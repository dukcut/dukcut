//! `dukcut skills` end to end: the skill built into the binary installed
//! for the user and in a project, and updated in place, in a home of the
//! test's own.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::workspace;
use serde_json::Value;

/// Runs `dukcut --json skills …` in `home/project` with `home` as the home,
/// and returns its exit code and answer.
fn skills(home: &Path, arguments: &[&str]) -> (i32, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_dukcut"))
        .env("DUKCUT_LOG", "off")
        .current_dir(home.join("project"))
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .args(["--json", "skills"])
        .args(arguments)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    (
        output.status.code().unwrap(),
        serde_json::from_str(&text).unwrap_or_else(|_| panic!("not JSON: {text}")),
    )
}

/// Each copy's path, relative to `home`, and status.
fn copies(home: &Path, answer: &Value) -> Vec<(String, String)> {
    answer["skills"]
        .as_array()
        .unwrap()
        .iter()
        .map(|copy| {
            let path = Path::new(copy["path"].as_str().unwrap());
            let path = path
                .strip_prefix(home)
                .unwrap()
                .to_str()
                .unwrap()
                .to_string();
            (path, copy["status"].as_str().unwrap().to_string())
        })
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(path, status)| (path.to_string(), status.to_string()))
        .collect()
}

/// The skill in the repository, which the binary carries.
fn source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/dukcut")
}

/// Whether `copy` holds the same files as the repository's skill.
fn same_as_source(copy: &Path) {
    for name in [
        "SKILL.md",
        "references/commands.md",
        "references/project-format.md",
        "references/recipes.md",
    ] {
        assert_eq!(
            fs::read(copy.join(name)).unwrap(),
            fs::read(source().join(name)).unwrap(),
            "{name} in {}",
            copy.display()
        );
    }
}

#[test]
fn install_puts_the_skill_where_each_agent_reads_it() {
    let home = workspace("skills_install");
    fs::create_dir_all(home.join("project")).unwrap();

    let (code, answer) = skills(&home, &["install"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(answer["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        copies(&home, &answer),
        pairs(&[
            (".claude/skills/dukcut", "installed"),
            (".agents/skills/dukcut", "installed"),
            (".config/opencode/skills/dukcut", "installed"),
        ])
    );
    for copy in &answer["skills"].as_array().unwrap()[..] {
        same_as_source(Path::new(copy["path"].as_str().unwrap()));
    }

    // Again: nothing to do.
    let (_, answer) = skills(&home, &["install"]);
    assert!(
        copies(&home, &answer)
            .iter()
            .all(|(_, status)| status == "current")
    );

    // Codex and `agents` share a directory; a project has its own.
    let (_, answer) = skills(&home, &["install", "codex", "agents", "--project"]);
    assert_eq!(
        copies(&home, &answer),
        pairs(&[("project/.agents/skills/dukcut", "installed")])
    );
    same_as_source(&home.join("project/.agents/skills/dukcut"));
}

#[cfg(unix)]
#[test]
fn update_replaces_the_copies_there_are_and_leaves_links() {
    let home = workspace("skills_update");
    fs::create_dir_all(home.join("project")).unwrap();

    let (code, answer) = skills(&home, &["update"]);
    assert_eq!(code, 1);
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("dukcut skills install"),
        "{answer}"
    );

    skills(&home, &["install", "claude", "codex"]);
    skills(&home, &["install", "opencode", "--project"]);
    // An older skill: a changed file, and one it no longer has.
    let claude = home.join(".claude/skills/dukcut");
    fs::write(claude.join("SKILL.md"), "an older skill").unwrap();
    fs::write(claude.join("references/gone.md"), "gone").unwrap();
    // One linked to a checkout, which must not be written through.
    let checkout = home.join("checkout");
    fs::create_dir_all(&checkout).unwrap();
    fs::write(checkout.join("SKILL.md"), "being edited").unwrap();
    let agents = home.join(".agents/skills/dukcut");
    fs::remove_dir_all(&agents).unwrap();
    std::os::unix::fs::symlink(&checkout, &agents).unwrap();

    let (code, answer) = skills(&home, &["update"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(
        copies(&home, &answer),
        pairs(&[
            (".claude/skills/dukcut", "installed"),
            (".agents/skills/dukcut", "linked"),
            ("project/.opencode/skills/dukcut", "current"),
        ])
    );
    same_as_source(&claude);
    assert!(!claude.join("references/gone.md").exists());
    assert!(fs::symlink_metadata(&agents).unwrap().is_symlink());
    assert_eq!(
        fs::read_to_string(checkout.join("SKILL.md")).unwrap(),
        "being edited"
    );
}
