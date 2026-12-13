//! Motion blur of what a clip moves: its picture drawn at evenly spaced
//! moments of the frame's exposure and averaged, as a shutter open while it
//! moves would show it.
//!
//! The shutter is open for `shutter` of the time between two frames,
//! centred on the frame's time; before the clip's start and after its end
//! its animation holds its first and last values, as keyframes do, so the
//! first and last frames are blurred by the motion within the clip. The
//! picture's corners are followed along [`PROBES`] steps across the
//! exposure, and it is drawn at one moment for about every [`STEP`] pixels
//! the farthest-travelling corner goes, at most [`MOST_SAMPLES`]: each
//! moment in the middle of its share of the exposure. A picture that goes
//! nowhere is drawn once, at the frame's time, as without motion blur.

use dukcut_core::Clip;
use dukcut_core::timeline::Pose;
use dukcut_render::cpu::Rect;

/// The most moments a frame's exposure is drawn at. Further than this many
/// pixels in a frame's exposure, the copies are more than a pixel apart.
pub(crate) const MOST_SAMPLES: usize = 32;
/// About how many pixels the picture's corners move from one moment drawn
/// to the next.
const STEP: f64 = 1.0;
/// How many steps the path of the corners is followed along.
const PROBES: usize = MOST_SAMPLES;

/// Where a clip's picture is at one moment, for the compositor: its signed
/// `[sx, sy]` scale, position, anchor and turn in radians clockwise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sample {
    pub(super) scale: [f32; 2],
    pub(super) position: [f32; 2],
    pub(super) anchor: [f32; 2],
    pub(super) angle: f32,
    pub(super) projection: Option<dukcut_render::plane::Projection>,
}

impl Sample {
    pub(super) fn of(pose: Pose) -> Self {
        Sample {
            projection: None,
            scale: pose.scale.map(|v| v as f32),
            position: pose.position.map(|v| v as f32),
            anchor: pose.anchor.map(|v| v as f32),
            // Whole turns look like none and take the faster unturned path.
            angle: (pose.rotation % 360.0).to_radians() as f32,
        }
    }

    fn at(clip: &Clip, time: f64, size: (u32, u32)) -> Self {
        let mut sample = Self::of(clip.pose_at(time, size));
        sample.projection = super::clip::projection(clip, time, sample.anchor);
        sample
    }

    pub(super) fn max_abs_scale(self) -> f32 {
        self.scale[0].abs().max(self.scale[1].abs())
    }

    pub(super) fn visible(self) -> bool {
        self.scale[0] != 0.0 && self.scale[1] != 0.0
    }
}

/// How a clip moves during one frame's exposure: the stretch of its time
/// the shutter is open for, and where it is along it.
pub(super) struct Sweep {
    /// Seconds into the clip the shutter opens and closes.
    from: f64,
    to: f64,
    size: (u32, u32),
    /// Where it is at `PROBES + 1` evenly spaced moments from `from` to `to`.
    probes: Vec<Sample>,
}

impl Sweep {
    /// How `clip` moves on a canvas of `size` while the shutter of its
    /// motion blur is open around `local` seconds into it, a frame lasting
    /// `frame` seconds; `None` when it has no motion blur or goes nowhere.
    pub(super) fn of(clip: &Clip, local: f64, frame: f64, size: (u32, u32)) -> Option<Self> {
        if !clip.blurs_motion() {
            return None;
        }
        let shutter = clip.motion_blur.as_ref()?.shutter_at(local);
        if shutter <= 0.0 {
            return None;
        }
        let half = shutter * frame / 2.0;
        let (from, to) = (local - half, local + half);
        let probes: Vec<Sample> = (0..=PROBES)
            .map(|i| Sample::at(clip, at(from, to, i, PROBES), size))
            .collect();
        let first = probes[0];
        if probes.iter().all(|probe| *probe == first) {
            return None;
        }
        Some(Sweep {
            from,
            to,
            size,
            probes,
        })
    }

    /// The largest axis scale it gets while the shutter is open.
    pub(super) fn largest(&self) -> f32 {
        self.probes
            .iter()
            .map(|probe| probe.max_abs_scale())
            .fold(0.0, f32::max)
    }

    /// The poses sampled across the exposure.
    pub(super) fn probes(&self) -> &[Sample] {
        &self.probes
    }

