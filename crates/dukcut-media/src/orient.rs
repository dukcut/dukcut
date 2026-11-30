//! How a video stream asks to be shown: phones store portrait video as
//! landscape pictures with a display matrix (side data on the stream, or
//! a `rotate` tag in older files) that turns them upright. Readers hand out
//! pictures already turned, so nothing above this crate sees the matrix.

use ffmpeg::format::Pixel;
use ffmpeg_next as ffmpeg;

/// One of the eight ways to lay a picture on its side or flip it: the
/// pixel shown at `(x, y)` is the stored one at `(u, v)`, where `(u, v)`
/// is `(y, x)` when `transpose` is set and `(x, y)` otherwise, then
/// mirrored across the stored picture's width (`flip_x`) and height
/// (`flip_y`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Orientation {
    transpose: bool,
    flip_x: bool,
    flip_y: bool,
}

/// What a stream's display matrix (or `rotate` tag) says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Display {
    /// How its pictures are turned to be shown.
    pub orientation: Orientation,
    /// The matrix asks for something other than quarter turns and mirrors
    /// (a 45° turn, a shear, a scale of zero), which is not applied.
    pub ignored: bool,
}

impl Orientation {
    pub const UPRIGHT: Orientation = Orientation {
        transpose: false,
        flip_x: false,
        flip_y: false,
    };

    /// Turned `rotation` degrees clockwise (0, 90, 180 or 270) after
    /// being mirrored left to right when `mirrored`.
    pub fn new(rotation: u32, mirrored: bool) -> Option<Orientation> {
        let (transpose, flip_x, flip_y) = match (rotation % 360, mirrored) {
            (0, false) => (false, false, false),
            (90, false) => (true, false, true),
            (180, false) => (false, true, true),
            (270, false) => (true, true, false),
            (0, true) => (false, true, false),
            (90, true) => (true, true, true),
            (180, true) => (false, false, true),
            (270, true) => (true, false, false),
            _ => return None,
        };
        Some(Orientation {
            transpose,
            flip_x,
            flip_y,
        })
    }

    /// Degrees clockwise it turns the picture, after mirroring it.
    pub fn rotation(self) -> u32 {
        match (self.transpose, self.flip_x, self.flip_y) {
            (false, false, false) | (false, true, false) => 0,
            (true, false, true) | (true, true, true) => 90,
            (false, true, true) | (false, false, true) => 180,
            (true, true, false) | (true, false, false) => 270,
        }
    }

    /// Whether it mirrors the picture left to right before turning it.
    pub fn mirrored(self) -> bool {
        Orientation::new(self.rotation(), true) == Some(self)
    }

    pub fn is_upright(self) -> bool {
        self == Self::UPRIGHT
    }

    /// The size a stored picture of `width` by `height` is shown at.
    pub fn shown(self, width: u32, height: u32) -> (u32, u32) {
        match self.transpose {
            true => (height, width),
            false => (width, height),
        }
    }

    /// The orientation of a display matrix (nine 32-bit numbers, row by
    /// row, as FFmpeg keeps them), or `None` when it is not a quarter turn
    /// or a mirror. Only the signs of its 2×2 part matter: FFmpeg applies
    /// the same eight orientations this way.
    pub fn of_matrix(matrix: &[i32; 9]) -> Option<Orientation> {
        let [a, b, _, c, d, ..] = *matrix;
        if b == 0 && c == 0 && a != 0 && d != 0 {
            Some(Orientation {
                transpose: false,
                flip_x: a < 0,
                flip_y: d < 0,
            })
        } else if a == 0 && d == 0 && b != 0 && c != 0 {
            Some(Orientation {
                transpose: true,
                flip_x: b < 0,
                flip_y: c < 0,
            })
        } else {
            None
        }
    }

    /// The display matrix that asks for this orientation.
    pub fn matrix(self) -> [i32; 9] {
        let sign = |flip: bool| if flip { -0x10000 } else { 0x10000 };
        let (x, y) = (sign(self.flip_x), sign(self.flip_y));
        match self.transpose {
            false => [x, 0, 0, 0, y, 0, 0, 0, 1 << 30],
            true => [0, x, 0, y, 0, 0, 0, 0, 1 << 30],
        }
    }

