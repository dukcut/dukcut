//! Where a track's sound crosses from one clip to the next apart from its
//! picture: a clip's `audio.crossfade` and `audio.split`, and the track's
//! `audio.crossfade` at its hard cuts. Times are in flicks, not frames, so
//! a crossfade can be shorter than a frame.

use super::{Clip, Track};
use crate::project::FadeCurve;
use crate::{FrameRate, Time};

/// The shortest crossfade the track's `audio.crossfade` makes where the
/// clips' spare source would shorten it: below this it is left out.
const SHORTEST: f64 = 0.001;

/// How the sound crosses into one clip from the clip before it, apart from
/// the picture. The outgoing sound is heard until `end`, the incoming one
/// from `start`; between the two, one fades out as the other fades in
/// along `curve`. Both are the same moment for a hard cut of the sound
/// away from the picture's (a split edit without a crossfade).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioCut {
    pub start: Time,
    pub end: Time,
    pub curve: FadeCurve,
}

impl Track {
    /// For each clip, how its sound takes over from the clip before it
    /// where that differs from the picture: `None` where the sound cuts
    /// with the picture or crosses with a transition.
    pub fn audio_cuts(&self, fps: FrameRate) -> Vec<Option<AudioCut>> {
        (0..self.clips.len())
            .map(|index| self.audio_cut(index, fps))
            .collect()
    }

    fn audio_cut(&self, index: usize, fps: FrameRate) -> Option<AudioCut> {
        let clip = &self.clips[index];
        let previous = index
            .checked_sub(1)
            .map(|before| &self.clips[before])
            .filter(|previous| previous.end_frame == clip.start_frame)?;
        let cut = fps.frame_time(clip.start_frame);
        let curve = clip
            .audio
            .curve
            .unwrap_or_else(|| crossfade_curve(previous, clip));
        if clip.audio.crossfade != 0.0 || clip.audio.split != 0.0 {
            let at = cut - Time::from_secs_f64(clip.audio.split);
            let half = Time::from_secs_f64(clip.audio.crossfade / 2.0);
            return Some(AudioCut {
                start: at - half,
                end: at + half,
                curve,
            });
        }
        let wanted = self.audio.crossfade;
        let hard = clip.transition.is_none() && clip.fade_in == 0 && previous.fade_out == 0;
        let plain = !clip.is_sped() && !previous.is_sped();
        if wanted <= 0.0 || !hard || !plain || !clip.plays_audio() || !previous.plays_audio() {
            return None;
        }
        // As long as both clips have the source for it, and each gives at
        // most half of itself to the cut, so that two cuts never meet.
        let (spare_in, _) = clip.spare(fps);
        let (_, spare_out) = previous.spare(fps);
        let length = |clip: &Clip| {
            (fps.frame_time(clip.end_frame) - fps.frame_time(clip.start_frame)).as_secs_f64()
        };
        let half = [
            wanted / 2.0,
            spare_in.unwrap_or(f64::INFINITY),
            spare_out.unwrap_or(f64::INFINITY),
            length(previous) / 2.0,
            length(clip) / 2.0,
        ]
        .into_iter()
        .fold(f64::INFINITY, f64::min);
        (2.0 * half >= SHORTEST).then(|| {
            let half = Time::from_secs_f64(half);
            AudioCut {
                start: cut - half,
                end: cut + half,
                curve,
            }
        })
    }
}

/// The curve of a crossfade from `outgoing` into `incoming` when the
/// incoming clip names none: linear between two parts of one recording,
/// whose sounds add up in phase, so the level neither dips nor bumps;
/// equal power between unrelated sounds, which add up in power.
pub fn crossfade_curve(outgoing: &Clip, incoming: &Clip) -> FadeCurve {
    let path = |clip: &Clip| clip.media().map(|media| media.path.clone());
    match path(outgoing).is_some() && path(outgoing) == path(incoming) {
        true => FadeCurve::Linear,
        false => FadeCurve::EqualPower,
    }
}
