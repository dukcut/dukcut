//! What the sound is like: stretched past what keeping its pitch allows,
//! and the mix a render makes, clipped, silent, too quiet or loud, with
//! clicks at its edges and tracks over each other.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use anyhow::Result;
use dukcut_core::Timeline;
use dukcut_core::project::{CheckRule, Pitch};

use super::limits::{LOUD_LUFS, MIN_SILENCE_SECONDS, QUIET_LUFS, SILENCE_RMS};
use super::{CheckOptions, Finding, Loudness, edges, levels};
use crate::dynamics::LoudnessMeter;
use crate::mix::Master;

/// Keeping the pitch far from the source's own pace cuts the sound into
/// audibly repeated or skipped pieces.
pub(super) fn stretched_audio(
    timeline: &Timeline,
    frames: &Range<i64>,
    findings: &mut Vec<Finding>,
) {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for track in &timeline.tracks {
        for clip in track
            .clips
            .iter()
            .filter(|clip| frames.start < clip.end_frame && clip.start_frame < frames.end)
            .filter(|clip| clip.plays_audio() && clip.pitch == Pitch::Keep)
            // Backwards or forwards, what matters is how fast.
            .filter(|clip| {
                let speeds = clip.speed.values();
                speeds
                    .iter()
                    .any(|speed| !(0.5..=2.0).contains(&speed.abs()))
            })
        {
            findings.push(Finding::new(
            CheckRule::StretchedAudio,
            seconds(clip.start_frame),
            seconds(clip.end_frame),
            format!(
                "clip {} plays its sound at speed {} with its pitch kept, which can sound choppy or echoing",
                clip.id,
                match clip.speed.fixed() {
                    Some(speed) => speed.to_string(),
                    None => {
                        let speeds = clip.speed.values();
                        format!(
                            "{} to {}",
                            speeds.iter().copied().fold(f64::INFINITY, f64::min),
                            speeds.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                        )
                    }
                }
            ),
            "keep the speed between 0.5 and 2 (-0.5 and -2 backwards), set pitch to shift, or mute the clip",
        ).about(&clip.id, &track.id));
        }
    }
}

/// Mixes the timeline's sound as a render does and looks at it.
pub(super) fn listen(
    timeline: &Timeline,
    options: &CheckOptions,
    frames: &Range<i64>,
    whole: bool,
    findings: &mut Vec<Finding>,
) -> Result<Loudness> {
    // The same mix a render makes, so clipping the limiter removes is
    // not reported.
    let mut mixer = Master::new(timeline)?;
    let per_track = options.wants_any(&[CheckRule::MusicOverVoice, CheckRule::MonoSide]);
    if per_track {
        mixer.record_tracks();
    }
    let edges = match options.wants(CheckRule::AbruptAudio) {
        true => edges::hard_edges(timeline, frames),
        false => Vec::new(),
    };
    let edge_frames: BTreeSet<i64> = edges.iter().map(|edge| edge.frame).collect();
    let heard = hear(timeline, &mut mixer, frames, &edge_frames)?;

    clipping(timeline, &heard.clipped, findings);
    silences(timeline, &heard.silent, findings);
    if whole && timeline.loudness.is_none() && options.wants(CheckRule::Loudness) {
        loudness(timeline, &heard.loudness, findings);
    }
    for edge in &edges {
        let (Some(before), Some(after)) =
            (heard.tails.get(&edge.frame), heard.heads.get(&edge.frame))
        else {
            continue;
        };
        findings.extend(edges::abrupt(edge, before, after, timeline.fps));
    }
    if per_track {
        let energy = mixer.track_energy();
        if options.wants(CheckRule::MusicOverVoice) {
            levels::over_voice(timeline, frames, &energy, findings);
        }
        if options.wants(CheckRule::MonoSide) {
            levels::one_sided(timeline, frames, &energy, findings);
        }
    }
    Ok(heard.loudness)
}

/// What one pass of the mix over the frames checked tells.
struct Heard {
    loudness: Loudness,
    /// Stretches over full scale, with the loudest peak in each.
    clipped: Vec<(Range<i64>, f32)>,
    /// Stretches quieter than `SILENCE_RMS`, however short.
    silent: Vec<Range<i64>>,
    /// The last 10 ms before each edge frame, and the first 10 ms at it.
    tails: BTreeMap<i64, Vec<f32>>,
    heads: BTreeMap<i64, Vec<f32>>,
}

