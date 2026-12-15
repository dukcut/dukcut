//! `dukcut skills`: puts the agent skill built into this dukcut where coding
//! agents look for skills, and updates the copies already there.

use crate::common::write_atomic;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use dukcut_core::sha256;

use crate::cli::{Agent, SkillsCommand};
use crate::output::{self, SkillCopy, SkillsAnswer, Yes};

/// Built in, so the installed skill documents this dukcut's commands.
const SKILL: &str = "SKILL.md";
const CONTENT: &[u8] = include_bytes!("../../../../skills/dukcut/SKILL.md");
const CHECKSUM: &str = ".dukcut-skill.sha256";

// Releases 0.1.0 through 0.6.0 and the last pre-checksum development
// version. Recognize their exact contents so installations can migrate.
const LEGACY_CHECKSUMS: [&str; 7] = [
    "7c45c37c236be675d5f9ec67fc2419e8609c304dcb79e11775f229a3bdfdae25",
    "cf363b9315826f34f43dcced0c41c5a27f9d3cfbb28c086bdf1d3aab0e287469",
    "d597443f0fdf0768cb489f19353fdc7ba59325c370a7e94f54c6c498c471ea58",
    "d5ee965105a9478c0601085a8cd8cad62ecf3c31f3431180e6243e3f1ed1366d",
    "713421f0092df09c19ffbfcb8a8b3cab2d3b95e0e514924ff72cbc7d4baa3272",
    "0f08ed32ba0e113d59e82c33efe0f005cce0f5d7fcc990c927702984384ca230",
    "89077d1b06585dd7229bcac1832ddc03574104d22c66d5e82854251b5df89fa0",
];

/// The skill's directory in each skills directory.
const NAME: &str = "dukcut";

/// Installed for when no agent is named, and looked for by an update.
const AGENTS: [Agent; 3] = [Agent::Claude, Agent::Codex, Agent::Opencode];

