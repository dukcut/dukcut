//! Looking at a timeline without rendering it: single frames, contact
//! sheets, and before/after comparisons.

use std::ops::Range;

use anyhow::Result;
use dukcut_core::diff::changed_frames;
use dukcut_core::{Time, Timeline};
use dukcut_render::cpu::Yuv420Mut;

use crate::compose::Compositor;
use crate::image::Image;

/// A canvas of unpadded planes to composite previews into.
pub(crate) struct Canvas {
    pub width: u32,
    pub height: u32,
    pub planes: [Vec<u8>; 3],
}

impl Canvas {
    /// A canvas `width` pixels wide with the timeline's aspect ratio. Sizes
    /// are rounded to even numbers; `None` keeps the timeline's own size.
    pub fn for_timeline(timeline: &Timeline, width: Option<u32>) -> Self {
        let width = width.map_or(timeline.width, |w| {
            (w.clamp(16, 8192) / 2 * 2).min(timeline.width)
        });
        let height =
            ((width as u64 * timeline.height as u64 / timeline.width as u64) as u32 / 2 * 2).max(2);
        let (luma, chroma) = (
            (width * height) as usize,
            (width / 2 * (height / 2)) as usize,
        );
        Canvas {
            width,
            height,
            planes: [vec![0; luma], vec![0; chroma], vec![0; chroma]],
        }
    }

    /// A compositor for this canvas, reading sources at the fraction of
    /// their size that the canvas is of the timeline's, as a preview
    /// render does (see [`crate::preview`]).
    pub fn compositor<'a>(&self, timeline: &'a Timeline) -> Compositor<'a> {
        Compositor::new(timeline).with_source_scale(self.width as f64 / timeline.width as f64)
    }

    pub fn draw(&mut self, compositor: &mut Compositor<'_>, frame: i64) -> Result<()> {
        let [y, u, v] = &mut self.planes;
        let mut target = Yuv420Mut {
            width: self.width,
            height: self.height,
            planes: [y, u, v],
            strides: [self.width, self.width / 2, self.width / 2],
        };
        compositor.draw(frame, &mut target)
    }

    pub fn image(&self) -> Image {
        let [y, u, v] = &self.planes;
        Image::from_yuv420(self.width, self.height, [y, u, v])
    }
}

/// One output frame as a picture, optionally scaled down to `width` pixels.
pub fn frame(timeline: &Timeline, frame: i64, width: Option<u32>) -> Result<Image> {
    anyhow::ensure!(
        (0..timeline.frames).contains(&frame),
        "the timeline has frames 0 to {}",
        timeline.frames - 1
    );
    let mut canvas = Canvas::for_timeline(timeline, width);
    let mut compositor = canvas.compositor(timeline);
    if !timeline.transparent {
        canvas.draw(&mut compositor, frame)?;
        return Ok(canvas.image());
    }
    // Over nothing: a picture with transparency.
    let mut alpha = vec![0; (canvas.width * canvas.height) as usize];
    let [y, u, v] = &mut canvas.planes;
    let mut target = Yuv420Mut {
        width: canvas.width,
        height: canvas.height,
        planes: [y, u, v],
        strides: [canvas.width, canvas.width / 2, canvas.width / 2],
    };
    compositor.draw_transparent(frame, &mut target, &mut alpha, canvas.width as usize)?;
    Ok(Image {
        alpha: Some(alpha),
        ..canvas.image()
    })
}

/// One picture of a contact sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub frame: i64,
    pub label: String,
}

/// `12.500S C2`: the time and the topmost clip showing a picture, or
/// `C1>C2` during a transition.
fn caption(timeline: &Timeline, frame: i64) -> String {
    let seconds = timeline.fps.frame_time(frame).as_secs_f64();
    let on_top = timeline.tracks.iter().rev().find_map(|track| {
        if track.matte {
            return None;
        }
        let names: Vec<&str> = track
            .playing(frame)?
            .clips()
            .into_iter()
            .filter(|(_, clip)| clip.shows_picture())
            .map(|(_, clip)| clip.id.as_str())
            .collect();
        (!names.is_empty()).then(|| names.join(">"))
    });
    match on_top {
        Some(names) => format!("{seconds:.3}s {names}"),
        None => format!("{seconds:.3}s -"),
    }
}

/// `count` frames spread evenly over `frames`.
pub fn spread(timeline: &Timeline, frames: Range<i64>, count: usize) -> Vec<Cell> {
    let length = frames.end - frames.start;
    let count = (count.max(1) as i64).min(length);
    // Sample the middle of each of `count` equal stretches.
    (0..count)
        .map(|n| frames.start + (2 * n + 1) * length / (2 * count))
        .map(|frame| Cell {
            frame,
            label: caption(timeline, frame),
        })
        .collect()
}

/// The last frame before and the first frame after every cut inside
/// `frames`: where one clip gives way to another, or to nothing.
pub fn cuts(timeline: &Timeline, frames: Range<i64>) -> Vec<Cell> {
    let mut edges: Vec<i64> = timeline
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .filter(|clip| clip.changes_picture())
        .flat_map(|clip| [clip.start_frame, clip.end_frame])
        .filter(|edge| frames.start < *edge && *edge < frames.end)
        .collect();
    edges.sort_unstable();
    edges.dedup();
    edges
        .into_iter()
        .flat_map(|edge| [edge - 1, edge])
        .map(|frame| Cell {
            frame,
            label: caption(timeline, frame),
        })
        .collect()
}

