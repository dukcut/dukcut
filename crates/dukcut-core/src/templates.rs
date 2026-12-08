//! Template catalog search and composable project/block merging.
//!
//! Pure data and algorithms (no I/O or network): the CLI fetches and caches
//! the catalog index and template files, expands `{{placeholders}}` via
//! [`crate::template`], and uses this module to search entries and merge
//! templates into projects without ID collisions.

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::FrameRate;
use crate::project::{
    Asset, CheckSettings, Clip, Composition, Marker, Metadata, Output, Project, TextStyle, Track,
    VERSION, Variant,
};

/// Whether a template is a complete project or a reusable building block.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum TemplateKind {
    /// A complete project timeline (canvas, tracks, styles, compositions).
    Project,
    /// A composable piece (lower third, intro, outro, caption style, look)
    /// meant to be merged into a project or combined with other templates.
    Block,
}

impl TemplateKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TemplateKind::Project => "project",
            TemplateKind::Block => "block",
        }
    }
}

/// What reusable parts a template brings into a project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TemplateProvides {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compositions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<String>,
}

impl TemplateProvides {
    pub fn is_empty(&self) -> bool {
        self.compositions.is_empty()
            && self.styles.is_empty()
            && self.tracks.is_empty()
            && self.variants.is_empty()
    }
}

/// Summary of one `$vars` variable declared by a template.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TemplateVar {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Any JSON value; null when the variable must be given.
    #[serde(default)]
    pub default: Option<Value>,
    pub required: bool,
}

/// One entry in a template registry's `index.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TemplateEntry {
    pub id: String,
    pub name: String,
    pub kind: TemplateKind,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aspect: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pairs_with: Vec<String>,
    #[serde(default, skip_serializing_if = "TemplateProvides::is_empty")]
    pub provides: TemplateProvides,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<TemplateVar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Relative path to `template.json` inside the registry.
    pub path: String,
    /// Relative path to `README.md` inside the registry, if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readme: Option<String>,
    /// SHA-256 hex digest of `template.json`, used to validate cached copies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// A registry's `index.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TemplateIndex {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default)]
    pub templates: Vec<TemplateEntry>,
}

/// Filters for [`search`].
#[derive(Clone, Debug, Default)]
pub struct SearchQuery<'a> {
    pub text: &'a str,
    pub kind: Option<TemplateKind>,
    pub tags: &'a [String],
    pub aspect: Option<&'a str>,
    pub limit: usize,
}

/// One search match with its relevance score.
#[derive(Clone, Debug)]
pub struct SearchHit<'a> {
    pub entry: &'a TemplateEntry,
    pub score: u32,
}

/// Searches `index` by query tokens, kind, tags and aspect ratio.
///
/// Multi-word queries prefer entries matching every token; if none match all
/// tokens, partial matches are returned ordered by how many tokens matched.
pub fn search<'a>(index: &'a TemplateIndex, query: &SearchQuery<'_>) -> Vec<SearchHit<'a>> {
    let candidates: Vec<&TemplateEntry> = index
        .templates
        .iter()
        .filter(|entry| query.kind.is_none_or(|kind| entry.kind == kind))
        .filter(|entry| {
            query.tags.iter().all(|wanted| {
                let wanted = wanted.to_ascii_lowercase();
                entry
                    .tags
                    .iter()
                    .any(|tag| tag.to_ascii_lowercase() == wanted)
            })
        })
        .filter(|entry| {
            query.aspect.is_none_or(|wanted| {
                let wanted = wanted.to_ascii_lowercase();
                entry
                    .aspect
                    .iter()
                    .any(|aspect| aspect.to_ascii_lowercase() == wanted)
            })
        })
        .collect();

    let raw_query = query.text.trim().to_ascii_lowercase();
    let tokens = tokenize(&raw_query);

    let mut hits: Vec<SearchHit<'a>> = if tokens.is_empty() {
        let mut all: Vec<SearchHit<'a>> = candidates
            .into_iter()
            .map(|entry| SearchHit { entry, score: 1 })
            .collect();
        all.sort_by(|a, b| {
            a.entry
                .kind
                .cmp(&b.entry.kind)
                .then(a.entry.id.cmp(&b.entry.id))
        });
        all
    } else {
        let mut scored: Vec<(usize, u32, &'a TemplateEntry)> = candidates
            .into_iter()
            .filter_map(|entry| {
                let (matched, score) = score_entry(entry, &raw_query, &tokens);
                (matched > 0).then_some((matched, score, entry))
            })
            .collect();

        // Prefer entries that match every query token; fall back to partial
        // matches when nothing hits all of them.
        let full_count = scored
            .iter()
            .filter(|(matched, _, _)| *matched == tokens.len())
            .count();
        if full_count > 0 {
            scored.retain(|(matched, _, _)| *matched == tokens.len());
        }

        scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.id.cmp(&b.2.id)));

        scored
            .into_iter()
            .map(|(_, score, entry)| SearchHit { entry, score })
            .collect()
    };

    if query.limit > 0 && hits.len() > query.limit {
        hits.truncate(query.limit);
    }
    hits
}

