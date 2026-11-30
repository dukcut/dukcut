//! What the sound is like: stretched past what keeping its pitch allows,
//! and the mix a render makes, clipped, silent, too quiet or loud, with
//! clicks at its edges and tracks over each other.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use anyhow::Result;
use dukcut_core::Timeline;
use dukcut_core::project::{CheckRule, Pitch};

use super::limits::{LOUD_LUFS, MIN_SILENCE_SECONDS, QUIET_LUFS, SILENCE_RMS};
use super::memo::{Measure, Memo};
use super::{CheckOptions, Finding, Loudness, edges, levels};
use crate::dynamics::LoudnessMeter;
use crate::mix::{self, MOST_PUSH_DB, Master, Normalization};

/// A visualizer whose sound has nothing in it for the whole of its clip
/// draws nothing that moves: it names the wrong track or clip, or sits
/// where nothing is heard.
pub(super) fn silent_visualizers(
    timeline: &Timeline,
    frames: &Range<i64>,
    findings: &mut Vec<Finding>,
) -> anyhow::Result<()> {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for track in &timeline.tracks {
        for clip in track
            .clips
            .iter()
            .filter(|clip| frames.start < clip.end_frame && clip.start_frame < frames.end)
        {
            let dukcut_core::Source::Visualizer(visualizer) = &clip.source else {
                continue;
            };
            let (before, after) = visualizer.look.hears_around().unwrap_or((0.0, 0.0));
            let around = |s: f64| (s * timeline.fps.as_f64()).ceil() as i64;
            let hears = clip.start_frame - around(before)..clip.end_frame + around(after);
            let hearing = crate::listen::Hearing::of(timeline, visualizer.hears)?;
            if hearing.plays_during(&hears) {
                continue;
            }
            let whose = match visualizer.hears {
                dukcut_core::Hears::Mix => "the mix".to_string(),
                dukcut_core::Hears::Track(index) => format!("track {}", timeline.tracks[index].id),
                dukcut_core::Hears::Clip(t, c) => {
                    format!("clip {}", timeline.tracks[t].clips[c].id)
                }
            };
            findings.push(
                Finding::new(
                    CheckRule::SilentVisualizer,
                    seconds(clip.start_frame),
                    seconds(clip.end_frame),
                    format!(
                        "visualizer {} shows {whose}, which plays no sound while it is on screen, so it draws nothing",
                        clip.id
                    ),
                    "set visualizer.source to the track or clip that is heard there (one that is not muted), or move the clip over it",
                )
                .about(&clip.id, &track.id),
            );
        }
    }
    Ok(())
}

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

/// A track's delay or reverb rings on after its last clip, but the sound
/// stops where the timeline does: a tail cut off while still loud ends
/// the video on an audible cut.
pub(super) fn cut_tails(timeline: &Timeline, frames: &Range<i64>, findings: &mut Vec<Finding>) {
    if frames.end < timeline.frames {
        return;
    }
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    let end = seconds(timeline.frames);
    for track in &timeline.tracks {
        let chain = track.audio.chain();
        let tail = chain.tail();
        let Some(last) = (track.clips.iter())
            .filter(|clip| clip.plays_audio())
            .max_by_key(|clip| clip.end_frame)
        else {
            continue;
        };
        let left = end - seconds(last.end_frame);
        // Half its tail is 30 dB down.
        if tail <= 0.0 || left >= tail / 2.0 {
            continue;
        }
        let what = match (chain.delay.is_some(), chain.reverb.is_some()) {
            (true, true) => "delay and reverb ring",
            (true, false) => "delay rings",
            _ => "reverb rings",
        };
        findings.push(
            Finding::new(
                CheckRule::TailCut,
                seconds(last.end_frame),
                end,
                format!(
                    "track {}'s {what} for {tail:.2} s after clip {} ends, but the timeline ends {left:.2} s later and cuts the tail off",
                    track.id, last.id
                ),
                format!(
                    "let the timeline run {:.2} s longer (a longer last picture, or a still at the end), or shorten the reverb's decay or the delay's feedback",
                    tail - left
                ),
            )
            .about(&last.id, &track.id),
        );
    }
}

/// Mixes the timeline's sound as a render does and looks at it.
pub(super) fn listen(
    timeline: &Timeline,
    options: &CheckOptions,
    frames: &Range<i64>,
    whole: bool,
    memo: &mut Memo,
    findings: &mut Vec<Finding>,
) -> Result<Loudness> {
    // The same mix a render makes, so clipping the limiter removes is
    // not reported. Bringing it to its target takes measuring it a few
    // times: what that found is kept under the key of the whole mix.
    let normalization = match timeline.loudness {
        Some(_) => {
            let key = format!(
                "normalization {}",
                mix::sound_key(timeline, &(0..timeline.frames))?
            );
            match memo.get(&key) {
                Some(Measure::Normalization {
                    before,
                    gain_db,
                    reached,
                    held_back,
                }) => Some(Normalization {
                    before: f64::from_bits(before),
                    gain_db: f64::from_bits(gain_db),
                    reached: reached.map(f64::from_bits),
                    held_back,
                }),
                _ => {
                    let found = mix::normalize(timeline)?;
                    if let Some(found) = found {
                        memo.put(
                            key,
                            Measure::Normalization {
                                before: found.before.to_bits(),
                                gain_db: found.gain_db.to_bits(),
                                reached: found.reached.map(f64::to_bits),
                                held_back: found.held_back,
                            },
                        );
                    }
                    found
                }
            }
        }
        None => None,
    };
    let mut mixer = Master::normalized(timeline, normalization);
    if let (Some(target), Some(found)) = (timeline.loudness, normalization)
        && options.wants(CheckRule::Loudness)
    {
        held_back(timeline, target, &found, findings);
    }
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
        // A mono output plays both sides of every track in its one channel.
        if options.wants(CheckRule::MonoSide)
            && timeline.channels == dukcut_core::project::AudioLayout::Stereo
        {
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
    let mut meter = LoudnessMeter::of(timeline);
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

/// A loudness target the mix does not reach, because the limiter would
/// have to take too much away.
fn held_back(timeline: &Timeline, target: f64, found: &Normalization, findings: &mut Vec<Finding>) {
    let Some(reached) = found.reached else {
        return;
    };
    if !found.held_back || target - reached < 0.2 {
        return;
    }
    findings.push(
        Finding::new(
            CheckRule::Loudness,
            0.0,
            timeline.fps.frame_time(timeline.frames).as_secs_f64(),
            format!(
                "the mix reaches {reached:.1} LUFS, not the target {target}: its peaks are so far above the rest that getting there would take the limiter more than {MOST_PUSH_DB} dB off them"
            ),
            format!(
                "fine as it is; or lower output.loudness to {:.0}, or turn down what peaks (gain_db, or a compressor in the clip's audio)",
                reached.floor()
            ),
        )
        .info(),
    );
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
