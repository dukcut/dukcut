//! How loud each track is beside the others: music over a voice, sound
//! on one side only.

use std::collections::BTreeMap;
use std::ops::Range;

use dukcut_core::project::{Channels, CheckRule};
use dukcut_core::words::spoken;
use dukcut_core::{Source, Timeline};

use super::Finding;
use super::limits::{MONO_SIDE_DB, VOICE_OVER_DB};
use crate::mix::TrackEnergy;

/// Level in dBFS of tracks over frames, from their energy.
fn level(energy: &BTreeMap<i64, Vec<TrackEnergy>>, track: usize, frames: Range<i64>) -> [f64; 2] {
    let (mut squares, mut samples) = ([0f64; 2], 0usize);
    for (_, each) in energy.range(frames) {
        if let Some(found) = each.get(track) {
            squares[0] += found.squares[0];
            squares[1] += found.squares[1];
            samples += found.samples;
        }
    }
    squares.map(|sum| 10.0 * (sum / samples.max(1) as f64).max(1e-12).log10())
}

fn both(levels: [f64; 2]) -> f64 {
    10.0 * ((10f64.powf(levels[0] / 10.0) + 10f64.powf(levels[1] / 10.0)) / 2.0).log10()
}

/// Other tracks nearly as loud as the voice while words are said.
pub(super) fn over_voice(
    timeline: &Timeline,
    frames: &Range<i64>,
    energy: &BTreeMap<i64, Vec<TrackEnergy>>,
    findings: &mut Vec<Finding>,
) {
    let fps = timeline.fps;
    let frame_of = |seconds: f64| dukcut_core::Time::from_secs_f64(seconds).round_to_frame(fps);
    let seconds = |frame: i64| fps.frame_time(frame).as_secs_f64();
    for (&voice, spans) in &speech(timeline) {
        for (other, track) in timeline.tracks.iter().enumerate() {
            if other == voice
                || track
                    .duck
                    .as_ref()
                    .is_some_and(|duck| duck.under.contains(&voice))
            {
                continue;
            }
            // Runs of speech with too little between voice and this track.
            let mut runs: Vec<(f64, f64, f64)> = Vec::new();
            for &(from, to) in spans.iter().filter(|(from, to)| to - from >= 1.0) {
                let range = frame_of(from).max(frames.start)..frame_of(to).min(frames.end);
                if range.end - range.start < fps.as_f64() as i64 {
                    continue;
                }
                let (voiced, under) = (
                    both(level(energy, voice, range.clone())),
                    both(level(energy, other, range.clone())),
                );
                if under < -50.0 || voiced - under >= VOICE_OVER_DB {
                    continue;
                }
                let (a, b) = (seconds(range.start), seconds(range.end));
                match runs.last_mut() {
                    Some(last) if a - last.1 <= 2.0 => {
                        last.1 = b;
                        last.2 = last.2.min(voiced - under);
                    }
                    _ => runs.push((a, b, voiced - under)),
                }
            }
            let voice_id = &timeline.tracks[voice].id;
            for (a, b, margin) in runs {
                let hint = match &track.duck {
                    Some(_) => format!(
                        "add {voice_id} to the duck.under of track {}, or lower its clips' gain_db by {:.0}",
                        track.id,
                        (VOICE_OVER_DB - margin).ceil()
                    ),
                    None => format!(
                        "duck it under the voice: {{\"op\":\"set_track\",\"track\":\"{}\",\"fields\":{{\"duck\":{{\"under\":[\"{voice_id}\"]}}}}}}, or lower its clips' gain_db by {:.0}",
                        track.id,
                        (VOICE_OVER_DB - margin).ceil()
                    ),
                };
                findings.push(
                    Finding::new(
                        CheckRule::MusicOverVoice,
                        a,
                        b,
                        format!(
                            "track {} is only {margin:.1} dB under the speech on track {voice_id} (about {VOICE_OVER_DB:.0} dB keeps words clear)",
                            track.id
                        ),
                        hint,
                    )
                    .on_track(&track.id),
                );
            }
        }
    }
}

/// Stretches of speech by the project track that carries them.
fn speech(timeline: &Timeline) -> BTreeMap<usize, Vec<(f64, f64)>> {
    let (words, _) = spoken(timeline);
    let mut speech: BTreeMap<usize, Vec<(f64, f64)>> = BTreeMap::new();
    for word in &words {
        let outer = word.via.first().unwrap_or(&word.clip);
        let Some(track) = timeline
            .tracks
            .iter()
            .position(|track| track.clips.iter().any(|clip| clip.id == *outer))
        else {
            continue;
        };
        let spans = speech.entry(track).or_default();
        match spans.last_mut() {
            Some(last) if word.start - last.1 <= 0.5 => last.1 = last.1.max(word.end),
            _ => spans.push((word.start, word.end)),
        }
    }
    speech
}

/// Clips that play sound on one side only.
pub(super) fn one_sided(
    timeline: &Timeline,
    frames: &Range<i64>,
    energy: &BTreeMap<i64, Vec<TrackEnergy>>,
    findings: &mut Vec<Finding>,
) {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for (t, track) in timeline.tracks.iter().enumerate() {
        for (index, clip) in track.clips.iter().enumerate() {
            let Source::Media(media) = &clip.source else {
                continue;
            };
            if !media.audio
                || clip.audio.channels != Channels::Stereo
                || clip.audio.pan.values().iter().any(|&pan| pan != 0.0)
            {
                continue;
            }
            // Its own frames, without the transitions it shares.
            let start = clip.start_frame
                + clip
                    .transition
                    .as_ref()
                    .map_or(0, |entering| entering.after);
            let end = clip.end_frame
                - track
                    .clips
                    .get(index + 1)
                    .and_then(|next| next.transition.as_ref())
                    .map_or(0, |entering| entering.before);
            let range = start.max(frames.start)..end.min(frames.end);
            if range.end - range.start < 2 {
                continue;
            }
            let [left, right] = level(energy, t, range);
            let (loud, quiet) = (left.max(right), left.min(right));
            if loud < -50.0 || loud - quiet < MONO_SIDE_DB {
                continue;
            }
            let side = match left > right {
                true => "left",
                false => "right",
            };
            let other = match left > right {
                true => "right",
                false => "left",
            };
            let hint = match clip.audio.chain().is_empty() {
                true => format!(
                    "play that channel on both sides: {{\"op\":\"set\",\"clip\":\"{}\",\"fields\":{{\"audio\":{{\"channels\":\"{side}\"}}}}}}",
                    clip.id
                ),
                false => format!("set audio.channels of clip {} to \"{side}\"", clip.id),
            };
            findings.push(
                Finding::new(
                    CheckRule::MonoSide,
                    seconds(clip.start_frame),
                    seconds(clip.end_frame),
                    format!(
                        "clip {} has sound on its {side} channel only ({other} is {:.0} dB lower): it plays from one side",
                        clip.id,
                        loud - quiet
                    ),
                    hint,
                )
                .about(&clip.id, &track.id),
            );
        }
    }
}