fn tokenize(text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric() && c != ':')
        .filter(|part| !part.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    tokens.sort();
    tokens.dedup();
    tokens
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != ':')
        .filter(|part| !part.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

fn score_entry(entry: &TemplateEntry, raw_query: &str, tokens: &[String]) -> (usize, u32) {
    let id_lower = entry.id.to_ascii_lowercase();
    let id_words = words(&id_lower);
    let name_lower = entry.name.to_ascii_lowercase();
    let name_words = words(&name_lower);
    let summary_lower = entry.summary.to_ascii_lowercase();
    let summary_words = words(&summary_lower);
    let desc_lower = entry
        .description
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let desc_words = words(&desc_lower);
    let tags_lower: Vec<String> = entry.tags.iter().map(|t| t.to_ascii_lowercase()).collect();
    let tag_words: Vec<String> = tags_lower.iter().flat_map(|t| words(t)).collect();
    let aspect_lower: Vec<String> = entry
        .aspect
        .iter()
        .map(|a| a.to_ascii_lowercase())
        .collect();
    let pairs_lower: Vec<String> = entry
        .pairs_with
        .iter()
        .map(|p| p.to_ascii_lowercase())
        .collect();
    let provides_lower: Vec<String> = entry
        .provides
        .compositions
        .iter()
        .chain(&entry.provides.styles)
        .chain(&entry.provides.tracks)
        .chain(&entry.provides.variants)
        .map(|p| p.to_ascii_lowercase())
        .collect();

    let mut total = 0u32;
    let mut matched = 0usize;

    if id_lower == raw_query || name_lower == raw_query {
        total += 120;
    } else if id_lower.contains(raw_query) && raw_query.len() >= 3 {
        total += 40;
    }

    for token in tokens {
        let mut best = 0u32;

        if id_words.iter().any(|w| w == token) {
            best = best.max(40);
        } else if id_lower.contains(token.as_str()) {
            best = best.max(24);
        }

        if tags_lower.iter().any(|t| t == token) || tag_words.iter().any(|w| w == token) {
            best = best.max(35);
        } else if tags_lower.iter().any(|t| t.contains(token.as_str())) {
            best = best.max(18);
        }

        if name_words.iter().any(|w| w == token) {
            best = best.max(30);
        } else if name_lower.contains(token.as_str()) {
            best = best.max(16);
        }

        if aspect_lower.iter().any(|a| a == token) {
            best = best.max(28);
        }

        if provides_lower
            .iter()
            .any(|p| p == token || p.contains(token.as_str()))
        {
            best = best.max(22);
        }

        if summary_words.iter().any(|w| w == token) {
            best = best.max(18);
        } else if summary_lower.contains(token.as_str()) {
            best = best.max(10);
        }

        if desc_words.iter().any(|w| w == token)
            || pairs_lower.iter().any(|p| p.contains(token.as_str()))
        {
            best = best.max(10);
        } else if desc_lower.contains(token.as_str()) {
            best = best.max(6);
        }

        if best > 0 {
            matched += 1;
            total += best;
        }
    }

    (matched, total)
}

/// A template payload after `$vars` expansion: either a full project or a
/// composable block holding any subset of project sections.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateBundle {
    #[serde(default)]
    pub version: Option<u32>,
    #[serde(default)]
    pub output: Option<Output>,
    #[serde(default)]
    pub assets: BTreeMap<String, Asset>,
    #[serde(default)]
    pub compositions: BTreeMap<String, Composition>,
    #[serde(default)]
    pub styles: BTreeMap<String, TextStyle>,
    #[serde(default)]
    pub fonts: Vec<String>,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub check: Option<CheckSettings>,
    #[serde(default)]
    pub variants: BTreeMap<String, Variant>,
    #[serde(default)]
    pub metadata: Option<Metadata>,
}

