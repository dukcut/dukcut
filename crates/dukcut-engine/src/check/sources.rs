//! Which sound of its source a clip plays: all the channels of a recorder
//! that keeps a microphone on each, summed, or one of several audio
//! streams while the others are left out.

use std::ops::Range;

use dukcut_core::project::CheckRule;
use dukcut_core::{Source, Timeline};

use super::Finding;

/// Reports clips that play every channel of a source with more than two
/// that its file does not name (a field recorder's microphones, each on a
/// channel of its own), mixed down as if they were a surround layout; and
/// clips that play the main audio stream of a file that has others,
/// without choosing it. Compositions included.
pub(super) fn unpicked_sound(
    timeline: &Timeline,
    frames: &Range<i64>,
    findings: &mut Vec<Finding>,
) {
    walk(timeline, 0, frames.clone(), "", findings);
}

fn walk(
    timeline: &Timeline,
    offset: i64,
    within: Range<i64>,
    prefix: &str,
    findings: &mut Vec<Finding>,
) {
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    for track in &timeline.tracks {
        for clip in track.clips.iter().filter(|clip| clip.plays_audio()) {
            let heard = (clip.start_frame + offset).max(within.start)
                ..(clip.end_frame + offset).min(within.end);
            if heard.start >= heard.end {
                continue;
            }
            let media = match &clip.source {
                Source::Composition(nested) => {
                    walk(
                        &nested.timeline,
                        offset + clip.start_frame - nested.first,
                        heard,
                        &format!("{prefix}{}/", clip.id),
                        findings,
                    );
                    continue;
                }
                Source::Media(media) => media,
                _ => continue,
            };
            let Some(sound) = &media.sound else { continue };
            let (start, end) = (seconds(heard.start), seconds(heard.end));
            let id = format!("{prefix}{}", clip.id);
            if sound.channels > 2 && sound.layout.is_none() && media.pick.is_none() {
                findings.push(
                    Finding::new(
                        CheckRule::UnnamedChannels,
                        start,
                        end,
                        format!(
                            "clip {} plays all {} channels of asset {}, which its file does not name (as field recorders write a microphone on each): they are mixed to stereo as if they were a surround layout, every microphone at once",
                            clip.id, sound.channels, media.asset
                        ),
                        format!(
                            "pick the microphone with audio.channels, by number from 1 to {} (dukcut probe lists them): 1 plays channel 1 on both sides, [1, 2] plays two as left and right",
                            sound.channels
                        ),
                    )
                    .about(id.clone(), &track.id),
                );
            }
            if sound.streams > 1 && media.stream.is_none() {
                findings.push(
                    Finding::new(
                        CheckRule::UnchosenStream,
                        start,
                        end,
                        format!(
                            "clip {} plays the main audio stream of asset {}, which has {}: the others (a second language, a commentary, a screen recorder's microphone) are not heard",
                            clip.id, media.asset, sound.streams
                        ),
                        "say which with audio.stream (dukcut probe lists them, from 1); to hear two, put the asset on two audio tracks, each clip with its own stream",
                    )
                    .about(id, &track.id),
                );
            }
        }
    }
}
