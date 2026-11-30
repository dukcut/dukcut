use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::{AudioStreamInfo, FrameRate, MediaInfo, SequenceInfo, Time, VideoStreamInfo};
use ffmpeg::format::stream::Disposition;
use ffmpeg::media::Type;
use ffmpeg_next as ffmpeg;

/// Reads a file's duration and the properties of its main video and audio streams.
/// A numbered image sequence (a path with `%04d`) is probed at 30 fps:
/// see [`MediaInfo::at_rate`] for another rate. An animated GIF, PNG or
/// WebP of one frame is a still.
pub fn probe(path: impl AsRef<Path>) -> Result<MediaInfo> {
    crate::init();
    let path = path.as_ref();
    let sequence = match crate::sequence::pattern(path) {
        Some(_) => Some(crate::sequence::find(path)?),
        None => None,
    };
    if sequence.is_none() && crate::webp::is_animated(path) {
        return crate::webp::probe(path);
    }
    let mut input = crate::open_input(
        path,
        sequence
            .as_ref()
            .map(|sequence| (sequence.first, FrameRate::new(30, 1))),
    )?;
    // Animated pictures, which give each frame its own delay.
    let format = input.format().name().to_string();
    let animated = matches!(format.as_str(), "gif" | "apng");

    // Cover art is exposed as a video stream; it is not footage.
    let mut video_stream = None;
    let mut video = input
        .streams()
        .best(Type::Video)
        .filter(|stream| !stream.disposition().contains(Disposition::ATTACHED_PIC))
        .map(|stream| -> Result<_> {
            let decoder = ffmpeg::codec::Context::from_parameters(stream.parameters())?
                .decoder()
                .video()?;
            let rate = match stream.avg_frame_rate() {
                rate if rate.numerator() > 0 && rate.denominator() > 0 => rate,
                _ => stream.rate(),
            };
            anyhow::ensure!(
                rate.numerator() > 0 && rate.denominator() > 0,
                "video stream has no frame rate"
            );
            // Sizes are those of the picture shown, turned upright.
            let display = crate::orient::Display::of_stream(&stream);
            let alpha = crate::alpha::StreamAlpha::of(&stream);
            video_stream = Some(stream.index());
            let (width, height) = display.orientation.shown(decoder.width(), decoder.height());
            Ok(VideoStreamInfo {
                codec: stream.parameters().id().name().to_string(),
                width,
                height,
                fps: FrameRate::new(rate.numerator() as u32, rate.denominator() as u32),
                pixel_format: decoder
                    .format()
                    .descriptor()
                    .map_or("unknown", |d| d.name())
                    .to_string(),
                color: crate::color::describe(&crate::color::Tags::of_stream(&decoder)),
                rotation: display.orientation.rotation(),
                mirrored: display.orientation.mirrored(),
                rotation_ignored: display.ignored,
                // Found below, once the streams are read.
                variable_frame_rate: false,
                alpha: alpha.present() && !alpha.lost(),
                alpha_undecodable: alpha.lost(),
            })
        })
        .transpose()
        .context("unreadable video stream")?;

    let main = input
        .streams()
        .best(Type::Audio)
        .map(|stream| stream.index());
    let mut audio = None;
    let mut audio_streams = Vec::new();
    for (number, stream) in input
        .streams()
        .filter(|stream| stream.parameters().medium() == Type::Audio)
        .enumerate()
    {
        let info = audio_stream(&stream, number as u32 + 1).context("unreadable audio stream")?;
        if Some(stream.index()) == main {
            audio = Some(info.clone());
        }
        audio_streams.push(info);
    }
    if audio_streams.len() < 2 {
        audio_streams.clear();
    }

    // Their demuxers may not know how long an animation lasts (APNG's
    // does not), and whether it has more than one frame: its packets say.
    let mut frames = None;
    if let (Some(video), Some(index)) = (&mut video, video_stream) {
        match animated {
            true => frames = Some(animation(&mut input, index)),
            false => video.variable_frame_rate = crate::rate::variable(&mut input, index),
        }
    }

    anyhow::ensure!(
        video.is_some() || audio.is_some(),
        "no video or audio stream"
    );
    let mut duration = Time::from_timebase(input.duration().max(0), 1, ffmpeg::ffi::AV_TIME_BASE);
    // Image files are read through FFmpeg's single-picture demuxers.
    let mut still = audio.is_none() && (format == "image2" || format.ends_with("_pipe"));
    if let Some((count, end)) = frames {
        still = count <= 1;
        duration = duration.max(end);
    }
    let sequence = sequence.map(|sequence| {
        still = false;
        SequenceInfo {
            first: sequence.first,
            frames: sequence.files.len() as u64,
        }
    });
    let info = MediaInfo {
        duration,
        still,
        video,
        audio,
        audio_streams,
        sequence,
    };
    Ok(match info.sequence.is_some() {
        true => info.at_rate(FrameRate::new(30, 1)),
        false => info,
    })
}

