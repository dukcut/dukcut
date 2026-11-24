//! What the numbers of a source picture mean, and how they are brought into
//! the working space every picture is composited in: BT.709 matrix and
//! primaries, limited range, 8 bits, SDR.
//!
//! The colour of a source comes from the tags of its decoded frames. Tags
//! that are missing ("unspecified") are filled in the way players do:
//!
//! - RGB, palette and gray pixel formats are full-range R'G'B' (gray as
//!   R' = G' = B'), whatever the tags say.
//! - `yuvj*` pixel formats are full range; other untagged Y'CbCr is limited.
//! - Untagged Y'CbCr is BT.601 when the picture is at most 576 lines high (SD)
//!   and BT.709 otherwise. Matrices dukcut does not handle (constant
//!   luminance BT.2020, ICtCp, YCgCo) are treated as untagged.
//! - An untagged transfer is SDR. PQ (SMPTE ST 2084) and HLG (ARIB STD-B67)
//!   are HDR; with untagged primaries, HDR is taken to be BT.2020.
//! - Primaries other than BT.2020 are treated as BT.709: the BT.601 sets are
//!   close enough that players do not convert them either. SDR transfer
//!   curves (BT.709, BT.601, sRGB, gamma 2.2) are likewise taken as they are.
//!
//! Pictures that already are in the working space pass through untouched.
//! RGB is converted by swscale. Other 8-bit Y'CbCr goes through [`Fixup`],
//! which changes matrix and range in one pass. BT.2020 and HDR pictures go
//! through [`ToneMap`], which works in linear light.

use ffmpeg::color::{Primaries, Range, Space, TransferCharacteristic};
use ffmpeg::format::Pixel;
use ffmpeg_next as ffmpeg;

/// A Y'CbCr matrix, by its luma coefficients.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Matrix {
    Rgb,
    Bt709,
    Bt601,
    Bt2020,
    Fcc,
    Smpte240m,
}

impl Matrix {
    /// Kr and Kb.
    fn coefficients(self) -> (f64, f64) {
        match self {
            Matrix::Rgb | Matrix::Bt709 => (0.2126, 0.0722),
            Matrix::Bt601 => (0.299, 0.114),
            Matrix::Bt2020 => (0.2627, 0.0593),
            Matrix::Fcc => (0.30, 0.11),
            Matrix::Smpte240m => (0.212, 0.087),
        }
    }

    /// The name FFmpeg gives the matrix.
    fn name(self) -> &'static str {
        match self {
            Matrix::Rgb => "gbr",
            Matrix::Bt709 => "bt709",
            Matrix::Bt601 => "smpte170m",
            Matrix::Bt2020 => "bt2020nc",
            Matrix::Fcc => "fcc",
            Matrix::Smpte240m => "smpte240m",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Transfer {
    Sdr,
    Pq,
    Hlg,
}

/// How to read the numbers of a decoded picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Colour {
    pub matrix: Matrix,
    pub full_range: bool,
    /// BT.2020 primaries (otherwise BT.709).
    pub wide_gamut: bool,
    pub transfer: Transfer,
}

/// The tags of a stream or frame.
pub(crate) struct Tags {
    pub format: Pixel,
    pub height: u32,
    pub space: Space,
    pub range: Range,
    pub primaries: Primaries,
    pub transfer: TransferCharacteristic,
}

impl Tags {
    /// The stream-level tags, as the container and first frames give them.
    pub fn of_stream(decoder: &ffmpeg::decoder::Video) -> Self {
        Tags {
            format: decoder.format(),
            height: decoder.height(),
            space: decoder.color_space(),
            range: decoder.color_range(),
            primaries: decoder.color_primaries(),
            transfer: decoder.color_transfer_characteristic(),
        }
    }

