//! Animated GIF output.
//!
//! A GIF has at most 256 colors per picture. One palette is chosen for the
//! whole animation from a sample of its pictures (median cut over a color
//! histogram, like FFmpeg's `palettegen`), so colors do not flicker from one
//! picture to the next, and every picture is mapped onto it with ordered
//! (Bayer) dithering, which hides banding in gradients without the crawling
//! noise and larger files that error diffusion gives an animation. This is
//! done here rather than with libavfilter, which the static FFmpeg the
//! release links does not include.

use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::FrameRate;
use ffmpeg::format::Pixel;
use ffmpeg::software::scaling;
use ffmpeg::{Rational, frame};
use ffmpeg_next as ffmpeg;

/// Colors in the palette; the last of the 256 entries is left transparent,
/// so the encoder can leave unchanged pixels out of later pictures.
const COLORS: usize = 255;
/// GIF delays count hundredths of a second.
const TICKS: i64 = 100;
/// How far dithering moves a color, in 8-bit steps from its lowest to its
/// highest offset.
const DITHER_SPREAD: f32 = 16.0;

pub struct GifWriter {
    output: ffmpeg::format::context::Output,
    encoder: ffmpeg::encoder::Video,
    stream: usize,
    stream_time_base: Rational,
    fps: FrameRate,
    /// What the compositor paints: 8-bit YUV 4:2:0 at the source size.
    picture: frame::Video,
    /// The picture at the GIF's size in full-range RGB.
    rgb: frame::Video,
    scaler: scaling::Context,
    indexed: frame::Video,
    histogram: Histogram,
    /// Set by the first written picture.
    mapper: Option<Mapper>,
    next_frame: i64,
}

