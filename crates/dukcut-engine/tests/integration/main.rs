//! The engine's integration tests, one module per file beside this one.
//!
//! They are a single test binary on purpose: each binary links the whole
//! engine and compiles `common` again, so one binary instead of one per file
//! builds several times faster, and its tests all run in parallel. Run one
//! file's tests with `cargo test -p dukcut-engine --test integration transitions::`.

mod common;

mod adjustments;
mod alpha;
mod analysis;
mod animation;
mod bench;
mod blending;
mod cache;
mod captions;
mod censor;
mod channels;
mod chapters;
mod check;
mod color;
mod composition;
mod crossfades;
mod easing;
mod effects;
mod flow;
mod fonts;
mod formats;
mod frame_rate;
mod gradients;
mod grain;
mod hardware;
mod interpolation;
mod iteration;
mod joins;
mod keying;
mod luts;
mod mattes;
mod mixed_fonts;
mod mixing;
mod motion_blur;
mod moving_fills;
mod nesting;
mod numbers;
mod orientation;
mod preview;
mod punch;
mod reframe;
mod render;
mod reverse;
mod scenes;
mod shake;
mod shapes;
mod sound;
mod sound_effects;
mod speakers;
mod speed;
mod styles;
mod sync;
mod text_motion;
mod tracking;
mod transitions;
mod typography;
mod variants;
mod visualizer;
