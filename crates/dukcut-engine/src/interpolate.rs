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
//!
//! With motion blur of footage, a picture is smeared along the motion
//! between the source frame it shows and the next one
//! ([`dukcut_render::flow::smear`]), as far as a shutter open for its
//! share of the source the output frame covers would show it move: at
//! a quarter speed a quarter as far as at speed 1, at speed 4 four times.
//! The last frame of a source goes by the motion from the frame before
//! it. In slow motion a mix of two frames is the mix of the two smeared
//! along their own motion; with `flow` the moment drawn between them is
//! smeared along the motion found for that moment, from the same estimate.
//! An average of several frames (faster than 1.5 with `blend` or `flow`)
//! already averages the motion over the whole stretch, and is left as it
//! is.

use anyhow::Result;
use dukcut_core::Time;
use dukcut_media::{Around, VideoReader, alpha_plane};
use dukcut_render::Yuv420;
use dukcut_render::cpu::{Mix, mix_pair};
use dukcut_render::flow::{self, Along, Moment, Motion};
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
    /// The motion from `first`, which starts at `at`, to `second`, which
    /// starts at `next`: found again only for another two frames.
    fn motion(
        &mut self,
        (at, first): (Time, &Yuv420<'_>),
        (next, second): (Time, &Yuv420<'_>),
    ) -> &Motion {
        if self.pair != Some((at, next)) {
            self.motion.estimate(first, second);
            self.pair = Some((at, next));
        }
        &self.motion
    }

    /// Draws the moment `weights` describes between `first`, which starts
    /// at `at`, and `second`, which starts at `next`, into `out`.
    fn between(
        &mut self,
        first: (Time, &Yuv420<'_>),
        second: (Time, &Yuv420<'_>),
        weights: (u32, u32),
        out: &mut Picture,
    ) {
        self.motion(first, second);
        flow::between(
            first.1,
            second.1,
            &self.motion,
            weights,
            &mut self.moment,
            out,
        );
    }
}

/// How a clip's pictures are made from its source frames, and the buffers
/// to make them with.
pub(crate) struct Making<'m> {
    /// Source frames being averaged.
    pub mix: &'m mut Mix,
    /// The motion between source frames kept for the clip, when it follows
    /// it (`frames: flow`) or blurs it.
    pub flow: Option<&'m mut Flow>,
    /// Whether a moment between two frames follows their motion.
    pub follow: bool,
    /// The shutter of its motion blur of footage, in 256ths of the time an
    /// output frame lasts; 0 for none.
    pub shutter: u32,
    /// Smeared pictures.
    pub smeared: &'m mut [Picture; 2],
}

/// How much of the time from a source frame at `at` to the next at `next`
/// a shutter open for `shutter` 256ths of an output frame that covers
/// `from..to` of the source spans, in 256ths.
fn exposure(shutter: u32, (from, to): (Time, Time), (at, next): (Time, Time)) -> u32 {
    let (span, gap) = ((to - from).0.max(0) as i128, (next - at).0 as i128);
    if gap <= 0 {
        return 0;
    }
    ((2 * shutter as i128 * span + gap) / (2 * gap)).min(u32::MAX as i128) as u32
}

/// Which picture of two source frames is smeared.
#[derive(Clone, Copy)]
enum Which {
    First,
    Second,
    /// The moment last drawn between them.
    Moment,
}

/// Smears `picture`, the one `which` says of `first` and `second`, by
/// `length` (see [`flow::smear`]) into `out`, with the motion between them
/// from `flow`; `false` when there is nothing to follow.
fn smear(
    flow: &mut Flow,
    picture: &Yuv420<'_>,
    first: (Time, &Yuv420<'_>),
    second: (Time, &Yuv420<'_>),
    which: Which,
    length: u32,
    out: &mut Picture,
) -> bool {
    if length == 0 {
        return false;
    }
    flow.motion(first, second);
    let along = match which {
        Which::First => Along::First,
        Which::Second => Along::Second,
        Which::Moment => Along::Moment(&flow.moment),
    };
    flow::smear(
        picture,
        (first.1, second.1),
        &flow.motion,
        along,
        length,
        out,
    )
}

/// The source frame on screen at `time`, smeared along its motion to the
/// next frame (or from the one before, for the last frame) by a shutter
/// open for `making.shutter` of an output frame covering `span` of the
/// source, into `out`, reading forwards or, for a clip played backwards,
/// backwards. `false` when it is to be shown as it is: no motion blur of
/// footage, nothing covered, or no motion to follow.
pub(crate) fn smeared(
    reader: &mut VideoReader,
    backward: bool,
    time: Time,
    span: (Time, Time),
    making: &mut Making<'_>,
    out: &mut Picture,
) -> Result<bool> {
    let shutter = making.shutter;
    let Some(flow) = making.flow.as_deref_mut().filter(|_| shutter > 0) else {
        return Ok(false);
    };
    let found = match backward {
        true => reader.frames_around_backward(time)?,
        false => reader.frames_around(time)?,
    };
    let at = found.at;
    if let Some((next_at, next)) = found.next {
        let length = exposure(shutter, span, (at, next_at));
        let (frame, next) = (view(found.frame), view(next));
        return Ok(smear(
            flow,
            &frame,
            (at, &frame),
            (next_at, &next),
            Which::First,
            length,
            out,
        ));
    }
    // The last frame: the motion from the one before.
    let half = Time(reader.frame_duration().0 / 2);
    if at.0 < half.0 {
        return Ok(false);
    }
    let before = match backward {
        true => reader.frames_around_backward(at - half)?,
        false => reader.frames_around(at - half)?,
    };
    let Some((then, frame)) = before
        .next
        .filter(|(then, _)| (*then - at).0.abs() <= TOLERANCE.0)
    else {
        return Ok(false);
    };
    let length = exposure(shutter, span, (before.at, then));
    let (previous, frame) = (view(before.frame), view(frame));
    Ok(smear(
        flow,
        &frame,
        (before.at, &previous),
        (then, &frame),
        Which::Second,
        length,
        out,
    ))
}

/// Mixes the picture of an output frame covering `from..to` of the
/// source `reader` reads into `out`, reading forwards or, for a clip
/// played backwards, backwards; with `making.follow`, a moment between two
/// source frames follows the motion between them, and with a shutter, the
/// two frames or the moment between them are smeared along it. `false`
/// when it is a single source frame as it is: the one on screen at `from`,
/// for the caller to show itself.
pub(crate) fn blend(
    reader: &mut VideoReader,
    backward: bool,
    (from, to): (Time, Time),
    making: &mut Making<'_>,
    out: &mut Picture,
) -> Result<bool> {
    let (follow, shutter) = (making.follow, making.shutter);
    let Making {
        mix, flow, smeared, ..
    } = making;
    let flow = flow.as_deref_mut();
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
            let (first, second) = ((at, &view(frame)), (next_at, &view(next)));
            let length = exposure(shutter, (from, to), (at, next_at));
            match flow {
                Some(flow) if follow => {
                    flow.between(first, second, weights, out);
                    let [smeared, _] = smeared;
                    if smear(
                        flow,
                        &out.layer(),
                        first,
                        second,
                        Which::Moment,
                        length,
                        smeared,
                    ) {
                        std::mem::swap(out, smeared);
                    }
                }
                Some(flow) if length > 0 => {
                    // Each frame along its own motion, then mixed.
                    let [a, b] = smeared;
                    let in_a = smear(flow, first.1, first, second, Which::First, length, a);
                    let in_b = smear(flow, second.1, first, second, Which::Second, length, b);
                    let (a, b) = (a.layer(), b.layer());
                    let a = if in_a { &a } else { first.1 };
                    let b = if in_b { &b } else { second.1 };
                    mix_pair(a, b, weights, out);
                }
                _ => mix_pair(first.1, second.1, weights, out),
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
