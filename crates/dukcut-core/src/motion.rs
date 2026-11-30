//! How the picture of a clip moves, as the engine finds it for `dukcut
//! track` and the `follow` and `stabilize` edits: the answers it gives and
//! the thinning that turns a value on every frame into few keyframes.
//! Finding the motion takes media I/O, which this crate does not do.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What to follow: a point on the picture of a footage clip at a moment.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackRequest {
    /// The clip whose footage is followed. It must play a video file on the
    /// project's own timeline.
    pub clip: String,
    /// The timeline second the point is given at.
    pub at: f64,
    /// Where the point is on the canvas at `at`, as `position` writes it:
    /// `[0, 0]` the centre, `[1, 1]` the bottom-right corner.
    pub point: [f64; 2],
    /// The stretch of the timeline to follow it through, `(start, end)`
    /// seconds; the whole clip when `None`. It is cut to the clip.
    pub range: Option<(f64, f64)>,
    /// The side of the patch of picture matched, as a fraction of the
    /// footage's height.
    pub size: f64,
}

/// The side of the patch [`TrackRequest::size`] is when not given.
pub const PATCH: f64 = 0.08;

/// Where the followed point is on one frame.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrackSample {
    /// The output frame.
    pub frame: i64,
    /// Its time on the timeline, in seconds.
    pub time: f64,
    /// Where the point is on the canvas, as `position` writes it.
    pub position: [f64; 2],
    /// Where it is in the footage's picture, in its pixels from the top left.
    pub source: [f64; 2],
    /// How alike the patch there is to the one at `at`: 1 the same, 0
    /// nothing alike.
    pub confidence: f64,
}

/// Where a track stopped before the end of its stretch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Lost {
    /// The first output frame it was lost on, and its time.
    pub frame: i64,
    pub time: f64,
    /// `forward` (after `at`) or `backward` (before it).
    pub direction: String,
    /// Why: the patch reached the edge of the picture, or no longer looked
    /// like itself (covered, turned, out of focus).
    pub reason: String,
}

/// A followed point: every frame it was found on, in time order, and where
/// it was lost on either side of `at`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub samples: Vec<TrackSample>,
    pub lost: Vec<Lost>,
    /// The analysis was kept from before.
    pub cached: bool,
}

/// How far a clip is held still: `crop` of `stabilize`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Zoom {
    /// `"auto"`: the least zoom that keeps the frame covered.
    Auto(AutoWord),
    /// This zoom, at least 1.
    Scale(f64),
}

/// The word `auto`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AutoWord {
    Auto,
}

impl Default for Zoom {
    fn default() -> Self {
        Zoom::Auto(AutoWord::Auto)
    }
}

/// The most `"auto"` zooms in to keep the frame covered.
pub const MOST_ZOOM: f64 = 1.3;

/// What to hold still.
#[derive(Clone, Debug, PartialEq)]
pub struct SteadyRequest {
    pub clip: String,
    /// From 0 (as it was) to 1 (locked off).
    pub strength: f64,
    pub zoom: Zoom,
}

/// The pose of a clip on one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SteadyFrame {
    pub frame: i64,
    pub position: [f64; 2],
    pub scale: f64,
    pub rotation: f64,
}

/// A stabilized clip: its new pose on every frame, which keeps what its
/// `position`, `scale` and `rotation` did and takes the camera's shake out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Steady {
    pub frames: Vec<SteadyFrame>,
    /// The zoom applied over the whole clip.
    pub zoom: f64,
    /// Frames on which the canvas the clip covered is not all covered
    /// still: the zoom needed was above the cap, or above the one given.
    pub uncovered: Vec<i64>,
    /// How far the picture moved on the canvas from one frame to the next,
    /// on average in pixels, before and after.
    pub moved_before: f64,
    pub moved_after: f64,
    /// Pairs of frames whose motion could not be found (a cut, a blur),
    /// taken to be still.
    pub unmatched: usize,
    pub cached: bool,
}

/// What to reframe: the footage of `clips` (every video clip of the
/// project's own timeline when empty), followed by a virtual camera the
/// size of the variant's canvas, or of the project's own canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct ReframeRequest {
    /// The variant whose `focus` follows the subject; `None` moves each
    /// clip's own `position` on the project's canvas.
    pub variant: Option<String>,
    pub clips: Vec<String>,
    /// From 0 (follows closely) to 1 (holds as long as it can).
    pub smooth: f64,
}