    pub fn of_frame(frame: &ffmpeg::frame::Video) -> Self {
        Tags {
            format: frame.format(),
            height: frame.height(),
            space: frame.color_space(),
            range: frame.color_range(),
            primaries: frame.color_primaries(),
            transfer: frame.color_transfer_characteristic(),
        }
    }
}

/// Whether a pixel format holds R'G'B' (or gray) rather than Y'CbCr.
pub(crate) fn is_rgb(format: Pixel) -> bool {
    format.descriptor().is_some_and(|descriptor| {
        let flags = unsafe { (*descriptor.as_ptr()).flags };
        flags & (ffmpeg::ffi::AV_PIX_FMT_FLAG_RGB | ffmpeg::ffi::AV_PIX_FMT_FLAG_PAL) as u64 != 0
            || descriptor.nb_components() <= 2
    })
}

fn is_jpeg_range(format: Pixel) -> bool {
    format
        .descriptor()
        .is_some_and(|descriptor| descriptor.name().starts_with("yuvj"))
}

/// Bits per component.
pub(crate) fn bit_depth(format: Pixel) -> u32 {
    format.descriptor().map_or(8, |descriptor| unsafe {
        (*descriptor.as_ptr()).comp[0].depth as u32
    })
}

/// The tags that were missing and assumed, by name.
#[derive(Default)]
pub(crate) struct Assumed {
    pub matrix: bool,
    pub range: bool,
    pub primaries: bool,
    pub transfer: bool,
}

impl Colour {
    /// The working space.
    pub const WORKING: Colour = Colour {
        matrix: Matrix::Bt709,
        full_range: false,
        wide_gamut: false,
        transfer: Transfer::Sdr,
    };

    pub fn of(tags: &Tags) -> Colour {
        Self::resolve(tags).0
    }

    /// The colour the tags describe, with the rules in the module comment
    /// for what they leave out.
    pub fn resolve(tags: &Tags) -> (Colour, Assumed) {
        let mut assumed = Assumed::default();
        let rgb = is_rgb(tags.format);
        let matrix = if rgb {
            Matrix::Rgb
        } else {
            match tags.space {
                Space::BT709 => Matrix::Bt709,
                Space::BT470BG | Space::SMPTE170M => Matrix::Bt601,
                Space::BT2020NCL => Matrix::Bt2020,
                Space::FCC => Matrix::Fcc,
                Space::SMPTE240M => Matrix::Smpte240m,
                _ => {
                    assumed.matrix = true;
                    match tags.height <= 576 {
                        true => Matrix::Bt601,
                        false => Matrix::Bt709,
                    }
                }
            }
        };
        let full_range = rgb
            || is_jpeg_range(tags.format)
            || match tags.range {
                Range::JPEG => true,
                Range::MPEG => false,
                _ => {
                    assumed.range = true;
                    false
                }
            };
        let transfer = match tags.transfer {
            TransferCharacteristic::SMPTE2084 => Transfer::Pq,
            TransferCharacteristic::ARIB_STD_B67 => Transfer::Hlg,
            TransferCharacteristic::Unspecified | TransferCharacteristic::Reserved0 => {
                assumed.transfer = true;
                Transfer::Sdr
            }
            _ => Transfer::Sdr,
        };
        let wide_gamut = match tags.primaries {
            Primaries::BT2020 => true,
            Primaries::Unspecified | Primaries::Reserved0 => {
                assumed.primaries = true;
                transfer != Transfer::Sdr
            }
            _ => false,
        };
        let colour = Colour {
            matrix,
            full_range,
            wide_gamut,
            transfer,
        };
        (colour, assumed)
    }

    /// Whether the numbers can be used as they are.
    pub fn is_working(&self) -> bool {
        *self == Colour::WORKING
    }

