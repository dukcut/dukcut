//! Studio chrome. Video and its overlays keep a neutral dark surround.
use gpui::{prelude::*, *};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Mode {
    #[default]
    System,
    Dark,
    Light,
}
impl Mode {
    pub fn next(self) -> Self {
        match self {
            Self::System => Self::Dark,
            Self::Dark => Self::Light,
            Self::Light => Self::System,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "◐  Auto",
            Self::Dark => "☾  Dark",
            Self::Light => "☀  Light",
        }
    }
    pub fn resolve(self, appearance: WindowAppearance) -> Palette {
        match self {
            Self::Light => LIGHT,
            Self::System
                if matches!(
                    appearance,
                    WindowAppearance::Light | WindowAppearance::VibrantLight
                ) =>
            {
                LIGHT
            }
            _ => DARK,
        }
    }
}
#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: u32,
    pub panel: u32,
    pub raised: u32,
    pub line: u32,
    pub fg: u32,
    pub muted: u32,
    pub accent: u32,
    pub tint: u32,
    pub hover: u32,
    pub track: u32,
    pub audio: u32,
    pub alert: u32,
}
pub const DARK: Palette = Palette {
    bg: 0x09090b,
    panel: 0x121215,
    raised: 0x1e1e24,
    line: 0x313139,
    fg: 0xfafafa,
    muted: 0xaaaab7,
    accent: 0x818cf8,
    tint: 0x242547,
    hover: 0x35355c,
    track: 0x30345a,
    audio: 0x30304a,
    alert: 0xff997e,
};
pub const LIGHT: Palette = Palette {
    bg: 0xfafafa,
    panel: 0xffffff,
    raised: 0xf1f1f5,
    line: 0xdadbe5,
    fg: 0x09090b,
    muted: 0x565667,
    accent: 0x4f46e5,
    tint: 0xededff,
    hover: 0xdedfff,
    track: 0xe2e5ff,
    audio: 0xece6fa,
    alert: 0xbe4127,
};

impl Palette {
    fn base(self, label: &str) -> Div {
        div()
            .cursor_pointer()
            .rounded_md()
            .px_2()
            .py_1()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .bg(rgb(self.raised))
            .text_color(rgb(self.fg))
            .child(label.to_owned())
    }
    pub fn control(self, label: &str) -> Div {
        self.base(label).hover(move |d| d.bg(rgb(self.hover)))
    }
    pub fn primary(self, label: &str) -> Div {
        self.base(label)
            .px_3()
            .bg(rgb(self.accent))
            .text_color(rgb(self.bg))
            .hover(move |d| d.bg(rgb(self.fg)).text_color(rgb(self.bg)))
    }
    pub fn logo(self, height: f32, mark: bool) -> impl IntoElement {
        static IMAGES: [OnceLock<Arc<RenderImage>>; 4] = [const { OnceLock::new() }; 4];
        let i = usize::from(self.bg == LIGHT.bg) + 2 * usize::from(mark);
        let image = IMAGES[i].get_or_init(|| render_logo(i));
        img(image.clone())
            .h(px(height))
            .w(px(if mark { height } else { height * 226. / 64. }))
            .object_fit(ObjectFit::Contain)
    }
}

// GPUI's Metal atlas expects BGRA. Rasterize the embedded vector once
// at Retina resolution and keep the same texture across redraws.
fn render_logo(index: usize) -> Arc<RenderImage> {
    use resvg::{tiny_skia, usvg};
    let sources: [&[u8]; 4] = [
        include_bytes!("../brand/dukcut-logo-dark.svg"),
        include_bytes!("../brand/dukcut-logo-light.svg"),
        include_bytes!("../brand/dukcut-mark-dark.svg"),
        include_bytes!("../brand/dukcut-mark-light.svg"),
    ];
    let tree = usvg::Tree::from_data(sources[index], &usvg::Options::default())
        .expect("embedded brand SVG");
    let size = tree.size().to_int_size();
    let (w, h) = (size.width() * 4, size.height() * 4);
    let mut pixels = tiny_skia::Pixmap::new(w, h).unwrap();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(4., 4.),
        &mut pixels.as_mut(),
    );
    let mut bytes = pixels.take();
    for p in bytes.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    let frame = image::Frame::new(image::RgbaImage::from_raw(w, h, bytes).unwrap());
    Arc::new(RenderImage::new([frame]))
}
/// A soft highlight sweeps across the glyphs without moving the text.
pub fn shine(label: &'static str, seconds: f32, t: Palette) -> Div {
    let center = (seconds / 1.65).fract() * (label.chars().count() as f32 + 7.) - 3.5;
    let spans = label.char_indices().enumerate().map(|(i, (byte, ch))| {
        let distance = ((i as f32 - center) / 2.8).abs().min(1.);
        let mut light = rgb(t.fg);
        light.a = 0.5 + 0.5 * (std::f32::consts::PI * distance).cos();
        let color = rgb(t.muted).blend(light);
        (
            byte..byte + ch.len_utf8(),
            HighlightStyle {
                color: Some(color.into()),
                ..Default::default()
            },
        )
    });
    div()
        .px_2()
        .py_1()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .child(StyledText::new(label).with_highlights(spans))
}

#[cfg(test)]
mod tests {
    use super::{DARK, LIGHT, Mode};
    use gpui::WindowAppearance;

    fn luminance(color: u32) -> f64 {
        let linear = |shift: u32| {
            let value = ((color >> shift) & 255) as f64 / 255.;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
    }

    #[test]
    fn text_contrast() {
        for t in [DARK, LIGHT] {
            for (fg, bg) in [
                (t.fg, t.panel),
                (t.muted, t.panel),
                (t.muted, t.bg),
                (t.accent, t.bg),
                (t.accent, t.tint),
                (t.fg, t.track),
                (t.fg, t.audio),
                (t.muted, t.raised),
            ] {
                let (a, b) = (luminance(fg), luminance(bg));
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(ratio >= 4.5, "{fg:x} on {bg:x}: {ratio}");
            }
        }
    }
    #[test]
    fn appearance_cycle() {
        assert_eq!(
            Mode::System.resolve(WindowAppearance::VibrantLight).bg,
            LIGHT.bg
        );
        assert_eq!(
            Mode::System.next().resolve(WindowAppearance::Light).bg,
            DARK.bg
        );
        assert_eq!(
            Mode::Dark.next().resolve(WindowAppearance::Dark).bg,
            LIGHT.bg
        );
        assert!(Mode::Light.next() == Mode::System);
    }
}
