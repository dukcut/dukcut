//! File transactions, undo and redo. Writers lock a stable sidecar before
//! reading the project. Readers see complete old or new files via rename.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use dukcut_core::sha256;
use serde::{Deserialize, Serialize};

fn directory(project: &Path) -> PathBuf {
    project
        .parent()
        .unwrap_or(Path::new(""))
        .join(".dukcut/history")
        .join(project.file_name().unwrap_or_default())
}

fn state(directory: &Path, index: usize) -> PathBuf {
    directory.join(format!("{index:05}.json"))
}

/// Write in the destination directory so the final rename stays on one
/// filesystem. A failed write never truncates the existing file.
fn replace(path: &Path, text: &str) -> io::Result<()> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let (temporary, mut file) = loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let temporary = path.with_file_name(format!(".dukcut-{}-{id}.tmp", std::process::id()));
        match File::create_new(&temporary) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            result => break (temporary, result?),
        }
    };
    let result = (|| {
        match fs::metadata(path) {
            Ok(metadata) if metadata.permissions().readonly() => {
                return Err(io::Error::new(
                    ErrorKind::PermissionDenied,
                    format!("{} is read-only", path.display()),
                ));
            }
            Ok(metadata) => file.set_permissions(metadata.permissions())?,
            Err(error) if error.kind() == ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

/// Snapshot numbers are immutable while in use. An edit after undo can
/// therefore prepare a new branch without overwriting the redo states.
#[derive(Clone, Default, Serialize, Deserialize)]
struct History {
    states: Vec<usize>,
    cursor: usize,
    receipts: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Head {
    /// The original format, a number pointing into consecutive snapshots.
    Legacy(usize),
    Saved(History),
    /// Publish both choices before replacing the project. If a process
    /// stops between renames, the project itself decides which one won.
    Pending {
        before: History,
        after: History,
        revision: String,
    },
}

impl History {
    fn read(directory: &Path, current: &str) -> io::Result<Self> {
        let head = match fs::read(directory.join("head")) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let legacy = matches!(head, Head::Legacy(_));
        let history = match head {
            Head::Legacy(cursor) => {
                let mut states = Vec::new();
                while state(directory, states.len()).try_exists()? {
                    states.push(states.len());
                }
                if states.is_empty() {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        "missing undo snapshot",
                    ));
                }
                Self {
                    states,
                    cursor,
                    ..Self::default()
                }
            }
            Head::Saved(history) => history,
            Head::Pending {
                before,
                after,
                revision,
            } => {
                if sha256::hex(current.as_bytes()) == revision {
                    after
                } else {
                    before
                }
            }
        };
        if history.cursor >= history.states.len().max(1)
            || !history.states.windows(2).all(|pair| pair[0] < pair[1])
        {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "invalid undo history",
            ));
        }
        // Freeze the old format's implicitly discovered redo range before
        // writing new snapshots. Otherwise an interrupted first edit would
        // expose uncommitted files as redo entries on the next open.
        if legacy {
            replace(&directory.join("head"), &serde_json::to_string(&history)?)?;
        }
        Ok(history)
    }
}

/// A locked project snapshot. Dry runs read only the project and cannot commit.
pub struct Transaction {
    project: PathBuf,
    directory: PathBuf,
    lock: Option<File>,
    current: String,
    history: History,
}

impl Transaction {
    pub fn open(project: &Path, dry_run: bool) -> io::Result<Self> {
        // Resolve symlinks so edits through different spellings share a
        // lock, and rename replaces the file the symlink points to.
        let project = project.canonicalize()?;
        let directory = directory(&project);
        let lock = if dry_run {
            None
        } else {
            fs::create_dir_all(&directory)?;
            let file = File::options()
                .create(true)
                .append(true)
                .read(true)
                .open(directory.join("lock"))?;
            file.lock()?;
            Some(file)
        };
        let current = fs::read_to_string(&project)?;
        let history = if dry_run {
            History::default()
        } else {
            History::read(&directory, &current)?
        };
        Ok(Self {
            project,
            directory,
            lock,
            current,
            history,
        })
    }