    /// Whether only the matrix and range differ from the working space.
    pub fn needs_linear_light(&self) -> bool {
        self.wide_gamut || self.transfer != Transfer::Sdr
    }
}

/// The colour properties `probe` reports.
pub(crate) fn describe(tags: &Tags) -> dukcut_core::VideoColor {
    let (colour, assumed) = Colour::resolve(tags);
    let mut assumptions = Vec::new();
    for (name, was) in [
        ("matrix", assumed.matrix),
        ("range", assumed.range),
        ("primaries", assumed.primaries),
        ("transfer", assumed.transfer),
    ] {
        if was {
            assumptions.push(name.to_string());
        }
    }
    let primaries = match (assumed.primaries, colour.wide_gamut) {
        (true, true) => "bt2020",
        (true, false) => "bt709",
        (false, _) => tags.primaries.name().unwrap_or("bt709"),
    };
    let transfer = match assumed.transfer {
        true => "bt709",
        false => tags.transfer.name().unwrap_or("bt709"),
    };
    dukcut_core::VideoColor {
        matrix: colour.matrix.name().to_string(),
        range: match colour.full_range {
            true => "full",
            false => "limited",
        }
        .to_string(),
        primaries: primaries.to_string(),
        transfer: transfer.to_string(),
        bit_depth: bit_depth(tags.format),
        hdr: match colour.transfer {
            Transfer::Sdr => None,
            Transfer::Pq => Some("pq".to_string()),
            Transfer::Hlg => Some("hlg".to_string()),
        },
        assumed: assumptions,
    }
}

/// swscale's coefficient table for a matrix.
pub(crate) fn sws_table(matrix: Matrix) -> *const std::ffi::c_int {
    let id = match matrix {
        Matrix::Rgb | Matrix::Bt709 => ffmpeg::ffi::SWS_CS_ITU709,
        Matrix::Bt601 => ffmpeg::ffi::SWS_CS_ITU601,
        Matrix::Bt2020 => ffmpeg::ffi::SWS_CS_BT2020,
        Matrix::Fcc => ffmpeg::ffi::SWS_CS_FCC,
        Matrix::Smpte240m => ffmpeg::ffi::SWS_CS_SMPTE240M,
    };
    unsafe { ffmpeg::ffi::sws_getCoefficients(id) }
}

/// Normalised Y'CbCr → R'G'B' for a matrix: R' = Y' + rv·Cr,
/// G' = Y' − gu·Cb − gv·Cr, B' = Y' + bu·Cb, with Cb and Cr in [−½, ½].
#[derive(Clone, Copy)]
struct ToRgb {
    rv: f64,
    gu: f64,
    gv: f64,
    bu: f64,
}

impl ToRgb {
    fn of(matrix: Matrix) -> Self {
        let (kr, kb) = matrix.coefficients();
        let kg = 1.0 - kr - kb;
        ToRgb {
            rv: 2.0 * (1.0 - kr),
            gu: 2.0 * kb * (1.0 - kb) / kg,
            gv: 2.0 * kr * (1.0 - kr) / kg,
            bu: 2.0 * (1.0 - kb),
        }
    }
}

/// Offset and scale of luma and chroma code values: Y' = (code − offset) /
/// scale, and C = (code − middle) / chroma scale.
fn levels(full_range: bool, bits: u32) -> (f64, f64, f64, f64) {
    let unit = (1u32 << (bits - 8)) as f64;
    let max = ((1u32 << bits) - 1) as f64;
    match full_range {
        true => (0.0, max, 128.0 * unit, max),
        false => (16.0 * unit, 219.0 * unit, 128.0 * unit, 224.0 * unit),
    }
}

const FRACTION: u32 = 16;
const ONE: f64 = (1 << FRACTION) as f64;

/// Converts 8-bit 4:2:0 Y'CbCr of another matrix or range to BT.709 limited
/// range. Both are linear in Y'CbCr, so this is one 3×3 matrix: chroma
/// depends on chroma alone and is converted at its own resolution; luma
/// takes in the chroma of its 2×2 block. Tables keep it to a lookup and an
/// add per sample.
pub(crate) struct Fixup {
    luma: [i32; 256],
    /// Contributions of Cb and Cr to luma, Cb and Cr.
    cb: [[i32; 256]; 3],
    cr: [[i32; 256]; 3],
}

impl Fixup {
    pub fn new(colour: Colour) -> Self {
        let (y_offset, y_scale, c_middle, c_scale) = levels(colour.full_range, 8);
        let from = ToRgb::of(colour.matrix);
        let (kr, kb) = Matrix::Bt709.coefficients();
        let kg = 1.0 - kr - kb;
        // R'G'B' from unit chroma, then BT.709 Y'CbCr of that.
        let to709 = |r: f64, g: f64, b: f64| {
            let y = kr * r + kg * g + kb * b;
            [
                y,
                (b - y) / (2.0 * (1.0 - kb)),
                (r - y) / (2.0 * (1.0 - kr)),
            ]
        };
        let of_cb = to709(0.0, -from.gu, from.bu);
        let of_cr = to709(from.rv, -from.gv, 0.0);
        let out_scale = [219.0, 224.0, 224.0];
        let mut fixup = Fixup {
            luma: [0; 256],
            cb: [[0; 256]; 3],
            cr: [[0; 256]; 3],
        };
        for code in 0..256 {
            let value = code as f64;
            fixup.luma[code] = ((16.0 + 219.0 * (value - y_offset) / y_scale) * ONE).round() as i32;
            let chroma = (value - c_middle) / c_scale;
            for plane in 0..3 {
                // Chroma planes also carry the 128 offset, on the Cb table.
                let base = if plane > 0 { 128.0 } else { 0.0 };
                fixup.cb[plane][code] =
                    ((base + out_scale[plane] * of_cb[plane] * chroma) * ONE).round() as i32;
                fixup.cr[plane][code] =
                    ((out_scale[plane] * of_cr[plane] * chroma) * ONE).round() as i32;
            }
        }
        fixup
    }

