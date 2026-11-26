//! Thresholds of the rules.

/// Text closer to an edge than this fraction of the picture may be cut off by a screen.
pub(super) const SAFE_MARGIN: f32 = 0.025;
/// Title safe: text inside this margin of an edge is crowded or covered by
/// a player's controls (SMPTE ST 2046-1 title safe area, 90%).
pub(super) const TITLE_SAFE: f32 = 0.05;
/// On a vertical video, the share of the height at the top and at the
/// bottom that short-video apps (TikTok, Reels, Shorts) cover with their
/// own controls and captions. Their overlays are larger than this; these
/// are the parts all of them cover.
pub(super) const VERTICAL_TOP: f32 = 0.07;
pub(super) const VERTICAL_BOTTOM: f32 = 0.15;
/// Luma at or below this average counts as a black picture (16 is video black).
pub(super) const BLACK_LUMA: u64 = 22;
/// Mixed audio quieter than this RMS (−60 dB) counts as silence.
pub(super) const SILENCE_RMS: f32 = 0.001;
/// Silences shorter than this are normal pauses.
pub(super) const MIN_SILENCE_SECONDS: f64 = 1.0;
/// Fewer source pixels per output pixel than this is a visible enlargement
/// (720p on a 1080p canvas is 0.667 and passes).
pub(super) const UPSCALED: f64 = 0.66;
/// A clip seen for fewer frames than this is a flash.
pub(super) const SHORT_FRAMES: i64 = 5;
/// Letters smaller than this fraction of the picture's height (24 px at
/// 1080p) are hard to read on a phone.
pub(super) const SMALL_TEXT: f64 = 0.022;
/// Reading time: this many seconds, plus one per this many characters.
pub(super) const READ_BASE: f64 = 0.3;
pub(super) const READ_CHARS_PER_SECOND: f64 = 25.0;
/// WCAG 2 minimum contrast for large text.
pub(super) const MIN_CONTRAST: f64 = 3.0;
/// A jump in the source smaller than this between two clips of one
/// recording looks like a stutter rather than a cut.
pub(super) const JUMP_CUT_SECONDS: f64 = 0.3;
/// Two clips of one recording replaying up to this much of it again (and
/// less than half of the second clip: more is a replay on purpose).
pub(super) const REPEAT_SECONDS: f64 = 0.5;
/// How far inside a word a cut may fall before it is heard as chopped:
/// transcripts' word edges are good to a few hundredths of a second.
pub(super) const WORD_TOLERANCE: f64 = 0.03;
/// Loudness outside this range without `output.loudness` is too quiet or
/// too loud for where videos are played.
pub(super) const QUIET_LUFS: f64 = -24.0;
pub(super) const LOUD_LUFS: f64 = -10.0;
/// A sound edge louder than this (−30 dBFS RMS over 10 ms) is heard.
pub(super) const EDGE_RMS: f64 = 0.0316;
/// Speech should be this many dB above any other track.
pub(super) const VOICE_OVER_DB: f64 = 10.0;
/// A channel this many dB under the other is as good as silent.
pub(super) const MONO_SIDE_DB: f64 = 40.0;
