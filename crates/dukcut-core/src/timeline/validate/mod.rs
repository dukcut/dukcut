//! What can be wrong with the parts of a project, each check reporting
//! its problems as [`Issue`]s.

use std::fmt::Display;

use super::Issue;

mod audio;
mod clip;
mod crossfade;
mod drawn;
mod matte;
mod scene;
mod transition;
pub(super) use scene::scene_issues;
mod visualizer;

pub(super) use audio::{audio_issues, mixing_issues};
pub(super) use clip::{
    animation_issues, chroma_key_issue, crop_issue, curve_issues, fade_issues, inapplicable_issues,
    loop_issue, mask_issues, overlap_issues, overrun_issue, shadow_issues, shutter_issue,
    speed_issue, time_issues,
};
pub(super) use crossfade::crossfade_issues;
pub(super) use drawn::{FONT_HINT, gradient_issues, shape_issues, style_issues, text_issues};
pub(super) use matte::link_mattes;
pub(super) use transition::transition_issues;
pub(super) use visualizer::{link_visualizers, visualizer_issues};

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
        "blur" | "glow/radius" | "directional_blur/amount" | "pixelate" => {
            (0.0, 0.5, "between 0 and 0.5")
        }
        "vignette" | "glow/threshold" | "zoom_blur/amount" | "posterize/softness"
        | "posterize/amount" => (0.0, 1.0, "between 0 and 1"),
        "posterize/levels" => (2.0, 64.0, "between 2 and 64"),
        "grain/amount" | "grain/chroma" | "grain/response" | "glitch/amount" | "glitch/split"
        | "glitch/blocks" | "scan_lines" => (0.0, 1.0, "between 0 and 1"),
        "grain/size" => (0.0, 0.02, "between 0 and 0.02"),
        "lens" => (-1.0, 1.0, "between -1 and 1"),
        "displace/amount" => (0.0, 0.2, "between 0 and 0.2"),
        "displace/size" => (0.002, 1.0, "between 0.002 and 1"),
        "rgb_split/amount" => (0.0, 0.1, "between 0 and 0.1"),
        "glow/amount" => (0.0, 4.0, "between 0 and 4"),
        "spin_blur/angle" => (0.0, 90.0, "between 0 and 90"),
        _ => (f64::NEG_INFINITY, f64::INFINITY, "finite"),
    }
}

/// What to suggest when an effect's number is out of range, for the
/// effects that have a typical value worth knowing.
pub fn look_hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "lens" => "0.3 is a fisheye punch, -0.3 a pinch",
        "displace/amount" => {
            "a fraction of the canvas height: 0.002 is subtle line boil, 0.01 heat shimmer"
        }
        "displace/size" => "wavelength as a fraction of the canvas height: 0.04 to 0.1 is typical",
        "rgb_split/amount" => {
            "a fraction of the canvas height: 0.004 is a subtle fringe, 0.02 a hard hit"
        }
        "glow/amount" => "0.6 is a soft glow, 2 a blinding one",
        "glow/radius" => "a fraction of the canvas height, like blur: 0.03 is a soft halo",
        "glow/threshold" => "0.6 makes the brightest parts glow, 0 all of the picture",
        "directional_blur/amount" => "a fraction of the canvas height: 0.05 is a fast pan's streak",
        "zoom_blur/amount" => {
            "a fraction of each point's distance from the center: 0.2 is a punch-in"
        }
        "spin_blur/angle" => "degrees of arc: 8 is a quick turn, 30 a fast spin",
        "pixelate" => "the side of a block, a fraction of the canvas height: 0.04 hides a face",
        "posterize/levels" => {
            "6 gives bold graphic bands, 12 to 18 a subtle painterly illustration look"
        }
        "posterize/softness" => "0 is crisp cel bands, 0.3 to 0.6 blends softly like gouache",
        "posterize/amount" => "0 leaves the picture unchanged, 1 applies the full posterization",
        "grain/amount" => "0.15 is barely there, 0.3 fine film grain, 0.6 heavy",
        "grain/size" => "a fraction of the canvas height: 0.002 is about two pixels at 1080p",
        "glitch/amount" => "0.15 is a flicker of bad signal, 0.5 a clear glitch, 1 a wreck",
        "scan_lines" => {
            "0.3 is a faint CRT texture, 1 takes half the light out of every other line"
        }
        _ => return None,
    })
}