    /// Converts `src` (8-bit planar 4:2:0, with or without alpha) into `dst`
    /// of the same size; an alpha plane is copied.
    pub fn run(&self, src: &ffmpeg::frame::Video, dst: &mut ffmpeg::frame::Video) {
        let (width, height) = (src.width() as usize, src.height() as usize);
        let chroma_width = width.div_ceil(2);
        let to_u8 = |value: i32| ((value + (1 << (FRACTION - 1))) >> FRACTION).clamp(0, 255) as u8;
        let (y_stride, c_stride) = (src.stride(0), src.stride(1));
        let (dy_stride, dc_stride) = (dst.stride(0), dst.stride(1));
        let mut cy = vec![0i32; chroma_width];
        for chroma_row in 0..height.div_ceil(2) {
            let u = &src.data(1)[chroma_row * c_stride..][..chroma_width];
            let v = &src.data(2)[chroma_row * src.stride(2)..][..chroma_width];
            for (x, (&cb, &cr)) in u.iter().zip(v).enumerate() {
                cy[x] = self.cb[0][cb as usize] + self.cr[0][cr as usize];
            }
            {
                let du = &mut dst.data_mut(1)[chroma_row * dc_stride..][..chroma_width];
                for (out, (&cb, &cr)) in du.iter_mut().zip(u.iter().zip(v)) {
                    *out = to_u8(self.cb[1][cb as usize] + self.cr[1][cr as usize]);
                }
            }
            {
                let dv_stride = dst.stride(2);
                let dv = &mut dst.data_mut(2)[chroma_row * dv_stride..][..chroma_width];
                for (out, (&cb, &cr)) in dv.iter_mut().zip(u.iter().zip(v)) {
                    *out = to_u8(self.cb[2][cb as usize] + self.cr[2][cr as usize]);
                }
            }
            for row in chroma_row * 2..(chroma_row * 2 + 2).min(height) {
                let y = &src.data(0)[row * y_stride..][..width];
                let dy = &mut dst.data_mut(0)[row * dy_stride..][..width];
                for (x, (out, &luma)) in dy.iter_mut().zip(y).enumerate() {
                    *out = to_u8(self.luma[luma as usize] + cy[x / 2]);
                }
            }
        }
        if src.planes() > 3 && dst.planes() > 3 {
            let (a_stride, da_stride) = (src.stride(3), dst.stride(3));
            for row in 0..height {
                let alpha = &src.data(3)[row * a_stride..][..width];
                dst.data_mut(3)[row * da_stride..][..width].copy_from_slice(alpha);
            }
        }
    }
}

/// Intervals in the transfer-function tables, which are read at the nearest
/// entry: fine enough that this is far below what 10-bit input can resolve.
const TABLE: usize = 16384;

/// A function on [0, 1], sampled.
struct Curve(Vec<f32>);

impl Curve {
    fn new(f: impl Fn(f64) -> f64) -> Self {
        Curve(
            (0..=TABLE)
                .map(|i| f(i as f64 / TABLE as f64) as f32)
                .collect(),
        )
    }

    #[inline(always)]
    fn at(&self, x: f32) -> f32 {
        // Unlike `clamp`, `max` and `min` also turn NaN into 0, which the
        // unchecked index below relies on.
        #[allow(clippy::manual_clamp)]
        let x = x.max(0.0).min(1.0);
        // SAFETY: x is in [0, 1], so the index is in 0..=TABLE.
        unsafe {
            let index: usize = (x * TABLE as f32 + 0.5).to_int_unchecked();
            *self.0.get_unchecked(index)
        }
    }
}

/// Linear light is in units of 100 cd/m², so SDR white is 1.
const REFERENCE_WHITE: f64 = 100.0;
/// The display HLG is made for, and the peak assumed for PQ without metadata.
const NOMINAL_PEAK: f64 = 1000.0;

fn pq_eotf(signal: f64) -> f64 {
    let (m1, m2) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0);
    let (c1, c2, c3) = (
        3424.0 / 4096.0,
        2413.0 / 4096.0 * 32.0,
        2392.0 / 4096.0 * 32.0,
    );
    let p = signal.powf(1.0 / m2);
    ((p - c1).max(0.0) / (c2 - c3 * p)).powf(1.0 / m1) * 10000.0 / REFERENCE_WHITE
}

/// HLG signal to normalised scene light (inverse OETF), in [0, 1].
fn hlg_inverse_oetf(signal: f64) -> f64 {
    let (a, b) = (0.178_832_77, 0.284_668_92);
    let c = 0.559_910_73;
    match signal <= 0.5 {
        true => signal * signal / 3.0,
        false => (((signal - c) / a).exp() + b) / 12.0,
    }
}

/// The BT.1886 EOTF of an SDR display (gamma 2.4, black at 0).
fn bt1886_eotf(signal: f64) -> f64 {
    signal.powf(2.4)
}