impl TemplateBundle {
    pub fn from_value(value: Value) -> Result<Self, serde_json::Error> {
        serde_json::from_value(value)
    }

    /// Converts this bundle into a full [`Project`], falling back to a standard
    /// 1920x1080@30 output when a block omits `output`.
    pub fn into_project(self) -> Project {
        let output = self.output.unwrap_or(Output {
            width: 1920,
            height: 1080,
            fps: FrameRate::new(30, 1),
            sample_rate: 48_000,
            background: Default::default(),
            limiter: None,
            loudness: None,
            channels: Default::default(),
            motion_blur: None,
        });
        Project {
            version: self.version.unwrap_or(VERSION),
            output,
            assets: self.assets,
            compositions: self.compositions,
            styles: self.styles,
            fonts: self.fonts,
            tracks: self.tracks,
            markers: self.markers,
            note: self.note,
            check: self.check,
            variants: self.variants,
            metadata: self.metadata,
        }
    }

    /// The end of the latest clip or marker on this bundle's own timeline, in seconds.
    pub fn span(&self) -> f64 {
        let clips_end = self
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(Clip::end)
            .fold(0.0_f64, f64::max);
        let markers_end = self.markers.iter().map(Marker::end).fold(0.0_f64, f64::max);
        clips_end.max(markers_end)
    }
}

/// Which parts of a template to bring in when merging.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MergePart {
    Compositions,
    Styles,
    Tracks,
    Assets,
    Variants,
    Markers,
    Fonts,
}

/// Where imported tracks and markers land on the target timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InsertAt {
    /// At an explicit timeline time in seconds.
    Time(f64),
    /// Immediately after the current end of the target timeline.
    End,
}

impl Default for InsertAt {
    fn default() -> Self {
        InsertAt::Time(0.0)
    }
}

/// Options controlling [`merge_into`].
#[derive(Clone, Debug, Default)]
pub struct MergeOptions {
    pub at: InsertAt,
    /// Shift existing clips and markers at or after `at` forward by the
    /// imported timeline's duration.
    pub ripple: bool,
    /// Prefix prepended to imported IDs (`compositions`, `styles`, `tracks`,
    /// `clips`, `assets`, `variants`, `markers`).
    pub prefix: Option<String>,
    /// Overwrite existing styles, compositions, assets or variants with the
    /// same ID instead of creating a suffixed copy.
    pub replace: bool,
    /// When non-empty, only merge the listed parts.
    pub only: Vec<MergePart>,
}

impl MergeOptions {
    fn includes(&self, part: MergePart) -> bool {
        self.only.is_empty() || self.only.contains(&part)
    }
}

/// What [`merge_into`] added or updated in the target project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MergeReport {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compositions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<String>,
}

