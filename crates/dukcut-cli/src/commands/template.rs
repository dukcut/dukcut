//! `template`: projects made from a template's placeholders.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use dukcut_core::{Issue, Project, Timeline, template};
use serde_json::{Map, Value, json};

use crate::common::{Invalid, summary};
use crate::output::{self, Made, MadeProject, Summary, Variable, Variables, Yes};

fn read_json(path: &Path) -> Result<Value> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("{} is not valid JSON", path.display()))
}

/// Makes one project per set of values from the template at `path`: all of
/// them, or none if any is invalid.
pub fn fill_template(
    path: &Path,
    vars: Option<&Path>,
    set: &[String],
    output: Option<&str>,
    list: bool,
    as_json: bool,
) -> Result<()> {
    let fail = |code: &'static str, problems: Vec<String>| {
        let issues: Vec<Issue> = problems
            .into_iter()
            .map(|problem| Issue::new(code, "", problem))
            .collect();
        Invalid(issues)
    };
    let source = read_json(path)?;
    if list {
        let variables = template::variables(&source)
            .map_err(|problem| fail("invalid_template", vec![problem]))?;
        if as_json {
            let variables = variables
                .iter()
                .map(|v| Variable {
                    name: v.name.clone(),
                    description: v.description.clone(),
                    default: v.default.clone(),
                    required: v.default.is_none(),
                })
                .collect();
            output::print(&Variables { ok: Yes, variables });
        } else if variables.is_empty() {
            println!("the template declares no variables");
        } else {
            for variable in variables {
                let default = match &variable.default {
                    Some(default) => format!("default {default}"),
                    None => "required".into(),
                };
                let description = variable.description.unwrap_or_default();
                println!("{:<16}{default:<20}{description}", variable.name);
            }
        }
        return Ok(());
    }

    let mut sets: Vec<Map<String, Value>> = match vars.map(read_json).transpose()? {
        None => vec![Map::new()],
        Some(Value::Object(values)) => vec![values],
        Some(Value::Array(rows)) if rows.iter().all(Value::is_object) && !rows.is_empty() => rows
            .into_iter()
            .filter_map(|row| row.as_object().cloned())
            .collect(),
        Some(_) => anyhow::bail!("--vars must hold a JSON object, or a list of objects"),
    };
    for pair in set {
        let (name, value) = pair
            .split_once('=')
            .with_context(|| format!("--set expects NAME=VALUE, got {pair:?}"))?;
        let value = serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.into()));
        for values in &mut sets {
            values.insert(name.to_owned(), value.clone());
        }
    }
    anyhow::ensure!(
        sets.len() == 1 || output.is_some(),
        "making several projects needs --output with a placeholder, e.g. -o 'out-{{{{index}}}}.json'"
    );

    // Everything is checked before anything is written.
    let mut made: Vec<(Option<PathBuf>, String, Timeline)> = Vec::new();
    for (index, values) in sets.iter().enumerate() {
        let which = match sets.len() {
            1 => String::new(),
            _ => format!("set {}: ", index + 1),
        };
        let filled = template::expand(&source, values).map_err(|problems| {
            fail(
                "template_failed",
                problems
                    .into_iter()
                    .map(|p| format!("{which}{p}"))
                    .collect(),
            )
        })?;
        let target = match output {
            Some(pattern) => {
                let mut scope = values.clone();
                scope.insert("index".into(), json!(index + 1));
                let target = template::expand_text(pattern, &scope).map_err(|problems| {
                    fail(
                        "template_failed",
                        problems
                            .into_iter()
                            .map(|p| format!("{which}--output{p}"))
                            .collect(),
                    )
                })?;
                Some(PathBuf::from(target))
            }
            None => None,
        };
        if let Some(repeated) = target
            .as_ref()
            .filter(|t| made.iter().any(|(m, ..)| m.as_ref() == Some(*t)))
        {
            anyhow::bail!(
                "two sets of values would be saved to {}; put a placeholder such as {{{{index}}}} in --output",
                repeated.display()
            );
        }
        let project = Project::parse(&filled.to_string())
            .map_err(|error| fail("invalid_project", vec![format!("{which}{error}")]))?;
        // Asset paths are relative to where the project will live.
        let home = target.as_deref().unwrap_or(path);
        let timeline = dukcut_engine::resolve(&project, home).map_err(|mut issues| {
            issues
                .iter_mut()
                .for_each(|issue| issue.message = format!("{which}{}", issue.message));
            Invalid(issues)
        })?;
        made.push((target, project.to_json(), timeline));
    }

    let mut projects = Vec::new();
    for (target, text, timeline) in &made {
        match target {
            Some(target) => {
                if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent)
                        .with_context(|| format!("cannot create {}", parent.display()))?;
                }
                std::fs::write(target, text)
                    .with_context(|| format!("cannot write {}", target.display()))?;
                if !as_json {
                    println!("ok  {}  {}", target.display(), summary(timeline));
                }
                projects.push(MadeProject {
                    path: Some(target.clone()),
                    project: None,
                    summary: Summary::of(timeline),
                });
            }
            None if as_json => projects.push(MadeProject {
                path: None,
                project: Some(serde_json::from_str(text)?),
                summary: Summary::of(timeline),
            }),
            None => println!("{text}"),
        }
    }
    if as_json {
        output::print(&Made { ok: Yes, projects });
    }
    Ok(())
}