/// The inverse BT.1886 EOTF, sampled at the square root of light: the curve
/// is steep near black, and much less so in that variable.
fn bt1886_inverse_of_root(root: f64) -> f64 {
    (root * root).powf(1.0 / 2.4)
}

/// John Hable's filmic curve, as FFmpeg's `tonemap` filter uses it.
#[inline]
fn hable(x: f32) -> f32 {
    let (a, b, c, d, e, f) = (0.15, 0.50, 0.10, 0.20, 0.02, 0.30);
    (x * (x * a + c * b) + d * e) / (x * (x * a + b) + d * f) - e / f
}

/// `hable(x) / x` with one division.
#[inline]
fn hable_over_x(x: f32) -> f32 {
    let (a, b, c, d, e, f) = (0.15, 0.50, 0.10, 0.20, 0.02, 0.30);
    let numerator = x * (x * a + c * b) + d * e;
    let denominator = x * (x * a + b) + d * f;
    (numerator - e / f * denominator) / (denominator * x)
}

/// BT.2020 to BT.709 primaries, in linear light.
const GAMUT: [[f32; 3]; 3] = [
    [1.660_491, -0.587_641_1, -0.072_849_9],
    [-0.124_550_5, 1.132_899_9, -0.008_349_4],
    [-0.018_150_8, -0.100_578_9, 1.118_729_7],
];

/// Converts 10-bit 4:2:0 BT.2020 or HDR Y'CbCr to the working space.
///
/// Each pixel goes to linear display light (PQ: absolute, in units of
/// 100 cd/m²; HLG: through the BT.2100 OOTF for a 1000 cd/m² display; SDR:
/// the BT.1886 EOTF, gamma 2.4), then to BT.709 primaries. HDR is then tone mapped: the largest of
/// R, G and B goes through Hable's curve normalised to the source's peak
/// (1 = SDR white = 100 cd/m²) and all three are scaled by the same factor,
/// which keeps hues. Light goes back to a signal with the inverse BT.1886
/// EOTF. This is what FFmpeg's
/// `zscale=t=linear:npl=100,zscale=p=bt709,tonemap=hable:desat=0:peak=P,zscale=t=bt709`
/// does (zimg works in display light too). Colours still outside BT.709 are
/// clipped per component. Chroma is
/// the average of the 2×2 block's converted R'G'B'.
pub(crate) struct ToneMap {
    colour: Colour,
    to_rgb: ToRgb,
    levels: (f32, f32, f32, f32),
    to_linear: Curve,
    to_signal: Curve,
}

impl ToneMap {
    /// The format pictures must be in before [`run`](Self::run).
    pub const INPUT: Pixel = Pixel::YUV420P10LE;

    pub fn new(colour: Colour) -> Self {
        let (a, b, c, d) = levels(colour.full_range, 10);
        ToneMap {
            colour,
            to_rgb: ToRgb::of(match colour.matrix {
                Matrix::Rgb => Matrix::Bt709,
                matrix => matrix,
            }),
            levels: (a as f32, b as f32, c as f32, d as f32),
            to_linear: Curve::new(match colour.transfer {
                Transfer::Pq => pq_eotf,
                Transfer::Hlg => hlg_inverse_oetf,
                Transfer::Sdr => bt1886_eotf,
            }),
            to_signal: Curve::new(bt1886_inverse_of_root),
        }
    }

    /// The brightest light the frame is mastered for, in units of 100 cd/m²:
    /// its MaxCLL, else its mastering display's peak, else 1000 cd/m². HLG
    /// is always taken to be for a 1000 cd/m² display.
    pub fn peak(&self, frame: &ffmpeg::frame::Video) -> f32 {
        let nits = match self.colour.transfer {
            Transfer::Pq => content_peak(frame).unwrap_or(NOMINAL_PEAK),
            _ => NOMINAL_PEAK,
        };
        (nits.clamp(REFERENCE_WHITE, 10000.0) / REFERENCE_WHITE) as f32
    }

