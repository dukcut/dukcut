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

/// Declares [`CheckRule`] with its codes, in the order they are listed.
macro_rules! rules {
    ($($rule:ident = $code:literal,)*) => {
        /// Every rule of `dukcut check`, each known by the code its
        /// findings carry and settings and flags name it by.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum CheckRule {
            $($rule,)*
        }

        impl CheckRule {
            /// Every rule, in the order they are listed to users.
            pub const ALL: &[CheckRule] = &[$(CheckRule::$rule),*];

            /// The code its findings carry.
            pub const fn code(self) -> &'static str {
                match self {
                    $(CheckRule::$rule => $code,)*
                }
            }
        }
    };
}

rules! {
    // Picture.
    Gap = "gap",
    Black = "black",
    ShortClip = "short_clip",
    Upscaled = "upscaled",
    IgnoredRotation = "ignored_rotation",
    VariableFrameRate = "variable_frame_rate",
    UndecodableAlpha = "undecodable_alpha",
    JumpCut = "jump_cut",
    RepeatedFrames = "repeated_frames",
    NothingBeneath = "nothing_beneath",
    WeakCensor = "weak_censor",
    EmptyMatte = "empty_matte",
    SilentVisualizer = "silent_visualizer",
    // Text.
    TextClipped = "text_clipped",
    TextNearEdge = "text_near_edge",
    UnsafeArea = "unsafe_area",
    TextTooSmall = "text_too_small",
    TextTooBrief = "text_too_brief",
    LowContrastText = "low_contrast_text",
    FontNotFound = "font_not_found",
    FontSubstituted = "font_substituted",
    FontFallback = "font_fallback",
    MissingGlyph = "missing_glyph",
    // Sound.
    Clipping = "clipping",
    Silence = "silence",
    StretchedAudio = "stretched_audio",
    Loudness = "loudness",
    AbruptAudio = "abrupt_audio",
    AudioCutMidWord = "audio_cut_mid_word",
    MusicOverVoice = "music_over_voice",
    MonoSide = "mono_side",
    UnnamedChannels = "unnamed_channels",
    UnchosenStream = "unchosen_stream",
    TailCut = "tail_cut",
    OffbeatCut = "offbeat_cut",
    // Project.
    UnusedAsset = "unused_asset",
    UnusedComposition = "unused_composition",
    UnusedStyle = "unused_style",
    MarkerPastEnd = "marker_past_end",
    HiddenMarker = "hidden_marker",
    InvalidVariant = "invalid_variant",
    // Delivery, with `--for`.
    PresetAspect = "preset_aspect",
    PresetDuration = "preset_duration",
    PresetFps = "preset_fps",
    PresetSize = "preset_size",
    PresetChapters = "preset_chapters",
}

impl CheckRule {
    /// The rule with this code.
    pub fn parse(code: &str) -> Option<CheckRule> {
        CheckRule::ALL
            .iter()
            .copied()
            .find(|rule| rule.code() == code)
    }

    /// Every code, comma-separated, for messages that list them.
    pub fn codes() -> String {
        let codes: Vec<&str> = CheckRule::ALL.iter().map(|rule| rule.code()).collect();
        codes.join(", ")
    }
}

/// A `check.ignore` entry split into its code and the id it is limited
/// to, or the problem with it.
pub fn check_ignore_entry(entry: &str) -> Result<(CheckRule, Option<&str>), String> {
    let (code, id) = match entry.split_once(':') {
        Some((code, id)) => (code, Some(id)),
        None => (entry, None),
    };
    let Some(rule) = CheckRule::parse(code) else {
        return Err(format!("{code:?} is not a check code"));
    };
    if id.is_some_and(str::is_empty) {
        return Err("the id after : is empty".into());
    }
    Ok((rule, id))
}
