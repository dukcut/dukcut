//! RGB pictures for an agent to look at: frames, contact sheets, labels.

use std::path::Path;

use anyhow::{Context, Result};

/// An 8-bit RGB picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGB rows.
    pub pixels: Vec<u8>,
    /// How opaque each pixel is (straight alpha, rows of `width`), for a
    /// picture with transparency; `None` when it is opaque.
    pub alpha: Option<Vec<u8>>,
}

impl Image {
    pub fn new(width: u32, height: u32, color: [u8; 3]) -> Self {
        Image {
            width,
            height,
            pixels: color.repeat((width * height) as usize),
            alpha: None,
        }
    }

    /// Converts BT.709 limited-range planar YUV 4:2:0 with unpadded rows.
    pub fn from_yuv420(width: u32, height: u32, [y, u, v]: [&[u8]; 3]) -> Self {
        let (w, h) = (width as usize, height as usize);
        let chroma_width = w.div_ceil(2);
        let mut pixels = Vec::with_capacity(w * h * 3);
        for row in 0..h {
            for column in 0..w {
                let chroma = (row / 2) * chroma_width + column / 2;
                let luma = 1.164384 * (y[row * w + column] as f32 - 16.0);
                let (cb, cr) = (u[chroma] as f32 - 128.0, v[chroma] as f32 - 128.0);
                let rgb = [
                    luma + 1.792741 * cr,
                    luma - 0.213249 * cb - 0.532909 * cr,
                    luma + 2.112402 * cb,
                ];
                pixels.extend(rgb.map(|channel| channel.round().clamp(0.0, 255.0) as u8));
            }
        }
        Image {
            width,
            height,
            pixels,
            alpha: None,
        }
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let at = ((y * self.width + x) * 3) as usize;
        [self.pixels[at], self.pixels[at + 1], self.pixels[at + 2]]
    }

    fn fill(&mut self, x: u32, y: u32, width: u32, height: u32, color: [u8; 3]) {
        for row in y..(y + height).min(self.height) {
            for column in x..(x + width).min(self.width) {
                let at = ((row * self.width + column) * 3) as usize;
                self.pixels[at..at + 3].copy_from_slice(&color);
            }
        }
    }

    /// Draws the outline of a box `thickness` pixels wide, clipped to the
    /// picture; `[left, top, right, bottom]` in pixels.
    pub fn outline(&mut self, area: [f64; 4], thickness: u32, color: [u8; 3]) {
        let clip = |v: f64, most: u32| v.round().clamp(0.0, most as f64) as u32;
        let (l, t) = (clip(area[0], self.width), clip(area[1], self.height));
        let (r, b) = (clip(area[2], self.width), clip(area[3], self.height));
        if r <= l || b <= t {
            return;
        }
        let (w, h) = (r - l, b - t);
        let k = thickness.min(w).min(h).max(1);
        self.fill(l, t, w, k, color);
        self.fill(l, b - k, w, k, color);
        self.fill(l, t, k, h, color);
        self.fill(r - k, t, k, h, color);
    }

    /// Copies `other` with its top-left corner at `(x, y)`, clipped to this picture.
    pub fn paste(&mut self, other: &Image, x: u32, y: u32) {
        let width = other.width.min(self.width.saturating_sub(x)) as usize;
        for row in 0..other.height.min(self.height.saturating_sub(y)) {
            let from = (row * other.width * 3) as usize;
            let to = (((y + row) * self.width + x) * 3) as usize;
            self.pixels[to..to + width * 3].copy_from_slice(&other.pixels[from..from + width * 3]);
        }
    }

    /// Writes `text` in white on a dark box at `(x, y)`. Letters are drawn
    /// upper-case from a built-in 5×7 font, `scale` pixels per dot.
    pub fn label(&mut self, x: u32, y: u32, text: &str, scale: u32) {
        let count = text.chars().count() as u32;
        self.fill(x, y, (count * 6 + 1) * scale, 9 * scale, [16, 16, 16]);
        for (n, character) in text.chars().enumerate() {
            let rows = glyph(character);
            for (row, bits) in rows.iter().enumerate() {
                for column in 0..5 {
                    if bits >> (4 - column) & 1 == 1 {
                        let left = x + (1 + n as u32 * 6 + column) * scale;
                        self.fill(
                            left,
                            y + (1 + row as u32) * scale,
                            scale,
                            scale,
                            [255, 255, 255],
                        );
                    }
                }
            }
        }
    }

    pub fn save_png(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
        }
        let file = std::fs::File::create(path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        self.write_png(file)
    }

    /// Encode into an already opened file, including a staged preview.
    pub fn write_png(&self, file: std::fs::File) -> Result<()> {
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), self.width, self.height);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_color(if self.alpha.is_some() {
            png::ColorType::Rgba
        } else {
            png::ColorType::Rgb
        });
        let mut writer = encoder.write_header()?;
        match &self.alpha {
            None => writer.write_image_data(&self.pixels)?,
            Some(alpha) => {
                let pixels: Vec<u8> = (self.pixels.as_chunks::<3>().0.iter())
                    .zip(alpha)
                    .flat_map(|(&[r, g, b], &a)| [r, g, b, a])
                    .collect();
                writer.write_image_data(&pixels)?;
            }
        }
        // Drop cannot report failures flushing the PNG to its destination.
        writer.finish()?;
        Ok(())
    }
}

