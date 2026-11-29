//! What the picture rules measured on each frame they drew, and how the
//! mix is brought to its loudness target, kept between checks in
//! `.dukcut/check` next to the project.
//!
//! An entry is found by a key that describes what its frame shows (see
//! [`crate::pieces::frame_key`]), so an edit that only moves frames keeps
//! their entries, and one that changes a picture gives it a key that is not
//! there. Each entry also carries a digest of itself: one that does not
//! match, or does not read as what was asked for, is measured again.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Bump when what is measured changes, so older entries are not used.
const VERSION: u32 = 1;
/// The most entries kept: the least recently used go first. Each takes
/// about 150 bytes, so this is a few megabytes at most.
const MOST: usize = 50_000;
const FILE: &str = "measured.json";

/// What was measured on one frame, or on the whole mix.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Measure {
    /// The mean luma of the small picture.
    Luma(u64),
    /// The typical contrast of each letter color of one text, as the bits
    /// of each `f64` (so it reads back exactly), or `None` when there was
    /// too little to judge.
    Contrasts(Option<Vec<u64>>),
    /// How the whole mix is brought to its loudness target (see
    /// [`crate::mix::Normalization`]), each `f64` as its bits.
    Normalization {
        before: u64,
        gain_db: u64,
        reached: Option<u64>,
        held_back: bool,
    },
}

#[derive(Serialize, Deserialize)]
struct Entry {
    /// The check that last used it.
    run: u64,
    measure: Measure,
    /// [`digest`] of the key and the measure.
    sum: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    version: u32,
    run: u64,
    entries: HashMap<String, Entry>,
}

/// The measures kept, and those added by this check.
pub(super) struct Memo {
    file: Option<PathBuf>,
    stored: Stored,
    changed: bool,
}

impl Memo {
    /// The measures kept in `folder`; none when it is `None`, or when the
    /// file there is missing, unreadable or from another version.
    pub(super) fn open(folder: Option<&Path>) -> Self {
        let file = folder.map(|folder| folder.join(FILE));
        let mut stored = file
            .as_ref()
            .and_then(|file| std::fs::read(file).ok())
            .and_then(|bytes| serde_json::from_slice::<Stored>(&bytes).ok())
            .filter(|stored| stored.version == VERSION)
            .unwrap_or_default();
        stored.version = VERSION;
        stored.run += 1;
        Memo {
            file,
            stored,
            changed: false,
        }
    }

    /// What was measured on the frame `key` names, when it is kept and
    /// intact.
    pub(super) fn get(&mut self, key: &str) -> Option<Measure> {
        let run = self.stored.run;
        let entry = self.stored.entries.get_mut(key)?;
        if entry.sum != digest(key, &entry.measure) {
            return None;
        }
        if entry.run != run {
            entry.run = run;
            self.changed = true;
        }
        Some(entry.measure.clone())
    }

    pub(super) fn put(&mut self, key: String, measure: Measure) {
        if self.file.is_none() {
            return;
        }
        let sum = digest(&key, &measure);
        let run = self.stored.run;
        self.stored.entries.insert(key, Entry { run, measure, sum });
        self.changed = true;
    }

    /// Writes the measures back, the most recently used [`MOST`] of them.
    /// Not being able to is no reason to fail the check.
    pub(super) fn save(mut self) {
        let Some(file) = &self.file else {
            return;
        };
        if !self.changed {
            return;
        }
        if self.stored.entries.len() > MOST {
            let mut entries: Vec<_> = self.stored.entries.drain().collect();
            entries.sort_by_key(|(_, entry)| std::cmp::Reverse(entry.run));
            entries.truncate(MOST);
            self.stored.entries = entries.into_iter().collect();
        }
        let Some(folder) = file.parent() else {
            return;
        };
        let Ok(text) = serde_json::to_vec(&self.stored) else {
            return;
        };
        if std::fs::create_dir_all(folder).is_ok() {
            let temporary = file.with_extension(format!("{}.tmp", std::process::id()));
            if std::fs::write(&temporary, text).is_ok() {
                let _ = std::fs::rename(&temporary, file);
            }
        }
    }
}

/// A digest of an entry, to tell one that was damaged on disk.
fn digest(key: &str, measure: &Measure) -> String {
    let mut hasher = DefaultHasher::new();
    (VERSION, key, format!("{measure:?}")).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Where a project keeps what `check` measured: `.dukcut/check` next to it.
pub fn folder(project: &Path) -> PathBuf {
    project
        .parent()
        .unwrap_or(Path::new(""))
        .join(".dukcut")
        .join("check")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_measures_and_ignores_damaged_ones() {
        let folder = std::env::temp_dir().join(format!("dukcut-memo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut memo = Memo::open(Some(&folder));
        assert_eq!(memo.get("a"), None);
        memo.put("a".into(), Measure::Luma(17));
        let bits = vec![1.5f64.to_bits(), f64::INFINITY.to_bits()];
        memo.put("b".into(), Measure::Contrasts(Some(bits.clone())));
        memo.save();

        let mut memo = Memo::open(Some(&folder));
        assert_eq!(memo.get("a"), Some(Measure::Luma(17)));
        assert_eq!(memo.get("b"), Some(Measure::Contrasts(Some(bits))));
        drop(memo);

        // A value changed on disk no longer matches its digest.
        let file = folder.join(FILE);
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("{\"luma\":17}", "{\"luma\":18}")).unwrap();
        let mut memo = Memo::open(Some(&folder));
        assert_eq!(memo.get("a"), None);
        drop(memo);

        // A file that does not read is no cache at all.
        std::fs::write(&file, "{ not json").unwrap();
        let mut memo = Memo::open(Some(&folder));
        assert_eq!(memo.get("b"), None);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