    pub fn text(&self) -> &str {
        &self.current
    }

    /// A preview must never truncate the project or its undo history.
    pub fn check_output(&self, output: &Path) -> io::Result<()> {
        if let Some(parent) = output.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let path = match output.canonicalize() {
            Ok(path) => path,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let parent = output
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new("."));
                parent
                    .canonicalize()?
                    .join(output.file_name().unwrap_or_default())
            }
            Err(error) => return Err(error),
        };
        #[cfg(unix)]
        if let Ok(metadata) = path.metadata() {
            use std::os::unix::fs::MetadataExt;
            let project = self.project.metadata()?;
            if metadata.ino() == project.ino() && metadata.dev() == project.dev() {
                return Err(io::Error::other("preview would overwrite the project"));
            }
        }
        if path == self.project || path.starts_with(&self.directory) {
            return Err(io::Error::other(
                "preview would overwrite the project or its history",
            ));
        }
        Ok(())
    }

    pub fn receipt(&self, key: &str) -> Option<&str> {
        self.history
            .receipts
            .get(&sha256::hex(key.as_bytes()))
            .map(String::as_str)
    }

    /// Include a hand-edited project as its own state before a save or step.
    fn sync(&self, next: &mut History, current: &str) -> io::Result<()> {
        if let Some(index) = next.states.get(next.cursor)
            && fs::read_to_string(state(&self.directory, *index))? == current
        {
            return Ok(());
        }
        self.push(next, current)
    }

    fn push(&self, next: &mut History, text: &str) -> io::Result<()> {
        let index = match next.states.last() {
            None => 0,
            Some(last) => last
                .checked_add(1)
                .ok_or_else(|| io::Error::other("history full"))?,
        };
        replace(&state(&self.directory, index), text)?;
        next.states.truncate(next.cursor + 1);
        next.cursor = next.states.len();
        next.states.push(index);
        Ok(())
    }

    /// Commit an edit and its optional (idempotency key, request digest).
    /// A successful no-op can consume a key without adding an undo step.
    pub fn save(self, after: &str, receipt: Option<(&str, &str)>) -> io::Result<()> {
        if self.lock.is_none() {
            return Err(io::Error::other("cannot save a dry run"));
        }
        let mut next = self.history.clone();
        if let Some((key, digest)) = receipt {
            next.receipts
                .insert(sha256::hex(key.as_bytes()), digest.to_owned());
        }
        if after != self.current {
            self.sync(&mut next, &self.current)?;
            self.push(&mut next, after)?;
        }
        self.commit(next, after)
    }

    fn commit(&self, next: History, after: &str) -> io::Result<()> {
        if fs::read_to_string(&self.project)? != self.current {
            return Err(io::Error::other("project changed while editing"));
        }
        let head = self.directory.join("head");
        let saved = serde_json::to_string(&next)?;
        if after == self.current {
            return replace(&head, &saved);
        }
        let pending = Head::Pending {
            before: self.history.clone(),
            after: next.clone(),
            revision: sha256::hex(after.as_bytes()),
        };
        replace(&head, &serde_json::to_string(&pending)?)?;
        if let Err(error) = replace(&self.project, after) {
            let _ = replace(&head, &serde_json::to_string(&self.history)?);
            return Err(error);
        }
        // Already committed. Compacting the journal and removing abandoned
        // redo snapshots is optional; neither changes the visible result.
        if replace(&head, &saved).is_ok() {
            for (position, old) in self.history.states.iter().enumerate() {
                if next.states.get(position) != Some(old) {
                    let _ = fs::remove_file(state(&self.directory, *old));
                }
            }
        }
        Ok(())
    }
}