    /// The moments to draw `clip` at, its picture placed over `rect_at`
    /// for a `Sample`: `None` when its corners move so little that it is
    /// drawn once, as at the frame's time.
    pub(super) fn samples(
        &self,
        clip: &Clip,
        rect_at: impl Fn(Sample) -> Rect,
    ) -> Option<Vec<Sample>> {
        let count = count_at(&self.probes, rect_at, self.size);
        (count > 1).then(|| {
            (0..count)
                .map(|i| {
                    // The middle of the i-th of `count` equal shares.
                    let moment = at(self.from, self.to, 2 * i + 1, 2 * count);
                    Sample::at(clip, moment, self.size)
                })
                .collect()
        })
    }
}

/// The moment `i` of `steps` from `from` to `to`.
fn at(from: f64, to: f64, i: usize, steps: usize) -> f64 {
    from + (to - from) * i as f64 / steps as f64
}

/// How many moments to draw a picture at that is where `probes` say
/// along the exposure: one for every [`STEP`] pixels of the longest way a
/// corner goes, from 1 to [`MOST_SAMPLES`].
fn count_at(probes: &[Sample], rect_at: impl Fn(Sample) -> Rect, size: (u32, u32)) -> usize {
    let corners: Vec<[[f64; 2]; 4]> = probes
        .iter()
        .map(|&probe| {
            let rect = rect_at(probe);
            match probe.projection {
                Some(p) => p.screen_corners(rect, probe.angle, size),
                None => corners(rect, probe.angle),
            }
        })
        .collect();
    let longest = (0..4)
        .map(|c| {
            corners
                .windows(2)
                .map(|pair| {
                    let (a, b) = (pair[0][c], pair[1][c]);
                    (b[0] - a[0]).hypot(b[1] - a[1])
                })
                .sum::<f64>()
        })
        .fold(0.0, f64::max);
    // Whole sixteenths of a pixel decide, so that rounding in the last bit
    // cannot.
    let sixteenths = (longest * 16.0).round() as u64;
    let step = (STEP * 16.0) as u64;
    (sixteenths.div_ceil(step) as usize).clamp(1, MOST_SAMPLES)
}

