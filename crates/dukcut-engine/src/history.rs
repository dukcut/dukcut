//! Undo and redo for a project file.
//!
//! Every state the project has been in is kept as a numbered copy in
//! `.dukcut/history/<file name>/` next to the project, with `head` naming the
//! current one. Projects are small, so whole copies are cheaper than being
//! clever.

use std::io;
use std::path::{Path, PathBuf};

fn directory(project: &Path) -> PathBuf {
    let name = project.file_name().unwrap_or_default();
    project
        .parent()
        .unwrap_or(Path::new(""))
        .join(".dukcut")
        .join("history")
        .join(name)
}

fn state(directory: &Path, index: usize) -> PathBuf {
    directory.join(format!("{index:05}.json"))
}

fn head(directory: &Path) -> Option<usize> {
    std::fs::read_to_string(directory.join("head"))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Makes `text` the state after `head`, discarding anything that could have
/// been redone, and moves `head` to it.
fn push(directory: &Path, head: Option<usize>, text: &str) -> io::Result<usize> {
    let index = head.map_or(0, |head| head + 1);
    let mut stale = index + 1;
    while std::fs::remove_file(state(directory, stale)).is_ok() {
        stale += 1;
    }
    std::fs::write(state(directory, index), text)?;
    std::fs::write(directory.join("head"), index.to_string())?;
    Ok(index)
}

/// Brings the history up to date with the file as it is now (it may have been
/// edited by hand) and returns the current state's index.
fn sync(directory: &Path, current: &str) -> io::Result<usize> {
    std::fs::create_dir_all(directory)?;
    match head(directory) {
        Some(index)
            if std::fs::read_to_string(state(directory, index))
                .is_ok_and(|saved| saved == current) =>
        {
            Ok(index)
        }
        head => push(directory, head, current),
    }
}

/// Records that the project went from `before` to `after`.
pub fn record(project: &Path, before: &str, after: &str) -> io::Result<()> {
    let directory = directory(project);
    let index = sync(&directory, before)?;
    push(&directory, Some(index), after)?;
    Ok(())
}

/// Restores the previous (`steps = -1`) or next (`steps = 1`) state of the
/// project file. Returns the text before and after the move, or `None` when
/// there is nothing to move to.
pub fn step(project: &Path, steps: isize) -> io::Result<Option<(String, String)>> {
    let current = std::fs::read_to_string(project)?;
    let directory = directory(project);
    let index = sync(&directory, &current)?;
    let Some(target) = index.checked_add_signed(steps) else {
        return Ok(None);
    };
    let Ok(restored) = std::fs::read_to_string(state(&directory, target)) else {
        return Ok(None);
    };
    std::fs::write(project, &restored)?;
    std::fs::write(directory.join("head"), target.to_string())?;
    Ok(Some((current, restored)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_and_redo_walk_the_recorded_states() {
        let dir = std::env::temp_dir().join(format!("dukcut-history-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let project = dir.join("p.json");
        let read = || std::fs::read_to_string(&project).unwrap();
        let save = |before: &str, after: &str| {
            std::fs::write(&project, after).unwrap();
            record(&project, before, after).unwrap();
        };

        std::fs::write(&project, "one").unwrap();
        assert_eq!(step(&project, -1).unwrap(), None, "nothing to undo yet");
        save("one", "two");
        save("two", "three");

        assert_eq!(
            step(&project, -1).unwrap(),
            Some(("three".into(), "two".into()))
        );
        assert_eq!(step(&project, -1).unwrap().unwrap().1, "one");
        assert_eq!(step(&project, -1).unwrap(), None);
        assert_eq!(step(&project, 1).unwrap().unwrap().1, "two");
        assert_eq!(read(), "two");

        // A new edit discards what could have been redone.
        save("two", "four");
        assert_eq!(step(&project, 1).unwrap(), None);

        // A change made by hand is a state of its own, so undo returns to before it.
        std::fs::write(&project, "by hand").unwrap();
        assert_eq!(
            step(&project, -1).unwrap(),
            Some(("by hand".into(), "four".into()))
        );
        assert_eq!(step(&project, 1).unwrap().unwrap().1, "by hand");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
