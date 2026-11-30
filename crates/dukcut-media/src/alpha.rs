//! Sources with transparency: which ones have it, and how their pictures
//! reach the compositor as 8-bit 4:2:0 with a full-size alpha plane.
//!
//! Every format dukcut reads with an alpha channel (ProRes 4444, PNG,
//! QuickTime Animation, GIF, VP8 and VP9 with alpha) stores straight
//! (unpremultiplied) colour, which is what the compositor blends, so the
//! colour is kept as it is. Two things would still put fringes on edges:
//! the colour that fully transparent pixels happen to hold (black, white)
//! being averaged into their neighbours when chroma is subsampled or the
//! picture is scaled. So chroma is subsampled weighted by alpha
//! ([`subsample`]), and fully transparent pixels take the colour of the
//! visible ones next to them ([`bleed`]), which leaves what is shown alone.

use ffmpeg::format::Pixel;
use ffmpeg_next as ffmpeg;

/// Whether pictures in `format` can carry transparency: an alpha component,
/// or a palette (whose entries may have one).
pub(crate) fn has_alpha(format: Pixel) -> bool {
    format.descriptor().is_some_and(|descriptor| {
        let flags = unsafe { (*descriptor.as_ptr()).flags };
        flags & ffmpeg::ffi::AV_PIX_FMT_FLAG_PAL as u64 != 0
            || flags & ffmpeg::ffi::AV_PIX_FMT_FLAG_ALPHA as u64 != 0
    })
}

/// Transparency a video stream has, as far as its container tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StreamAlpha {
    /// None: the pictures are opaque.
    None,
    /// In the pixel format of the decoded pictures.
    Pixels,
    /// In a side stream of VP8 or VP9 (WebM's `alpha_mode`), which only
    /// libvpx's decoders read: with the decoder to open, or `None` when
    /// this build has none and the pictures come out opaque.
    Side(Option<&'static str>),
}

impl StreamAlpha {
    pub fn of(stream: &ffmpeg::Stream) -> Self {
        let parameters = stream.parameters();
        let id = parameters.id();
        let format = Pixel::from(unsafe {
            std::mem::transmute::<i32, ffmpeg::ffi::AVPixelFormat>((*parameters.as_ptr()).format)
        });
        let side = stream.metadata().get("alpha_mode") == Some("1");
        let libvpx = match id {
            ffmpeg::codec::Id::VP9 => Some("libvpx-vp9"),
            ffmpeg::codec::Id::VP8 => Some("libvpx"),
            _ => None,
        };
        match (side, libvpx) {
            (true, Some(name)) => {
                crate::init();
                StreamAlpha::Side(ffmpeg::decoder::find_by_name(name).map(|_| name))
            }
            _ if has_alpha(format) => StreamAlpha::Pixels,
            _ => StreamAlpha::None,
        }
    }

    /// Whether the file has transparency at all.
    pub fn present(self) -> bool {
        self != StreamAlpha::None
    }

    /// Whether it has transparency this build cannot decode.
    pub fn lost(self) -> bool {
        self == StreamAlpha::Side(None)
    }
}

/// Makes 8-bit 4:2:0 with alpha (`dst`) from 8-bit 4:4:4 with alpha
/// (`src`) of the same size: luma and alpha are copied, and each chroma
/// sample is the mean of its 2×2 block weighted by alpha, so the colour of
/// transparent pixels does not tint the visible ones beside them.
pub(crate) fn subsample(src: &ffmpeg::frame::Video, dst: &mut ffmpeg::frame::Video) {
    let (width, height) = (src.width() as usize, src.height() as usize);
    for plane in [0, 3] {
        let (from, to) = (src.stride(plane), dst.stride(plane));
        for row in 0..height {
            let line = &src.data(plane)[row * from..][..width];
            dst.data_mut(plane)[row * to..][..width].copy_from_slice(line);
        }
    }
    let alpha = |x: usize, y: usize| src.data(3)[y * src.stride(3) + x] as u32;
    for plane in 1..3 {
        let stride = dst.stride(plane);
        for cy in 0..height.div_ceil(2) {
            for cx in 0..width.div_ceil(2) {
                let (mut weighted, mut weights, mut plain) = (0u32, 0u32, 0u32);
                for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (x, y) = ((2 * cx + x).min(width - 1), (2 * cy + y).min(height - 1));
                    let value = src.data(plane)[y * src.stride(plane) + x] as u32;
                    let a = alpha(x, y);
                    weighted += value * a;
                    weights += a;
                    plain += value;
                }
                dst.data_mut(plane)[cy * stride + cx] = match weights {
                    0 => (plain + 2) / 4,
                    _ => (weighted + weights / 2) / weights,
                } as u8;
            }
        }
    }
}