impl GifWriter {
    /// A GIF of `size` pictures at `fps`, made from pictures of `source` size.
    pub fn create(
        path: impl AsRef<Path>,
        source: (u32, u32),
        size: (u32, u32),
        fps: FrameRate,
    ) -> Result<Self> {
        crate::init();
        let path = path.as_ref();
        let codec =
            ffmpeg::encoder::find_by_name("gif").context("this FFmpeg build has no GIF encoder")?;
        let mut output = ffmpeg::format::output(path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        let mut encoder = ffmpeg::codec::Context::new_with_codec(codec)
            .encoder()
            .video()?;
        let time_base = Rational::new(1, TICKS as i32);
        encoder.set_width(size.0);
        encoder.set_height(size.1);
        encoder.set_format(Pixel::PAL8);
        encoder.set_time_base(time_base);
        encoder.set_frame_rate(Some(Rational::new(fps.num as i32, fps.den as i32)));
        let encoder = encoder
            .open_as(codec)
            .context("could not start the GIF encoder")?;
        let mut stream = output.add_stream(codec)?;
        stream.set_parameters(&encoder);
        stream.set_time_base(time_base);
        let stream = stream.index();
        output.write_header()?;
        let stream_time_base = output.stream(stream).unwrap().time_base();

        let mut scaler = scaling::Context::get(
            Pixel::YUV420P,
            source.0,
            source.1,
            Pixel::RGB24,
            size.0,
            size.1,
            scaling::Flags::BICUBIC
                | scaling::Flags::ACCURATE_RND
                | scaling::Flags::FULL_CHR_H_INT
                | scaling::Flags::FULL_CHR_H_INP,
        )?;
        // The compositor's pictures are BT.709 limited range; GIF is full-range RGB.
        unsafe {
            let bt709 = ffmpeg::ffi::sws_getCoefficients(ffmpeg::ffi::SWS_CS_ITU709);
            let status = ffmpeg::ffi::sws_setColorspaceDetails(
                scaler.as_mut_ptr(),
                bt709,
                0,
                bt709,
                1,
                0,
                1 << 16,
                1 << 16,
            );
            anyhow::ensure!(status >= 0, "could not set up the color conversion");
        }
        Ok(GifWriter {
            output,
            encoder,
            stream,
            stream_time_base,
            fps,
            picture: frame::Video::new(Pixel::YUV420P, source.0, source.1),
            rgb: frame::Video::new(Pixel::RGB24, size.0, size.1),
            scaler,
            indexed: frame::Video::new(Pixel::PAL8, size.0, size.1),
            histogram: Histogram::new(),
            mapper: None,
            next_frame: 0,
        })
    }

    /// Lets the palette see a picture, painted by `draw` as in
    /// [`Writer::write_video`](crate::Writer::write_video), without adding
    /// it to the animation. Only pictures given before the first
    /// [`write_video`](Self::write_video) count.
    pub fn sample(
        &mut self,
        draw: impl FnOnce([&mut [u8]; 3], [usize; 3]) -> Result<()>,
    ) -> Result<()> {
        self.paint(draw)?;
        self.histogram.add(&self.rgb);
        Ok(())
    }

    /// Appends one picture, painted by `draw` into YUV 4:2:0 planes.
    pub fn write_video(
        &mut self,
        draw: impl FnOnce([&mut [u8]; 3], [usize; 3]) -> Result<()>,
    ) -> Result<()> {
        self.paint(draw)?;
        if self.mapper.is_none() {
            if self.histogram.is_empty() {
                self.histogram.add(&self.rgb);
            }
            self.mapper = Some(Mapper::new(self.histogram.palette(COLORS)));
        }
        let mapper = self.mapper.as_mut().unwrap();
        let status = unsafe { ffmpeg::ffi::av_frame_make_writable(self.indexed.as_mut_ptr()) };
        anyhow::ensure!(status >= 0, "could not get a writable frame");
        mapper.map(&self.rgb, &mut self.indexed);

        let pts = |frame: i64| frame * TICKS * self.fps.den as i64 / self.fps.num as i64;
        self.indexed.set_pts(Some(pts(self.next_frame)));
        let duration = pts(self.next_frame + 1) - pts(self.next_frame);
        self.next_frame += 1;
        self.encoder.send_frame(&self.indexed)?;
        self.drain(Some(duration))
    }

    pub fn finish(mut self) -> Result<()> {
        self.encoder.send_eof()?;
        self.drain(None)?;
        self.output.write_trailer()?;
        Ok(())
    }

    /// Paints the YUV picture and converts it to RGB at the GIF's size.
    fn paint(&mut self, draw: impl FnOnce([&mut [u8]; 3], [usize; 3]) -> Result<()>) -> Result<()> {
        let height = self.picture.height() as usize;
        let strides = [0, 1, 2].map(|i| self.picture.stride(i));
        // SAFETY: as in Writer::write_video.
        let planes = unsafe {
            let frame = self.picture.as_mut_ptr();
            let status = ffmpeg::ffi::av_frame_make_writable(frame);
            anyhow::ensure!(status >= 0, "could not get a writable frame");
            let rows = [height, height.div_ceil(2), height.div_ceil(2)];
            [0, 1, 2]
                .map(|i| std::slice::from_raw_parts_mut((*frame).data[i], strides[i] * rows[i]))
        };
        draw(planes, strides)?;
        self.scaler.run(&self.picture, &mut self.rgb)?;
        Ok(())
    }

    fn drain(&mut self, duration: Option<i64>) -> Result<()> {
        let mut packet = ffmpeg::Packet::empty();
        while self.encoder.receive_packet(&mut packet).is_ok() {
            if let Some(duration) = duration {
                packet.set_duration(duration);
            }
            packet.set_stream(self.stream);
            packet.rescale_ts(Rational::new(1, TICKS as i32), self.stream_time_base);
            packet.write_interleaved(&mut self.output)?;
        }
        Ok(())
    }
}

/// Bits kept per channel when counting colors.
const HISTOGRAM_BITS: u32 = 5;
const SIDE: usize = 1 << HISTOGRAM_BITS;

#[derive(Clone, Copy, Default)]
struct Bin {
    count: u64,
    sum: [u64; 3],
}

/// How often each color occurs, colors grouped into 32×32×32 cells.
struct Histogram {
    bins: Vec<Bin>,
}

impl Histogram {
    fn new() -> Self {
        Histogram {
            bins: vec![Bin::default(); SIDE * SIDE * SIDE],
        }
    }

    fn is_empty(&self) -> bool {
        self.bins.iter().all(|bin| bin.count == 0)
    }

    fn add(&mut self, rgb: &frame::Video) {
        let (width, height, stride) = (rgb.width() as usize, rgb.height() as usize, rgb.stride(0));
        let data = rgb.data(0);
        for y in 0..height {
            for pixel in data[y * stride..][..width * 3].as_chunks::<3>().0 {
                let cell = |c: u8| (c >> (8 - HISTOGRAM_BITS)) as usize;
                let bin = &mut self.bins
                    [(cell(pixel[0]) * SIDE + cell(pixel[1])) * SIDE + cell(pixel[2])];
                bin.count += 1;
                for (sum, c) in bin.sum.iter_mut().zip(pixel) {
                    *sum += *c as u64;
                }
            }
        }
    }

