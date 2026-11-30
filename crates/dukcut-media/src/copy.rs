//! Reading H.264 packets so they can be written to the output without
//! re-encoding.
//!
//! Copied packets keep referring to the source's parameter sets (SPS/PPS) by
//! id, while re-encoded stretches of the same output use the encoder's. Both
//! can live in one stream as long as their ids differ, so [`ParameterSets`]
//! tracks which ids are taken.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::{FrameRate, Time};
use ffmpeg::format::Pixel;
use ffmpeg::packet::Mut;
use ffmpeg_next as ffmpeg;

use crate::Clock;
use crate::color::{Colour, Tags};

const NAL_IDR: u8 = 5;
const NAL_SPS: u8 = 7;
const NAL_PPS: u8 = 8;

/// The H.264 parameter sets of one or more streams, by id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParameterSets {
    sps: BTreeMap<u32, Vec<u8>>,
    pps: BTreeMap<u32, Vec<u8>>,
}

impl ParameterSets {
    pub fn is_empty(&self) -> bool {
        self.sps.is_empty() && self.pps.is_empty()
    }

    /// Adds another stream's sets. Returns `false`, changing nothing, when one
    /// of them clashes with a different set already using its id.
    pub fn merge(&mut self, other: &ParameterSets) -> bool {
        let clashes = |mine: &BTreeMap<u32, Vec<u8>>, theirs: &BTreeMap<u32, Vec<u8>>| {
            theirs
                .iter()
                .any(|(id, set)| mine.get(id).is_some_and(|existing| existing != set))
        };
        if clashes(&self.sps, &other.sps) || clashes(&self.pps, &other.pps) {
            return false;
        }
        self.sps
            .extend(other.sps.iter().map(|(id, set)| (*id, set.clone())));
        self.pps
            .extend(other.pps.iter().map(|(id, set)| (*id, set.clone())));
        true
    }

    /// An id used by neither an SPS nor a PPS (x264 uses one number for both).
    pub(crate) fn free_id(&self) -> Option<u32> {
        (0..32).find(|id| !self.sps.contains_key(id) && !self.pps.contains_key(id))
    }

    pub(crate) fn has_ids(&self, id: u32) -> bool {
        self.sps.contains_key(&id) && self.pps.contains_key(&id)
    }

    /// All sets as start-code-prefixed NAL units.
    pub(crate) fn to_annex_b(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for set in self.sps.values().chain(self.pps.values()) {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(set);
        }
        out
    }

    fn insert(&mut self, nal: &[u8]) -> Option<()> {
        match nal.first()? & 0x1f {
            // profile_idc, constraint flags and level_idc precede the id.
            NAL_SPS => self
                .sps
                .insert(Bits::new(nal.get(4..)?).ue()?, nal.to_vec()),
            NAL_PPS => self
                .pps
                .insert(Bits::new(nal.get(1..)?).ue()?, nal.to_vec()),
            _ => None,
        };
        Some(())
    }

    /// Parses start-code-delimited NAL units (what encoders produce).
    pub(crate) fn from_annex_b(data: &[u8]) -> Option<Self> {
        let mut sets = ParameterSets::default();
        let mut starts = Vec::new();
        let mut i = 0;
        while i + 3 <= data.len() {
            if data[i..i + 3] == [0, 0, 1] {
                starts.push(i + 3);
                i += 3;
            } else {
                i += 1;
            }
        }
        for (n, &start) in starts.iter().enumerate() {
            let mut end = starts.get(n + 1).map_or(data.len(), |next| next - 3);
            while end > start && data[end - 1] == 0 {
                end -= 1;
            }
            sets.insert(&data[start..end])?;
        }
        Some(sets)
    }

