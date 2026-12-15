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

// File sync alone does not persist directory entries. Rust's standard
// library supports opening directories for synchronization on Unix.
fn sync_directory(directory: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(directory)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}

/// Write in the destination directory so the final rename stays on one
/// filesystem. A failed write never truncates the existing file.
fn replace(path: &Path, text: &str) -> io::Result<()> {
    let temporary = stage(path, text)?;
    let result = fs::rename(&temporary, path);
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn stage(path: &Path, text: &str) -> io::Result<PathBuf> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let (temporary, mut file) = loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let temporary =
            path.with_file_name(format!(".dukcut-{}-{nonce}-{id}.tmp", std::process::id()));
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
            Ok(metadata) => {
                // Directory write access alone must not authorize an edit.
                File::options().write(true).open(path)?;
                file.set_permissions(metadata.permissions())?;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
        file.write_all(text.as_bytes())?;
        file.sync_all()
    })();
    drop(file);
    if let Err(error) = result {
        let _ = fs::remove_file(temporary);
        return Err(error);
    }
    Ok(temporary)
}

/// Resolve existing ancestors without creating directories for a preview.
fn canonical_destination(path: &Path) -> io::Result<PathBuf> {
    let mut existing = std::path::absolute(path)?;
    let mut tail = Vec::new();
    loop {
        match existing.canonicalize() {
            Ok(mut resolved) => {
                for component in tail.into_iter().rev() {
                    resolved.push(component);
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                if existing.is_symlink() {
                    return Err(error);
                }
                tail.push(existing.file_name().ok_or(error)?.to_owned());
                existing.pop();
            }
            Err(error) => return Err(error),
        }
    }
}

/// Track the file across our own renames, while allowing in-place edits.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct ProjectFile {
    created: Option<std::time::SystemTime>,
    unix_id: Option<(u64, u64)>,
}

impl ProjectFile {
    fn read(path: &Path) -> io::Result<Self> {
        let metadata = path.metadata()?;
        #[cfg(unix)]
        let unix_id = {
            use std::os::unix::fs::MetadataExt;
            Some((metadata.dev(), metadata.ino()))
        };
        #[cfg(not(unix))]
        let unix_id = None;
        Ok(Self {
            created: metadata.created().ok(),
            unix_id,
        })
    }
}

/// Snapshot numbers are immutable while in use. An edit after undo can
/// therefore prepare a new branch without overwriting the redo states.
#[derive(Clone, Default, Serialize, Deserialize)]
struct History {
    states: Vec<usize>,
    cursor: usize,
    receipts: BTreeMap<String, String>,
    #[serde(default)]
    receipt_file: Option<ProjectFile>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Head {
    /// The original format, a number pointing into consecutive snapshots.
    Legacy(usize),
    Saved(History),
    /// Renaming the staged file into place consumes its name at the same
    /// instant the project changes, even if the final head write fails.
    Pending {
        #[serde(default)]
        staged: Option<String>,
        before: History,
        after: History,
        #[serde(default)]
        before_revision: Option<String>,
        revision: String,
    },
}

impl History {
    fn read(directory: &Path, project: &Path, current: &str) -> io::Result<Self> {
        let head = match fs::read(directory.join("head")) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let mut history = match head {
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
                staged,
                before,
                after,
                before_revision,
                revision,
            } => {
                let actual = sha256::hex(current.as_bytes());
                if let Some(name) = staged {
                    if !name.starts_with(".dukcut-")
                        || !name.ends_with(".tmp")
                        || name.contains(['/', '\\'])
                    {
                        return Err(io::Error::new(
                            ErrorKind::InvalidData,
                            "invalid staged project name",
                        ));
                    }
                    // A later legacy edit may have changed the project again.
                    // Only the commit rename removes the staged file while
                    // this journal is live. Older journals only have hashes.
                    // Finish a rename interrupted before its directory sync
                    // before any subsequent transaction replaces this head.
                    sync_directory(project.parent().unwrap())?;
                    if project.with_file_name(name).try_exists()? {
                        before
                    } else {
                        after
                    }
                } else if actual == revision {
                    after
                } else if before_revision.as_ref() == Some(&actual) {
                    before
                } else {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        "cannot recover interrupted save: project matches neither recorded revision",
                    ));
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
        if !history.receipts.is_empty() {
            let file = ProjectFile::read(project)?;
            let replaced = match &history.receipt_file {
                Some(previous) => *previous != file,
                // Pre-identity receipts cannot belong to a file created after the head.
                None => file
                    .created
                    .zip(directory.join("head").metadata()?.modified().ok())
                    .is_some_and(|(created, written)| created > written),
            };
            if replaced {
                history.receipts.clear();
            }
            history.receipt_file = Some(file);
        }
        Ok(history)
    }
}

/// Keeps project access errors distinguishable from lock and history I/O.
#[derive(Debug)]
pub struct ProjectAccess(io::Error);

impl std::fmt::Display for ProjectAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for ProjectAccess {}

fn project_access(error: io::Error) -> io::Error {
    io::Error::new(error.kind(), ProjectAccess(error))
}

/// A locked project snapshot. Dry runs read only the project and cannot commit.
pub struct Transaction {
    project: PathBuf,
    directory: PathBuf,
    legacy: PathBuf,
    lock: Option<File>,
    current: String,
    history: History,
}

impl Transaction {
    pub fn open(project: &Path, dry_run: bool) -> io::Result<Self> {
        // Resolve symlinks so edits through different spellings share a
        // lock, and rename replaces the file the symlink points to.
        let alias = directory(project);
        let project = project.canonicalize().map_err(project_access)?;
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
        let current = fs::read_to_string(&project).map_err(project_access)?;
        // Older binaries reset an unrecognized head and reuse snapshot numbers.
        // Leave their files intact and keep our own snapshots in a separate tree.
        let mut legacy = directory;
        let directory = legacy.join("v2");
        let history = if dry_run {
            History::default()
        } else if directory.join("head").try_exists()? {
            History::read(&directory, &project, &current)?
        } else {
            // The old CLI used the supplied spelling, including file symlinks.
            if alias != legacy && alias.join("head").try_exists()? {
                legacy = alias;
            }
            History::read(&legacy, &project, &current)?
        };
        Ok(Self {
            project,
            directory,
            legacy,
            lock,
            current,
            history,
        })
    }