pub fn skills_command(command: &SkillsCommand, as_json: bool) -> Result<()> {
    let places = Places::here()?;
    let (paths, write, force, dry_run) = match command {
        SkillsCommand::Install {
            agents,
            project,
            force,
            dry_run,
        } => {
            let agents: &[Agent] = if agents.is_empty() { &AGENTS } else { agents };
            (places.paths(agents, &[*project]), true, *force, *dry_run)
        }
        SkillsCommand::Update { force, dry_run } => (
            places.paths(&AGENTS, &[false, true]),
            true,
            *force,
            *dry_run,
        ),
        SkillsCommand::Status => (places.paths(&AGENTS, &[false, true]), false, false, false),
    };
    let mut skills = Vec::new();
    for path in paths {
        let mut found = inspect(&path)?;
        let update = matches!(command, SkillsCommand::Update { .. });
        let _lock = if write && !dry_run && found.needs_write(update, force) {
            // Use a stable sibling because the two managed files are replaced.
            let parent = path.parent().unwrap();
            fs::create_dir_all(parent)?;
            let file = fs::File::options()
                .create(true)
                .append(true)
                .read(true)
                .open(parent.join(".dukcut-install.lock"))?;
            file.lock()?;
            found = inspect(&path)?;
            Some(file)
        } else {
            None
        };
        if found.state == State::Missing && update {
            continue;
        }
        let status = if write && found.needs_write(update, force) {
            put(&path, &found, dry_run)?
        } else {
            found.state.label()
        };
        skills.push(SkillCopy { path, status });
    }
    if skills.is_empty() {
        bail!(
            "the skill is not installed for your user or in the project in the current \
             directory; `dukcut skills install` installs it"
        );
    }
    let version = env!("CARGO_PKG_VERSION");
    if as_json {
        output::print(&SkillsAnswer {
            ok: Yes,
            version: version.to_string(),
            skills,
        });
    } else {
        for copy in &skills {
            let path = copy.path.display();
            let message = match copy.status {
                "installed" => format!("installed the skill for dukcut {version}"),
                "current" => format!("has the skill for dukcut {version}"),
                "linked" => "uses a symlink, left in place".into(),
                "missing" => "skill is missing".into(),
                "outdated" => "skill can be updated".into(),
                "modified" if write => {
                    "skill differs from the installed copy, use --force to replace it".into()
                }
                "modified" => "skill differs from the installed copy".into(),
                "blocked" => "a path needed by the installer has a different file type".into(),
                "would_install" => format!("would install the skill for dukcut {version}"),
                "would_update" => format!("would update to the skill for dukcut {version}"),
                status => unreachable!("unrecognized skill status: {status}"),
            };
            println!("{path}: {message}");
        }
    }
    if write && !on_path() {
        eprintln!("note: dukcut is not on your PATH, and the skill runs it from there");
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

    fn paths(&self, agents: &[Agent], scopes: &[bool]) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for &project in scopes {
            for &agent in agents {
                let path = self.skill(agent, project);
                // Codex and agents share a path. A project can also be the home.
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
        paths
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Missing,
    Current,
    Outdated,
    Modified,
    Linked,
    Blocked,
}

impl State {
    fn label(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Current => "current",
            Self::Outdated => "outdated",
            Self::Modified => "modified",
            Self::Linked => "linked",
            Self::Blocked => "blocked",
        }
    }
}

#[derive(PartialEq, Eq)]
struct Found {
    state: State,
    skill: Option<Vec<u8>>,
    checksum: Option<Vec<u8>>,
}

impl Found {
    fn needs_write(&self, update: bool, force: bool) -> bool {
        match self.state {
            State::Missing => !update,
            State::Modified => force,
            State::Outdated => true,
            State::Linked | State::Blocked => false,
            // An interrupted update can leave the previous installation's marker.
            State::Current => self
                .checksum
                .as_deref()
                .is_some_and(|expected| expected != digest(CONTENT).as_bytes()),
        }
    }

    fn at(state: State) -> Self {
        Self {
            state,
            skill: None,
            checksum: None,
        }
    }
}

// Read only the files owned by the installer. Everything else belongs to the user.
fn inspect(path: &Path) -> Result<Found> {
    match kind(path)? {
        None => return Ok(Found::at(State::Missing)),
        Some(kind) if kind.is_symlink() => return Ok(Found::at(State::Linked)),
        Some(kind) if !kind.is_dir() => return Ok(Found::at(State::Blocked)),
        Some(_) => {}
    }
    let skill_path = path.join(SKILL);
    let checksum_path = path.join(CHECKSUM);
    let skill_kind = kind(&skill_path)?;
    let checksum_kind = kind(&checksum_path)?;
    for kind in [skill_kind, checksum_kind].into_iter().flatten() {
        if kind.is_symlink() {
            return Ok(Found::at(State::Linked));
        }
        if !kind.is_file() {
            return Ok(Found::at(State::Blocked));
        }
    }
    let skill = read(&skill_path, skill_kind)?;
    let checksum = read(&checksum_path, checksum_kind)?;
    let state = match (skill.as_deref(), checksum.as_deref()) {
        (None, None) => State::Missing,
        (Some(CONTENT), _) => State::Current,
        (Some(bytes), expected) if is_managed(bytes, expected) => State::Outdated,
        _ => State::Modified,
    };
    Ok(Found {
        state,
        skill,
        checksum,
    })
}

fn kind(path: &Path) -> Result<Option<fs::FileType>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata.file_type())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("cannot inspect {}", path.display())),
    }
}

fn read(path: &Path, kind: Option<fs::FileType>) -> Result<Option<Vec<u8>>> {
    kind.map(|_| fs::read(path))
        .transpose()
        .with_context(|| format!("cannot read {}", path.display()))
}

fn digest(bytes: &[u8]) -> String {
    format!("{}\n", sha256::hex(bytes))
}

fn is_managed(bytes: &[u8], expected: Option<&[u8]>) -> bool {
    let checksum = digest(bytes);
    match expected {
        Some(expected) => expected == checksum.as_bytes(),
        None => LEGACY_CHECKSUMS.contains(&checksum.trim_end()),
    }
}

fn put(path: &Path, found: &Found, dry_run: bool) -> Result<&'static str> {
    if dry_run {
        return Ok(if found.state == State::Missing {
            "would_install"
        } else {
            "would_update"
        });
    }
    fs::create_dir_all(path).with_context(|| format!("cannot create {}", path.display()))?;
    // Check again before writing in case another process installed or linked it.
    if inspect(path)? != *found {
        bail!(
            "the skill at {} changed during installation",
            path.display()
        );
    }
    if found.state != State::Current {
        write_atomic(path, SKILL, CONTENT)?;
        if inspect(path)?.state != State::Current {
            bail!(
                "the skill at {} changed during installation",
                path.display()
            );
        }
    }
    write_atomic(path, CHECKSUM, digest(CONTENT).as_bytes())?;
    Ok("installed")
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
    use std::path::Path;

    #[test]
    fn every_file_of_the_skill_is_built_in() {
        let skill = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/dukcut");
        let found: Vec<_> = std::fs::read_dir(skill)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(found, [super::SKILL]);
    }
}