    /// Writes `from`, a planar 4:2:0 picture (with or without an alpha
    /// plane), into `to` turned: `to` must have the same format and the
    /// size [`shown`](Self::shown) gives. Each plane is turned on its own,
    /// so odd sizes work: the chroma planes of a turned picture are those
    /// of the stored one, turned.
    pub fn apply(self, from: &ffmpeg::frame::Video, to: &mut ffmpeg::frame::Video) {
        debug_assert!(matches!(from.format(), Pixel::YUV420P | Pixel::YUVA420P));
        debug_assert_eq!(from.format(), to.format());
        debug_assert_eq!(
            self.shown(from.width(), from.height()),
            (to.width(), to.height())
        );
        for plane in 0..from.planes() {
            let (width, height) = (
                from.plane_width(plane) as usize,
                from.plane_height(plane) as usize,
            );
            let stride = (from.stride(plane), to.stride(plane));
            let (source, target) = (from.data(plane), to.data_mut(plane));
            self.turn_plane(source, stride.0, width, height, target, stride.1);
        }
    }

    fn turn_plane(
        self,
        from: &[u8],
        from_stride: usize,
        width: usize,
        height: usize,
        to: &mut [u8],
        to_stride: usize,
    ) {
        if !self.transpose {
            for y in 0..height {
                let v = if self.flip_y { height - 1 - y } else { y };
                let row = &from[v * from_stride..][..width];
                let out = &mut to[y * to_stride..][..width];
                match self.flip_x {
                    true => out
                        .iter_mut()
                        .zip(row.iter().rev())
                        .for_each(|(o, i)| *o = *i),
                    false => out.copy_from_slice(row),
                }
            }
            return;
        }
        // Shown `height` wide and `width` high, in tiles so the stored
        // rows read across a tile stay in the cache.
        const TILE: usize = 32;
        let (shown_width, shown_height) = (height, width);
        for top in (0..shown_height).step_by(TILE) {
            for left in (0..shown_width).step_by(TILE) {
                for y in top..(top + TILE).min(shown_height) {
                    let u = if self.flip_x { width - 1 - y } else { y };
                    let out = &mut to[y * to_stride..];
                    for (x, pixel) in out
                        .iter_mut()
                        .enumerate()
                        .take((left + TILE).min(shown_width))
                        .skip(left)
                    {
                        let v = if self.flip_y { height - 1 - x } else { x };
                        *pixel = from[v * from_stride + u];
                    }
                }
            }
        }
    }
}

impl Display {
    /// What `stream` asks: its display matrix, or else its `rotate` tag
    /// (degrees clockwise), or else nothing.
    pub fn of_stream(stream: &ffmpeg::Stream) -> Display {
        if let Some(matrix) = display_matrix(stream) {
            return match Orientation::of_matrix(&matrix) {
                Some(orientation) => Display {
                    orientation,
                    ignored: false,
                },
                None => Display {
                    orientation: Orientation::UPRIGHT,
                    ignored: true,
                },
            };
        }
        match stream.metadata().get("rotate") {
            None => Display::default(),
            Some(tag) => match tag
                .trim()
                .parse::<i64>()
                .ok()
                .and_then(|degrees| Orientation::new(degrees.rem_euclid(360) as u32, false))
            {
                Some(orientation) => Display {
                    orientation,
                    ignored: false,
                },
                None => Display {
                    orientation: Orientation::UPRIGHT,
                    ignored: true,
                },
            },
        }
    }

    /// Whether the stream says anything other than "upright": its packets
    /// copied into a file of ours would lose that.
    pub fn is_turned(self) -> bool {
        self.ignored || !self.orientation.is_upright()
    }
}

/// The display matrix among the stream's side data, when it has one.
fn display_matrix(stream: &ffmpeg::Stream) -> Option<[i32; 9]> {
    unsafe {
        let parameters = stream.parameters();
        let raw = parameters.as_ptr();
        let found = ffmpeg::ffi::av_packet_side_data_get(
            (*raw).coded_side_data,
            (*raw).nb_coded_side_data,
            ffmpeg::ffi::AVPacketSideDataType::AV_PKT_DATA_DISPLAYMATRIX,
        );
        let found = found.as_ref()?;
        if found.data.is_null() || found.size < 36 {
            return None;
        }
        let mut matrix = [0i32; 9];
        std::ptr::copy_nonoverlapping(found.data, matrix.as_mut_ptr().cast::<u8>(), 36);
        Some(matrix)
    }
}