/// The corners of `rect` turned `angle` radians clockwise about its
/// center.
fn corners(rect: Rect, angle: f32) -> [[f64; 2]; 4] {
    let (cx, cy) = (
        (rect.x + rect.width / 2.0) as f64,
        (rect.y + rect.height / 2.0) as f64,
    );
    let (hw, hh) = (rect.width as f64 / 2.0, rect.height as f64 / 2.0);
    let (sin, cos) = (angle as f64).sin_cos();
    [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]]
        .map(|[dx, dy]| [cx + dx * cos - dy * sin, cy + dx * sin + dy * cos])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(probes: &[Sample], rect_at: impl Fn(Sample) -> Rect) -> usize {
        count_at(probes, rect_at, (320, 180))
    }

    fn still(scale: f32, position: [f32; 2], angle: f32) -> Sample {
        Sample {
            projection: None,
            scale: [scale, scale],
            position,
            anchor: [0.0, 0.0],
            angle,
        }
    }

    /// A 100×100 picture centred at `position` pixels.
    fn square(sample: Sample) -> Rect {
        let (w, h) = (100.0 * sample.scale[0].abs(), 100.0 * sample.scale[1].abs());
        Rect {
            x: sample.position[0] - w / 2.0,
            y: sample.position[1] - h / 2.0,
            width: w,
            height: h,
        }
    }

    #[test]
    fn the_count_follows_the_farthest_corner_and_is_capped() {
        // Ten pixels across, in ten steps: ten moments.
        let across: Vec<Sample> = (0..=10).map(|i| still(1.0, [i as f32, 0.0], 0.0)).collect();
        assert_eq!(count(&across, square), 10);
        // Standing still, or under a pixel: once.
        assert_eq!(count(&[still(1.0, [0.0; 2], 0.0); 4], square), 1);
        assert_eq!(
            count(
                &[still(1.0, [0.0; 2], 0.0), still(1.0, [0.9, 0.0], 0.0)],
                square
            ),
            1
        );
        // Growing 10%: each corner goes 5 px out each way, 7.07 px.
        let grow = [still(1.0, [0.0; 2], 0.0), still(1.1, [0.0; 2], 0.0)];
        assert_eq!(count(&grow, square), 8);
        // A tenth of a radian about the center: corners 70.7 px out go 7.07.
        let turn: Vec<Sample> = (0..=10)
            .map(|i| still(1.0, [0.0; 2], i as f32 * 0.01))
            .collect();
        assert_eq!(count(&turn, square), 8);
        // There and back: the whole way counts, not where it ends.
        let back = [
            still(1.0, [0.0; 2], 0.0),
            still(1.0, [6.0, 0.0], 0.0),
            still(1.0, [0.0; 2], 0.0),
        ];
        assert_eq!(count(&back, square), 12);
        // A whip pan: at most MOST_SAMPLES.
        let whip = [still(1.0, [0.0; 2], 0.0), still(1.0, [500.0, 0.0], 0.0)];
        assert_eq!(count(&whip, square), MOST_SAMPLES);
    }

    fn timeline_of(json: &str) -> dukcut_core::Timeline {
        let json = format!(
            r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                "tracks": [{{"id": "v", "kind": "video", "clips": [{json}]}}]}}"#
        );
        let project = dukcut_core::Project::parse(&json).unwrap();
        dukcut_core::resolve(&project, std::path::Path::new("."), &mut |_| unreachable!()).unwrap()
    }

    #[test]
    fn the_shutter_is_centred_on_the_frame_and_moments_are_mid_share() {
        // From x = -1 to 1 over 1 s: 320 px a second, 10.67 a frame; half
        // a frame's shutter is 5.33 px.
        let timeline = timeline_of(
            r#"{"id": "s", "shape": {"size": [0.1, 0.1]}, "start": 0, "duration": 1,
                "position": [{"t": 0, "v": [-1, 0]}, {"t": 1, "v": [1, 0]}], "motion_blur": {"footage": false}}"#,
        );
        let clip = &timeline.tracks[0].clips[0];
        let frame = 1.0 / 30.0;
        let sweep = Sweep::of(clip, 0.5, frame, (320, 180)).unwrap();
        assert!((sweep.from - (0.5 - frame / 4.0)).abs() < 1e-12);
        assert!((sweep.to - (0.5 + frame / 4.0)).abs() < 1e-12);
        let rect_at = |sample: Sample| {
            super::super::clip::centered(
                32.0 * sample.scale[0].abs(),
                18.0 * sample.scale[1].abs(),
                sample.position,
                (320, 180),
            )
        };
        let samples = sweep.samples(clip, rect_at).unwrap();
        assert_eq!(samples.len(), 6);
        // Centred on the frame's position, 0 at t = 0.5.
        let mean: f32 = samples.iter().map(|s| s.position[0]).sum::<f32>() / 6.0;
        assert!(mean.abs() < 1e-6, "{mean}");
        // Each in the middle of its share: 1/12 of the exposure from its ends.
        // Two units a second for half a frame.
        let span = frame as f32;
        let first = -span / 2.0 + span / 12.0;
        assert!(
            (samples[0].position[0] - first).abs() < 1e-5,
            "{:?}",
            samples[0]
        );
        // Before the start the motion holds: the first frame's exposure
        // reaches back before 0, where the clip is at -1.
        let start = Sweep::of(clip, 0.0, frame, (320, 180)).unwrap();
        assert_eq!(start.probes[0].position[0], -1.0);
        // Shutter 0, no motion blur, no motion: nothing to sweep.
        for other in [
            r#""motion_blur": {"shutter": 0}"#,
            r#""shake": {"amount": 0}, "motion_blur": {}"#,
            r#""position": [{"t": 0, "v": [0, 0]}, {"t": 1, "v": [1, 0]}]"#,
        ] {
            let timeline = timeline_of(&format!(
                r#"{{"id": "s", "shape": {{"size": [0.1, 0.1]}}, "start": 0, "duration": 1, {other}}}"#
            ));
            assert!(
                Sweep::of(&timeline.tracks[0].clips[0], 0.5, frame, (320, 180)).is_none(),
                "{other}"
            );
        }
        // Moving only before the frame: held still around a later one.
        let timeline = timeline_of(
            r#"{"id": "s", "shape": {"size": [0.1, 0.1]}, "start": 0, "duration": 1,
                "position": [{"t": 0, "v": [-1, 0]}, {"t": 0.2, "v": [0, 0]}], "motion_blur": {}}"#,
        );
        assert!(Sweep::of(&timeline.tracks[0].clips[0], 0.5, frame, (320, 180)).is_none());
    }
}