/// Merges `source` into `target` without introducing ID collisions, updating
/// all internal references (styles, compositions, assets, mattes, ducking,
/// visualizers) to the merged IDs.
pub fn merge_into(
    target: &mut Project,
    source: &TemplateBundle,
    options: &MergeOptions,
) -> MergeReport {
    let mut report = MergeReport::default();

    let mut used_assets: BTreeSet<String> = target.assets.keys().cloned().collect();
    let mut used_styles: BTreeSet<String> = target.styles.keys().cloned().collect();
    let mut used_comps: BTreeSet<String> = target.compositions.keys().cloned().collect();
    let mut used_variants: BTreeSet<String> = target.variants.keys().cloned().collect();
    let mut used_tracks: BTreeSet<String> = target.all_tracks().map(|t| t.id.clone()).collect();
    let mut used_clips: BTreeSet<String> = target.clips().map(|(_, c)| c.id.clone()).collect();
    let mut used_markers: BTreeSet<String> = collect_markers(target);

    // 1. Fonts
    if options.includes(MergePart::Fonts) {
        for font in &source.fonts {
            if !target.fonts.contains(font) {
                target.fonts.push(font.clone());
                report.fonts.push(font.clone());
            }
        }
    }

    // 2. Assets
    let mut asset_map: BTreeMap<String, String> = BTreeMap::new();
    if options.includes(MergePart::Assets) {
        for (old_id, asset) in &source.assets {
            let desired = prefixed(options.prefix.as_deref(), old_id);
            if target.assets.get(&desired) == Some(asset) {
                asset_map.insert(old_id.clone(), desired);
                continue;
            }
            let new_id = if options.replace {
                used_assets.insert(desired.clone());
                desired
            } else {
                unique_id(&desired, &mut used_assets)
            };
            target.assets.insert(new_id.clone(), asset.clone());
            asset_map.insert(old_id.clone(), new_id.clone());
            report.assets.push(new_id);
        }
    }

    // 3. Text styles
    let mut style_map: BTreeMap<String, String> = BTreeMap::new();
    if options.includes(MergePart::Styles) {
        for (old_id, style) in &source.styles {
            let desired = prefixed(options.prefix.as_deref(), old_id);
            if target.styles.get(&desired) == Some(style) {
                style_map.insert(old_id.clone(), desired);
                continue;
            }
            let new_id = if options.replace {
                used_styles.insert(desired.clone());
                desired
            } else {
                unique_id(&desired, &mut used_styles)
            };
            target.styles.insert(new_id.clone(), style.clone());
            style_map.insert(old_id.clone(), new_id.clone());
            report.styles.push(new_id);
        }
    }

    // 4. Compositions (two-pass ID assignment so compositions can reference each other)
    let mut comp_map: BTreeMap<String, String> = BTreeMap::new();
    if options.includes(MergePart::Compositions) {
        for old_id in source.compositions.keys() {
            let desired = prefixed(options.prefix.as_deref(), old_id);
            let new_id = if options.replace {
                used_comps.insert(desired.clone());
                desired
            } else {
                unique_id(&desired, &mut used_comps)
            };
            comp_map.insert(old_id.clone(), new_id);
        }
        for (old_id, comp) in &source.compositions {
            let new_id = comp_map[old_id].clone();
            let mut cloned = comp.clone();
            remap_timeline_tracks(
                &mut cloned.tracks,
                0.0,
                options.prefix.as_deref(),
                &asset_map,
                &style_map,
                &comp_map,
                &mut used_tracks,
                &mut used_clips,
                &mut used_markers,
            );
            for marker in &mut cloned.markers {
                let desired = prefixed(options.prefix.as_deref(), &marker.id);
                marker.id = unique_id(&desired, &mut used_markers);
            }
            target.compositions.insert(new_id.clone(), cloned);
            report.compositions.push(new_id);
        }
    }

    // 5. Variants
    if options.includes(MergePart::Variants) {
        for (old_id, variant) in &source.variants {
            let desired = prefixed(options.prefix.as_deref(), old_id);
            if target.variants.get(&desired) == Some(variant) {
                continue;
            }
            let new_id = if options.replace {
                used_variants.insert(desired.clone());
                desired
            } else {
                unique_id(&desired, &mut used_variants)
            };
            target.variants.insert(new_id.clone(), variant.clone());
            report.variants.push(new_id);
        }
    }

    // 6. Tracks & timeline placement
    let offset = match options.at {
        InsertAt::Time(t) => t.max(0.0),
        InsertAt::End => project_end(target),
    };
    let span = source.span();
    if options.ripple
        && span > 0.0
        && options.includes(MergePart::Tracks)
        && !source.tracks.is_empty()
    {
        ripple_project(target, offset, span);
    }

    if options.includes(MergePart::Tracks) && !source.tracks.is_empty() {
        let mut incoming_tracks = source.tracks.clone();
        // Identify tracks referenced as mattes in target or incoming so we
        // never merge clips onto a matte track.
        let target_mattes = matte_tracks(&target.tracks);
        let incoming_mattes = matte_tracks(&incoming_tracks);

        // Decide which incoming tracks can safely reuse an existing track of
        // the exact same desired ID (same kind/audio/duck, non-matte, no
        // overlapping clips after shifting).
        let mut track_map: BTreeMap<String, String> = BTreeMap::new();
        let mut reuse_existing: BTreeMap<String, usize> = BTreeMap::new();

        for track in &incoming_tracks {
            let desired = prefixed(options.prefix.as_deref(), &track.id);
            let can_reuse = (!incoming_mattes.contains(&track.id) && track.duck.is_none())
                .then(|| {
                    target
                        .tracks
                        .iter()
                        .enumerate()
                        .find(|(_, existing)| {
                            existing.id == desired
                                && existing.kind == track.kind
                                && existing.audio == track.audio
                                && existing.duck.is_none()
                                && !target_mattes.contains(&existing.id)
                                && !clips_overlap(&existing.clips, &track.clips, offset)
                        })
                        .map(|(idx, _)| idx)
                })
                .flatten();

            if let Some(existing_idx) = can_reuse {
                track_map.insert(track.id.clone(), desired.clone());
                reuse_existing.insert(track.id.clone(), existing_idx);
            } else {
                let new_id = unique_id(&desired, &mut used_tracks);
                track_map.insert(track.id.clone(), new_id);
            }
        }

        // Assign unique clip IDs first so visualizers referencing clips can remap.
        let mut clip_map: BTreeMap<String, String> = BTreeMap::new();
        for track in &mut incoming_tracks {
            for clip in &mut track.clips {
                let base = if clip.id.is_empty() {
                    "clip".to_string()
                } else {
                    prefixed(options.prefix.as_deref(), &clip.id)
                };
                let new_id = unique_id(&base, &mut used_clips);
                if !clip.id.is_empty() {
                    clip_map.insert(clip.id.clone(), new_id.clone());
                }
                clip.id = new_id;
            }
        }

        for mut track in incoming_tracks {
            let old_track_id = track.id.clone();
            let new_track_id = track_map[&old_track_id].clone();
            track.id = new_track_id.clone();
            if let Some(duck) = &mut track.duck {
                for under in &mut duck.under {
                    if let Some(mapped) = track_map.get(under) {
                        *under = mapped.clone();
                    }
                }
            }
            for clip in &mut track.clips {
                clip.start = round_micro(clip.start + offset);
                remap_clip_refs(
                    clip,
                    options.prefix.as_deref(),
                    &asset_map,
                    &style_map,
                    &comp_map,
                    &track_map,
                    &clip_map,
                    &mut used_markers,
                );
                report.clips.push(clip.id.clone());
            }

            if let Some(&existing_idx) = reuse_existing.get(&old_track_id) {
                let existing = &mut target.tracks[existing_idx];
                existing.clips.extend(track.clips);
                existing.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
            } else {
                report.tracks.push(new_track_id);
                target.tracks.push(track);
            }
        }
    }

    // 7. Top-level markers
    if options.includes(MergePart::Markers) {
        for marker in &source.markers {
            let mut cloned = marker.clone();
            cloned.at = round_micro(cloned.at + offset);
            let desired = prefixed(options.prefix.as_deref(), &cloned.id);
            cloned.id = unique_id(&desired, &mut used_markers);
            report.markers.push(cloned.id.clone());
            target.markers.push(cloned);
        }
    }

    report
}

