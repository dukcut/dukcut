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
    assert_eq!(
        fs::read(copy.join("SKILL.md")).unwrap(),
        fs::read(source().join("SKILL.md")).unwrap(),
        "{}",
        copy.display()
    );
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

#[test]
fn status_and_dry_run_are_read_only() {
    let home = workspace("skills_dry_run");
    fs::create_dir_all(home.join("project")).unwrap();

    let (code, answer) = skills(&home, &["status"]);
    assert_eq!(code, 0, "{answer}");
    let found = copies(&home, &answer);
    assert_eq!(found.len(), 6);
    assert!(found.iter().all(|(_, status)| status == "missing"));

    let (code, answer) = skills(&home, &["install", "claude", "--dry-run"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(
        copies(&home, &answer),
        pairs(&[(".claude/skills/dukcut", "would_install")])
    );
    assert!(!home.join(".claude").exists());

    let (code, answer) = skills(&home, &["update"]);
    assert_eq!(code, 1);
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("dukcut skills install"),
        "{answer}"
    );
}

#[test]
fn update_preserves_local_edits_until_forced_and_keeps_extra_files() {
    let home = workspace("skills_local_edits");
    fs::create_dir_all(home.join("project")).unwrap();
    skills(&home, &["install", "claude", "codex"]);
    skills(&home, &["install", "opencode", "--project"]);

    let claude = home.join(".claude/skills/dukcut");
    let extra = claude.join("references/local.md");
    fs::write(claude.join("SKILL.md"), "local edits").unwrap();
    fs::create_dir(extra.parent().unwrap()).unwrap();
    fs::write(&extra, "local reference").unwrap();

    let codex = home.join(".agents/skills/dukcut");
    let old_skill = b"an older skill";
    fs::write(codex.join("SKILL.md"), old_skill).unwrap();
    fs::write(
        codex.join(".dukcut-skill.sha256"),
        format!("{}\n", dukcut_core::sha256::hex(old_skill)),
    )
    .unwrap();

    let (code, answer) = skills(&home, &["status"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(
        copies(&home, &answer),
        pairs(&[
            (".claude/skills/dukcut", "modified"),
            (".agents/skills/dukcut", "outdated"),
            (".config/opencode/skills/dukcut", "missing"),
            ("project/.claude/skills/dukcut", "missing"),
            ("project/.agents/skills/dukcut", "missing"),
            ("project/.opencode/skills/dukcut", "current"),
        ])
    );

    let (code, answer) = skills(&home, &["update", "--dry-run", "--force"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(
        copies(&home, &answer),
        pairs(&[
            (".claude/skills/dukcut", "would_update"),
            (".agents/skills/dukcut", "would_update"),
            ("project/.opencode/skills/dukcut", "current"),
        ])
    );
    assert_eq!(fs::read(codex.join("SKILL.md")).unwrap(), old_skill);

    let (code, answer) = skills(&home, &["update"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(
        copies(&home, &answer),
        pairs(&[
            (".claude/skills/dukcut", "modified"),
            (".agents/skills/dukcut", "installed"),
            ("project/.opencode/skills/dukcut", "current"),
        ])
    );
    same_as_source(&codex);

    let (code, answer) = skills(&home, &["install", "claude"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(
        copies(&home, &answer),
        pairs(&[(".claude/skills/dukcut", "modified")])
    );
    assert_eq!(
        fs::read_to_string(claude.join("SKILL.md")).unwrap(),
        "local edits"
    );

    let (code, answer) = skills(&home, &["install", "claude", "--force"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(
        copies(&home, &answer),
        pairs(&[(".claude/skills/dukcut", "installed")])
    );
    same_as_source(&claude);
    assert_eq!(fs::read_to_string(extra).unwrap(), "local reference");
}

#[cfg(unix)]
#[test]
fn install_and_update_preserve_links_even_with_force() {
    use std::os::unix::fs::symlink;

    let home = workspace("skills_links");
    fs::create_dir_all(home.join("project")).unwrap();
    let checkout = home.join("checkout");
    fs::create_dir_all(&checkout).unwrap();
    fs::write(checkout.join("SKILL.md"), "being edited").unwrap();

    let claude = home.join(".claude/skills/dukcut");
    fs::create_dir_all(claude.parent().unwrap()).unwrap();
    symlink(&checkout, &claude).unwrap();
    let codex = home.join(".agents/skills/dukcut");
    fs::create_dir_all(&codex).unwrap();
    symlink(checkout.join("SKILL.md"), codex.join("SKILL.md")).unwrap();

    let opencode = home.join(".config/opencode/skills/dukcut");
    fs::create_dir_all(opencode.parent().unwrap()).unwrap();
    symlink(home.join("missing"), &opencode).unwrap();

    for action in ["install", "update"] {
        let (code, answer) = skills(&home, &[action, "--force"]);
        assert_eq!(code, 0, "{answer}");
        assert_eq!(
            copies(&home, &answer),
            pairs(&[
                (".claude/skills/dukcut", "linked"),
                (".agents/skills/dukcut", "linked"),
                (".config/opencode/skills/dukcut", "linked"),
            ])
        );
    }
    assert!(
        !claude
            .parent()
            .unwrap()
            .join(".dukcut-install.lock")
            .exists()
    );
    assert!(fs::symlink_metadata(&claude).unwrap().is_symlink());
    assert!(
        fs::symlink_metadata(codex.join("SKILL.md"))
            .unwrap()
            .is_symlink()
    );
    assert!(fs::symlink_metadata(&opencode).unwrap().is_symlink());
    assert_eq!(
        fs::read_to_string(checkout.join("SKILL.md")).unwrap(),
        "being edited"
    );
}

#[test]
fn force_keeps_non_file_collisions_in_place() {
    let home = workspace("skills_blocked");
    fs::create_dir_all(home.join("project")).unwrap();
    let claude = home.join(".claude/skills/dukcut");
    fs::create_dir_all(claude.join("SKILL.md")).unwrap();
    let codex = home.join(".agents/skills/dukcut");
    fs::create_dir_all(codex.parent().unwrap()).unwrap();
    fs::write(&codex, "another file").unwrap();

    let (code, answer) = skills(&home, &["install", "claude", "codex", "--force"]);
    assert_eq!(code, 0, "{answer}");
    assert_eq!(
        copies(&home, &answer),
        pairs(&[
            (".claude/skills/dukcut", "blocked"),
            (".agents/skills/dukcut", "blocked"),
        ])
    );
    assert!(claude.join("SKILL.md").is_dir());
    assert_eq!(fs::read_to_string(codex).unwrap(), "another file");
}

#[cfg(unix)]
#[test]
fn checkout_install_tracks_its_content_and_protects_edits() {
    let home = common::TestDir::new("shell-skill");
    let project = home.join("project");
    fs::create_dir(&project).unwrap();
    let status = Command::new("sh")
        .arg(source().parent().unwrap().join("install.sh"))
        .args(["--project", "codex"])
        .current_dir(&project)
        .status()
        .unwrap();
    assert!(status.success());
    let copy = project.join(".agents/skills/dukcut");
    let file = copy.join("SKILL.md");
    let digest = dukcut_core::sha256::hex(&fs::read(&file).unwrap());
    assert_eq!(
        fs::read_to_string(copy.join(".dukcut-skill.sha256"))
            .unwrap()
            .trim(),
        digest
    );
    fs::write(&file, "local").unwrap();
    let (_, answer) = skills(&home, &["update"]);
    assert_eq!(answer["skills"][0]["status"], "modified");
    assert_eq!(fs::read_to_string(file).unwrap(), "local");
}

#[test]
fn no_op_install_and_update_do_not_need_a_writable_lock() {
    let home = common::TestDir::new("skills-read-only");
    fs::create_dir_all(home.join("project")).unwrap();
    let parent = home.join(".agents/skills");
    let copy = parent.join("dukcut");
    fs::create_dir_all(&copy).unwrap();
    // Even opening the lock would fail, regardless of the test user's permissions.
    fs::create_dir(parent.join(".dukcut-install.lock")).unwrap();
    for state in ["current", "modified", "blocked"] {
        match state {
            "current" => {
                fs::copy(source().join("SKILL.md"), copy.join("SKILL.md")).unwrap();
            }
            "modified" => fs::write(copy.join("SKILL.md"), "local").unwrap(),
            _ => {
                fs::remove_file(copy.join("SKILL.md")).unwrap();
                fs::create_dir(copy.join("SKILL.md")).unwrap();
            }
        }
        for args in [&["install", "codex"][..], &["update"]] {
            let (code, answer) = skills(&home, args);
            assert_eq!(code, 0, "{answer}");
            assert_eq!(answer["skills"][0]["status"], state);
            assert!(!copy.join(".dukcut-skill.sha256").exists());
        }
    }
}

#[test]
fn update_repairs_only_a_stale_checksum_for_current_content() {
    let home = common::TestDir::new("skills-stale-marker");
    fs::create_dir(home.join("project")).unwrap();
    assert_eq!(skills(&home, &["install", "codex"]).0, 0);
    let copy = home.join(".agents/skills/dukcut");
    let marker = copy.join(".dukcut-skill.sha256");
    let expected = fs::read(&marker).unwrap();
    let skill = copy.join("SKILL.md");
    let original = home.join("original");
    fs::hard_link(&skill, &original).unwrap();
    fs::write(&marker, "stale").unwrap();
    for args in [&["status"][..], &["update", "--dry-run"]] {
        assert_eq!(skills(&home, args).0, 0);
        assert_eq!(fs::read(&marker).unwrap(), b"stale");
    }
    assert_eq!(skills(&home, &["update"]).0, 0);
    assert_eq!(fs::read(&marker).unwrap(), expected);
    let lock = home.join(".agents/skills/.dukcut-install.lock");
    fs::remove_file(&lock).unwrap();
    fs::create_dir(lock).unwrap();
    assert_eq!(skills(&home, &["update"]).0, 0);
    fs::write(original, "local").unwrap();
    assert_eq!(fs::read(skill).unwrap(), b"local");
    assert_eq!(
        skills(&home, &["update"]).1["skills"][0]["status"],
        "modified"
    );
    assert_eq!(fs::read(marker).unwrap(), expected);
}

#[cfg(unix)]
#[test]
fn checkout_installer_does_not_adopt_edits_made_after_copy() {
    use std::os::unix::fs::PermissionsExt;
    let home = common::TestDir::new("shell-skill-edit");
    let project = home.join("project");
    fs::create_dir(&project).unwrap();
    let cp = home.join("cp");
    fs::write(
        &cp,
        "#!/bin/sh\n/bin/cp \"$@\" || exit 1\nprintf local > .agents/skills/dukcut/SKILL.md\n",
    )
    .unwrap();
    fs::set_permissions(cp, fs::Permissions::from_mode(0o755)).unwrap();
    let status = Command::new("sh")
        .arg(source().parent().unwrap().join("install.sh"))
        .args(["--project", "codex"])
        .env("PATH", format!("{}:/usr/bin:/bin", home.display()))
        .current_dir(&project)
        .status()
        .unwrap();
    assert!(status.success());
    let (_, answer) = skills(&home, &["update"]);
    assert_eq!(answer["skills"][0]["status"], "modified");
    assert_eq!(
        fs::read(project.join(".agents/skills/dukcut/SKILL.md")).unwrap(),
        b"local"
    );
}