/// The seven rows of a character, five bits each, most significant on the left.
fn glyph(character: char) -> [u8; 7] {
    let wanted = character.to_ascii_uppercase();
    let mut tokens = FONT.split_whitespace();
    while let Some(name) = tokens.next() {
        let rows: Vec<&str> = tokens.by_ref().take(7).collect();
        if name.starts_with(wanted) {
            let mut out = [0u8; 7];
            for (row, dots) in rows.iter().enumerate() {
                out[row] = dots
                    .bytes()
                    .fold(0, |bits, dot| bits << 1 | (dot == b'#') as u8);
            }
            return out;
        }
    }
    match character {
        ' ' => [0; 7],
        _ => glyph('?'),
    }
}

const FONT: &str = "
0 .###. #...# #..## #.#.# ##..# #...# .###.
1 ..#.. .##.. ..#.. ..#.. ..#.. ..#.. .###.
2 .###. #...# ....# ...#. ..#.. .#... #####
3 .###. #...# ....# ..##. ....# #...# .###.
4 ...#. ..##. .#.#. #..#. ##### ...#. ...#.
5 ##### #.... ####. ....# ....# #...# .###.
6 ..##. .#... #.... ####. #...# #...# .###.
7 ##### ....# ...#. ..#.. .#... .#... .#...
8 .###. #...# #...# .###. #...# #...# .###.
9 .###. #...# #...# .#### ....# ...#. .##..
A .###. #...# #...# ##### #...# #...# #...#
B ####. #...# #...# ####. #...# #...# ####.
C .###. #...# #.... #.... #.... #...# .###.
D ####. #...# #...# #...# #...# #...# ####.
E ##### #.... #.... ####. #.... #.... #####
F ##### #.... #.... ####. #.... #.... #....
G .###. #...# #.... #.### #...# #...# .###.
H #...# #...# #...# ##### #...# #...# #...#
I .###. ..#.. ..#.. ..#.. ..#.. ..#.. .###.
J ..### ...#. ...#. ...#. ...#. #..#. .##..
K #...# #..#. #.#.. ##... #.#.. #..#. #...#
L #.... #.... #.... #.... #.... #.... #####
M #...# ##.## #.#.# #.#.# #...# #...# #...#
N #...# ##..# #.#.# #..## #...# #...# #...#
O .###. #...# #...# #...# #...# #...# .###.
P ####. #...# #...# ####. #.... #.... #....
Q .###. #...# #...# #...# #.#.# #..#. .##.#
R ####. #...# #...# ####. #.#.. #..#. #...#
S .#### #.... #.... .###. ....# ....# ####.
T ##### ..#.. ..#.. ..#.. ..#.. ..#.. ..#..
U #...# #...# #...# #...# #...# #...# .###.
V #...# #...# #...# #...# #...# .#.#. ..#..
W #...# #...# #...# #.#.# #.#.# ##.## #...#
X #...# #...# .#.#. ..#.. .#.#. #...# #...#
Y #...# #...# .#.#. ..#.. ..#.. ..#.. ..#..
Z ##### ....# ...#. ..#.. .#... #.... #####
. ..... ..... ..... ..... ..... .##.. .##..
: ..... .##.. .##.. ..... .##.. .##.. .....
- ..... ..... ..... ##### ..... ..... .....
_ ..... ..... ..... ..... ..... ..... #####
/ ....# ....# ...#. ..#.. .#... #.... #....
+ ..... ..#.. ..#.. ##### ..#.. ..#.. .....
> #.... .#... ..#.. ...#. ..#.. .#... #....
( ...#. ..#.. .#... .#... .#... ..#.. ...#.
) .#... ..#.. ...#. ...#. ...#. ..#.. .#...
? .###. #...# ....# ...#. ..#.. ..... ..#..
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_video_levels_to_full_range_rgb() {
        let image = Image::from_yuv420(2, 2, [&[16, 235, 126, 126], &[128], &[128]]);
        assert_eq!(image.pixel(0, 0), [0, 0, 0]);
        assert_eq!(image.pixel(1, 0), [255, 255, 255]);
        assert_eq!(image.pixel(0, 1), [128, 128, 128]);
    }

    #[test]
    fn labels_are_legible_dots_and_unknown_characters_fall_back() {
        assert_eq!(
            glyph('1'),
            [
                0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110
            ]
        );
        assert_eq!(glyph('a'), glyph('A'));
        assert_eq!(glyph('~'), glyph('?'));
        assert_eq!(glyph(' '), [0; 7]);

        let mut image = Image::new(40, 12, [200, 0, 0]);
        image.label(0, 0, "1", 1);
        assert_eq!(image.pixel(3, 1), [255, 255, 255], "the top dot of the 1");
        assert_eq!(image.pixel(1, 1), [16, 16, 16], "the box behind it");
        assert_eq!(image.pixel(20, 5), [200, 0, 0], "outside the label");
    }

    #[test]
    fn pasting_clips_at_the_edges() {
        let mut sheet = Image::new(4, 4, [0, 0, 0]);
        sheet.paste(&Image::new(3, 3, [9, 9, 9]), 2, 2);
        assert_eq!(
            (sheet.pixel(3, 3), sheet.pixel(1, 3)),
            ([9, 9, 9], [0, 0, 0])
        );
    }
}