/// Record a transition for callers that have already written the file.
/// For atomic edits, open a [Transaction] before reading the project instead.
pub fn record(project: &Path, before: &str, after: &str) -> io::Result<()> {
    let transaction = Transaction::open(project, false)?;
    if transaction.text() != after {
        return Err(io::Error::other("project changed before recording history"));
    }
    let mut next = transaction.history.clone();
    transaction.sync(&mut next, before)?;
    transaction.push(&mut next, after)?;
    transaction.commit(next, after)
}

/// Restore a previous or subsequent state, returning both project texts.
pub fn step(project: &Path, steps: isize) -> io::Result<Option<(String, String)>> {
    let transaction = Transaction::open(project, false)?;
    let mut next = transaction.history.clone();
    transaction.sync(&mut next, transaction.text())?;
    let target = next.cursor.checked_add_signed(steps);
    let Some(target) = target.filter(|&i| i < next.states.len()) else {
        transaction.commit(next, transaction.text())?;
        return Ok(None);
    };
    let restored = fs::read_to_string(state(&transaction.directory, next.states[target]))?;
    next.cursor = target;
    transaction.commit(next, &restored)?;
    Ok(Some((transaction.current, restored)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_numbered_history_keeps_undo_and_redo() {
        let dir =
            std::env::temp_dir().join(format!("dukcut-history-legacy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let project = dir.join("p.json");
        let history = directory(&project);
        fs::create_dir_all(&history).unwrap();
        fs::write(&project, "two").unwrap();
        for (index, value) in ["one", "two", "three"].iter().enumerate() {
            fs::write(state(&history, index), value).unwrap();
        }
        fs::write(history.join("head"), "1").unwrap();
        // Interrupt a save after staging a snapshot on the legacy timeline.
        {
            let transaction = Transaction::open(&project, false).unwrap();
            let mut next = transaction.history.clone();
            transaction.push(&mut next, "uncommitted").unwrap();
        }
        assert_eq!(step(&project, 1).unwrap().unwrap().1, "three");
        assert_eq!(step(&project, 1).unwrap(), None);
        assert_eq!(step(&project, -1).unwrap().unwrap().1, "two");
        assert_eq!(step(&project, -1).unwrap().unwrap().1, "one");
        fs::write(&project, "four").unwrap();
        record(&project, "one", "four").unwrap();
        assert_eq!(step(&project, 1).unwrap(), None);
        assert_eq!(step(&project, -1).unwrap().unwrap().1, "one");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn interrupted_save_follows_the_project_rename() {
        let dir =
            std::env::temp_dir().join(format!("dukcut-history-pending-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let project = dir.join("p.json");
        let history = directory(&project);
        fs::create_dir_all(&history).unwrap();
        fs::write(state(&history, 0), "one").unwrap();
        fs::write(state(&history, 1), "two").unwrap();
        let pending = Head::Pending {
            before: History {
                states: vec![0],
                ..History::default()
            },
            after: History {
                states: vec![0, 1],
                cursor: 1,
                receipts: BTreeMap::from([(sha256::hex(b"retry"), "operation".to_owned())]),
            },
            revision: sha256::hex(b"two"),
        };
        fs::write(history.join("head"), serde_json::to_vec(&pending).unwrap()).unwrap();
        fs::write(&project, "one").unwrap();
        {
            let before = Transaction::open(&project, false).unwrap();
            assert_eq!(before.history.states, [0]);
            assert_eq!(before.receipt("retry"), None);
        }
        fs::write(&project, "two").unwrap();
        {
            let after = Transaction::open(&project, false).unwrap();
            assert_eq!(after.history.states, [0, 1]);
            assert_eq!(after.receipt("retry"), Some("operation"));
        }
        assert_eq!(step(&project, -1).unwrap().unwrap().1, "one");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn undo_and_redo_walk_the_recorded_states() {
        let dir = std::env::temp_dir().join(format!("dukcut-history-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let project = dir.join("p.json");
        let read = || std::fs::read_to_string(&project).unwrap();
        let save = |before: &str, after: &str| {
            let transaction = Transaction::open(&project, false).unwrap();
            assert_eq!(transaction.text(), before);
            transaction.save(after, None).unwrap();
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
