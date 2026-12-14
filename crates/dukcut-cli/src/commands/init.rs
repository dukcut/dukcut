//! `dukcut init`: lays out a directory to edit videos in with a coding
//! agent, with the files that tell the agent how to work there and keep
//! what the user decides.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use dukcut_core::Issue;

use crate::common::Invalid;
use crate::output::{self, InitFile, Initialized, Yes};

const AGENTS: &str = include_str!("../../templates/init/AGENTS.md");
const STYLE: &str = include_str!("../../templates/init/STYLE.md");
const NOTES: &str = include_str!("../../templates/init/NOTES.md");
const PROJECT: &str = include_str!("../../templates/init/project.json");
const GITIGNORE: &str = include_str!("../../templates/init/gitignore");

/// The line of `STYLE.md` that says the user was not asked yet. The agent
/// deletes it after the first session (see the `AGENTS.md` template).
const NOT_SET_UP: &str = "Status: not set up";

/// The video made when none is named and the project has none.
const FIRST_VIDEO: &str = "main";

pub fn init_command(dir: Option<&Path>, video: Option<&str>, as_json: bool) -> Result<()> {
    let root = dir.unwrap_or(Path::new("."));
    let video = match video {
        Some(name) => Some(video_name(name)?),
        // A project that has videos is not given another unasked.
        None if has_videos(&root.join("videos")) => None,
        None => Some(FIRST_VIDEO),
    };

    let mut files = Vec::new();
    let mut put = |path: PathBuf, text: &str| -> Result<()> {
        let status = write_new(&path, text)?;
        files.push(InitFile { path, status });
        Ok(())
    };
    put(root.join("AGENTS.md"), AGENTS)?;
    put(root.join("STYLE.md"), STYLE)?;
    put(root.join(".gitignore"), GITIGNORE)?;
    make_dir(&root.join("media"))?;
    make_dir(&root.join("references"))?;
    if let Some(name) = video {
        let dir = root.join("videos").join(name);
        // Written as JSON text, so a quote in the name stays a valid file.
        let title = serde_json::Value::from(name).to_string();
        put(
            dir.join("project.json"),
            &PROJECT.replace("\"{{video}}\"", &title),
        )?;
        put(dir.join("NOTES.md"), &NOTES.replace("{{video}}", name))?;
        make_dir(&dir.join("media"))?;
        make_dir(&dir.join("out"))?;
    }

    let not_set_up =
        fs::read_to_string(root.join("STYLE.md")).is_ok_and(|text| text.contains(NOT_SET_UP));
    let prompt = match video {
        _ if not_set_up => "Read AGENTS.md and set this project up with me.".to_string(),
        Some(name) => {
            format!("Read AGENTS.md and videos/{name}/NOTES.md, and start this video with me.")
        }
        None => "Read AGENTS.md and continue with me.".to_string(),
    };

    if as_json {
        output::print(&Initialized {
            ok: Yes,
            path: root.to_path_buf(),
            video: video.map(str::to_string),
            files,
            prompt,
        });
    } else {
        for file in &files {
            println!("{:<8} {}", file.status, file.path.display());
        }
        println!("\nOpen {} in your coding agent and say:", root.display());
        println!("  {prompt}");
    }
    Ok(())
}

/// A video's name is its directory's, so it must be one path component.
fn video_name(name: &str) -> Result<&str, Invalid> {
    let plain = !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control);
    if plain {
        return Ok(name);
    }
    let issue = Issue {
        hint: Some("a directory name, such as episode-2".into()),
        ..Issue::new(
            "invalid_argument",
            "",
            format!("--video {name}: not a name for a directory in videos/"),
        )
    };
    Err(issue.into())
}

fn has_videos(videos: &Path) -> bool {
    fs::read_dir(videos).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
    })
}

/// Writes `text` to `path` unless something is there already: what the
/// user or the agent wrote is never replaced. Says which.
fn write_new(path: &Path, text: &str) -> Result<&'static str> {
    if let Some(parent) = path.parent() {
        make_dir(parent)?;
    }
    // A second init may have created the file since we listed the videos.
    let mut file = match fs::File::create_new(path) {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => return Ok("kept"),
        result => result.with_context(|| format!("cannot create {}", path.display()))?,
    };
    file.write_all(text.as_bytes())
        .with_context(|| format!("cannot write {}", path.display()))?;
    Ok("created")
}

fn make_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).with_context(|| format!("cannot create {}", path.display()))
}
