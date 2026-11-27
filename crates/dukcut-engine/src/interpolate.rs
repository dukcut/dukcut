//! The pictures of a clip with `frames: blend` or `flow`: mixes of the
//! source frames around and across the stretch of source each output frame
//! covers.
//!
//! An output frame covers source time `from..to` (see
//! [`Clip::source_frame_span`](dukcut_core::Clip::source_frame_span)).
//! It looks at as many evenly spaced moments of that stretch as it holds
//! source frames, rounded, from 1 to [`MOST_MOMENTS`], starting at `from`.
//! Each moment is the two source frames around it, weighted by how close
//! each one is; the moments count equally. In slow motion, or from a
//! source with fewer frames per second, that is one moment: the mix of
//! the two frames around `from`, or the frame on screen as it is when
//! `from` falls on it. Faster, it is an average of the frames the stretch
//! spans. With `flow`, the one moment between two frames is drawn by
//! following the motion between them ([`dukcut_render::flow`]) instead of
//! mixing them where they are; an average of several frames is the same.
//! Everything here depends only on the stretch and the source's frame
//! times, never on what was decoded before: the motion kept between output
//! frames is only reused for the same two source frames, and finding it
//! again would give the same.

use anyhow::Result;
use dukcut_core::Time;
use dukcut_media::{Around, VideoReader, alpha_plane};
use dukcut_render::Yuv420;
use dukcut_render::cpu::{Mix, mix_pair};
use dukcut_render::flow::{self, Moment, Motion};
use dukcut_render::look::Picture;

/// Absorbs timestamp rounding when comparing frame times (about 1.4 µs),
/// as the decoder does.
const TOLERANCE: Time = Time(1000);
/// What the weights of one output frame add up to.
const WHOLE: u32 = 4096;
/// The most moments, and so about the most source frames, one output
/// frame averages.
pub(crate) const MOST_MOMENTS: i64 = 8;

/// The moments of source to look at for an output frame covering
/// `from..to` of a source whose frames last `period`, from `from` up, each
/// with its share of [`WHOLE`].
fn moments(from: Time, to: Time, period: Time) -> Vec<(Time, u32)> {
    let span = (to - from).0.max(0);
    let count = match period.0 > 0 {
        true => ((span + period.0 / 2) / period.0).clamp(1, MOST_MOMENTS),
        false => 1,
    };
    let whole = WHOLE as i64;
    (0..count)
        .map(|i| {
            let at = from + Time(span * i / count);
            let share = whole * (i + 1) / count - whole * i / count;
            (at, share as u32)
        })
        .collect()
}

/// How much of `share` goes to the frame after the one on screen at
/// `time`: the frame on screen starts at `at`, the next one at `next`.
/// Nothing when `time` is on `at` (or before it, at the start of the
/// stream) or there is no next frame.
fn toward_next(time: Time, at: Time, next: Option<Time>, share: u32) -> u32 {
    let Some(next) = next else { return 0 };
    if time <= at + TOLERANCE || next <= at {
        return 0;
    }
    let (into, length) = ((time - at).0 as i128, (next - at).0 as i128);
    let part = (2 * into * share as i128 + length) / (2 * length);
    part.clamp(0, share as i128) as u32
}

/// A decoded frame as a layer to draw or mix.
pub(crate) fn view(picture: &dukcut_media::VideoFrame) -> Yuv420<'_> {
    let strides = [0, 1, 2].map(|p| picture.stride(p) as u32);
    Yuv420 {
        width: picture.width(),
        height: picture.height(),
        planes: [picture.data(0), picture.data(1), picture.data(2)],
        strides,
        alpha: alpha_plane(picture).map(|(plane, stride)| (plane, stride as u32)),
    }
}

/// The motion between the two source frames a clip with `frames: flow`
/// last drew a moment between, kept for the next output frames between
/// the same two (four of them at a quarter speed).
#[derive(Default)]
pub(crate) struct Flow {
    /// When the two frames start.
    pair: Option<(Time, Time)>,
    motion: Motion,
    moment: Moment,
}

