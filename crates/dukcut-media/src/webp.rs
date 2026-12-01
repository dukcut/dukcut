//! Animated WebP, decoded with the pure-Rust `image-webp` crate.
//!
//! FFmpeg's WebP decoder reads single pictures only (it finds no image
//! data in an animation's frames), so animated files are decoded here,
//! frame by frame onto the animation's canvas with each frame's blending
//! and disposal applied, and handed to the reader as R'G'B'(A) pictures
//! that go through the same colour and alpha conversion as any other.
//! A WebP that is no animation is still read by FFmpeg.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::{FrameRate, MediaInfo, Time, VideoColor, VideoStreamInfo};
use ffmpeg::format::Pixel;
use ffmpeg_next as ffmpeg;
use image_webp::{DecodingError, WebPDecoder};

/// Whether the file at `path` is an animated WebP: its extended header
/// says it has an animation. Reads its first 21 bytes.
pub(crate) fn is_animated(path: &Path) -> bool {
    let mut header = [0u8; 21];
    let read = File::open(path).and_then(|mut file| file.read_exact(&mut header));
    read.is_ok()
        && &header[0..4] == b"RIFF"
        && &header[8..16] == b"WEBPVP8X"
        && header[20] & 0x02 != 0
}

/// Frames of an animated WebP, in order.
pub(crate) struct Frames {
    decoder: WebPDecoder<BufReader<File>>,
    width: u32,
    height: u32,
    alpha: bool,
    /// When the next frame starts.
    at: Time,
    /// Every frame says it lasts 0 ms: each is shown for 100 ms instead,
    /// as browsers do.
    untimed: bool,
    canvas: Vec<u8>,
}

/// How long a frame that says it lasts `millis` is shown, in an
/// animation whose frames all say 0 when `untimed`.
fn shown_for(millis: u32, untimed: bool) -> Time {
    let millis = if untimed { 100 } else { millis };
    Time::from_secs_f64(millis as f64 / 1000.0)
}

fn open(path: &Path) -> Result<WebPDecoder<BufReader<File>>> {
    let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    WebPDecoder::new(BufReader::new(file))
        .with_context(|| format!("cannot decode the animated WebP {}", path.display()))
}

impl Frames {
    pub fn open(path: &Path) -> Result<Self> {
        let decoder = open(path)?;
        let (width, height) = decoder.dimensions();
        let alpha = decoder.has_alpha();
        let untimed = decoder.loop_duration() == 0;
        let size = decoder
            .output_buffer_size()
            .context("animated WebP too large")?;
        Ok(Frames {
            decoder,
            width,
            height,
            alpha,
            at: Time::ZERO,
            untimed,
            canvas: vec![0; size],
        })
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn transparent(&self) -> bool {
        self.alpha
    }

    /// Back to the first frame.
    pub fn rewind(&mut self) {
        self.decoder.reset_animation();
        self.at = Time::ZERO;
    }

    /// Decodes the next frame into `frame` (RGBA, or RGB24 for an opaque
    /// animation) and gives when it starts; `None` after the last one.
    pub fn next(&mut self, frame: &mut ffmpeg::frame::Video) -> Result<Option<Time>> {
        let lasts = match self.decoder.read_frame(&mut self.canvas) {
            Ok(lasts) => lasts,
            Err(DecodingError::NoMoreFrames) => return Ok(None),
            Err(error) => return Err(error).context("cannot decode a frame of an animated WebP"),
        };
        let (format, bytes) = match self.alpha {
            true => (Pixel::RGBA, 4),
            false => (Pixel::RGB24, 3),
        };
        if frame.format() != format
            || frame.width() != self.width
            || frame.height() != self.height
            || unsafe { frame.is_empty() }
        {
            *frame = ffmpeg::frame::Video::new(format, self.width, self.height);
        }
        let row = self.width as usize * bytes;
        let stride = frame.stride(0);
        let data = frame.data_mut(0);
        for (y, line) in self.canvas.chunks_exact(row).enumerate() {
            data[y * stride..][..row].copy_from_slice(line);
        }
        let at = self.at;
        self.at = at + shown_for(lasts, self.untimed);
        Ok(Some(at))
    }
}

/// What [`crate::probe`] says of an animated WebP.
pub(crate) fn probe(path: &Path) -> Result<MediaInfo> {
    let decoder = WebPDecoder::new(BufReader::new(
        File::open(path).with_context(|| format!("cannot open {}", path.display()))?,
    ))
    .map_err(|error| crate::ReadError {
        code: "animation_undecodable",
        message: format!("cannot decode the animated WebP: {error}"),
        hint: "export it again, or as an animated GIF or PNG, or as a numbered PNG sequence".into(),
    })?;
    let (width, height) = decoder.dimensions();
    anyhow::ensure!(width > 0 && height > 0, "the animated WebP has no picture");
    let frames = decoder.num_frames();
    let duration = match decoder.loop_duration() {
        0 => Time(shown_for(0, true).0 * frames as i64),
        millis => Time::from_secs_f64(millis as f64 / 1000.0),
    };
    // The average rate, in frames per 1000 seconds to keep it close.
    let fps = match duration.as_secs_f64() {
        0.0 => FrameRate::new(25, 1),
        seconds => FrameRate::new(
            ((frames as f64 / seconds) * 1000.0).round().max(1.0) as u32,
            1000,
        ),
    };
    Ok(MediaInfo {
        audio_streams: Vec::new(),
        duration,
        still: frames <= 1,
        video: Some(VideoStreamInfo {
            codec: "webp".into(),
            width,
            height,
            fps,
            pixel_format: match decoder.has_alpha() {
                true => "rgba",
                false => "rgb24",
            }
            .into(),
            color: VideoColor {
                matrix: "gbr".into(),
                range: "full".into(),
                primaries: "bt709".into(),
                transfer: "bt709".into(),
                bit_depth: 8,
                hdr: None,
                assumed: vec!["primaries".into(), "transfer".into()],
            },
            rotation: 0,
            mirrored: false,
            rotation_ignored: false,
            variable_frame_rate: false,
            alpha: decoder.has_alpha(),
            alpha_undecodable: false,
        }),
        audio: None,
        sequence: None,
    })
}
