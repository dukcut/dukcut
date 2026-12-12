//! Compositing, text, shape, and look primitives on planar YUV 4:2:0.

pub mod caption;
pub mod cpu;
pub mod family;
pub mod flow;
mod font;
pub mod gradient;
mod layout;
pub mod look;
pub mod plane;
pub mod reveal;
pub mod scene;
pub mod shape;
pub mod text;
pub mod visualizer;

/// A borrowed 8-bit planar YUV 4:2:0 picture. Strides may exceed the width.
pub struct Yuv420<'a> {
    pub width: u32,
    pub height: u32,
    pub planes: [&'a [u8]; 3],
    pub strides: [u32; 3],
    /// Per-pixel opacity at full resolution, with its stride. Opaque when `None`.
    pub alpha: Option<(&'a [u8], u32)>,
}