    /// Up to `size` colors that represent the histogram: median cut, each
    /// color the average of the pixels in its box.
    fn palette(&self, size: usize) -> Vec<[u8; 3]> {
        let cells: Vec<([u8; 3], Bin)> = self
            .bins
            .iter()
            .enumerate()
            .filter(|(_, bin)| bin.count > 0)
            .map(|(index, bin)| {
                let cell = [index / (SIDE * SIDE), index / SIDE % SIDE, index % SIDE];
                (cell.map(|c| c as u8), *bin)
            })
            .collect();
        let mut boxes = vec![cells];
        while boxes.len() < size {
            // Split the box whose pixels spread the most along one axis,
            // weighted by how many there are.
            let best = boxes
                .iter()
                .enumerate()
                .filter(|(_, cells)| cells.len() > 1)
                .map(|(index, cells)| {
                    let (axis, extent) = longest_axis(cells);
                    let count: u64 = cells.iter().map(|(_, bin)| bin.count).sum();
                    (index, axis, extent as u64 * count)
                })
                .max_by_key(|(_, _, score)| *score);
            let Some((index, axis, _)) = best else { break };
            let mut cells = boxes.swap_remove(index);
            cells.sort_unstable_by_key(|(cell, _)| cell[axis]);
            let total: u64 = cells.iter().map(|(_, bin)| bin.count).sum();
            let mut seen = 0;
            let mut split = 1;
            for (at, (_, bin)) in cells.iter().enumerate() {
                seen += bin.count;
                if seen * 2 >= total {
                    split = (at + 1).clamp(1, cells.len() - 1);
                    break;
                }
            }
            let rest = cells.split_off(split);
            boxes.push(cells);
            boxes.push(rest);
        }
        boxes
            .iter()
            .map(|cells| {
                let count: u64 = cells.iter().map(|(_, bin)| bin.count).sum();
                [0, 1, 2].map(|c| {
                    let sum: u64 = cells.iter().map(|(_, bin)| bin.sum[c]).sum();
                    ((sum + count / 2) / count.max(1)) as u8
                })
            })
            .collect()
    }
}

fn longest_axis(cells: &[([u8; 3], Bin)]) -> (usize, u8) {
    (0..3)
        .map(|axis| {
            let low = cells.iter().map(|(cell, _)| cell[axis]).min().unwrap_or(0);
            let high = cells.iter().map(|(cell, _)| cell[axis]).max().unwrap_or(0);
            (axis, high - low)
        })
        .max_by_key(|(_, extent)| *extent)
        .unwrap()
}

/// The classic 8×8 ordered-dither matrix, values 0..64.
const BAYER: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

/// Maps RGB pixels to palette indices, remembering the nearest palette
/// color of each 64×64×64 cell it has looked up.
struct Mapper {
    palette: Vec<[u8; 3]>,
    nearest: Vec<u8>,
    known: Vec<bool>,
    offsets: [[i16; 8]; 8],
}

impl Mapper {
    fn new(palette: Vec<[u8; 3]>) -> Self {
        let offsets = BAYER.map(|row| {
            row.map(|value| ((value as f32 + 0.5) / 64.0 - 0.5) * DITHER_SPREAD)
                .map(|offset| offset.round() as i16)
        });
        Mapper {
            palette,
            nearest: vec![0; 1 << 18],
            known: vec![false; 1 << 18],
            offsets,
        }
    }

    fn index(&mut self, rgb: [u8; 3]) -> u8 {
        let cell =
            ((rgb[0] as usize >> 2) << 12) | ((rgb[1] as usize >> 2) << 6) | (rgb[2] as usize >> 2);
        if !self.known[cell] {
            // The middle of the cell.
            let center = rgb.map(|c| (c & 0xfc) as i32 + 2);
            let distance = |color: &[u8; 3]| -> i32 {
                (0..3).map(|c| (color[c] as i32 - center[c]).pow(2)).sum()
            };
            let (best, _) = self
                .palette
                .iter()
                .enumerate()
                .min_by_key(|(_, color)| distance(color))
                .unwrap();
            self.nearest[cell] = best as u8;
            self.known[cell] = true;
        }
        self.nearest[cell]
    }

    fn map(&mut self, rgb: &frame::Video, indexed: &mut frame::Video) {
        let (width, height) = (rgb.width() as usize, rgb.height() as usize);
        let (source, source_stride) = (rgb.data(0), rgb.stride(0));
        let stride = indexed.stride(0);
        let pixels = indexed.data_mut(0);
        for y in 0..height {
            let row = &source[y * source_stride..][..width * 3];
            for (x, pixel) in row.as_chunks::<3>().0.iter().enumerate() {
                let offset = self.offsets[y % 8][x % 8];
                let dithered = [0, 1, 2].map(|c| (pixel[c] as i16 + offset).clamp(0, 255) as u8);
                pixels[y * stride + x] = self.index(dithered);
            }
        }
        // AARRGGBB in native byte order; unused entries are transparent.
        // SAFETY: FFmpeg allocates the 256 entries of a PAL8 frame's palette
        // with the frame, which the caller made writable.
        let palette = unsafe {
            let data = (*indexed.as_mut_ptr()).data[1];
            assert!(!data.is_null(), "PAL8 frame without a palette");
            std::slice::from_raw_parts_mut(data, 1024)
        };
        for (index, entry) in palette.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let value = match self.palette.get(index) {
                Some([r, g, b]) => 0xff00_0000 | (*r as u32) << 16 | (*g as u32) << 8 | *b as u32,
                None => 0,
            };
            entry.copy_from_slice(&value.to_ne_bytes());
        }
    }
}