    /// Converts `src` (`INPUT` format) into `dst` (8-bit 4:2:0), on up to
    /// `threads` threads. `peak` is from [`peak`](Self::peak).
    pub fn run(
        &self,
        src: &ffmpeg::frame::Video,
        dst: &mut ffmpeg::frame::Video,
        peak: f32,
        threads: usize,
    ) {
        let (width, height) = (src.width() as usize, src.height() as usize);
        let chroma_height = height.div_ceil(2);
        let bands = threads.clamp(1, chroma_height.max(1));
        let rows_per_band = chroma_height.div_ceil(bands);
        let strides = [dst.stride(0), dst.stride(1), dst.stride(2)];
        let input = [0, 1, 2].map(|plane| (src.data(plane), src.stride(plane)));
        // Split the output planes into bands of whole 2×2 rows.
        let [y, u, v] = unsafe {
            let frame = dst.as_mut_ptr();
            [0, 1, 2].map(|plane| {
                let rows = if plane == 0 { height } else { chroma_height };
                std::slice::from_raw_parts_mut((*frame).data[plane], strides[plane] * rows)
            })
        };
        let hable_peak = hable(peak);
        let bands: Vec<_> = y
            .chunks_mut(strides[0] * rows_per_band * 2)
            .zip(u.chunks_mut(strides[1] * rows_per_band))
            .zip(v.chunks_mut(strides[2] * rows_per_band))
            .enumerate()
            .collect();
        let count = bands.len();
        std::thread::scope(|scope| {
            for (band, ((y, u), v)) in bands {
                let first = band * rows_per_band;
                let last = (first + rows_per_band).min(chroma_height);
                let input = &input;
                let mut work = move || {
                    for chroma_row in first..last {
                        let local = chroma_row - first;
                        self.row(
                            input,
                            chroma_row,
                            (width, height),
                            hable_peak,
                            [
                                &mut y[local * 2 * strides[0]..],
                                &mut u[local * strides[1]..],
                                &mut v[local * strides[2]..],
                            ],
                            strides[0],
                        );
                    }
                };
                // The last band runs on this thread.
                if band + 1 == count {
                    work();
                } else {
                    scope.spawn(work);
                }
            }
        });
    }

    /// One row of 2×2 blocks.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        input: &[(&[u8], usize); 3],
        chroma_row: usize,
        (width, height): (usize, usize),
        hable_peak: f32,
        [y_out, u_out, v_out]: [&mut [u8]; 3],
        y_stride: usize,
    ) {
        let line = |plane: usize, row: usize, samples: usize| {
            let (data, stride) = input[plane];
            &data[row * stride..][..samples * 2]
        };
        let sample =
            |line: &[u8], x: usize| u16::from_le_bytes([line[x * 2], line[x * 2 + 1]]) as f32;
        let chroma_width = width.div_ceil(2);
        let (cb_line, cr_line) = (
            line(1, chroma_row, chroma_width),
            line(2, chroma_row, chroma_width),
        );
        let rows = (height - chroma_row * 2).min(2);
        let luma_lines = [
            line(0, chroma_row * 2, width),
            line(0, chroma_row * 2 + rows - 1, width),
        ];
        let (y_offset, y_scale, c_middle, c_scale) = self.levels;
        let (y_unit, c_unit) = (1.0 / y_scale, 1.0 / c_scale);
        let m = self.to_rgb;
        let (rv, gu, gv, bu) = (m.rv as f32, m.gu as f32, m.gv as f32, m.bu as f32);
        let (kr, kb) = (0.2126f32, 0.0722f32);
        let kg = 1.0 - kr - kb;
        let (cb_gain, cr_gain) = (224.0 / (2.0 * (1.0 - kb)), 224.0 / (2.0 * (1.0 - kr)));
        // Values are never negative, so adding ½ and truncating rounds.
        let quantise = |value: f32| (value.clamp(0.0, 255.0) + 0.5) as u8;
        let inverse_peak = 1.0 / hable_peak;
        for chroma_x in 0..chroma_width {
            let cb = (sample(cb_line, chroma_x) - c_middle) * c_unit;
            let cr = (sample(cr_line, chroma_x) - c_middle) * c_unit;
            let (r_offset, g_offset, b_offset) = (rv * cr, -gu * cb - gv * cr, bu * cb);
            let mut sum = [0.0f32; 3];
            let columns = (width - chroma_x * 2).min(2);
            for (dy, luma_line) in luma_lines.iter().enumerate().take(rows) {
                for x in chroma_x * 2..chroma_x * 2 + columns {
                    let luma = (sample(luma_line, x) - y_offset) * y_unit;
                    let rgb = self.pixel(
                        [luma + r_offset, luma + g_offset, luma + b_offset],
                        inverse_peak,
                    );
                    let out_luma = kr * rgb[0] + kg * rgb[1] + kb * rgb[2];
                    y_out[dy * y_stride + x] = quantise(16.0 + 219.0 * out_luma);
                    for (total, value) in sum.iter_mut().zip(rgb) {
                        *total += value;
                    }
                }
            }
            let share = 1.0 / (rows * columns) as f32;
            let [r, g, b] = sum.map(|total| total * share);
            let luma = kr * r + kg * g + kb * b;
            u_out[chroma_x] = quantise(128.0 + cb_gain * (b - luma));
            v_out[chroma_x] = quantise(128.0 + cr_gain * (r - luma));
        }
    }

    /// Source R'G'B' to working R'G'B', each in [0, 1].
    #[inline(always)]
    fn pixel(&self, signal: [f32; 3], inverse_peak: f32) -> [f32; 3] {
        let mut light = signal.map(|value| self.to_linear.at(value));
        if self.colour.transfer == Transfer::Hlg {
            // BT.2100 OOTF with a system gamma of 1.2 (a 1000 cd/m² display).
            let scene = 0.2627 * light[0] + 0.6780 * light[1] + 0.0593 * light[2];
            let gain = (NOMINAL_PEAK / REFERENCE_WHITE) as f32 * scene.max(0.0).powf(0.2);
            light = light.map(|value| value * gain);
        }
        if self.colour.wide_gamut {
            light = GAMUT.map(|row| row[0] * light[0] + row[1] * light[1] + row[2] * light[2]);
        }
        if self.colour.transfer != Transfer::Sdr {
            let brightest = light[0].max(light[1]).max(light[2]).max(1e-6);
            let gain = hable_over_x(brightest) * inverse_peak;
            light = light.map(|value| value * gain);
        }
        light.map(|value| self.to_signal.at(value.max(0.0).sqrt()))
    }
}