    /// Parses an `avcC` record (what MP4 files carry). Returns `None` for
    /// anything but 4-byte NAL lengths, the only layout packets are copied from.
    pub(crate) fn from_avcc(data: &[u8]) -> Option<Self> {
        if *data.first()? != 1 || data.get(4)? & 3 != 3 {
            return None;
        }
        let mut sets = ParameterSets::default();
        let mut at = 5;
        for mask in [0x1f, 0xff] {
            let count = data.get(at)? & mask;
            at += 1;
            for _ in 0..count {
                let length = u16::from_be_bytes([*data.get(at)?, *data.get(at + 1)?]) as usize;
                sets.insert(data.get(at + 2..at + 2 + length)?)?;
                at += 2 + length;
            }
        }
        (!sets.sps.is_empty() && !sets.pps.is_empty()).then_some(sets)
    }
}

/// Reads Exp-Golomb codes from the start of a NAL unit payload.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Bits { data, at: 0 }
    }

    fn bit(&mut self) -> Option<u32> {
        let byte = *self.data.get(self.at / 8)?;
        let bit = (byte >> (7 - self.at % 8)) & 1;
        self.at += 1;
        Some(bit as u32)
    }

    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 16 {
                return None;
            }
        }
        let mut value = 1;
        for _ in 0..zeros {
            value = value << 1 | self.bit()?;
        }
        Some(value - 1)
    }
}

/// Locates the NAL units of a packet that uses 4-byte length prefixes: the
/// offset of each prefix and the unit's first byte. `None` if malformed.
fn nal_units(data: &[u8]) -> Option<Vec<(usize, u8)>> {
    let mut units = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let prefix: [u8; 4] = data.get(at..at + 4)?.try_into().ok()?;
        let length = u32::from_be_bytes(prefix) as usize;
        let unit = data.get(at + 4..at + 4 + length)?;
        units.push((at, *unit.first()?));
        at += 4 + length;
    }
    Some(units)
}

/// Rewrites a packet from length-prefixed NAL units to start codes, in place.
pub(crate) fn to_annex_b(packet: &mut ffmpeg::Packet) -> Result<()> {
    let status = unsafe { ffmpeg::ffi::av_packet_make_writable(packet.as_mut_ptr()) };
    anyhow::ensure!(status >= 0, "could not get a writable packet");
    let data = packet.data_mut().context("empty video packet")?;
    for (at, _) in nal_units(data).context("malformed H.264 packet")? {
        data[at..at + 4].copy_from_slice(&[0, 0, 0, 1]);
    }
    Ok(())
}

/// What stream copy needs to know about one packet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PacketInfo {
    /// Presentation time since the start of the stream.
    pub time: Time,
    pub pts: i64,
    /// Whether decoding can start here (an IDR picture).
    pub key: bool,
}

/// A video stream whose packets can be copied into an output.
pub struct CopySource {
    input: ffmpeg::format::context::Input,
    stream: usize,
    clock: Clock,
    fps: FrameRate,
    size: (u32, u32),
    sets: ParameterSets,
}

impl CopySource {
    /// Opens `path`, or returns `None` when its video cannot be copied:
    /// anything other than 8-bit 4:2:0 H.264 stored the way MP4 files do, in
    /// the working colour space (BT.709, limited range, SDR), shown as
    /// stored (no display matrix that turns it). Untagged
    /// properties count as what [`VideoReader`](crate::VideoReader) assumes
    /// for them, so untagged HD video is copied (decoded, it is taken as
    /// BT.709 too) and untagged SD video is not (it is taken as BT.601).
    pub fn open(path: impl AsRef<Path>) -> Result<Option<Self>> {
        crate::init();
        let path = path.as_ref();
        let input = ffmpeg::format::input(path)
            .with_context(|| format!("cannot open {}", path.display()))?;
        let Some(stream) = input.streams().best(ffmpeg::media::Type::Video) else {
            return Ok(None);
        };
        let parameters = stream.parameters();
        if parameters.id() != ffmpeg::codec::Id::H264 {
            return Ok(None);
        }
        // Copied packets would lose the display matrix that turns them
        // upright; such a source is decoded, turned and encoded again.
        if crate::orient::Display::of_stream(&stream).is_turned() {
            return Ok(None);
        }
        // H.264 holds no transparency, but a copy must never pass a picture
        // that has some as opaque.
        if crate::alpha::StreamAlpha::of(&stream).present() {
            return Ok(None);
        }
        let decoder = ffmpeg::codec::Context::from_parameters(parameters.clone())?
            .decoder()
            .video()?;
        let rate = stream.avg_frame_rate();
        if decoder.format() != Pixel::YUV420P || rate.numerator() <= 0 || rate.denominator() <= 0 {
            return Ok(None);
        }
        if !Colour::of(&Tags::of_stream(&decoder)).is_working() {
            return Ok(None);
        }
        let extradata = unsafe {
            let raw = parameters.as_ptr();
            match (*raw).extradata.is_null() {
                true => &[][..],
                false => {
                    std::slice::from_raw_parts((*raw).extradata, (*raw).extradata_size as usize)
                }
            }
        };
        let Some(sets) = ParameterSets::from_avcc(extradata) else {
            return Ok(None);
        };
        Ok(Some(CopySource {
            stream: stream.index(),
            clock: Clock::of(&stream),
            fps: FrameRate::new(rate.numerator() as u32, rate.denominator() as u32),
            size: (decoder.width(), decoder.height()),
            sets,
            input,
        }))
    }