/// Adds `matrix` to `stream`'s side data, for the muxer to write.
pub(crate) fn set_display_matrix(stream: &mut ffmpeg::StreamMut, matrix: [i32; 9]) {
    unsafe {
        let raw = (*stream.as_mut_ptr()).codecpar;
        let data = ffmpeg::ffi::av_packet_side_data_new(
            &mut (*raw).coded_side_data,
            &mut (*raw).nb_coded_side_data,
            ffmpeg::ffi::AVPacketSideDataType::AV_PKT_DATA_DISPLAYMATRIX,
            36,
            0,
        );
        assert!(!data.is_null(), "out of memory");
        std::ptr::copy_nonoverlapping(matrix.as_ptr().cast::<u8>(), (*data).data, 36);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eight_orientations_round_trip() {
        for rotation in [0, 90, 180, 270] {
            for mirrored in [false, true] {
                let orientation = Orientation::new(rotation, mirrored).unwrap();
                assert_eq!(orientation.rotation(), rotation);
                assert_eq!(orientation.mirrored(), mirrored);
                assert_eq!(
                    Orientation::of_matrix(&orientation.matrix()),
                    Some(orientation)
                );
            }
        }
        assert_eq!(Orientation::new(45, false), None);
    }

    #[test]
    fn matrices_read_as_ffmpeg_applies_them() {
        // `ffmpeg -display_rotation 90` (counter-clockwise), as ffprobe
        // prints it; FFmpeg's autorotate turns it 90° counter-clockwise.
        let ccw = [0, -65536, 0, 65536, 0, 0, 0, 0, 1 << 30];
        assert_eq!(Orientation::of_matrix(&ccw).unwrap().rotation(), 270);
        // `-display_hflip`.
        let flip = [-65536, 0, 0, 0, 65536, 0, 0, 0, 1 << 30];
        let flip = Orientation::of_matrix(&flip).unwrap();
        assert_eq!((flip.rotation(), flip.mirrored()), (0, true));
        // 45°.
        let tilted = [46341, -46341, 0, 46341, 46341, 0, 0, 0, 1 << 30];
        assert_eq!(Orientation::of_matrix(&tilted), None);
    }

    #[test]
    fn planes_of_odd_sizes_turn_whole() {
        // 3 wide, 2 high: 0 1 2 / 3 4 5.
        let from = [0u8, 1, 2, 9, 3, 4, 5, 9];
        let turn = |rotation, mirrored| {
            let orientation = Orientation::new(rotation, mirrored).unwrap();
            let (w, h) = orientation.shown(3, 2);
            let mut to = vec![0u8; (w * h) as usize];
            orientation.turn_plane(&from, 4, 3, 2, &mut to, w as usize);
            to
        };
        assert_eq!(turn(0, false), [0, 1, 2, 3, 4, 5]);
        assert_eq!(turn(90, false), [3, 0, 4, 1, 5, 2]);
        assert_eq!(turn(180, false), [5, 4, 3, 2, 1, 0]);
        assert_eq!(turn(270, false), [2, 5, 1, 4, 0, 3]);
        assert_eq!(turn(0, true), [2, 1, 0, 5, 4, 3]);
        assert_eq!(turn(90, true), [5, 2, 4, 1, 3, 0]);
    }

    #[test]
    fn odd_pictures_with_alpha_turn_every_plane() {
        crate::init();
        let mut from = ffmpeg::frame::Video::new(Pixel::YUVA420P, 5, 3);
        for plane in 0..4 {
            let (width, height) = (from.plane_width(plane), from.plane_height(plane));
            let stride = from.stride(plane);
            for y in 0..height as usize {
                for x in 0..width as usize {
                    from.data_mut(plane)[y * stride + x] = (plane * 50 + y * 10 + x) as u8;
                }
            }
        }
        let orientation = Orientation::new(90, false).unwrap();
        let (width, height) = orientation.shown(5, 3);
        let mut to = ffmpeg::frame::Video::new(Pixel::YUVA420P, width, height);
        orientation.apply(&from, &mut to);
        assert_eq!((to.plane_width(1), to.plane_height(1)), (2, 3));
        for plane in 0..4 {
            let stride = to.stride(plane);
            let height = from.plane_height(plane) as usize;
            // The top right of the turned plane is the stored top left,
            // its top left the stored bottom left.
            let top = &to.data(plane)[..stride];
            assert_eq!(
                top[0] as usize,
                plane * 50 + (height - 1) * 10,
                "plane {plane}"
            );
            assert_eq!(top[height - 1] as usize, plane * 50, "plane {plane}");
        }
    }
}
