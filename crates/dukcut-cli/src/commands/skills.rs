//! `dukcut skills`: puts the agent skill built into this dukcut where coding
//! agents look for skills, and updates the copies already there.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::cli::{Agent, SkillsCommand};
use crate::output::{self, SkillCopy, SkillsAnswer, Yes};

/// The skill's files, by their path in its directory. Built in, so the
/// skill a dukcut installs documents that dukcut's commands.
const FILES: [(&str, &str); 4] = [
    (
        "SKILL.md",
        include_str!("../../../../skills/dukcut/SKILL.md"),
    ),
    (
        "references/commands.md",
        include_str!("../../../../skills/dukcut/references/commands.md"),
    ),
    (
        "references/project-format.md",
        include_str!("../../../../skills/dukcut/references/project-format.md"),
    ),
    (
        "references/recipes.md",
        include_str!("../../../../skills/dukcut/references/recipes.md"),
    ),
];

/// The skill's directory in each skills directory.
const NAME: &str = "dukcut";

/// Installed for when no agent is named, and looked for by an update.
const AGENTS: [Agent; 3] = [Agent::Claude, Agent::Codex, Agent::Opencode];

pub fn skills_command(command: &SkillsCommand, as_json: bool) -> Result<()> {
    let places = Places::here()?;
    let skills = match command {
        SkillsCommand::Install { agents, project } => install(&places, agents, *project)?,
        SkillsCommand::Update => update(&places)?,
    };
    let version = env!("CARGO_PKG_VERSION");
    if !as_json {
        for copy in &skills {
            let path = copy.path.display();
            match copy.status {
                "current" => println!("{path} already has the skill of dukcut {version}"),
                "linked" => match fs::read_link(&copy.path) {
                    Ok(target) => {
                        println!("{path} links to {}, left as it is", target.display())
                    }
                    Err(_) => println!("{path} is a link, left as it is"),
                },
                _ => println!("skill of dukcut {version} installed in {path}"),
            }
        }
    }
    if !on_path() {
        eprintln!("note: dukcut is not on your PATH, and the skill runs it from there");
    }
    if as_json {
        output::print(&SkillsAnswer {
            ok: Yes,
            version: version.to_string(),
            skills,
        });
    }
    Ok(())
}

/// Where skills directories are: under the home and configuration
/// directories for the user, under the current directory for its project.
struct Places {
    home: PathBuf,
    config: PathBuf,
    project: PathBuf,
}

impl Places {
    fn here() -> Result<Places> {
        let set = |name| std::env::var_os(name).filter(|value| !value.is_empty());
        let home = PathBuf::from(
            set("HOME")
                .or_else(|| set("USERPROFILE"))
                .context("HOME (or USERPROFILE) is not set")?,
        );
        let config = set("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
        let project = std::env::current_dir().context("cannot tell the current directory")?;
        Ok(Places {
            home,
            config,
            project,
        })
    }

    /// Where `agent` finds this skill, for the user or in the project.
    fn skill(&self, agent: Agent, project: bool) -> PathBuf {
        let skills = match (project, agent) {
            (false, Agent::Claude) => self.home.join(".claude/skills"),
            (false, Agent::Codex | Agent::Agents) => self.home.join(".agents/skills"),
            (false, Agent::Opencode) => self.config.join("opencode/skills"),
            (true, Agent::Claude) => self.project.join(".claude/skills"),
            (true, Agent::Codex | Agent::Agents) => self.project.join(".agents/skills"),
            (true, Agent::Opencode) => self.project.join(".opencode/skills"),
        };
        skills.join(NAME)
    }
}

fn install(places: &Places, agents: &[Agent], project: bool) -> Result<Vec<SkillCopy>> {
    let agents = if agents.is_empty() { &AGENTS } else { agents };
    let mut copies: Vec<SkillCopy> = Vec::new();
    for &agent in agents {
        let path = places.skill(agent, project);
        // Codex and `agents` share a directory.
        if copies.iter().all(|copy| copy.path != path) {
            let status = put(&path)?;
            copies.push(SkillCopy { path, status });
        }
    }
    Ok(copies)
}

/// Replaces every copy of the skill found for the user or in the project,
/// except links, which follow what they point to (a checkout).
fn update(places: &Places) -> Result<Vec<SkillCopy>> {
    let mut copies: Vec<SkillCopy> = Vec::new();
    for project in [false, true] {
        for agent in AGENTS {
            let path = places.skill(agent, project);
            // The project's directories are the user's when it is the home.
            if copies.iter().any(|copy| copy.path == path) {
                continue;
            }
            let kind = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata.file_type(),
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    return Err(error).with_context(|| format!("cannot read {}", path.display()));
                }
            };
            let status = if kind.is_symlink() {
                "linked"
            } else {
                put(&path)?
            };
            copies.push(SkillCopy { path, status });
        }
    }
    if copies.is_empty() {
        bail!(
            "the skill is not installed for your user or in the project in the current \
             directory; `dukcut skills install` installs it"
        );
    }
    Ok(copies)
}

/// Puts this dukcut's skill at `path`, in place of whatever is there,
/// unless it already is. Says which.
fn put(path: &Path) -> Result<&'static str> {
    if holds_skill(path) {
        return Ok("current");
    }
    let parent = path.parent().context("a skill needs a parent directory")?;
    fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
    // Written beside it, then moved in place of the old one at once.
    let fresh = parent.join(format!(".{NAME}.new"));
    remove(&fresh)?;
    write_skill(&fresh).with_context(|| format!("cannot write to {}", parent.display()))?;
    remove(path)?;
    fs::rename(&fresh, path).with_context(|| format!("cannot write {}", path.display()))?;
    Ok("installed")
}

fn write_skill(dir: &Path) -> io::Result<()> {
    for (name, text) in FILES {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, text)?;
    }
    Ok(())
}

/// Removes a file, a link (not what it points to) or a directory.
fn remove(path: &Path) -> Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => Err(error),
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
    };
    removed.with_context(|| format!("cannot remove {}", path.display()))
}

/// Whether `path` is a directory (not a link) holding this dukcut's skill
/// and nothing else.
fn holds_skill(path: &Path) -> bool {
    if !fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir()) {
        return false;
    }
    let mut found = BTreeSet::new();
    if files(path, Path::new(""), &mut found).is_err() {
        return false;
    }
    let expected: BTreeSet<PathBuf> = FILES.iter().map(|(name, _)| name.into()).collect();
    found == expected
        && FILES.iter().all(|(name, text)| {
            fs::read(path.join(name)).is_ok_and(|bytes| bytes == text.as_bytes())
        })
}

/// Adds the files under `root`/`dir` to `found`, by their path in `root`.
fn files(root: &Path, dir: &Path, found: &mut BTreeSet<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(root.join(dir))? {
        let entry = entry?;
        let name = dir.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            files(root, &name, found)?;
        } else {
            found.insert(name);
        }
    }
    Ok(())
}

/// Whether a `dukcut` is on the PATH, where the skill runs it from.
fn on_path() -> bool {
    let binary = if cfg!(windows) {
        "dukcut.exe"
    } else {
        "dukcut"
    };
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(binary).is_file()))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    #[test]
    fn every_file_of_the_skill_is_built_in() {
        let skill = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/dukcut");
        let mut found = BTreeSet::new();
        super::files(&skill, Path::new(""), &mut found).unwrap();
        let built_in: BTreeSet<PathBuf> =
            super::FILES.iter().map(|(name, _)| name.into()).collect();
        assert_eq!(found, built_in, "add the skill's files to FILES");
    }
}