/// What [`ReframeRequest::smooth`] is when not given.
pub const SMOOTH: f64 = 0.5;

/// What the virtual camera does in a shot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Behaviour {
    /// One framing for the whole shot: the subject stays inside it.
    Locked,
    /// Holds, and pans smoothly where the subject walks out of the frame.
    Pan,
    /// Holds, and jumps to a new framing where the subject jumps (or the
    /// one moving changes) further than a pan should go.
    Cut,
    /// No clear subject: the frame stays in the middle.
    Centred,
}

/// One shot of a reframe: a stretch of a clip between cuts of the picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReframeShot {
    /// The clip it is part of.
    pub clip: String,
    /// Timeline seconds, from its first frame to the end of its last.
    pub start: f64,
    pub end: f64,
    pub behaviour: Behaviour,
    /// How sure the estimate of the subject is, from 0 to 1: how much of
    /// what stands out (moves against the background, looks like skin,
    /// differs from its surroundings) is in one place, and how strongly.
    pub confidence: f64,
    /// Below 0.35: look at this shot and set its framing by hand if it is
    /// wrong.
    pub low: bool,
    /// The share of its frames whose subject box is inside the frame kept.
    pub inside: f64,
    /// Where the middle of the frame kept goes, as fractions of the
    /// picture it is cut from (`[0.5, 0.5]` its middle): few keys, a step
    /// where the frame cuts.
    pub path: Vec<ReframeKey>,
    /// How many times the frame pans, and cuts, within the shot.
    pub pans: usize,
    pub cuts: usize,
    /// Two subjects far apart were seen in it.
    pub two: bool,
}

/// The middle of the frame kept at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReframeKey {
    /// Timeline seconds.
    pub time: f64,
    pub at: [f64; 2],
}

/// What is written for one animated value: a value on every frame, in the
/// units of what it sets, and how near the keys must stay to it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReframePath {
    /// The clip whose `position` it is; `None` for the variant's `focus`.
    pub clip: Option<String>,
    /// The frame the keys are counted from: the clip's first, or 0.
    pub origin: i64,
    /// The output frames, in order, and their timeline seconds.
    pub frames: Vec<i64>,
    pub times: Vec<f64>,
    pub values: Vec<[f64; 2]>,
    pub tolerance: [f64; 2],
}

/// A planned reframe.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reframe {
    pub shots: Vec<ReframeShot>,
    pub paths: Vec<ReframePath>,
    /// Clips whose fit was `contain` and is now `cover`, so that their
    /// picture fills the canvas and can be moved.
    pub covered: Vec<String>,
    /// The analysis was all kept from before.
    pub cached: bool,
}

/// The confidence below which a shot is listed to look at.
pub const LOW_CONFIDENCE: f64 = 0.35;

/// The samples to keep so that straight lines between them come within
/// `tolerance` of every sample: `values[i]` at `times[i]`, each component
/// within its own tolerance. The first and last are always kept. Indices,
/// in order.
pub fn thin(times: &[f64], values: &[Vec<f64>], tolerance: &[f64]) -> Vec<usize> {
    let count = times.len();
    if count <= 2 {
        return (0..count).collect();
    }
    let mut keep = vec![false; count];
    keep[0] = true;
    keep[count - 1] = true;
    let mut stack = vec![(0, count - 1)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let mut worst = (0.0, 0);
        for i in a + 1..b {
            let k = (times[i] - times[a]) / (times[b] - times[a]);
            let error = (0..tolerance.len())
                .map(|c| {
                    let line = values[a][c] + (values[b][c] - values[a][c]) * k;
                    (values[i][c] - line).abs() / tolerance[c]
                })
                .fold(0.0, f64::max);
            if error > worst.0 {
                worst = (error, i);
            }
        }
        if worst.0 > 1.0 {
            keep[worst.1] = true;
            stack.push((a, worst.1));
            stack.push((worst.1, b));
        }
    }
    (0..count).filter(|&i| keep[i]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_straight_line_thins_to_its_ends_and_a_corner_stays() {
        let times: Vec<f64> = (0..10).map(f64::from).collect();
        let line: Vec<Vec<f64>> = times.iter().map(|t| vec![2.0 * t]).collect();
        assert_eq!(thin(&times, &line, &[0.1]), vec![0, 9]);
        let corner: Vec<Vec<f64>> = times.iter().map(|t| vec![(t - 4.0).abs()]).collect();
        assert_eq!(thin(&times, &corner, &[0.1]), vec![0, 4, 9]);
    }
}