#[repr(C)]
struct ContentLightMetadata {
    max_cll: std::ffi::c_uint,
    max_fall: std::ffi::c_uint,
}

#[repr(C)]
struct MasteringDisplayMetadata {
    display_primaries: [[ffmpeg::ffi::AVRational; 2]; 3],
    white_point: [ffmpeg::ffi::AVRational; 2],
    min_luminance: ffmpeg::ffi::AVRational,
    max_luminance: ffmpeg::ffi::AVRational,
    has_primaries: std::ffi::c_int,
    has_luminance: std::ffi::c_int,
}

/// MaxCLL, else the mastering display's peak, in cd/m².
fn content_peak(frame: &ffmpeg::frame::Video) -> Option<f64> {
    use ffmpeg::ffi::AVFrameSideDataType::*;
    unsafe {
        let side =
            ffmpeg::ffi::av_frame_get_side_data(frame.as_ptr(), AV_FRAME_DATA_CONTENT_LIGHT_LEVEL);
        if !side.is_null() && (*side).size as usize >= std::mem::size_of::<ContentLightMetadata>() {
            let light = &*((*side).data as *const ContentLightMetadata);
            if light.max_cll > 0 {
                return Some(light.max_cll as f64);
            }
        }
        let side = ffmpeg::ffi::av_frame_get_side_data(
            frame.as_ptr(),
            AV_FRAME_DATA_MASTERING_DISPLAY_METADATA,
        );
        if !side.is_null()
            && (*side).size as usize >= std::mem::size_of::<MasteringDisplayMetadata>()
        {
            let display = &*((*side).data as *const MasteringDisplayMetadata);
            let max = display.max_luminance;
            if display.has_luminance != 0 && max.den > 0 && max.num > 0 {
                return Some(max.num as f64 / max.den as f64);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(format: Pixel, height: u32, space: Space, range: Range) -> Tags {
        Tags {
            format,
            height,
            space,
            range,
            primaries: Primaries::Unspecified,
            transfer: TransferCharacteristic::Unspecified,
        }
    }

    #[test]
    fn untagged_sources_follow_the_usual_rules() {
        let of = |format, height, space, range| Colour::of(&tags(format, height, space, range));
        let untagged = |format, height| of(format, height, Space::Unspecified, Range::Unspecified);
        assert_eq!(untagged(Pixel::YUV420P, 1080), Colour::WORKING);
        assert_eq!(untagged(Pixel::YUV420P, 720).matrix, Matrix::Bt709);
        assert_eq!(untagged(Pixel::YUV420P, 576).matrix, Matrix::Bt601);
        assert_eq!(untagged(Pixel::YUV420P, 480).matrix, Matrix::Bt601);
        assert!(!untagged(Pixel::YUV420P, 480).full_range);
        assert!(untagged(Pixel::YUVJ420P, 1080).full_range);
        for rgb in [
            Pixel::RGB24,
            Pixel::RGBA,
            Pixel::GBRP,
            Pixel::GRAY8,
            Pixel::PAL8,
        ] {
            let colour = of(rgb, 480, Space::BT709, Range::MPEG);
            assert_eq!(
                (colour.matrix, colour.full_range),
                (Matrix::Rgb, true),
                "{rgb:?}"
            );
        }
        // Tags win over the size.
        assert_eq!(
            of(Pixel::YUV420P, 480, Space::BT709, Range::MPEG),
            Colour::WORKING
        );
        assert!(of(Pixel::YUV420P, 1080, Space::BT709, Range::JPEG).full_range);

        let hdr = |transfer, primaries| {
            Colour::of(&Tags {
                transfer,
                primaries,
                ..tags(Pixel::YUV420P10LE, 2160, Space::BT2020NCL, Range::MPEG)
            })
        };
        let pq = hdr(TransferCharacteristic::SMPTE2084, Primaries::Unspecified);
        assert_eq!((pq.transfer, pq.wide_gamut), (Transfer::Pq, true));
        let hlg = hdr(TransferCharacteristic::ARIB_STD_B67, Primaries::BT2020);
        assert_eq!((hlg.transfer, hlg.wide_gamut), (Transfer::Hlg, true));
        let sdr = hdr(TransferCharacteristic::BT2020_10, Primaries::BT2020);
        assert!(sdr.needs_linear_light() && sdr.transfer == Transfer::Sdr);
    }

    /// The fixup against the same conversion done in floating point.
    #[test]
    fn fixup_matches_the_exact_conversion() {
        for (matrix, full_range) in [
            (Matrix::Bt601, false),
            (Matrix::Bt601, true),
            (Matrix::Bt709, true),
            (Matrix::Bt2020, false),
        ] {
            let colour = Colour {
                matrix,
                full_range,
                ..Colour::WORKING
            };
            let fixup = Fixup::new(colour);
            let (y_offset, y_scale, c_middle, c_scale) = levels(full_range, 8);
            let from = ToRgb::of(matrix);
            for (y, cb, cr) in [
                (16, 128, 128),
                (235, 128, 128),
                (81, 90, 240),
                (145, 54, 34),
                (0, 0, 255),
                (255, 255, 0),
                (120, 200, 60),
            ] {
                let luma = (y as f64 - y_offset) / y_scale;
                let (u, v) = (
                    (cb as f64 - c_middle) / c_scale,
                    (cr as f64 - c_middle) / c_scale,
                );
                let r = luma + from.rv * v;
                let g = luma - from.gu * u - from.gv * v;
                let b = luma + from.bu * u;
                let out_y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let exact = [
                    16.0 + 219.0 * out_y,
                    128.0 + 224.0 * (b - out_y) / 1.8556,
                    128.0 + 224.0 * (r - out_y) / 1.5748,
                ]
                .map(|value| value.round().clamp(0.0, 255.0) as i32);
                let fixed = [
                    fixup.luma[y] + fixup.cb[0][cb] + fixup.cr[0][cr],
                    fixup.cb[1][cb] + fixup.cr[1][cr],
                    fixup.cb[2][cb] + fixup.cr[2][cr],
                ]
                .map(|value| ((value + (1 << (FRACTION - 1))) >> FRACTION).clamp(0, 255));
                for (a, b) in fixed.iter().zip(exact) {
                    assert!(
                        (a - b).abs() <= 1,
                        "{matrix:?} {full_range}: {fixed:?} against {exact:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn transfer_functions_meet_their_reference_points() {
        // PQ 0.5 is about 92 cd/m², 1 is 10000.
        assert!((pq_eotf(0.508_078) * REFERENCE_WHITE - 100.0).abs() < 0.1);
        assert!((pq_eotf(1.0) * REFERENCE_WHITE - 10000.0).abs() < 1e-6);
        // HLG 0.5 is scene light 1/12.
        assert!((hlg_inverse_oetf(0.5) - 1.0 / 12.0).abs() < 1e-9);
        assert!((hlg_inverse_oetf(1.0) - 1.0).abs() < 1e-6);
        // Hable through its own peak is 1, and one division gives the same.
        assert!((hable(10.0) / hable(10.0) - 1.0).abs() < 1e-6);
        for x in [0.01f32, 0.5, 1.0, 7.0] {
            assert!((hable_over_x(x) - hable(x) / x).abs() < 1e-4 * hable(x) / x);
        }
        let curve = Curve::new(bt1886_inverse_of_root);
        assert_eq!(curve.at(0.0), 0.0);
        assert!((curve.at(0.5f32.sqrt()) - 0.5f32.powf(1.0 / 2.4)).abs() < 1e-4);
        assert_eq!(curve.at(f32::NAN), 0.0);
    }
}