    pub fn fps(&self) -> FrameRate {
        self.fps
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn parameter_sets(&self) -> &ParameterSets {
        &self.sets
    }

    /// Lists packets in decode order, from the keyframe at or before `from` up
    /// to and including the first keyframe at or after `until`. The flag is
    /// `true` when the stream ended before such a keyframe.
    pub fn scan(&mut self, from: Time, until: Time) -> Result<(Vec<PacketInfo>, bool)> {
        crate::seek(&mut self.input, from)?;
        let mut packets = Vec::new();
        while let Some(packet) = self.next_packet()? {
            let info = self.info(&packet)?;
            packets.push(info);
            if info.key && info.time >= until {
                return Ok((packets, false));
            }
        }
        Ok((packets, true))
    }

    /// Finds and returns the keyframe with timestamp `pts`, shown at `time`;
    /// [`next_packet`](Self::next_packet) then continues after it.
    pub fn seek_to_key(&mut self, pts: i64, time: Time) -> Result<ffmpeg::Packet> {
        crate::seek(&mut self.input, time)?;
        while let Some(packet) = self.next_packet()? {
            match packet.pts() {
                Some(found) if found == pts => return Ok(packet),
                Some(found) if found > pts && packet.is_key() => break,
                _ => {}
            }
        }
        anyhow::bail!("keyframe at {time} not found; did the file change?")
    }

    /// The next video packet in decode order, or `None` at the end.
    pub fn next_packet(&mut self) -> Result<Option<ffmpeg::Packet>> {
        for (stream, packet) in self.input.packets() {
            if stream.index() == self.stream {
                return Ok(Some(packet));
            }
        }
        Ok(None)
    }

    pub fn info(&self, packet: &ffmpeg::Packet) -> Result<PacketInfo> {
        let pts = packet.pts().context("video packet has no timestamp")?;
        // Demuxers also flag recovery points; only an IDR resets the decoder.
        let key = packet.is_key()
            && nal_units(packet.data().unwrap_or_default())
                .context("malformed H.264 packet")?
                .iter()
                .any(|(_, header)| header & 0x1f == NAL_IDR);
        Ok(PacketInfo {
            time: self.clock.time(Some(pts)).unwrap(),
            pts,
            key,
        })
    }
}

/// The encoded sound of an audio file (one [`crate::AudioWriter`] wrote),
/// read packet by packet to be copied into a video file as it is.
pub struct SoundPackets {
    input: ffmpeg::format::context::Input,
    stream: usize,
    pub(crate) parameters: ffmpeg::codec::Parameters,
    pub(crate) time_base: ffmpeg::Rational,
    clock: Clock,
    /// The next packet, read ahead to know when it plays.
    ahead: Option<ffmpeg::Packet>,
}

impl SoundPackets {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        crate::init();
        let path = path.as_ref();
        let input = ffmpeg::format::input(path)
            .with_context(|| format!("cannot open {}", path.display()))?;
        let stream = input
            .streams()
            .best(ffmpeg::media::Type::Audio)
            .with_context(|| format!("{} has no sound", path.display()))?;
        Ok(SoundPackets {
            stream: stream.index(),
            parameters: stream.parameters(),
            time_base: stream.time_base(),
            clock: Clock {
                time_base: stream.time_base(),
                start: 0,
            },
            input,
            ahead: None,
        })
    }

