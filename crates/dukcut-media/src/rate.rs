//! Whether a video stream has a variable frame rate: frames at irregular
//! times, as screen recorders and phones write them, rather than one every
//! `1 / fps` seconds.
//!
//! The rule looks at the times between consecutive frames. MP4 and MOV
//! list every frame's time in their index, read when the file is opened,
//! so all of them are looked at for free; other containers are read for
//! their first [`SCANNED`] packets, so probing a long file stays fast.
//! Let `m` be the median of those gaps. A gap is irregular when it is off
//! `m` by more than a tenth of it and by more than one tick of the
//! stream's time base (times rounded to a coarse time base, as 29.97 fps
//! in milliseconds is, are off by one tick). The first and last gaps are
//! left out, since the first and last frames often last longer. The
//! stream is variable when at least 2 of the other gaps, and at least 1%
//! of them, are irregular: a single dropped frame is not.

use ffmpeg_next as ffmpeg;

/// Packets read, at most, from a container whose index does not list
/// every frame: 10 seconds at 30 fps.
const SCANNED: usize = 300;

/// Whether the video stream `index` of `input` has a variable frame rate.
/// May read packets, so `input` is not where it was afterwards.
pub(crate) fn variable(input: &mut ffmpeg::format::context::Input, index: usize) -> bool {
    let Some(stream) = input.stream(index) else {
        return false;
    };
    let mut times = match indexed(&stream) {
        Some(times) => times,
        None => {
            let mut times = Vec::with_capacity(SCANNED);
            for (stream, packet) in input.packets() {
                if stream.index() != index {
                    continue;
                }
                if let Some(pts) = packet.pts() {
                    times.push(pts);
                }
                if times.len() == SCANNED {
                    break;
                }
            }
            times
        }
    };
    times.sort_unstable();
    times.dedup();
    irregular(&times)
}

/// Every frame's time, from the demuxer's index, when it lists every
/// frame (MP4 and MOV do; Matroska lists keyframes only). These are
/// decoding times, which follow the same gaps as the times shown.
fn indexed(stream: &ffmpeg::Stream) -> Option<Vec<i64>> {
    let pointer = unsafe { stream.as_ptr() } as *mut ffmpeg::ffi::AVStream;
    let count = unsafe { ffmpeg::ffi::avformat_index_get_entries_count(pointer) };
    let frames = stream.frames();
    if frames < 3 || (count as i64) < frames {
        return None;
    }
    Some(
        (0..count)
            .filter_map(|at| {
                let entry = unsafe { ffmpeg::ffi::avformat_index_get_entry(pointer, at).as_ref()? };
                (entry.flags() & ffmpeg::ffi::AVINDEX_DISCARD_FRAME == 0).then_some(entry.timestamp)
            })
            .collect(),
    )
}

/// The rule of this module, on sorted, distinct frame times in ticks.
fn irregular(times: &[i64]) -> bool {
    let mut gaps: Vec<i64> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
    // The first and last frames often last longer or shorter than the
    // others (encoder delay, a recording stopped mid-frame).
    if gaps.len() < 4 {
        return false;
    }
    gaps.pop();
    gaps.remove(0);
    let count = gaps.len();
    let median = *gaps.select_nth_unstable(count / 2).1;
    let allowed = (median / 10).max(1);
    let off = gaps
        .iter()
        .filter(|&&gap| (gap - median).abs() > allowed)
        .count();
    off >= 2 && off * 100 >= count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regular_times_are_constant_even_rounded_or_with_odd_ends() {
        // 29.97 and 23.976 fps in milliseconds.
        for (num, den) in [(30000, 1001), (24000, 1001)] {
            let times: Vec<i64> = (0..600).map(|n| n * 1000 * den / num).collect();
            assert!(!irregular(&times));
        }
        // A first frame that lasts longer, and a last one too.
        let mut times: Vec<i64> = (0..100).map(|n| 50 + n * 3000).collect();
        times.insert(0, 0);
        times.push(times[times.len() - 1] + 9000);
        assert!(!irregular(&times));
        // One dropped frame in a long recording.
        let times: Vec<i64> = (0..300).filter(|&n| n != 150).map(|n| n * 512).collect();
        assert!(!irregular(&times));
        assert!(!irregular(&[0, 10, 500, 510, 2000]));
    }

    #[test]
    fn irregular_times_are_variable() {
        // A screen recording: 30 fps while things move, nothing for a
        // while when they do not.
        let mut times = Vec::new();
        let mut at = 0;
        for burst in 0..10 {
            for _ in 0..20 {
                times.push(at);
                at += 33;
            }
            at += 500 + burst * 100;
        }
        assert!(irregular(&times));
        // A phone alternating between 30 and 24 fps.
        let times: Vec<i64> = (0..100)
            .scan(0, |at, n| {
                *at += if n % 2 == 0 { 3000 } else { 3750 };
                Some(*at)
            })
            .collect();
        assert!(irregular(&times));
    }
}