/// A frame at every marker on the timeline that starts inside `frames`,
/// labelled with its id: its first frame, and for a marker that spans a
/// stretch also its last, labelled `id.end`. Markers that are not on the
/// timeline, or lie past its end, are left out.
pub fn marked(timeline: &Timeline, frames: Range<i64>) -> Vec<Cell> {
    let frame = |seconds: f64| {
        Time::from_secs_f64(seconds)
            .frame_index(timeline.fps)
            .clamp(0, (timeline.frames - 1).max(0))
    };
    let mut cells = Vec::new();
    for placed in &timeline.markers {
        let Some((start, end)) = placed.times() else {
            continue;
        };
        // Past the end there is nothing to show.
        if start > timeline.duration().as_secs_f64() + 1e-9 {
            continue;
        }
        let first = frame(start);
        if !frames.contains(&first) {
            continue;
        }
        cells.push(Cell {
            frame: first,
            label: format!("{} {}", placed.id, caption(timeline, first)),
        });
        if placed.span {
            // The last frame inside it.
            let last = (Time::from_secs_f64(end).round_to_frame(timeline.fps) - 1)
                .clamp(first, (timeline.frames - 1).max(0));
            cells.push(Cell {
                frame: last,
                label: format!("{}.end {}", placed.id, caption(timeline, last)),
            });
        }
    }
    cells
}

const GUTTER: u32 = 4;

/// Lays `cells` out in a grid, each `cell_width` pixels wide and labelled.
/// Cells past the end of the timeline are left blank.
pub fn sheet(
    timeline: &Timeline,
    cells: &[Cell],
    columns: usize,
    cell_width: u32,
) -> Result<Image> {
    anyhow::ensure!(!cells.is_empty(), "nothing to show");
    let mut sheet = Sheet::new(timeline, cells.len(), columns, cell_width);
    sheet.fill_row_major(timeline, cells, 0)?;
    Ok(sheet.image)
}

struct Sheet {
    image: Image,
    columns: usize,
    cell: (u32, u32),
}

impl Sheet {
    fn new(timeline: &Timeline, cells: usize, columns: usize, cell_width: u32) -> Self {
        let size = Canvas::for_timeline(timeline, Some(cell_width));
        let columns = columns.clamp(1, cells.max(1));
        let rows = cells.div_ceil(columns) as u32;
        let width = columns as u32 * (size.width + GUTTER) + GUTTER;
        let height = rows * (size.height + GUTTER) + GUTTER;
        Sheet {
            image: Image::new(width, height, [40, 40, 40]),
            columns,
            cell: (size.width, size.height),
        }
    }

    /// Draws `cells` starting at grid position `first`, left to right.
    fn fill_row_major(&mut self, timeline: &Timeline, cells: &[Cell], first: usize) -> Result<()> {
        let mut canvas = Canvas::for_timeline(timeline, Some(self.cell.0));
        let mut compositor = canvas.compositor(timeline);
        for (n, cell) in cells.iter().enumerate() {
            let (column, row) = (
                ((first + n) % self.columns) as u32,
                ((first + n) / self.columns) as u32,
            );
            let (x, y) = (
                GUTTER + column * (self.cell.0 + GUTTER),
                GUTTER + row * (self.cell.1 + GUTTER),
            );
            if (0..timeline.frames).contains(&cell.frame) {
                canvas.draw(&mut compositor, cell.frame)?;
                self.image.paste(&canvas.image(), x, y);
            }
            let scale = (self.cell.0 / 240).max(1);
            self.image.label(x, y, &cell.label, scale);
        }
        Ok(())
    }
}

/// Before/after pictures of what an edit changed: `old` on the top row and
/// `new` below, at up to `count` moments where the two differ. `None` when
/// nothing visible or audible changed.
pub fn compare(
    old: &Timeline,
    new: &Timeline,
    count: usize,
    cell_width: u32,
) -> Result<Option<Image>> {
    let changed = changed_frames(old, new);
    if changed.is_empty() {
        return Ok(None);
    }
    // Spread the samples over the changed frames only, always including the
    // first and last, which is where an edit begins and ends.
    let total: i64 = changed.iter().map(|range| range.end - range.start).sum();
    let count = (count.max(1) as i64).min(total);
    let nth = |position: i64| {
        let mut left = position;
        for range in &changed {
            if left < range.end - range.start {
                return range.start + left;
            }
            left -= range.end - range.start;
        }
        unreachable!("position is within the changed frames")
    };
    let picked: Vec<i64> = (0..count)
        .map(|n| nth(n * (total - 1) / (count - 1).max(1)))
        .collect();

    let row = |timeline: &Timeline, name: &str| -> Vec<Cell> {
        picked
            .iter()
            .map(|&frame| match frame < timeline.frames {
                true => Cell {
                    frame,
                    label: format!("{name} {}", caption(timeline, frame)),
                },
                false => Cell {
                    frame,
                    label: format!("{name} past end"),
                },
            })
            .collect()
    };
    // Both rows share the new timeline's cell size so they line up.
    let mut sheet = Sheet::new(new, picked.len() * 2, picked.len(), cell_width);
    sheet.fill_row_major(old, &row(old, "before"), 0)?;
    sheet.fill_row_major(new, &row(new, "after"), picked.len())?;
    Ok(Some(sheet.image))
}