impl Flow {
    /// Draws the moment `weights` describes between `first`, which starts
    /// at `at`, and `second`, which starts at `next`, into `out`.
    fn between(
        &mut self,
        (at, first): (Time, &Yuv420<'_>),
        (next, second): (Time, &Yuv420<'_>),
        weights: (u32, u32),
        out: &mut Picture,
    ) {
        if self.pair != Some((at, next)) {
            self.motion.estimate(first, second);
            self.pair = Some((at, next));
        }
        flow::between(first, second, &self.motion, weights, &mut self.moment, out);
    }
}

/// Mixes the picture of an output frame covering `from..to` of the
/// source `reader` reads into `out`, reading forwards or, for a clip
/// played backwards, backwards; with `flow`, a moment between two source
/// frames follows the motion between them. `false` when it is a single
/// source frame as it is: the one on screen at `from`, for the caller to
/// show itself.
pub(crate) fn blend(
    reader: &mut VideoReader,
    backward: bool,
    (from, to): (Time, Time),
    mix: &mut Mix,
    flow: Option<&mut Flow>,
    out: &mut Picture,
) -> Result<bool> {
    let mut moments = moments(from, to, reader.frame_duration());
    // In the order the reader goes.
    if backward {
        moments.reverse();
    }
    let alone = moments.len() == 1;
    let mut started = false;
    for (time, share) in moments {
        let Around { at, frame, next } = match backward {
            true => reader.frames_around_backward(time)?,
            false => reader.frames_around(time)?,
        };
        let toward = toward_next(time, at, next.map(|(at, _)| at), share);
        if alone {
            // Slow motion: two frames, or one as it is.
            let Some((next_at, next)) = next.filter(|_| toward > 0) else {
                return Ok(false);
            };
            let weights = (share - toward, toward);
            match flow {
                Some(flow) => {
                    flow.between((at, &view(frame)), (next_at, &view(next)), weights, out)
                }
                None => mix_pair(&view(frame), &view(next), weights, out),
            }
            return Ok(true);
        }
        if !started {
            mix.start(frame.width(), frame.height(), alpha_plane(frame).is_some());
            started = true;
        }
        mix.add(&view(frame), share - toward);
        if let Some((_, next)) = next {
            mix.add(&view(next), toward);
        }
    }
    mix.finish(out);
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Time = Time(23_520_000); // 1/30 s

    #[test]
    fn slow_motion_looks_at_one_moment_and_fast_motion_at_the_frames_it_spans() {
        let from = Time(1_000_000_000);
        // A quarter of a frame, or one frame: one moment, all of the weight.
        assert_eq!(
            moments(from, from + Time(FRAME.0 / 4), FRAME),
            [(from, WHOLE)]
        );
        assert_eq!(moments(from, from + FRAME, FRAME), [(from, WHOLE)]);
        // Nothing at all (a freeze frame): still one.
        assert_eq!(moments(from, from, FRAME), [(from, WHOLE)]);
        // 24 fps footage on a 30 fps timeline: 0.8 frames, one moment; 30
        // on 24: 1.25 frames, still one.
        let source_24 = Time(29_400_000);
        assert_eq!(moments(from, from + FRAME, source_24).len(), 1);
        assert_eq!(moments(from, from + source_24, FRAME).len(), 1);
        // Twice as fast, or 60 fps footage at 30: two frames, half each.
        assert_eq!(
            moments(from, from + Time(2 * FRAME.0), FRAME),
            [(from, 2048), (from + FRAME, 2048)]
        );
        // Three: shares that add up to the whole.
        let three = moments(from, from + Time(3 * FRAME.0), FRAME);
        assert_eq!(
            three,
            [
                (from, 1365),
                (from + FRAME, 1365),
                (from + Time(2 * FRAME.0), 1366)
            ]
        );
        // From 1.5 frames on, two moments.
        assert_eq!(moments(from, from + Time(FRAME.0 * 3 / 2), FRAME).len(), 2);
        assert_eq!(
            moments(from, from + Time(FRAME.0 * 3 / 2 - 1), FRAME).len(),
            1
        );
        // At speed 10 no more than 8, spread over the whole stretch.
        let ten = moments(from, from + Time(10 * FRAME.0), FRAME);
        assert_eq!(ten.len(), 8);
        assert_eq!(ten[4].0, from + Time(5 * FRAME.0));
        assert!(ten.iter().all(|(_, share)| *share == WHOLE / 8));
    }

    #[test]
    fn the_frame_after_gets_the_share_of_how_far_the_moment_is_from_the_one_on_screen() {
        let at = Time(FRAME.0 * 10);
        let next = Some(at + FRAME);
        let quarter = Time(FRAME.0 / 4);
        // On the frame, or within rounding of it: that frame alone.
        assert_eq!(toward_next(at, at, next, WHOLE), 0);
        assert_eq!(toward_next(at + Time(999), at, next, WHOLE), 0);
        // Before it (the first frame of a stream): that frame alone.
        assert_eq!(toward_next(at - quarter, at, next, WHOLE), 0);
        // A quarter, half and three quarters of the way.
        assert_eq!(toward_next(at + quarter, at, next, WHOLE), 1024);
        assert_eq!(toward_next(at + Time(2 * quarter.0), at, next, WHOLE), 2048);
        assert_eq!(toward_next(at + Time(3 * quarter.0), at, next, 2048), 1536);
        // 24 fps frames from a 30 fps timeline: 0.8 of the way, rounded.
        let (at24, next24) = (Time(0), Some(Time(29_400_000)));
        assert_eq!(toward_next(FRAME, at24, next24, WHOLE), 3277);
        // No frame after the last one.
        assert_eq!(toward_next(at + quarter, at, None, WHOLE), 0);
    }

    /// Draws `frames` of the timeline in order with one compositor.
    fn draw_run(
        timeline: &dukcut_core::Timeline,
        frames: std::ops::Range<i64>,
    ) -> Vec<[Vec<u8>; 3]> {
        let mut compositor = crate::compose::Compositor::new(timeline);
        let mut canvas = crate::stills::Canvas::for_timeline(timeline, None);
        frames
            .map(|frame| {
                canvas.draw(&mut compositor, frame).unwrap();
                canvas.planes.clone()
            })
            .collect()
    }

    #[test]
    fn a_blended_or_flowed_picture_is_the_same_whatever_was_drawn_before_it() {
        let dir = std::env::temp_dir().join(format!("dukcut-blend-order-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fps = dukcut_core::FrameRate::new(30, 1);
        // A pattern that moves on every frame, with a keyframe every 7.
        let options = dukcut_media::EncodeOptions {
            preset: Some("ultrafast".into()),
            crf: Some(10),
            keyframe_interval: Some(7),
            ..Default::default()
        };
        let mut writer =
            dukcut_media::Writer::create(dir.join("a.mp4"), 64, 36, fps, None, &options).unwrap();
        for n in 0..120u32 {
            writer
                .write_video(|[y, u, v], _| {
                    for (i, value) in y.iter_mut().enumerate() {
                        let (col, row) = (i as u32 % 64, i as u32 / 64);
                        *value = ((col * 3 + row * 2 + n * 11) % 220 + 16) as u8;
                    }
                    for (i, value) in u.iter_mut().enumerate() {
                        *value = ((i as u32 + n * 5) % 200 + 28) as u8;
                    }
                    v.fill(128);
                    Ok(())
                })
                .unwrap();
        }
        writer.finish().unwrap();
        for frames in ["blend", "flow"] {
            let project = dir.join(format!("{frames}.json"));
            std::fs::write(
                &project,
                r#"{"version": 1, "output": {"width": 64, "height": 36, "fps": 30},
                    "assets": {"a": {"path": "a.mp4"}},
                    "tracks": [{"id": "v", "kind": "video", "clips": [
                        {"id": "slow", "asset": "a", "start": 0, "in": 0.11, "duration": 1, "speed": 0.3, "frames": "blend"},
                        {"id": "back", "asset": "a", "start": 1, "in": 0.5, "duration": 1, "speed": -0.4, "frames": "blend",
                         "transition": {"kind": "dissolve", "duration": 0.4}},
                        {"id": "fast", "asset": "a", "start": 2, "in": 0.2, "duration": 0.5, "speed": 2.5, "frames": "blend"},
                        {"id": "rewind", "asset": "a", "start": 2.5, "in": 0.1, "duration": 0.5, "speed": -3, "frames": "blend"},
                        {"id": "ramp", "asset": "a", "start": 3, "in": 0.3, "duration": 1, "frames": "blend",
                         "speed": [{"t": 0, "v": 0.2}, {"t": 1, "v": 2}]}]}]}"#
                    .replace("blend", frames),
            )
            .unwrap();
            let timeline = crate::load(&project).unwrap();
            assert_eq!(timeline.frames, 120);
            let all = draw_run(&timeline, 0..120);
            // Some pictures are mixes: they differ from both frames around them.
            assert_ne!(all[1], all[0]);
            // Each frame drawn alone, and runs that start anywhere, as pieces
            // and ranges do.
            for frame in 0..120 {
                assert!(
                    draw_run(&timeline, frame..frame + 1)[0] == all[frame as usize],
                    "{frames}: frame {frame} drawn alone"
                );
            }
            for start in [5, 29, 31, 44, 61, 77, 88, 100] {
                let run = draw_run(&timeline, start..120);
                assert!(
                    run[..] == all[start as usize..],
                    "{frames}: frames drawn from {start} on"
                );
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
