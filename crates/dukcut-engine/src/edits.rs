//! The media facts some edit operations need, found here for
//! `dukcut_core::edit`, which does no media I/O.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use dukcut_core::beats::Rhythm;
use dukcut_core::transcript::Transcript;
use dukcut_core::{Issue, Project, edit};

use crate::analyze;

/// Where a file is silent, as `(start, end)` seconds; `None` without sound.
type Silences = Option<Vec<(f64, f64)>>;

/// The media of the project at `path`, for the edits that need it: the
/// rhythm of a file, found once and kept in `.dukcut/beats`, where a file
/// is silent, kept in `.dukcut/analysis` beside it, the transcripts of
/// assets, and whether a changed project still holds together.
pub struct Media {
    project: PathBuf,
    /// Rhythms found during this run, by the asset's path.
    found: RefCell<HashMap<String, Rhythm>>,
    /// Silences found during this run, by the asset's path and threshold.
    quiet: RefCell<HashMap<(String, u64), Silences>>,
    /// Matches found during this run, by the two assets' paths.
    synced: RefCell<HashMap<(String, String), dukcut_core::sync::Match>>,
}

impl Media {
    pub fn new(project: &Path) -> Self {
        Media {
            project: project.to_path_buf(),
            found: Default::default(),
            quiet: Default::default(),
            synced: Default::default(),
        }
    }

    /// A path as an asset writes it, from the project's folder.
    fn file(&self, path: &str) -> PathBuf {
        self.project.parent().unwrap_or(Path::new("")).join(path)
    }

    /// The rhythm of the file at `path` (as an asset writes it), and
    /// whether it was kept from before.
    pub fn rhythm_of(&self, path: &str) -> Result<(Rhythm, bool)> {
        if let Some(found) = self.found.borrow().get(path) {
            return Ok((found.clone(), true));
        }
        let file = self.file(path);
        let (found, cached) = analyze::rhythm_cached(&file, &analyze::rhythm_folder(&self.project))
            .with_context(|| format!("cannot find the beats of {}", file.display()))?;
        self.found
            .borrow_mut()
            .insert(path.to_string(), found.clone());
        Ok((found, cached))
    }

    /// Where the file at `path` (as an asset writes it) is silent; `None`
    /// when it has no sound.
    pub fn silences_of(&self, path: &str, threshold_db: f64) -> Result<Silences> {
        let key = (path.to_string(), threshold_db.to_bits());
        if let Some(found) = self.quiet.borrow().get(&key) {
            return Ok(found.clone());
        }
        let file = self.file(path);
        let info = dukcut_media::probe(&file)
            .with_context(|| format!("cannot read {}", file.display()))?;
        let found = match info.audio {
            Some(_) => Some(
                analyze::silences_cached(&file, threshold_db, &analyze::analysis_folder(&file))
                    .with_context(|| format!("cannot hear {}", file.display()))?
                    .0,
            ),
            None => None,
        };
        self.quiet.borrow_mut().insert(key, found.clone());
        Ok(found)
    }
}

impl edit::Context for Media {
    fn rhythm(&self, path: &str) -> Result<Rhythm, String> {
        self.rhythm_of(path)
            .map(|(found, _)| found)
            .map_err(|error| format!("{error:#}"))
    }

    fn problems(&self, project: &Project) -> Vec<Issue> {
        crate::resolve(project, &self.project)
            .err()
            .unwrap_or_default()
    }

    fn silences(&self, path: &str, threshold_db: f64) -> Result<Option<Vec<(f64, f64)>>, String> {
        self.silences_of(path, threshold_db)
            .map_err(|error| format!("{error:#}"))
    }

    fn track(
        &self,
        project: &Project,
        request: &dukcut_core::motion::TrackRequest,
    ) -> Result<dukcut_core::motion::Track, String> {
        crate::motion::track(project, &self.project, request).map_err(|error| format!("{error:#}"))
    }

    fn steady(
        &self,
        project: &Project,
        request: &dukcut_core::motion::SteadyRequest,
    ) -> Result<dukcut_core::motion::Steady, String> {
        crate::motion::steady(project, &self.project, request).map_err(|error| format!("{error:#}"))
    }

    fn reframe(
        &self,
        project: &Project,
        request: &dukcut_core::motion::ReframeRequest,
    ) -> Result<dukcut_core::motion::Reframe, String> {
        crate::motion::reframe(project, &self.project, request)
            .map_err(|error| format!("{error:#}"))
    }

    fn sync(&self, reference: &str, other: &str) -> Result<dukcut_core::sync::Match, String> {
        let key = (reference.to_string(), other.to_string());
        if let Some(found) = self.synced.borrow().get(&key) {
            return Ok(*found);
        }
        let found = crate::sync::align(&self.file(reference), &self.file(other))
            .map_err(|error| format!("{error:#}"))?;
        self.synced.borrow_mut().insert(key, found);
        Ok(found)
    }

    fn transcript(&self, path: &str) -> Result<Transcript, String> {
        let file = self.file(path);
        let text = std::fs::read_to_string(&file)
            .map_err(|error| format!("cannot read the transcript {}: {error}", file.display()))?;
        Transcript::parse(&text)
            .map_err(|error| format!("the transcript {}: {error}", file.display()))
    }
}
