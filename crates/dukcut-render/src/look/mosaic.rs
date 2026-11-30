//! A mosaic: the picture as flat blocks, each the mean of what it covers.

use rayon::prelude::*;

use super::{PARALLEL_WORK, Picture};

/// See [`pixelate`]. The default changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pixelate {
    /// The side of a block, in pixels of the picture.
    pub size: f32,
    /// A point where four blocks meet, in pixels of the picture.
    pub origin: [f32; 2],
}

impl Pixelate {
    pub fn is_neutral(&self) -> bool {
        self.block() < 2
    }

    /// The side of a block in pixels: `size` to the nearest even count, so
    /// that a block of luma holds whole chroma samples.
    pub fn block(&self) -> usize {
        let half = (self.size.max(0.0) / 2.0).round();
        match half.is_finite() {
            true => 2 * half as usize,
            false => 0,
        }
    }
}

/// Turns `picture` into square blocks `mosaic.block()` pixels on a side,
/// laid out so that four meet at `mosaic.origin` (to the nearest even
/// pixel). Each block takes the mean of the luma under it, and the mean
/// of the chroma samples it holds, rounded: a flat block keeps its color
/// exactly. Blocks cut by the picture's edges take the mean of the part
/// inside. On a picture with transparency the colors are weighted by
/// opacity, so clear pixels do not tint a block, and each block is as
/// opaque as the mean of its pixels.
pub fn pixelate(picture: &mut Picture, mosaic: &Pixelate) {
    let block = mosaic.block();
    let (w, h) = (picture.width as usize, picture.height as usize);
    if block < 2 || w == 0 || h == 0 {
        return;
    }
    let even = |v: f32| 2 * (v / 2.0).round() as i64;
    let [ox, oy] = mosaic.origin.map(even);
    let (cw, ch) = picture.chroma_size();
    let luma = Grid {
        columns: spans(w, ox, block),
        rows: spans(h, oy, block),
        width: w,
    };
    let chroma = Grid {
        columns: spans(cw, ox / 2, block / 2),
        rows: spans(ch, oy / 2, block / 2),
        width: cw,
    };
    let parallel = w * h >= PARALLEL_WORK;
    let Some(alpha) = picture.alpha.as_deref() else {
        for (p, plane) in picture.planes.iter_mut().enumerate() {
            let grid = if p == 0 { &luma } else { &chroma };
            let means = grid.means(plane, |_| 1, 0, parallel);
            grid.fill(plane, &means, parallel);
        }
        return;
    };
    // Each chroma sample weighs as much as the opacity of its 2×2 block.
    let block_opacity: Vec<u64> = (0..cw * ch)
        .map(|n| {
            let (x, y) = (n % cw * 2, n / cw * 2);
            let (x1, y1) = ((x + 1).min(w - 1), (y + 1).min(h - 1));
            [y * w + x, y * w + x1, y1 * w + x, y1 * w + x1]
                .iter()
                .map(|&i| alpha[i] as u64)
                .sum()
        })
        .collect();
    let opaque = luma.means(alpha, |_| 1, 0, parallel);
    let colors = [
        luma.means(&picture.planes[0], |i| alpha[i] as u64, 16, parallel),
        chroma.means(&picture.planes[1], |i| block_opacity[i], 128, parallel),
        chroma.means(&picture.planes[2], |i| block_opacity[i], 128, parallel),
    ];
    for (p, (plane, means)) in picture.planes.iter_mut().zip(&colors).enumerate() {
        let grid = if p == 0 { &luma } else { &chroma };
        grid.fill(plane, means, parallel);
    }
    let alpha = picture.alpha.as_mut().expect("checked above");
    luma.fill(alpha, &opaque, parallel);
}

/// The `[start, end)` of each block along a side `length` samples long
/// whose blocks are `block` samples and have an edge at `origin`, cut to
/// the side.
fn spans(length: usize, origin: i64, block: usize) -> Vec<(usize, usize)> {
    let b = block as i64;
    let mut start = origin.rem_euclid(b);
    if start > 0 {
        start -= b;
    }
    let mut out = Vec::new();
    while start < length as i64 {
        let end = start + b;
        out.push((start.max(0) as usize, end.min(length as i64) as usize));
        start = end;
    }
    out
}