fn project_end(project: &Project) -> f64 {
    project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .map(Clip::end)
        .fold(0.0_f64, f64::max)
}

fn ripple_project(project: &mut Project, from: f64, delta: f64) {
    let eps = 1e-9;
    for track in &mut project.tracks {
        for clip in &mut track.clips {
            if clip.start >= from - eps {
                clip.start = round_micro(clip.start + delta);
            }
        }
    }
    for marker in &mut project.markers {
        if marker.at >= from - eps {
            marker.at = round_micro(marker.at + delta);
        }
    }
}

fn clips_overlap(existing: &[Clip], incoming: &[Clip], offset: f64) -> bool {
    let eps = 1e-6;
    for a in existing {
        for b in incoming {
            let b_start = b.start + offset;
            let b_end = b_start + b.duration;
            if a.start < b_end - eps && b_start < a.end() - eps {
                return true;
            }
        }
    }
    false
}

fn matte_tracks(tracks: &[Track]) -> BTreeSet<String> {
    tracks
        .iter()
        .flat_map(|t| &t.clips)
        .filter_map(|c| c.matte.as_ref().map(|m| m.track.clone()))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn remap_timeline_tracks(
    tracks: &mut [Track],
    offset: f64,
    prefix: Option<&str>,
    asset_map: &BTreeMap<String, String>,
    style_map: &BTreeMap<String, String>,
    comp_map: &BTreeMap<String, String>,
    used_tracks: &mut BTreeSet<String>,
    used_clips: &mut BTreeSet<String>,
    used_markers: &mut BTreeSet<String>,
) {
    let mut track_map = BTreeMap::new();
    for track in tracks.iter_mut() {
        let desired = prefixed(prefix, &track.id);
        let new_id = unique_id(&desired, used_tracks);
        track_map.insert(track.id.clone(), new_id.clone());
        track.id = new_id;
    }
    let mut clip_map = BTreeMap::new();
    for track in tracks.iter_mut() {
        for clip in &mut track.clips {
            let base = if clip.id.is_empty() {
                "clip".to_string()
            } else {
                prefixed(prefix, &clip.id)
            };
            let new_id = unique_id(&base, used_clips);
            if !clip.id.is_empty() {
                clip_map.insert(clip.id.clone(), new_id.clone());
            }
            clip.id = new_id;
        }
    }
    for track in tracks.iter_mut() {
        if let Some(duck) = &mut track.duck {
            for under in &mut duck.under {
                if let Some(mapped) = track_map.get(under) {
                    *under = mapped.clone();
                }
            }
        }
        for clip in &mut track.clips {
            if offset != 0.0 {
                clip.start = round_micro(clip.start + offset);
            }
            remap_clip_refs(
                clip,
                prefix,
                asset_map,
                style_map,
                comp_map,
                &track_map,
                &clip_map,
                used_markers,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn remap_clip_refs(
    clip: &mut Clip,
    prefix: Option<&str>,
    asset_map: &BTreeMap<String, String>,
    style_map: &BTreeMap<String, String>,
    comp_map: &BTreeMap<String, String>,
    track_map: &BTreeMap<String, String>,
    clip_map: &BTreeMap<String, String>,
    used_markers: &mut BTreeSet<String>,
) {
    if let Some(asset) = &mut clip.asset
        && let Some(mapped) = asset_map.get(asset)
    {
        *asset = mapped.clone();
    }
    if let Some(comp) = &mut clip.composition
        && let Some(mapped) = comp_map.get(comp)
    {
        *comp = mapped.clone();
    }
    if let Some(text) = &mut clip.text
        && let Some(style) = &mut text.style
        && let Some(mapped) = style_map.get(style)
    {
        *style = mapped.clone();
    }
    if let Some(matte) = &mut clip.matte
        && let Some(mapped) = track_map.get(&matte.track)
    {
        matte.track = mapped.clone();
    }
    if let Some(vis) = &mut clip.visualizer
        && let Some(source) = &mut vis.source
    {
        if let Some(track) = &mut source.track
            && let Some(mapped) = track_map.get(track)
        {
            *track = mapped.clone();
        }
        if let Some(target_clip) = &mut source.clip
            && let Some(mapped) = clip_map.get(target_clip)
        {
            *target_clip = mapped.clone();
        }
    }
    for marker in &mut clip.markers {
        let desired = prefixed(prefix, &marker.id);
        marker.id = unique_id(&desired, used_markers);
    }
}

fn collect_markers(project: &Project) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for m in &project.markers {
        ids.insert(m.id.clone());
    }
    for comp in project.compositions.values() {
        for m in &comp.markers {
            ids.insert(m.id.clone());
        }
    }
    for (_, clip) in project.clips() {
        for m in &clip.markers {
            ids.insert(m.id.clone());
        }
    }
    ids
}

fn prefixed(prefix: Option<&str>, id: &str) -> String {
    match prefix {
        Some(prefix) if !prefix.is_empty() => {
            if prefix.ends_with('_') || prefix.ends_with('-') {
                format!("{prefix}{id}")
            } else {
                format!("{prefix}_{id}")
            }
        }
        _ => id.to_string(),
    }
}

fn unique_id(desired: &str, used: &mut BTreeSet<String>) -> String {
    if used.insert(desired.to_string()) {
        return desired.to_string();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{desired}_{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

fn round_micro(seconds: f64) -> f64 {
    (seconds * 1e6).round() / 1e6
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_index() -> TemplateIndex {
        TemplateIndex {
            version: 1,
            repository: Some("dukcut/templates".into()),
            templates: vec![
                TemplateEntry {
                    id: "youtube-talking-head".into(),
                    name: "YouTube Talking Head".into(),
                    kind: TemplateKind::Project,
                    summary: "16:9 talking-head starter with lower third and caption style.".into(),
                    description: Some("Ready for commentary, tutorials and devlogs.".into()),
                    tags: vec!["youtube".into(), "talking-head".into(), "tutorial".into()],
                    aspect: vec!["16:9".into()],
                    duration: Some(15.0),
                    pairs_with: vec!["lower-third-clean".into(), "outro-cta".into()],
                    provides: TemplateProvides {
                        compositions: vec!["lower_third".into()],
                        styles: vec!["captions".into()],
                        tracks: vec!["video".into(), "titles".into()],
                        variants: vec!["vertical".into()],
                    },
                    variables: vec![],
                    author: Some("dukcut".into()),
                    path: "templates/youtube-talking-head/template.json".into(),
                    readme: None,
                    sha256: None,
                },
                TemplateEntry {
                    id: "lower-third-clean".into(),
                    name: "Clean Lower Third".into(),
                    kind: TemplateKind::Block,
                    summary: "Minimal accent-bar lower third with slide-in text.".into(),
                    description: Some("Works on 16:9 and 9:16 videos.".into()),
                    tags: vec!["lower-third".into(), "minimal".into(), "interview".into()],
                    aspect: vec!["16:9".into(), "9:16".into()],
                    duration: Some(4.0),
                    pairs_with: vec!["youtube-talking-head".into()],
                    provides: TemplateProvides {
                        compositions: vec!["lower_third".into()],
                        styles: vec!["lt_name".into()],
                        tracks: vec![],
                        variants: vec![],
                    },
                    variables: vec![],
                    author: Some("dukcut".into()),
                    path: "templates/lower-third-clean/template.json".into(),
                    readme: None,
                    sha256: None,
                },
                TemplateEntry {
                    id: "podcast-clip-9x16".into(),
                    name: "Podcast Vertical Clip".into(),
                    kind: TemplateKind::Project,
                    summary:
                        "Vertical 9:16 clip with audio waveform visualizer and karaoke captions."
                            .into(),
                    description: Some("Built for Shorts, Reels and TikTok.".into()),
                    tags: vec![
                        "podcast".into(),
                        "shorts".into(),
                        "reels".into(),
                        "visualizer".into(),
                    ],
                    aspect: vec!["9:16".into()],
                    duration: Some(12.0),
                    pairs_with: vec!["lower-third-clean".into()],
                    provides: TemplateProvides::default(),
                    variables: vec![],
                    author: Some("dukcut".into()),
                    path: "templates/podcast-clip-9x16/template.json".into(),
                    readme: None,
                    sha256: None,
                },
            ],
        }
    }

    #[test]
    fn search_ranks_by_relevance_and_filters() {
        let index = sample_index();

        let hits = search(
            &index,
            &SearchQuery {
                text: "lower third",
                ..Default::default()
            },
        );
        assert_eq!(hits[0].entry.id, "lower-third-clean");

        let blocks = search(
            &index,
            &SearchQuery {
                kind: Some(TemplateKind::Block),
                ..Default::default()
            },
        );
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].entry.id, "lower-third-clean");

        let vertical = search(
            &index,
            &SearchQuery {
                aspect: Some("9:16"),
                ..Default::default()
            },
        );
        assert_eq!(vertical.len(), 2);

        // Multi-word partial fallback: "podcast minimal" hits both partially
        let partial = search(
            &index,
            &SearchQuery {
                text: "podcast nonexistent_xyz",
                ..Default::default()
            },
        );
        assert_eq!(partial.len(), 1);
        assert_eq!(partial[0].entry.id, "podcast-clip-9x16");
    }

    #[test]
    fn merge_block_deduplicates_ids_and_remaps_references() {
        let base_json = json!({
            "version": 1,
            "output": {"width": 1920, "height": 1080, "fps": 30},
            "assets": {},
            "styles": {
                "title": {"size": 0.08, "color": "#ffffff"}
            },
            "tracks": [
                {"id": "v1", "kind": "video", "clips": [
                    {"id": "c1", "text": {"content": "Main", "style": "title"}, "start": 0, "duration": 5}
                ]}
            ]
        });
        let mut project = Project::parse(&base_json.to_string()).unwrap();

        let block_json = json!({
            "styles": {
                "title": {"size": 0.05, "color": "#ffdd00"}
            },
            "compositions": {
                "lower_third": {
                    "params": {"name": "Ana"},
                    "tracks": [
                        {"id": "v1", "kind": "video", "clips": [
                            {"id": "c1", "text": {"content": "${name}", "style": "title"}, "start": 0, "duration": 3}
                        ]}
                    ]
                }
            }
        });
        let block = TemplateBundle::from_value(block_json).unwrap();
        let report = merge_into(&mut project, &block, &MergeOptions::default());

        assert_eq!(report.styles, vec!["title_2"]);
        assert_eq!(report.compositions, vec!["lower_third"]);
        let comp = &project.compositions["lower_third"];
        assert_eq!(comp.tracks[0].id, "v1_2");
        assert_eq!(comp.tracks[0].clips[0].id, "c1_2");
        assert_eq!(
            comp.tracks[0].clips[0]
                .text
                .as_ref()
                .unwrap()
                .style
                .as_deref(),
            Some("title_2")
        );
    }

    #[test]
    fn merge_append_and_ripple_shift_times_cleanly() {
        let base_json = json!({
            "version": 1,
            "output": {"width": 1920, "height": 1080, "fps": 30},
            "assets": {},
            "tracks": [
                {"id": "video", "kind": "video", "clips": [
                    {"id": "body", "text": {"content": "Body"}, "start": 0, "duration": 10}
                ]}
            ],
            "markers": [{"id": "hook", "at": 2.0}]
        });
        let mut project = Project::parse(&base_json.to_string()).unwrap();

        let intro = TemplateBundle::from_value(json!({
            "tracks": [
                {"id": "video", "kind": "video", "clips": [
                    {"id": "intro_title", "text": {"content": "Intro"}, "start": 0, "duration": 3}
                ]}
            ],
            "markers": [{"id": "intro_start", "at": 0.0}]
        }))
        .unwrap();

        // Prepend intro at 0 with ripple
        merge_into(
            &mut project,
            &intro,
            &MergeOptions {
                at: InsertAt::Time(0.0),
                ripple: true,
                ..Default::default()
            },
        );
        // Same track reused cleanly without overlapping!
        assert_eq!(project.tracks.len(), 1);
        assert_eq!(project.tracks[0].clips.len(), 2);
        assert_eq!(project.tracks[0].clips[0].id, "intro_title");
        assert_eq!(project.tracks[0].clips[0].start, 0.0);
        assert_eq!(project.tracks[0].clips[1].id, "body");
        assert_eq!(project.tracks[0].clips[1].start, 3.0);
        assert_eq!(project.markers[0].at, 5.0); // hook shifted by 3s

        // Append outro at end
        let outro = TemplateBundle::from_value(json!({
            "tracks": [
                {"id": "video", "kind": "video", "clips": [
                    {"id": "outro_cta", "text": {"content": "Subscribe"}, "start": 0, "duration": 4}
                ]}
            ]
        }))
        .unwrap();
        merge_into(
            &mut project,
            &outro,
            &MergeOptions {
                at: InsertAt::End,
                ..Default::default()
            },
        );
        assert_eq!(project.tracks[0].clips.len(), 3);
        assert_eq!(project.tracks[0].clips[2].id, "outro_cta");
        assert_eq!(project.tracks[0].clips[2].start, 13.0);
    }
}