/// Mixes `frames` in order, keeping the sound around `edge_frames`.
fn hear(
    timeline: &Timeline,
    mixer: &mut Master,
    frames: &Range<i64>,
    edge_frames: &BTreeSet<i64>,
) -> Result<Heard> {
    let window = (timeline.sample_rate / 100).max(1) as usize * 2;
    let mut tails: BTreeMap<i64, Vec<f32>> = BTreeMap::new();
    let mut heads: BTreeMap<i64, Vec<f32>> = BTreeMap::new();
    let mut meter = LoudnessMeter::new(timeline.sample_rate);
    let mut loudest = 0f32;
    let mut clipped: Vec<(Range<i64>, f32)> = Vec::new();
    let mut silent: Vec<Range<i64>> = Vec::new();
    for frame in frames.clone() {
        let samples = mixer.mix(frame)?;
        if edge_frames.contains(&(frame + 1)) {
            tails.insert(
                frame + 1,
                samples[samples.len().saturating_sub(window)..].to_vec(),
            );
        }
        if edge_frames.contains(&frame) {
            heads.insert(frame, samples[..window.min(samples.len())].to_vec());
        }
        meter.push(samples);
        loudest = samples.iter().fold(loudest, |peak, s| peak.max(s.abs()));
        let rms = (samples.iter().map(|sample| sample * sample).sum::<f32>()
            / samples.len().max(1) as f32)
            .sqrt();
        let peak = mixer.peak;
        if peak > 1.0 {
            match clipped.last_mut() {
                Some((range, loudest)) if range.end == frame => {
                    (range.end, *loudest) = (frame + 1, loudest.max(peak))
                }
                _ => clipped.push((frame..frame + 1, peak)),
            }
        }
        if rms < SILENCE_RMS {
            match silent.last_mut() {
                Some(range) if range.end == frame => range.end = frame + 1,
                _ => silent.push(frame..frame + 1),
            }
        }
    }
    let loudness = Loudness {
        integrated: meter.integrated(),
        // Digital silence reads -120 rather than minus infinity.
        peak_db: (20.0 * (loudest as f64).log10()).max(-120.0),
        before_normalization: mixer.measured,
    };
    Ok(Heard {
        loudness,
        clipped,
        silent,
        tails,
        heads,
    })
}

fn clipping(timeline: &Timeline, clipped: &[(Range<i64>, f32)], findings: &mut Vec<Finding>) {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for (range, peak) in clipped {
        let over = 20.0 * peak.log10();
        findings.push(Finding::new(
            CheckRule::Clipping,
            seconds(range.start),
            seconds(range.end),
            format!("the mixed audio exceeds full scale by {over:.1} dB and will distort"),
            format!(
                "lower gain_db on the clips playing here by at least {:.1}, or set output.limiter",
                (over * 10.0).ceil() / 10.0
            ),
        ));
    }
}

/// Silences long enough not to be pauses.
fn silences(timeline: &Timeline, silent: &[Range<i64>], findings: &mut Vec<Finding>) {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for range in silent
        .iter()
        .filter(|range| seconds(range.end) - seconds(range.start) >= MIN_SILENCE_SECONDS)
    {
        findings.push(Finding::new(
            CheckRule::Silence,
            seconds(range.start),
            seconds(range.end),
            format!(
                "no sound for {:.1}s",
                seconds(range.end) - seconds(range.start)
            ),
            "intended? otherwise add audio here or cut the range",
        ));
    }
}

/// A whole mix with no loudness target that is quieter or louder than
/// videos usually are.
fn loudness(timeline: &Timeline, measured: &Loudness, findings: &mut Vec<Finding>) {
    let Some(lufs) = measured.integrated else {
        return;
    };
    let how = match lufs {
        lufs if lufs < QUIET_LUFS => "quiet",
        lufs if lufs > LOUD_LUFS => "loud",
        _ => "",
    };
    if !how.is_empty() {
        findings.push(Finding::new(
            CheckRule::Loudness,
            0.0,
            timeline.fps.frame_time(timeline.frames).as_secs_f64(),
            format!(
                "the mix is {lufs:.1} LUFS, too {how} next to other videos (between {QUIET_LUFS} and {LOUD_LUFS} is usual)"
            ),
            "bring it to a target: {\"op\":\"set_output\",\"fields\":{\"loudness\":-14}}",
        ));
    }
}
