use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::FrameRate;
use ffmpeg::format::Pixel;
use ffmpeg::software::scaling;
use ffmpeg::{Rational, color};
use ffmpeg_next as ffmpeg;

#[derive(Clone, Debug)]
pub struct EncodeOptions {
    /// x264 speed/size trade-off (ultrafast … veryslow).
    pub preset: String,
    /// Constant quality, lower is better (18–28 is the useful range).
    pub crf: u8,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        EncodeOptions {
            preset: "veryfast".into(),
            crf: 23,
        }
    }
}

/// Encodes RGBA frames to H.264 in the container implied by the file name.
pub struct VideoWriter {
    output: ffmpeg::format::context::Output,
    encoder: ffmpeg::encoder::Video,
    converter: scaling::Context,
    rgba: ffmpeg::frame::Video,
    yuv: ffmpeg::frame::Video,
    encoder_time_base: Rational,
    stream_time_base: Rational,
    next_pts: i64,
}

impl VideoWriter {
    pub fn create(
        path: impl AsRef<Path>,
        width: u32,
        height: u32,
        frame_rate: FrameRate,
        options: &EncodeOptions,
    ) -> Result<Self> {
        crate::init();
        let path = path.as_ref();
        anyhow::ensure!(
            width.is_multiple_of(2) && height.is_multiple_of(2),
            "output size must be even, got {width}x{height}"
        );
        let mut output = ffmpeg::format::output(path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        let global_header = output
            .format()
            .flags()
            .contains(ffmpeg::format::Flags::GLOBAL_HEADER);

        let codec = ffmpeg::encoder::find_by_name("libx264")
            .context("this FFmpeg build has no libx264 encoder")?;
        let mut encoder = ffmpeg::codec::Context::new_with_codec(codec)
            .encoder()
            .video()?;
        let encoder_time_base = Rational::new(frame_rate.den as i32, frame_rate.num as i32);
        encoder.set_width(width);
        encoder.set_height(height);
        encoder.set_format(Pixel::YUV420P);
        encoder.set_time_base(encoder_time_base);
        encoder.set_frame_rate(Some(Rational::new(
            frame_rate.num as i32,
            frame_rate.den as i32,
        )));
        encoder.set_colorspace(color::Space::BT709);
        encoder.set_color_range(color::Range::MPEG);
        if global_header {
            encoder.set_flags(ffmpeg::codec::Flags::GLOBAL_HEADER);
        }
        let mut settings = ffmpeg::Dictionary::new();
        settings.set("preset", &options.preset);
        settings.set("crf", &options.crf.to_string());
        let encoder = encoder
            .open_with(settings)
            .context("could not start the H.264 encoder")?;

        let mut stream = output.add_stream(codec)?;
        stream.set_parameters(&encoder);
        stream.set_time_base(encoder_time_base);
        output.write_header()?;
        let stream_time_base = output.stream(0).unwrap().time_base();

        let mut converter = scaling::Context::get(
            Pixel::RGBA,
            width,
            height,
            Pixel::YUV420P,
            width,
            height,
            scaling::Flags::BILINEAR,
        )?;
        // swscale defaults to BT.601; the compositor works in BT.709 limited range.
        unsafe {
            let bt709 = ffmpeg::ffi::sws_getCoefficients(ffmpeg::ffi::SWS_CS_ITU709);
            ffmpeg::ffi::sws_setColorspaceDetails(
                converter.as_mut_ptr(),
                bt709,
                1,
                bt709,
                0,
                0,
                1 << 16,
                1 << 16,
            );
        }

        Ok(VideoWriter {
            output,
            encoder,
            converter,
            rgba: ffmpeg::frame::Video::new(Pixel::RGBA, width, height),
            yuv: ffmpeg::frame::Video::new(Pixel::YUV420P, width, height),
            encoder_time_base,
            stream_time_base,
            next_pts: 0,
        })
    }

    /// Appends one frame of tightly packed RGBA rows.
    pub fn write_rgba(&mut self, pixels: &[u8]) -> Result<()> {
        let row = self.rgba.width() as usize * 4;
        anyhow::ensure!(
            pixels.len() == row * self.rgba.height() as usize,
            "frame has the wrong size"
        );
        let stride = self.rgba.stride(0);
        for (dst, src) in self
            .rgba
            .data_mut(0)
            .chunks_exact_mut(stride)
            .zip(pixels.chunks_exact(row))
        {
            dst[..row].copy_from_slice(src);
        }
        self.converter.run(&self.rgba, &mut self.yuv)?;
        self.submit()
    }

    /// Appends one frame that `fill` draws straight into the encoder's
    /// YUV 4:2:0 planes (`[y, u, v]` with their strides), with no extra copy.
    pub fn write_yuv420(&mut self, fill: impl FnOnce([&mut [u8]; 3], [usize; 3])) -> Result<()> {
        let height = self.yuv.height() as usize;
        let strides = [self.yuv.stride(0), self.yuv.stride(1), self.yuv.stride(2)];
        // SAFETY: the frame is made exclusively writable first, and the three
        // planes are distinct allocations of at least `stride * rows` bytes.
        let planes = unsafe {
            let frame = self.yuv.as_mut_ptr();
            let status = ffmpeg::ffi::av_frame_make_writable(frame);
            anyhow::ensure!(
                status >= 0,
                "could not get a writable frame: {}",
                ffmpeg::Error::from(status)
            );
            let rows = [height, height.div_ceil(2), height.div_ceil(2)];
            [0, 1, 2]
                .map(|i| std::slice::from_raw_parts_mut((*frame).data[i], strides[i] * rows[i]))
        };
        fill(planes, strides);
        self.submit()
    }

    fn submit(&mut self) -> Result<()> {
        self.yuv.set_pts(Some(self.next_pts));
        self.next_pts += 1;
        self.encoder.send_frame(&self.yuv)?;
        self.drain()
    }

    /// Flushes the encoder and finalizes the file.
    pub fn finish(mut self) -> Result<()> {
        self.encoder.send_eof()?;
        self.drain()?;
        self.output.write_trailer()?;
        Ok(())
    }

    fn drain(&mut self) -> Result<()> {
        let mut packet = ffmpeg::Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            packet.set_stream(0);
            packet.rescale_ts(self.encoder_time_base, self.stream_time_base);
            packet.write_interleaved(&mut self.output)?;
        }
        Ok(())
    }
}
