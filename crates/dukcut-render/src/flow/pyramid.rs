//! Luma at full size and at halves of it, down to a size where a few
//! blocks cover the picture, for finding large motions coarse to fine.

use crate::Yuv420;

/// The smallest width and height a level may have.
const SMALLEST: (usize, usize) = (32, 16);

/// One level of a [`Pyramid`]: a luma plane, tightly packed.
#[derive(Clone, Debug, Default)]
pub struct Plane {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Plane {
    /// The pixel at `(x, y)`, the nearest edge pixel outside the plane.
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> u8 {
        let x = x.clamp(0, self.width as i32 - 1) as usize;
        let y = y.clamp(0, self.height as i32 - 1) as usize;
        self.data[y * self.width + x]
    }

    /// The plane as a [`Luma`] view.
    pub(crate) fn view(&self) -> Luma<'_> {
        Luma {
            data: &self.data,
            stride: self.width,
            width: self.width,
            height: self.height,
        }
    }

    /// Half the size, each pixel the mean of 2×2, an odd last row or
    /// column pairing with itself.
    fn halve(&self, into: &mut Plane) {
        let (w, h) = (self.width, self.height);
        into.width = w.div_ceil(2);
        into.height = h.div_ceil(2);
        into.data.clear();
        into.data.reserve(into.width * into.height);
        for y in 0..into.height {
            let upper = &self.data[2 * y * w..][..w];
            let lower = &self.data[(2 * y + 1).min(h - 1) * w..][..w];
            into.data.extend((0..into.width).map(|x| {
                let (left, right) = (2 * x, (2 * x + 1).min(w - 1));
                let sum = upper[left] as u32
                    + upper[right] as u32
                    + lower[left] as u32
                    + lower[right] as u32;
                ((sum + 2) / 4) as u8
            }));
        }
    }
}

/// A borrowed luma plane with its stride.
#[derive(Clone, Copy)]
pub(crate) struct Luma<'a> {
    pub data: &'a [u8],
    pub stride: usize,
    pub width: usize,
    pub height: usize,
}

impl<'a> Luma<'a> {
    /// Plane `p` of a picture; chroma planes are half the size, rounded up.
    pub fn of(picture: &Yuv420<'a>, p: usize) -> Self {
        let (w, h) = (picture.width as usize, picture.height as usize);
        let (width, height) = match p {
            0 => (w, h),
            _ => (w.div_ceil(2), h.div_ceil(2)),
        };
        Luma {
            data: picture.planes[p],
            stride: picture.strides[p] as usize,
            width,
            height,
        }
    }

    /// The pixel at `(x, y)`, the nearest edge pixel outside the plane.
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> u8 {
        let x = x.clamp(0, self.width as i32 - 1) as usize;
        let y = y.clamp(0, self.height as i32 - 1) as usize;
        self.data[y * self.stride + x]
    }

    /// The value at `(x, y)` in sixteenths of a pixel, bilinear between
    /// the four pixels around it, times 256 (the weights add up to 256).
    /// Outside the plane, the nearest edge.
    #[inline]
    pub fn sample(&self, x: i32, y: i32) -> u32 {
        let (x0, x1, fx) = taps(x, self.width);
        let (y0, y1, fy) = taps(y, self.height);
        let (upper, lower) = (
            &self.data[y0 * self.stride..],
            &self.data[y1 * self.stride..],
        );
        let top = upper[x0] as u32 * (16 - fx) + upper[x1] as u32 * fx;
        let bottom = lower[x0] as u32 * (16 - fx) + lower[x1] as u32 * fx;
        top * (16 - fy) + bottom * fy
    }
}

/// The two pixels around position `at` (in sixteenths) along a line of
/// `size` pixels, and how far toward the second one it is, in sixteenths.
#[inline]
pub(crate) fn taps(at: i32, size: usize) -> (usize, usize, u32) {
    let whole = at >> 4;
    if whole < 0 {
        return (0, 0, 0);
    }
    let whole = whole as usize;
    if whole + 1 >= size {
        return (size - 1, size - 1, 0);
    }
    (whole, whole + 1, (at & 15) as u32)
}

/// The luma of a picture at full size and at each half of it down to
/// about 32×16.
#[derive(Clone, Debug, Default)]
pub struct Pyramid {
    pub(super) levels: Vec<Plane>,
}

impl Pyramid {
    /// Builds the pyramid of `picture`'s luma, reusing the buffers.
    pub fn build(&mut self, picture: &Yuv420<'_>) {
        let (w, h) = (picture.width as usize, picture.height as usize);
        if self.levels.is_empty() {
            self.levels.push(Plane::default());
        }
        let first = &mut self.levels[0];
        (first.width, first.height) = (w, h);
        first.data.clear();
        let stride = picture.strides[0] as usize;
        for y in 0..h {
            first
                .data
                .extend_from_slice(&picture.planes[0][y * stride..][..w]);
        }
        let mut count = 1;
        loop {
            let last = &self.levels[count - 1];
            let (lw, lh) = (last.width, last.height);
            if lw.div_ceil(2) < SMALLEST.0 || lh.div_ceil(2) < SMALLEST.1 {
                break;
            }
            if self.levels.len() == count {
                self.levels.push(Plane::default());
            }
            let (done, rest) = self.levels.split_at_mut(count);
            done[count - 1].halve(&mut rest[0]);
            count += 1;
        }
        self.levels.truncate(count);
    }

    /// The levels, full size first.
    pub fn levels(&self) -> &[Plane] {
        &self.levels
    }
}
