//! The gains of a track's clips worked out sample by sample, for a track
//! whose sound crosses over or splits apart from its picture, or whose
//! fades have a curve: a crossfade can then be shorter than a frame and
//! start anywhere inside one. Every other track is mixed frame by frame
//! as it always was (see [`super::mixer`]).

use dukcut_core::project::{FadeCurve, Transition};
use dukcut_core::timeline::{AudioCut, crossfade_curve};
use dukcut_core::{FrameRate, Track};

/// One fade in or out over the samples `from..to` of the timeline.
#[derive(Clone, Copy, Debug)]
struct Ramp {
    from: i64,
    to: i64,
    curve: FadeCurve,
    rising: bool,
}

impl Ramp {
    /// The gain at sample `at`: silent before a fade in, full after it,
    /// and the other way round for a fade out. A ramp of no length cuts.
    fn gain(&self, at: i64) -> f64 {
        if self.to <= self.from {
            return f64::from(u8::from((at >= self.from) == self.rising));
        }
        // Mid-sample, so that the two sides of a crossfade mirror each other.
        let x = ((at - self.from) as f64 + 0.5) / (self.to - self.from) as f64;
        match self.rising {
            true => self.curve.rise(x),
            false => self.curve.fall(x),
        }
    }
}

/// The gains of one clip's sound apart from its `gain_db`: how it comes in
/// and goes out.
#[derive(Clone, Debug, Default)]
pub(super) struct Ramps(Vec<Ramp>);

impl Ramps {
    /// Applies the gains to `heard`, interleaved stereo whose first sample
    /// is sample `first` of the timeline.
    pub(super) fn apply(&self, heard: &mut [f32], first: i64) {
        if self.0.is_empty() {
            return;
        }
        for (n, pair) in heard.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let at = first + n as i64;
            let gain = self.0.iter().map(|ramp| ramp.gain(at)).product::<f64>() as f32;
            pair[0] *= gain;
            pair[1] *= gain;
        }
    }
}

/// The clips of `track` heard during the `samples` from the start of
/// `frame`, with how each comes in and goes out; `cuts` are the track's
/// [`Track::audio_cuts`]. A clip's sound starts where its crossing in
/// starts (its transition's, or its own start) and ends where the crossing
/// out of it ends.
pub(super) fn heard<'a>(
    track: &'a Track,
    cuts: &[Option<AudioCut>],
    frame: i64,
    samples: usize,
    fps: FrameRate,
    rate: u32,
) -> Vec<super::mixer::Heard<'a>> {
    let at = |frame: i64| fps.frame_time(frame).sample_index(rate);
    let first = at(frame);
    let last = first + samples as i64;
    // A crossing never reaches past the clip on either side of it.
    let index = track.clips.partition_point(|clip| clip.end_frame <= frame);
    let range = index.saturating_sub(1)..(index + 2).min(track.clips.len());
    let mut heard = Vec::new();
    for n in range {
        let clip = &track.clips[n];
        if !clip.plays_audio() {
            continue;
        }
        let mut ramps = Vec::new();
        let begin = match (&cuts[n], &clip.transition) {
            (Some(cut), _) => {
                ramps.push(crossing(cut, rate, true));
                cut.start.sample_index(rate)
            }
            (None, Some(_)) => {
                let (_, incoming, from, _) = transition(track, n, fps, rate);
                ramps.push(incoming);
                from
            }
            (None, None) => {
                if let Some(curve) = clip.audio.curve
                    && clip.fade_in > 0
                {
                    ramps.push(Ramp {
                        from: at(clip.start_frame),
                        to: at(clip.start_frame + clip.fade_in),
                        curve,
                        rising: true,
                    });
                }
                at(clip.start_frame)
            }
        };
        let next = track.clips.get(n + 1);
        let end = match (
            cuts.get(n + 1).copied().flatten(),
            next.and_then(|next| next.transition.as_ref()),
        ) {
            (Some(cut), _) => {
                ramps.push(crossing(&cut, rate, false));
                cut.end.sample_index(rate)
            }
            (None, Some(_)) => {
                let (outgoing, _, _, to) = transition(track, n + 1, fps, rate);
                ramps.push(outgoing);
                to
            }
            (None, None) => {
                if let Some(curve) = clip.audio.curve
                    && clip.fade_out > 0
                {
                    ramps.push(Ramp {
                        from: at(clip.end_frame - clip.fade_out),
                        to: at(clip.end_frame),
                        curve,
                        rising: false,
                    });
                }
                at(clip.end_frame)
            }
        };
        if begin < last && first < end {
            heard.push(((n, clip), [1.0, 1.0], Some(Ramps(ramps))));
        }
    }
    heard
}

/// The incoming (`rising`) or outgoing side of `cut`.
fn crossing(cut: &AudioCut, rate: u32, rising: bool) -> Ramp {
    Ramp {
        from: cut.start.sample_index(rate),
        to: cut.end.sample_index(rate),
        curve: cut.curve,
        rising,
    }
}

/// The outgoing and incoming sides of the transition into clip `n` of
/// `track`, and the samples it starts and ends at. A dip goes out over its
/// first half and in over its second, through silence.
fn transition(track: &Track, n: usize, fps: FrameRate, rate: u32) -> (Ramp, Ramp, i64, i64) {
    let (outgoing, incoming) = (&track.clips[n - 1], &track.clips[n]);
    let entering = incoming
        .transition
        .as_ref()
        .expect("only asked of a clip that has one");
    let at = |frame: i64| fps.frame_time(frame).sample_index(rate);
    let (from, to) = (
        at(incoming.start_frame - entering.before),
        at(incoming.start_frame + entering.after),
    );
    let side = |from: i64, to: i64, curve: FadeCurve, rising: bool| Ramp {
        from,
        to,
        curve,
        rising,
    };
    match &entering.style {
        Transition::Dip { .. } => {
            let curve = incoming.audio.curve.unwrap_or(FadeCurve::Linear);
            let middle = (from + to) / 2;
            (
                side(from, middle, curve, false),
                side(middle, to, curve, true),
                from,
                to,
            )
        }
        _ => {
            let curve =
                (incoming.audio.curve).unwrap_or_else(|| crossfade_curve(outgoing, incoming));
            (
                side(from, to, curve, false),
                side(from, to, curve, true),
                from,
                to,
            )
        }
    }
}
