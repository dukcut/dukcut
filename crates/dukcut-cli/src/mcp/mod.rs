//! Local, opt-in MCP adapter. Each call uses the installed CLI's JSON contract.
//! Edits run in this process so they cannot outlive the server.
mod protocol;

use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Result, bail, ensure};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

const MAX_RESULT: usize = 12 * 1024;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(inline)]
enum Kind {
    Op,
    Section,
    Command,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Schema {
    kind: Kind,
    name: String,
    /// JSON Pointer within this schema, e.g. /properties/clip.
    #[serde(default)]
    pointer: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Edit {
    ops: Vec<serde_json::Map<String, Value>>,
    revision: String,
    key: String,
    /// Preview unless explicitly true.
    #[serde(default)]
    apply: bool,
}

fn tool<T: JsonSchema>(name: &str, description: &str) -> Value {
    json!({"name":name, "description":description, "inputSchema":schemars::schema_for!(T)})
}

fn catalog(allow_edits: bool) -> Value {
    let mut tools = vec![
        tool::<Empty>(
            "dukcut_context",
            "Read this project's revision, clips, problems and decisions. Check problems even on success.",
        ),
        tool::<Empty>(
            "dukcut_capabilities",
            "List CLI commands, flags, build features and edit operation names.",
        ),
        tool::<Schema>(
            "dukcut_schema",
            "Inspect one edit op, project section or command answer by name. Use pointer for large schemas.",
        ),
    ];
    if allow_edits {
        tools.push(tool::<Edit>(
            "dukcut_edit",
            "Preview an operation batch. Set apply=true to save. Use the context revision and a unique key per edit. Retry with the same key and ops. Closing stdin drains submitted requests. Wait for server exit before switching modes.",
        ));
    }
    Value::Array(tools)
}

pub fn serve(project: &Path, allow_edits: bool) -> Result<()> {
    let project = project.canonicalize()?;
    ensure!(project.is_file(), "expected a project file");
    let exe = std::env::current_exe()?;
    protocol::serve(catalog(allow_edits), |name, args| {
        call(&exe, &project, allow_edits, name, args).map_err(|error| {
            let message = error.to_string();
            if message.len() > MAX_RESULT {
                "Tool input or error too large. Check arguments and request a smaller batch.".into()
            } else {
                message
            }
        })
    })?;
    Ok(())
}

fn call(exe: &Path, project: &Path, allow_edits: bool, name: &str, args: &Value) -> Result<Value> {
    if matches!(name, "dukcut_context" | "dukcut_edit") {
        ensure!(
            project.canonicalize()? == project,
            "project path changed, restart the server"
        );
    }
    let mut cmd = Command::new(exe);
    cmd.arg("--json")
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    let mut pointer = String::new();
    match name {
        "dukcut_context" | "dukcut_capabilities" => {
            Empty::deserialize(args)?;
            if name == "dukcut_context" {
                cmd.arg("context").arg(project);
            } else {
                cmd.arg("capabilities");
            }
        }
        "dukcut_schema" => {
            let schema = Schema::deserialize(args)?;
            let flag = match schema.kind {
                Kind::Op => "op",
                Kind::Section => "section",
                Kind::Command => "command",
            };
            ensure!(schema.name.len() <= 256, "schema name too long");
            cmd.args(["schema", "--compact"])
                .arg(format!("--{flag}={}", schema.name));
            pointer = schema.pointer;
        }
        "dukcut_edit" if allow_edits => {
            let edit = Edit::deserialize(args)?;
            ensure!(
                dukcut_core::sha256::is_digest(&edit.revision),
                "expected the revision from dukcut_context"
            );
            ensure!(
                !edit.key.trim().is_empty() && edit.key.len() <= 256 && !edit.key.contains('\0'),
                "key must be 1–256 bytes, nonblank and free of NUL characters"
            );
            return run_edit(project, &edit);
        }
        _ => bail!("unknown or disabled tool"),
    }
    let output = cmd.output()?;
    let mut answer: Value = serde_json::from_slice(&output.stdout)?;
    if !output.status.success() {
        limit_lists(&mut answer);
        bail!("{answer}");
    }
    if name == "dukcut_schema" {
        let part = answer
            .pointer_mut(&pointer)
            .ok_or_else(|| anyhow::anyhow!("unknown schema pointer"))?
            .take();
        ensure!(
            part.to_string().len() <= MAX_RESULT,
            "Schema exceeds 12 KiB. Select a smaller pointer such as /required, /properties/NAME or /$defs/NAME."
        );
        return Ok(part);
    }
    limit_lists(&mut answer);
    ensure!(
        answer.to_string().len() <= MAX_RESULT,
        "Result exceeds 12 KiB. Use the CLI for full output."
    );
    Ok(answer)
}

fn run_edit(project: &Path, edit: &Edit) -> Result<Value> {
    let ops = serde_json::to_string(&edit.ops)?;
    let mut answer = Value::Null;
    let mut execute = || {
        crate::commands::edit::edit_command(
            project,
            &ops,
            !edit.apply,
            None,
            Some(|result: &crate::output::Edited| {
                answer = serde_json::to_value(result).expect("edit answers serialize");
            }),
            Some(&edit.key),
            Some(&edit.revision),
        )
    };
    let result = if edit.apply {
        execute()
    } else {
        dukcut_engine::analyze::without_cache_writes(execute)
    };
    if let Err(error) = result {
        let mut failure = match error.downcast_ref::<crate::common::Invalid>() {
            Some(invalid) => json!({"ok":false, "issues":invalid.0}),
            None => json!({"ok":false, "error":format!("{error:#}")}),
        };
        limit_lists(&mut failure);
        bail!("{failure}");
    }
    limit_lists(&mut answer);
    Ok(answer)
}

// Keep commit evidence and revision intact even when the diff is very large.
fn limit_lists(answer: &mut Value) {
    if answer.to_string().len() <= MAX_RESULT {
        return;
    }
    // Context and edit answers each contain at most three variable-size lists.
    for field in [
        "changes",
        "notes",
        "clips",
        "decisions",
        "problems",
        "issues",
    ] {
        if let Some(items) = answer.get_mut(field).and_then(Value::as_array_mut) {
            let mut bytes = 0;
            let keep = items
                .iter()
                .take_while(|item| {
                    bytes += item.to_string().len() + 1;
                    bytes <= MAX_RESULT / 4
                })
                .count();
            if keep < items.len() {
                items.truncate(keep);
                answer["truncated"] = true.into();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_diffs_preserve_commit_evidence() {
        let mut answer = json!({
            "saved":true, "revision":"rev", "receipt":"key",
            "changes":vec!["long change"; 4000]
        });
        limit_lists(&mut answer);
        assert!(answer.to_string().len() <= MAX_RESULT);
        assert_eq!(answer["truncated"], true);
        assert_eq!(answer["saved"], true);
        assert_eq!(answer["revision"], "rev");
        assert_eq!(answer["receipt"], "key");
        assert!(answer.get("clips").is_none());
    }
}
