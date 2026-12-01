//! Writes small videos with a chosen codec, pixel format and colour tags, so
//! tests can make sources the way cameras and other tools do (the render
//! [`Writer`](crate::Writer) always writes BT.709, limited range).

use std::path::Path;

use anyhow::{Context, Result};
use ffmpeg::color::{Primaries, Range, Space, TransferCharacteristic};
use ffmpeg::format::Pixel;
use ffmpeg_next as ffmpeg;

use crate::VideoFrame;

/// Colour tags by FFmpeg's names; `None` leaves one unspecified.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tags<'a> {
    pub matrix: Option<&'a str>,
    /// `tv` or `pc`.
    pub range: Option<&'a str>,
    pub primaries: Option<&'a str>,
    pub transfer: Option<&'a str>,
}

/// What to write.
pub struct Video<'a> {
    /// An FFmpeg encoder name: `libx264`, `ffv1`, `png`, ...
    pub encoder: &'a str,
    /// An FFmpeg pixel format name: `yuv420p`, `yuv420p10le`, `rgb24`, ...
    pub format: &'a str,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    /// Frames between keyframes.
    pub gop: u32,
    pub tags: Tags<'a>,
}

/// Writes `video` to `path` at 30 frames per second; `fill` draws frame `n`.
/// Returns `false`, writing nothing, when this FFmpeg build lacks the encoder.
pub fn write_video(
    path: &Path,
    video: &Video,
    fill: impl FnMut(u32, &mut VideoFrame),
) -> Result<bool> {
    write_video_with_matrix(path, video, None, fill)
}

/// Like [`write_video`], with a display matrix on the stream (nine numbers,
/// row by row, as FFmpeg keeps them; see
/// [`Orientation::matrix`](crate::Orientation::matrix)), the way phones
/// store portrait video: pictures as `fill` draws them, which players turn.
pub fn write_video_with_matrix(
    path: &Path,
    video: &Video,
    matrix: Option<[i32; 9]>,
    fill: impl FnMut(u32, &mut VideoFrame),
) -> Result<bool> {
    write(path, video, matrix, None, fill)
}

/// Like [`write_video`], with frames at irregular times, the way screen
/// recorders and phones write them (a variable frame rate): frame `n` is
/// shown from `times[n]` (in units of `1 / ticks_per_second`, which is
/// also the stream's time base) until the next one, and the last lasts as
/// long as the one before it. `video.frames` is ignored; there are as many
/// frames as times.
pub fn write_video_at_times(
    path: &Path,
    video: &Video,
    ticks_per_second: i32,
    times: &[i64],
    fill: impl FnMut(u32, &mut VideoFrame),
) -> Result<bool> {
    write(path, video, None, Some((ticks_per_second, times)), fill)
}