/// What an audio stream holds; `number` is its place among the file's
/// audio streams, from 1.
fn audio_stream(stream: &ffmpeg::format::stream::Stream, number: u32) -> Result<AudioStreamInfo> {
    let decoder = ffmpeg::codec::Context::from_parameters(stream.parameters())?
        .decoder()
        .audio()?;
    // Read from FFmpeg's own description, the same in every version since
    // 5.1, whichever channel layout API this crate is built with.
    // SAFETY: the parameters live as long as the stream.
    let layout = unsafe { &(*stream.parameters().as_ptr()).ch_layout };
    let named = layout.order != ffmpeg::ffi::AVChannelOrder::AV_CHANNEL_ORDER_UNSPEC;
    let text = |write: &dyn Fn(*mut std::ffi::c_char, usize) -> i32| {
        let mut buffer = [0 as std::ffi::c_char; 128];
        let written = write(buffer.as_mut_ptr(), buffer.len());
        (written > 0).then(|| {
            // SAFETY: FFmpeg wrote a terminated string into the buffer.
            unsafe { std::ffi::CStr::from_ptr(buffer.as_ptr()) }
                .to_string_lossy()
                .into_owned()
        })
    };
    let channel_names = match named {
        true => (0..layout.nb_channels.max(0) as u32)
            .map(|index| {
                // SAFETY: `index` is below the layout's channel count.
                let channel =
                    unsafe { ffmpeg::ffi::av_channel_layout_channel_from_index(layout, index) };
                text(&|buffer, size| unsafe { ffmpeg::ffi::av_channel_name(buffer, size, channel) })
                    .unwrap_or_else(|| format!("{}", index + 1))
            })
            .collect(),
        false => Vec::new(),
    };
    Ok(AudioStreamInfo {
        codec: stream.parameters().id().name().to_string(),
        sample_rate: decoder.rate(),
        channels: decoder.channels() as u32,
        stream: number,
        layout: named
            .then(|| {
                text(&|buffer, size| unsafe {
                    ffmpeg::ffi::av_channel_layout_describe(layout, buffer, size)
                })
            })
            .flatten(),
        channel_names,
    })
}

/// How many frames the video stream `index` of `input` has, and when the
/// last one ends, from its packets. Moves `input` to its end.
fn animation(input: &mut ffmpeg::format::context::Input, index: usize) -> (u64, Time) {
    let Some(stream) = input.stream(index) else {
        return (0, Time::ZERO);
    };
    let clock = crate::Clock::of(&stream);
    let (mut count, mut end) = (0, Time::ZERO);
    for (stream, packet) in input.packets() {
        if stream.index() != index {
            continue;
        }
        count += 1;
        let last = packet.pts().map(|pts| pts + packet.duration().max(0));
        if let Some(time) = clock.time(last) {
            end = end.max(time);
        }
    }
    (count, end)
}
