use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::{AudioStreamInfo, FrameRate, MediaInfo, Time, VideoStreamInfo};
use ffmpeg::format::stream::Disposition;
use ffmpeg::media::Type;
use ffmpeg_next as ffmpeg;

/// Reads a file's duration and the properties of its main video and audio streams.
pub fn probe(path: impl AsRef<Path>) -> Result<MediaInfo> {
    crate::init();
    let path = path.as_ref();
    let mut input = ffmpeg::format::input(path)?;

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

    let audio = input
        .streams()
        .best(Type::Audio)
        .map(|stream| -> Result<_> {
            let decoder = ffmpeg::codec::Context::from_parameters(stream.parameters())?
                .decoder()
                .audio()?;
            Ok(AudioStreamInfo {
                codec: stream.parameters().id().name().to_string(),
                sample_rate: decoder.rate(),
                channels: decoder.channels() as u32,
            })
        })
        .transpose()
        .context("unreadable audio stream")?;

    if let (Some(video), Some(index)) = (&mut video, video_stream) {
        video.variable_frame_rate = crate::rate::variable(&mut input, index);
    }

    anyhow::ensure!(
        video.is_some() || audio.is_some(),
        "no video or audio stream"
    );
    let duration = Time::from_timebase(input.duration().max(0), 1, ffmpeg::ffi::AV_TIME_BASE);
    // Image files are read through FFmpeg's single-picture demuxers.
    let format = input.format().name().to_string();
    let still = audio.is_none() && (format == "image2" || format.ends_with("_pipe"));
    Ok(MediaInfo {
        duration,
        still,
        video,
        audio,
    })
}