fn write(
    path: &Path,
    video: &Video,
    matrix: Option<[i32; 9]>,
    times: Option<(i32, &[i64])>,
    mut fill: impl FnMut(u32, &mut VideoFrame),
) -> Result<bool> {
    crate::init();
    let Some(codec) = ffmpeg::encoder::find_by_name(video.encoder) else {
        return Ok(false);
    };
    let format = pixel(video.format)?;
    let mut output = ffmpeg::format::output(path)?;
    let global = output
        .format()
        .flags()
        .contains(ffmpeg::format::Flags::GLOBAL_HEADER);
    let time_base = ffmpeg::Rational::new(1, times.map_or(30, |(ticks, _)| ticks));
    let pts: Vec<i64> = match times {
        Some((_, times)) => times.to_vec(),
        None => (0..video.frames as i64).collect(),
    };
    // How long each frame lasts, by its timestamp.
    let lasts = |at: i64| -> i64 {
        let after = pts.partition_point(|&time| time <= at);
        match (
            pts.get(after),
            after.checked_sub(2).map(|before| pts[before]),
        ) {
            (Some(&next), _) => next - at,
            (None, Some(before)) => at - before,
            (None, None) => 1,
        }
    };
    let mut encoder = ffmpeg::codec::Context::new_with_codec(codec)
        .encoder()
        .video()?;
    encoder.set_width(video.width);
    encoder.set_height(video.height);
    encoder.set_format(format);
    encoder.set_time_base(time_base);
    encoder.set_frame_rate(Some(ffmpeg::Rational::new(30, 1)));
    encoder.set_gop(video.gop);
    let tags = video.tags;
    let (space, range, primaries, transfer) = (
        tags.matrix.map_or(Ok(Space::Unspecified), space)?,
        tags.range.map_or(Ok(Range::Unspecified), self::range)?,
        tags.primaries
            .map_or(Ok(Primaries::Unspecified), self::primaries)?,
        tags.transfer
            .map_or(Ok(TransferCharacteristic::Unspecified), self::transfer)?,
    );
    encoder.set_colorspace(space);
    encoder.set_color_range(range);
    unsafe {
        let context = encoder.as_mut_ptr();
        (*context).color_primaries = primaries.into();
        (*context).color_trc = transfer.into();
    }
    let mut flags = ffmpeg::codec::Flags::CLOSED_GOP;
    if global {
        flags |= ffmpeg::codec::Flags::GLOBAL_HEADER;
    }
    encoder.set_flags(flags);
    let mut settings = ffmpeg::Dictionary::new();
    if video.encoder == "libx264" {
        settings.set("preset", "ultrafast");
        settings.set("crf", "1");
    }
    let mut encoder = encoder
        .open_with(settings)
        .with_context(|| format!("could not start {}", video.encoder))?;
    let mut stream = output.add_stream(codec)?;
    stream.set_parameters(&encoder);
    stream.set_time_base(time_base);
    if let Some(matrix) = matrix {
        crate::orient::set_display_matrix(&mut stream, matrix);
    }
    output.write_header()?;
    let stream_time_base = output.stream(0).context("no stream")?.time_base();

    let drain = |encoder: &mut ffmpeg::encoder::Video,
                 output: &mut ffmpeg::format::context::Output|
     -> Result<()> {
        let mut packet = ffmpeg::Packet::empty();
        while encoder.receive_packet(&mut packet).is_ok() {
            packet.set_stream(0);
            packet.set_duration(packet.pts().map_or(1, lasts));
            packet.rescale_ts(time_base, stream_time_base);
            packet.write_interleaved(output)?;
        }
        Ok(())
    };
    for (n, &at) in pts.iter().enumerate() {
        let n = n as u32;
        let mut frame = VideoFrame::new(format, video.width, video.height);
        fill(n, &mut frame);
        frame.set_pts(Some(at));
        frame.set_color_space(space);
        frame.set_color_range(range);
        frame.set_color_primaries(primaries);
        frame.set_color_transfer_characteristic(transfer);
        encoder.send_frame(&frame)?;
        drain(&mut encoder, &mut output)?;
    }
    encoder.send_eof()?;
    drain(&mut encoder, &mut output)?;
    output.write_trailer()?;
    Ok(true)
}

fn pixel(name: &str) -> Result<Pixel> {
    let name = std::ffi::CString::new(name)?;
    let format = unsafe { ffmpeg::ffi::av_get_pix_fmt(name.as_ptr()) };
    anyhow::ensure!(
        format != ffmpeg::ffi::AVPixelFormat::AV_PIX_FMT_NONE,
        "unknown pixel format {name:?}"
    );
    Ok(format.into())
}

fn space(name: &str) -> Result<Space> {
    Ok(match name {
        "bt709" => Space::BT709,
        "smpte170m" => Space::SMPTE170M,
        "bt470bg" => Space::BT470BG,
        "bt2020nc" => Space::BT2020NCL,
        "gbr" => Space::RGB,
        _ => anyhow::bail!("unknown matrix {name}"),
    })
}

fn range(name: &str) -> Result<Range> {
    Ok(match name {
        "tv" => Range::MPEG,
        "pc" => Range::JPEG,
        _ => anyhow::bail!("unknown range {name}"),
    })
}

fn primaries(name: &str) -> Result<Primaries> {
    Ok(match name {
        "bt709" => Primaries::BT709,
        "smpte170m" => Primaries::SMPTE170M,
        "bt2020" => Primaries::BT2020,
        _ => anyhow::bail!("unknown primaries {name}"),
    })
}

fn transfer(name: &str) -> Result<TransferCharacteristic> {
    Ok(match name {
        "bt709" => TransferCharacteristic::BT709,
        "smpte170m" => TransferCharacteristic::SMPTE170M,
        "smpte2084" => TransferCharacteristic::SMPTE2084,
        "arib-std-b67" => TransferCharacteristic::ARIB_STD_B67,
        _ => anyhow::bail!("unknown transfer {name}"),
    })
}