    /// Copy legacy snapshots only when writing. A rejected edit leaves the
    /// original history authoritative. Publish the new head only at commit.
    fn prepare(&self) -> io::Result<()> {
        if !self.directory.join("head").try_exists()? {
            fs::create_dir_all(&self.directory)?;
            // Persist the entire new history path up to the project directory.
            for parent in self.directory.ancestors().skip(1) {
                sync_directory(parent)?;
                if Some(parent) == self.project.parent() {
                    break;
                }
            }
            for &index in &self.history.states {
                let old = state(&self.legacy, index);
                replace(&state(&self.directory, index), &fs::read_to_string(old)?)?;
            }
        }
        Ok(())
    }

    pub fn text(&self) -> &str {
        &self.current
    }

    /// A preview must never truncate the project or its undo history.
    pub fn check_output(&self, output: &Path) -> io::Result<()> {
        let path = canonical_destination(output)?;
        let history = canonical_destination(self.directory.parent().unwrap())?;
        #[cfg(unix)]
        if let Ok(metadata) = path.metadata() {
            use std::os::unix::fs::MetadataExt;
            let project = self.project.metadata()?;
            if metadata.ino() == project.ino() && metadata.dev() == project.dev() {
                return Err(io::Error::other("preview would overwrite the project"));
            }
        }
        if path == self.project
            || path.starts_with(&history)
            || path.starts_with(canonical_destination(&self.directory)?)
        {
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
        self.prepare()?;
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

    fn commit(&self, mut next: History, after: &str) -> io::Result<()> {
        if fs::read_to_string(&self.project)? != self.current {
            return Err(io::Error::other("project changed while editing"));
        }
        let head = self.directory.join("head");
        // The new head must never refer to snapshots lost on restart.
        sync_directory(&self.directory)?;
        if after == self.current {
            next.receipt_file = Some(ProjectFile::read(&self.project)?);
            replace(&head, &serde_json::to_string(&next)?)?;
            return sync_directory(&self.directory);
        }
        let parent = self.project.parent().unwrap();
        let staged = stage(&self.project, after)?;
        next.receipt_file = Some(ProjectFile::read(&staged)?);
        let saved = serde_json::to_string(&next)?;
        let pending = Head::Pending {
            staged: Some(staged.file_name().unwrap().to_string_lossy().into_owned()),
            before: self.history.clone(),
            after: next.clone(),
            before_revision: Some(sha256::hex(self.current.as_bytes())),
            revision: sha256::hex(after.as_bytes()),
        };
        // Until the journal is durable, absence of the staged name must
        // never be observable as evidence of a successful project rename.
        let journal = serde_json::to_string(&pending)?;
        if let Err(error) = sync_directory(parent).and_then(|_| replace(&head, &journal)) {
            let _ = fs::remove_file(staged);
            return Err(error);
        }
        // A sync failure here leaves the journal and its evidence together.
        sync_directory(&self.directory)?;
        if let Err(error) = fs::rename(&staged, &self.project) {
            // Only discard the evidence after rollback is durable.
            if replace(&head, &serde_json::to_string(&self.history)?)
                .and_then(|_| sync_directory(&self.directory))
                .is_ok()
            {
                let _ = fs::remove_file(staged);
                let _ = sync_directory(parent);
            }
            return Err(error);
        }
        sync_directory(parent).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!(
                    "project replaced but directory sync failed: {error}; verify before retrying"
                ),
            )
        })?;
        // Already committed. Compacting the journal and removing abandoned
        // redo snapshots is optional; neither changes the visible result.
        if replace(&head, &saved)
            .and_then(|_| sync_directory(&self.directory))
            .is_ok()
        {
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
    transaction.prepare()?;
    let mut next = transaction.history.clone();
    transaction.sync(&mut next, before)?;
    transaction.push(&mut next, after)?;
    transaction.commit(next, after)
}

/// Restore a previous or subsequent state, returning both project texts.
pub fn step(project: &Path, steps: isize) -> io::Result<Option<(String, String)>> {
    let transaction = Transaction::open(project, false)?;
    transaction.prepare()?;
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
            assert_eq!(fs::read_to_string(history.join("head")).unwrap(), "1");
            transaction.prepare().unwrap();
            let mut next = transaction.history.clone();
            transaction.push(&mut next, "uncommitted").unwrap();
        }
        assert_eq!(step(&project, 1).unwrap().unwrap().1, "three");
        Transaction::open(&project, false)
            .unwrap()
            .save("three", Some(("k", "op")))
            .unwrap();
        // A legacy writer resets its numeric head and contiguous snapshots.
        fs::write(history.join("head"), "0").unwrap();
        fs::write(state(&history, 0), "overwritten").unwrap();
        fs::remove_file(state(&history, 1)).unwrap();
        fs::remove_file(state(&history, 2)).unwrap();
        assert_eq!(
            Transaction::open(&project, false).unwrap().receipt("k"),
            Some("op")
        );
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
            staged: None,
            before: History {
                states: vec![0],
                ..History::default()
            },
            after: History {
                states: vec![0, 1],
                cursor: 1,
                receipts: BTreeMap::from([(sha256::hex(b"retry"), "operation".to_owned())]),
                ..History::default()
            },
            before_revision: Some(sha256::hex(b"one")),
            revision: sha256::hex(b"two"),
        };
        fs::write(&project, "unrelated").unwrap();
        fs::write(history.join("head"), serde_json::to_vec(&pending).unwrap()).unwrap();
        assert!(
            matches!(Transaction::open(&project, false), Err(e) if e.kind() == ErrorKind::InvalidData)
        );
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
    fn pending_commit_survives_a_later_legacy_edit() {
        let dir =
            std::env::temp_dir().join(format!("dukcut-legacy-after-commit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let project = dir.join("p.json");
        let history = directory(&project).join("v2");
        fs::create_dir_all(&history).unwrap();
        fs::write(&project, "one").unwrap();
        fs::write(state(&history, 0), "one").unwrap();
        fs::write(state(&history, 1), "two").unwrap();
        let staged = stage(&project, "two").unwrap();
        let pending = Head::Pending {
            staged: Some(staged.file_name().unwrap().to_str().unwrap().into()),
            before: History {
                states: vec![0],
                ..History::default()
            },
            after: History {
                states: vec![0, 1],
                cursor: 1,
                receipts: BTreeMap::from([(sha256::hex(b"retry"), "operation".to_owned())]),
                ..History::default()
            },
            before_revision: Some(sha256::hex(b"one")),
            revision: sha256::hex(b"two"),
        };
        fs::write(history.join("head"), serde_json::to_vec(&pending).unwrap()).unwrap();
        assert_eq!(
            Transaction::open(&project, false).unwrap().receipt("retry"),
            None
        );
        fs::rename(staged, &project).unwrap();
        // No final head replacement. A legacy CLI then edits the same project.
        fs::write(&project, "three").unwrap();
        assert_eq!(
            Transaction::open(&project, false).unwrap().receipt("retry"),
            Some("operation")
        );
        assert_eq!(step(&project, -1).unwrap().unwrap().1, "two");
        assert_eq!(step(&project, 1).unwrap().unwrap().1, "three");
        assert_eq!(
            Transaction::open(&project, false).unwrap().receipt("retry"),
            Some("operation")
        );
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
