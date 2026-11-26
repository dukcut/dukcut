//! What can be wrong with the parts of a project, each check reporting
//! its problems as [`Issue`]s.

use std::fmt::Display;

use super::Issue;

mod audio;
mod clip;
mod drawn;
mod transition;

pub(super) use audio::{audio_issues, mixing_issues};
pub(super) use clip::{
    animation_issues, chroma_key_issue, crop_issue, curve_issues, fade_issues, inapplicable_issues,
    mask_issues, overlap_issues, overrun_issue, shadow_issues, speed_issue, time_issues,
};
pub(super) use drawn::{gradient_issues, shape_issues, text_issues};
pub(super) use transition::transition_issues;

/// A clip's JSON pointer and id, to word the issues found in it.
#[derive(Clone, Copy)]
pub(in crate::timeline) struct ClipAt<'a> {
    pub(in crate::timeline) path: &'a str,
    pub(in crate::timeline) id: &'a str,
}

impl ClipAt<'_> {
    /// An issue at `field` of the clip, its message led by the clip's id.
    pub(in crate::timeline) fn issue(
        self,
        code: &'static str,
        field: &str,
        message: impl Display,
    ) -> Issue {
        Issue::new(
            code,
            format!("{}/{field}", self.path),
            format!("clip {}: {message}", self.id),
        )
    }
}

/// The values a color correction setting or effect may take, and how to
/// say so.
/// The values a `grade` or `effects` setting may take: lowest, highest,
/// and how to say it.
pub fn look_range(name: &str) -> (f64, f64, &'static str) {
    match name {
        "brightness" | "temperature" | "tint" => (-1.0, 1.0, "between -1 and 1"),
        "contrast" | "saturation" | "sharpen" => (0.0, 4.0, "between 0 and 4"),
        "gamma" => (0.1, 10.0, "between 0.1 and 10"),
        "blur" => (0.0, 0.5, "between 0 and 0.5"),
        "vignette" => (0.0, 1.0, "between 0 and 1"),
        _ => (f64::NEG_INFINITY, f64::INFINITY, "finite"),
    }
}