/// The blocks of one plane.
struct Grid {
    columns: Vec<(usize, usize)>,
    rows: Vec<(usize, usize)>,
    /// Samples in a row of the plane, with no padding.
    width: usize,
}

impl Grid {
    /// The weighted mean of each block of `plane`, row by row of blocks,
    /// each sample `i` weighing `weight(i)`; `empty` where nothing weighs.
    fn means(
        &self,
        plane: &[u8],
        weight: impl Fn(usize) -> u64 + Sync,
        empty: u8,
        parallel: bool,
    ) -> Vec<u8> {
        let row = |&(top, bottom): &(usize, usize)| -> Vec<u8> {
            self.columns
                .iter()
                .map(|&(left, right)| {
                    let (mut sum, mut weights) = (0u64, 0u64);
                    for y in top..bottom {
                        let from = y * self.width + left;
                        for (i, &value) in (from..).zip(&plane[from..y * self.width + right]) {
                            let weight = weight(i);
                            sum += value as u64 * weight;
                            weights += weight;
                        }
                    }
                    match weights {
                        0 => empty,
                        _ => ((sum + weights / 2) / weights) as u8,
                    }
                })
                .collect()
        };
        match parallel {
            true => self.rows.par_iter().flat_map_iter(row).collect(),
            false => self.rows.iter().flat_map(row).collect(),
        }
    }

    /// Sets every sample of `plane` to the mean of its block, `means` as
    /// [`Grid::means`] gives them.
    fn fill(&self, plane: &mut [u8], means: &[u8], parallel: bool) {
        let count = self.columns.len();
        let block_of: Vec<usize> = (self.rows.iter().enumerate())
            .flat_map(|(n, &(top, bottom))| std::iter::repeat_n(n, bottom - top))
            .collect();
        let row = |(y, line): (usize, &mut [u8])| {
            let means = &means[block_of[y] * count..][..count];
            for (&(left, right), &mean) in self.columns.iter().zip(means) {
                line[left..right].fill(mean);
            }
        };
        let plane = &mut plane[..self.width * block_of.len()];
        match parallel {
            true => plane.par_chunks_mut(self.width).enumerate().for_each(row),
            false => plane.chunks_mut(self.width).enumerate().for_each(row),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_laid_out_from_the_origin_and_cut_to_the_side() {
        assert_eq!(spans(10, 0, 4), [(0, 4), (4, 8), (8, 10)]);
        assert_eq!(spans(10, 6, 4), [(0, 2), (2, 6), (6, 10)]);
        assert_eq!(spans(10, -2, 4), [(0, 2), (2, 6), (6, 10)]);
        assert_eq!(spans(3, 2, 2), [(0, 2), (2, 3)]);
    }

    #[test]
    fn each_block_is_the_rounded_mean_of_its_pixels() {
        // A 4×2 picture of luma 0..8, blocks of 2 from the corner.
        let mut picture = Picture {
            width: 4,
            height: 2,
            planes: [
                vec![10, 20, 30, 41, 50, 60, 70, 80],
                vec![100, 200],
                vec![1, 3],
            ],
            alpha: None,
        };
        pixelate(
            &mut picture,
            &Pixelate {
                size: 2.0,
                origin: [0.0, 0.0],
            },
        );
        // (10 + 20 + 50 + 60) / 4 = 35; (30 + 41 + 70 + 80) / 4 = 55.25.
        assert_eq!(picture.planes[0], [35, 35, 55, 55, 35, 35, 55, 55]);
        assert_eq!(picture.planes[1], [100, 200], "one chroma sample a block");
    }

    #[test]
    fn clear_pixels_do_not_tint_a_block() {
        let mut picture = Picture {
            width: 2,
            height: 2,
            planes: [vec![200, 16, 200, 16], vec![90], vec![160]],
            alpha: Some(vec![255, 0, 255, 0]),
        };
        let mosaic = Pixelate {
            size: 2.0,
            origin: [0.0, 0.0],
        };
        pixelate(&mut picture, &mosaic);
        assert_eq!(picture.planes[0], [200; 4]);
        assert_eq!(picture.alpha, Some(vec![128; 4]));
        assert!(
            Pixelate {
                size: 0.9,
                ..mosaic
            }
            .is_neutral()
        );
    }
}