/// Writes an animated WebP of `width`×`height` RGBA pictures (`frames`,
/// each with how many milliseconds it lasts), lossless and repeating, each
/// frame replacing the whole canvas. FFmpeg cannot write one, so this
/// wraps the single pictures `image-webp` encodes in the chunks of an
/// animation.
pub fn write_animated_webp(
    path: &Path,
    width: u32,
    height: u32,
    frames: &[(Vec<u8>, u32)],
) -> Result<()> {
    fn chunk(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(name);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
        if data.len() % 2 == 1 {
            out.push(0);
        }
    }
    let u24 = |value: u32| value.to_le_bytes()[..3].to_vec();
    let mut body = b"WEBP".to_vec();
    // Alpha and animation; then the canvas size.
    let mut header = vec![0x10 | 0x02, 0, 0, 0];
    header.extend(u24(width - 1));
    header.extend(u24(height - 1));
    chunk(&mut body, b"VP8X", &header);
    // A clear background, repeating forever.
    chunk(&mut body, b"ANIM", &[0, 0, 0, 0, 0, 0]);
    for (rgba, millis) in frames {
        let mut still = Vec::new();
        image_webp::WebPEncoder::new(&mut still).encode(
            rgba,
            width,
            height,
            image_webp::ColorType::Rgba8,
        )?;
        // A simple file: RIFF, its size, WEBP, then its one VP8L chunk.
        anyhow::ensure!(&still[12..16] == b"VP8L", "image-webp wrote no VP8L chunk");
        let mut frame = Vec::new();
        frame.extend(u24(0));
        frame.extend(u24(0));
        frame.extend(u24(width - 1));
        frame.extend(u24(height - 1));
        frame.extend(u24(*millis));
        // Not blended with the canvas, which is kept afterwards.
        frame.push(0x02);
        frame.extend_from_slice(&still[12..]);
        chunk(&mut body, b"ANMF", &frame);
    }
    let mut file = b"RIFF".to_vec();
    file.extend_from_slice(&(body.len() as u32).to_le_bytes());
    file.extend(body);
    std::fs::write(path, file).with_context(|| format!("cannot write {}", path.display()))
}

/// Writes a Matroska file with one 16-bit PCM audio stream per entry of
/// `streams`, at `rate` Hz, the way screen recorders keep a microphone
/// apart from the desktop sound: each entry is its channel count and its
/// samples, interleaved, from -1 to 1.
pub fn write_audio_streams(path: &Path, rate: u32, streams: &[(u32, Vec<f32>)]) -> Result<()> {
    crate::init();
    let mut output = ffmpeg::format::output_as(path, "matroska")
        .with_context(|| format!("cannot create {}", path.display()))?;
    for (channels, _) in streams {
        let mut stream = output.add_stream(ffmpeg::encoder::find(ffmpeg::codec::Id::PCM_S16LE))?;
        // SAFETY: the parameters belong to the stream just added.
        unsafe {
            let parameters = (*stream.as_mut_ptr()).codecpar;
            (*parameters).codec_type = ffmpeg::ffi::AVMediaType::AVMEDIA_TYPE_AUDIO;
            (*parameters).codec_id = ffmpeg::ffi::AVCodecID::AV_CODEC_ID_PCM_S16LE;
            (*parameters).sample_rate = rate as i32;
            (*parameters).format = ffmpeg::ffi::AVSampleFormat::AV_SAMPLE_FMT_S16 as i32;
            (*parameters).bits_per_coded_sample = 16;
            (*parameters).block_align = 2 * *channels as i32;
            ffmpeg::ffi::av_channel_layout_default(&mut (*parameters).ch_layout, *channels as i32);
        }
        stream.set_time_base(ffmpeg::Rational::new(1, rate as i32));
    }
    output.write_header()?;
    // A tenth of a second of each stream at a time, in turn.
    let block = rate as usize / 10;
    let longest = streams
        .iter()
        .map(|(channels, samples)| samples.len() / *channels as usize)
        .max()
        .unwrap_or(0);
    for start in (0..longest).step_by(block) {
        for (index, (channels, samples)) in streams.iter().enumerate() {
            let channels = *channels as usize;
            let frames = samples.len() / channels;
            if start >= frames {
                continue;
            }
            let end = (start + block).min(frames);
            let bytes: Vec<u8> = samples[start * channels..end * channels]
                .iter()
                .flat_map(|sample| {
                    ((sample.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()
                })
                .collect();
            let mut packet = ffmpeg::Packet::copy(&bytes);
            packet.set_stream(index);
            packet.set_pts(Some(start as i64));
            packet.set_dts(Some(start as i64));
            packet.set_duration((end - start) as i64);
            let time_base = output.stream(index).unwrap().time_base();
            packet.rescale_ts(ffmpeg::Rational::new(1, rate as i32), time_base);
            packet.write_interleaved(&mut output)?;
        }
    }
    output.write_trailer()?;
    Ok(())
}
