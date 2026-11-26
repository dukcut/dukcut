//! Settings and codes of `dukcut check`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Settings of `dukcut check` for one project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckSettings {
    /// Findings not to report: a code (`"jump_cut"`) for all of them, or a
    /// code and the id of a clip or track (`"upscaled:logo"`) for those
    /// about it (a clip that plays a composition covers its clips).
    #[serde(default)]
    pub ignore: Vec<String>,
}

/// Every code `dukcut check` reports, so that settings and flags naming
/// one can be checked.
pub const CHECK_CODES: &[&str] = &[
    // Picture.
    "gap",
    "black",
    "short_clip",
    "upscaled",
    "jump_cut",
    "repeated_frames",
    "nothing_beneath",
    // Text.
    "text_clipped",
    "text_near_edge",
    "unsafe_area",
    "text_too_small",
    "text_too_brief",
    "low_contrast_text",
    // Sound.
    "clipping",
    "silence",
    "stretched_audio",
    "loudness",
    "abrupt_audio",
    "audio_cut_mid_word",
    "music_over_voice",
    "mono_side",
    "offbeat_cut",
    // Project.
    "unused_asset",
    "unused_composition",
    "marker_past_end",
    "hidden_marker",
];

/// A `check.ignore` entry split into its code and the id it is limited
/// to, or the problem with it.
pub fn check_ignore_entry(entry: &str) -> Result<(&str, Option<&str>), String> {
    let (code, id) = match entry.split_once(':') {
        Some((code, id)) => (code, Some(id)),
        None => (entry, None),
    };
    if !CHECK_CODES.contains(&code) {
        return Err(format!("{code:?} is not a check code"));
    }
    if id.is_some_and(str::is_empty) {
        return Err("the id after : is empty".into());
    }
    Ok((code, id))
}
