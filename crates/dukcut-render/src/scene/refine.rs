//! Frame-local adaptive lens and shutter sampling, before bloom.
use glam::Vec4;
use rayon::prelude::*;

#[derive(Default)]
pub(super) struct Refinement {
    mean: Vec<Vec4>,
    active: Vec<bool>,
}

impl Refinement {
    pub fn mask(&self) -> &[bool] {
        &self.active
    }

    pub fn resolve(&mut self, pixels: &mut [Vec4], width: usize, tolerance: f32) {
        if self.mean.is_empty() {
            self.mean.extend_from_slice(pixels);
        } else if self.active.is_empty() {
            // Keep a one-pixel guard around changing silhouettes. Include
            // premultiplied alpha so a dark edge on transparency still counts.
            let changed: Vec<bool> = self
                .mean
                .par_iter_mut()
                .zip(&*pixels)
                .map(|(a, b)| {
                    let different = (*a - *b).abs().max_element() > tolerance;
                    *a = (*a + *b) * 0.5;
                    different
                })
                .collect();
            let height = pixels.len() / width;
            self.active = (0..pixels.len())
                .into_par_iter()
                .map(|i| {
                    let (x, y) = (i % width, i / width);
                    (y.saturating_sub(1)..=(y + 1).min(height - 1)).any(|row| {
                        let base = row * width;
                        changed[base + x.saturating_sub(1)..=base + (x + 1).min(width - 1)]
                            .contains(&true)
                    })
                })
                .collect();
        } else {
            // Restore the estimated source before filtering. This keeps
            // light from stable emitters in the bloom of moving neighbours.
            pixels.par_iter_mut().enumerate().for_each(|(i, p)| {
                if !self.active[i] {
                    *p = self.mean[i];
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_alpha_edges_without_wrapping_rows_and_restores_stable_pixels() {
        let mut r = Refinement::default();
        let mut pixels = vec![Vec4::ZERO; 15];
        r.resolve(&mut pixels, 5, 0.02);
        pixels.fill(Vec4::splat(0.01));
        pixels[5].w = 1.;
        r.resolve(&mut pixels, 5, 0.02);
        assert_eq!(r.mask(), [true, true, false, false, false].repeat(3));
        pixels.fill(Vec4::ONE);
        r.resolve(&mut pixels, 5, 0.02);
        assert_eq!(pixels[1], Vec4::ONE);
        assert_eq!(pixels[4], Vec4::splat(0.005));
    }
}