    /// How long the sound lasts, priming left out, when the file says.
    pub fn duration(&self) -> Option<Time> {
        let stream = self.input.stream(self.stream)?;
        let duration = stream.duration();
        (duration > 0)
            .then(|| self.clock.time(Some(duration)))
            .flatten()
    }

    /// The next packet when it starts before `until` (in time from the
    /// start of the file, before any priming it skips).
    pub fn next_before(&mut self, until: Time) -> Result<Option<ffmpeg::Packet>> {
        if self.ahead.is_none() {
            self.ahead = self.read()?;
        }
        let starts = self
            .ahead
            .as_ref()
            .and_then(|packet| self.clock.time(packet.pts()));
        match starts {
            Some(start) if start < until => Ok(self.ahead.take()),
            _ => Ok(None),
        }
    }

    /// Whatever packets are left.
    pub fn rest(&mut self) -> Result<Option<ffmpeg::Packet>> {
        match self.ahead.take() {
            Some(packet) => Ok(Some(packet)),
            None => self.read(),
        }
    }

    fn read(&mut self) -> Result<Option<ffmpeg::Packet>> {
        for (stream, packet) in self.input.packets() {
            if stream.index() == self.stream {
                return Ok(Some(packet));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // SPS with id 0 / id 1 and PPS with id 0 / id 1 (payloads cut short).
    const SPS0: [u8; 5] = [0x67, 100, 0, 31, 0b1000_0000];
    const SPS1: [u8; 5] = [0x67, 100, 0, 31, 0b0100_0000];
    const PPS0: [u8; 2] = [0x68, 0b1100_0000];
    const PPS1: [u8; 2] = [0x68, 0b0100_1000];

    fn avcc(sps: &[u8], pps: &[u8]) -> Vec<u8> {
        let mut data = vec![1, 100, 0, 31, 0xff, 0xe1, 0, sps.len() as u8];
        data.extend_from_slice(sps);
        data.extend_from_slice(&[1, 0, pps.len() as u8]);
        data.extend_from_slice(pps);
        data
    }

    #[test]
    fn reads_parameter_set_ids_from_both_layouts() {
        let mp4 = ParameterSets::from_avcc(&avcc(&SPS0, &PPS0)).unwrap();
        assert!(mp4.has_ids(0) && !mp4.has_ids(1));
        assert_eq!(mp4.free_id(), Some(1));

        let mut encoder = vec![0, 0, 0, 1];
        encoder.extend_from_slice(&SPS1);
        encoder.extend_from_slice(&[0, 0, 1]);
        encoder.extend_from_slice(&PPS1);
        let encoder = ParameterSets::from_annex_b(&encoder).unwrap();
        assert!(encoder.has_ids(1) && !encoder.has_ids(0));
        assert_eq!(
            ParameterSets::from_annex_b(&encoder.to_annex_b()),
            Some(encoder)
        );

        let mut short_lengths = avcc(&SPS0, &PPS0);
        short_lengths[4] = 0xfd;
        assert_eq!(
            ParameterSets::from_avcc(&short_lengths),
            None,
            "2-byte NAL lengths are not supported"
        );
    }

    #[test]
    fn merging_refuses_a_different_set_under_a_taken_id() {
        let mut sets = ParameterSets::from_avcc(&avcc(&SPS0, &PPS0)).unwrap();
        let same = sets.clone();
        assert!(sets.merge(&same));

        let mut other_sps = SPS0;
        other_sps[3] = 40;
        assert!(!sets.merge(&ParameterSets::from_avcc(&avcc(&other_sps, &PPS0)).unwrap()));
        assert_eq!(sets, same, "a refused merge changes nothing");

        assert!(sets.merge(&ParameterSets::from_avcc(&avcc(&SPS1, &PPS1)).unwrap()));
        assert_eq!(sets.free_id(), Some(2));
    }
}