/// Gives the fully transparent pixels of an 8-bit 4:2:0 picture with alpha
/// next to visible ones the colour of those, weighted by their alpha (and
/// the same for chroma samples, by the alpha of their 2×2 blocks). What is
/// shown does not change; scaling the picture then mixes only colours that
/// belong at its edges.
pub(crate) fn bleed(frame: &mut ffmpeg::frame::Video) {
    let (width, height) = (frame.width() as usize, frame.height() as usize);
    let alpha_stride = frame.stride(3);
    let alpha: Vec<u8> = (0..height)
        .flat_map(|row| frame.data(3)[row * alpha_stride..][..width].to_vec())
        .collect();
    if !alpha.contains(&0) {
        return;
    }
    // A decoder's own picture, handed on as it is, gets a copy to write.
    if unsafe { ffmpeg::ffi::av_frame_make_writable(frame.as_mut_ptr()) } < 0 {
        return;
    }
    let stride = frame.stride(0);
    spread(frame.data_mut(0), stride, width, height, |x, y| {
        alpha[y * width + x] as u32
    });
    let (chroma_width, chroma_height) = (width.div_ceil(2), height.div_ceil(2));
    let cover: Vec<u32> = (0..chroma_height)
        .flat_map(|cy| {
            let alpha = &alpha;
            (0..chroma_width).map(move |cx| {
                let at = |x: usize, y: usize| alpha[y.min(height - 1) * width + x.min(width - 1)];
                [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .into_iter()
                    .map(|(x, y)| at(2 * cx + x, 2 * cy + y) as u32)
                    .sum()
            })
        })
        .collect();
    for plane in 1..3 {
        let stride = frame.stride(plane);
        spread(
            frame.data_mut(plane),
            stride,
            chroma_width,
            chroma_height,
            |x, y| cover[y * chroma_width + x],
        );
    }
}

/// Sets each sample of `plane` whose weight is 0 to the weighted mean of
/// its eight neighbours that have weight, if any. Only samples of weight 0
/// are written and only samples with weight are read, so it works in place.
fn spread(
    plane: &mut [u8],
    stride: usize,
    width: usize,
    height: usize,
    weight: impl Fn(usize, usize) -> u32,
) {
    for y in 0..height {
        for x in 0..width {
            if weight(x, y) != 0 {
                continue;
            }
            let (mut sum, mut weights) = (0u32, 0u32);
            for ny in y.saturating_sub(1)..(y + 2).min(height) {
                for nx in x.saturating_sub(1)..(x + 2).min(width) {
                    let w = weight(nx, ny);
                    sum += plane[ny * stride + nx] as u32 * w;
                    weights += w;
                }
            }
            if let Some(mean) = (sum + weights / 2).checked_div(weights) {
                plane[y * stride + x] = mean as u8;
            }
        }
    }
}

/// Copies the alpha of a decoded picture in any format with an alpha
/// component into the alpha plane of `dst` (8-bit, the same size).
pub(crate) fn copy_alpha(src: &ffmpeg::frame::Video, dst: &mut ffmpeg::frame::Video) {
    let Some(descriptor) = src.format().descriptor() else {
        return;
    };
    let pointer = descriptor.as_ptr();
    let components = unsafe { (*pointer).nb_components } as usize;
    if !matches!(components, 2 | 4) {
        return;
    }
    let depth = unsafe { (*pointer).comp[components - 1].depth } as u32;
    let (width, height) = (src.width() as usize, src.height() as usize);
    let mut line = vec![0u16; width];
    let stride = dst.stride(3);
    for y in 0..height {
        unsafe {
            let frame = src.as_ptr();
            ffmpeg::ffi::av_read_image_line2(
                line.as_mut_ptr() as *mut std::ffi::c_void,
                (*frame).data.as_ptr() as *mut *const u8,
                (*frame).linesize.as_ptr(),
                pointer,
                0,
                y as i32,
                components as i32 - 1,
                width as i32,
                0,
                2,
            );
        }
        let out = &mut dst.data_mut(3)[y * stride..][..width];
        for (out, &value) in out.iter_mut().zip(&line) {
            *out = match depth {
                ..=8 => value as u8,
                _ => (value >> (depth - 8)) as u8,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(format: Pixel, width: u32, height: u32) -> ffmpeg::frame::Video {
        crate::init();
        ffmpeg::frame::Video::new(format, width, height)
    }

    #[test]
    fn chroma_of_transparent_pixels_does_not_tint_their_neighbours() {
        // A red pixel beside three clear black ones in one 2×2 block.
        let mut src = picture(Pixel::YUVA444P, 2, 2);
        let pixels = [
            [81, 90, 240, 255],
            [16, 128, 128, 0],
            [16, 128, 128, 0],
            [16, 128, 128, 0],
        ];
        for plane in 0..4 {
            let stride = src.stride(plane);
            for (i, pixel) in pixels.iter().enumerate() {
                src.data_mut(plane)[(i / 2) * stride + i % 2] = pixel[plane];
            }
        }
        let mut dst = picture(Pixel::YUVA420P, 2, 2);
        subsample(&src, &mut dst);
        assert_eq!((dst.data(1)[0], dst.data(2)[0]), (90, 240));
        assert_eq!(dst.data(3)[0], 255);
        assert_eq!(dst.data(3)[1], 0);
    }

    #[test]
    fn clear_pixels_take_the_colour_of_visible_neighbours() {
        let mut frame = picture(Pixel::YUVA420P, 4, 2);
        for plane in 0..4 {
            frame.data_mut(plane).fill(0);
        }
        // The left half is visible and red, the right half clear black.
        for row in 0..2 {
            let (y, a) = (frame.stride(0), frame.stride(3));
            frame.data_mut(0)[row * y..][..2].copy_from_slice(&[81, 81]);
            frame.data_mut(0)[row * y + 2..][..2].copy_from_slice(&[16, 16]);
            frame.data_mut(3)[row * a..][..2].copy_from_slice(&[255, 255]);
        }
        frame.data_mut(1)[..2].copy_from_slice(&[90, 128]);
        frame.data_mut(2)[..2].copy_from_slice(&[240, 128]);
        bleed(&mut frame);
        let y = frame.stride(0);
        assert_eq!(frame.data(0)[2], 81, "next to the red");
        assert_eq!(frame.data(0)[3], 16, "two pixels off, left alone");
        assert_eq!(frame.data(0)[y], 81);
        assert_eq!((frame.data(1)[1], frame.data(2)[1]), (90, 240));
        assert_eq!(frame.data(3)[2], 0, "alpha stays as it was");
    }
}
