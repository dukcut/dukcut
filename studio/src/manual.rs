use super::{Drag, Event, Layout, Studio, review};
use dukcut_core::project::Animated;
use gpui::{prelude::*, *};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Move,
    Head,
    Tail,
}
#[derive(Clone, Copy)]
pub struct Gesture {
    mode: Mode,
    anchor: f32,
    pub delta: f64,
    pub row: usize,
}
#[derive(Default)]
pub struct Manual {
    pub selected: Option<(usize, usize)>,
    pub range: Option<[f64; 2]>,
    pub inspect: bool,
    pub stop_at: Option<f64>,
}
pub fn row_height(l: Layout, count: usize) -> f32 {
    ((l.height - l.top - 126.) / count.max(1) as f32).clamp(14., 34.)
}
fn ordered(a: f64, b: f64) -> [f64; 2] {
    [a.min(b), a.max(b)]
}
fn snap(t: f64, fps: f64) -> f64 {
    (t * fps).round() / fps
}
fn bounds(mode: Mode, start: f64, len: f64, d: f64) -> (f64, f64) {
    match mode {
        Mode::Move => (start + d, len),
        Mode::Head => (start + d, len - d),
        Mode::Tail => (start, len + d),
    }
}
impl Studio {
    pub fn manual_review(&mut self, op: Value) {
        if self.busy || self.proposal.is_some() {
            return;
        }
        self.notice = Some(super::Notice::progress("Validating edit…"));
        self.busy = true;
        self.manual.inspect = false;
        self.notes_open = false;
        self.serial += 1;
        let image = self
            ._cache
            .path()
            .join(format!("manual-{}.png", self.serial));
        let path = self.path.clone();
        let revision = self.revision.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let batch = if op.is_array() { op } else { json!([op]) };
            let event = match review::validate(&path, revision, batch.to_string(), image) {
                Ok(p) => Event::Review(p),
                Err(e) => Event::Notice(super::Notice::error("Edit rejected", format!("{e:#}"))),
            };
            let _ = tx.send(event);
            let _ = tx.send(Event::Done);
        });
    }
    fn pointer_time(&self, l: Layout, x: f32) -> f64 {
        snap(
            self.offset + self.duration / self.zoom * (x / l.split).clamp(0., 1.) as f64,
            self.project.output.fps.as_f64(),
        )
        .min(self.duration)
    }
    pub fn begin_timeline(&mut self, l: Layout, x: f32, y: f32, shift: bool) {
        self.blur();
        self.manual.stop_at = None;
        if let Some(p) = &mut self.player {
            p.play(false)
        }
        self.compare = false;
        let t = self.pointer_time(l, x);
        if shift {
            self.manual.range = Some([t, t]);
            self.drag = Some(Drag::Range(t));
            self.manual.inspect = true;
            self.notes_open = false;
            return;
        }
        let top = l.top + 122.;
        let row = ((y - top) / row_height(l, self.project.tracks.len())) as usize;
        let scale = l.split as f64 * self.zoom / self.duration;
        let raw = self.offset + x as f64 / scale;
        if y >= top
            && let Some(track) = self.project.tracks.get(row)
            && let Some((index, c)) = track
                .clips
                .iter()
                .enumerate()
                .find(|(_, c)| raw >= c.start && raw < c.start + c.duration)
        {
            let edge = 7f64.min(c.duration * scale * 0.25);
            let mode = if (raw - c.start) * scale < edge {
                Mode::Head
            } else if (c.start + c.duration - raw) * scale < edge {
                Mode::Tail
            } else {
                Mode::Move
            };
            self.manual.selected = Some((row, index));
            self.manual.inspect = true;
            self.notes_open = false;
            if !self.busy && self.proposal.is_none() {
                self.drag = Some(Drag::Clip(Gesture {
                    mode,
                    anchor: x,
                    delta: 0.,
                    row,
                }));
            }
            self.seek(t);
            return;
        }
        self.drag = Some(Drag::Seek);
        self.seek(t);
    }
    pub fn update_manual(&mut self, l: Layout, x: f32, y: f32) {
        match self.drag {
            Some(Drag::Range(a)) => self.manual.range = Some(ordered(a, self.pointer_time(l, x))),
            Some(Drag::Clip(mut g)) => {
                let Some((r, i)) = self.manual.selected else {
                    return;
                };
                let c = &self.project.tracks[r].clips[i];
                let fps = self.project.output.fps.as_f64();
                let d = if (x - g.anchor).abs() < 3. {
                    0.
                } else {
                    snap(
                        (x - g.anchor) as f64 * self.duration / self.zoom / l.split as f64,
                        fps,
                    )
                };
                let max = (c.duration - 1. / fps).max(0.);
                g.delta = match g.mode {
                    Mode::Move => d.max(-c.start),
                    Mode::Head => d.clamp(-c.start, max),
                    Mode::Tail => d.max(-max),
                };
                if g.mode == Mode::Move && y >= l.top + 122. {
                    let row =
                        ((y - l.top - 122.) / row_height(l, self.project.tracks.len())) as usize;
                    if row < self.project.tracks.len() {
                        g.row = row
                    }
                }
                self.drag = Some(Drag::Clip(g));
            }
            _ => {}
        }
    }
    pub fn ghost(&self) -> Option<(usize, f64, f64)> {
        let Some(Drag::Clip(g)) = self.drag else {
            return None;
        };
        let (r, i) = self.manual.selected?;
        let c = &self.project.tracks[r].clips[i];
        let (start, len) = bounds(g.mode, c.start, c.duration, g.delta);
        Some((g.row, start, len))
    }
    pub fn drop_clip(&mut self, g: Gesture) {
        let Some((r, i)) = self.manual.selected else {
            return;
        };
        if g.delta == 0. && g.row == r {
            return;
        }
        let c = &self.project.tracks[r].clips[i];
        self.manual_review(match g.mode{
            Mode::Move=>json!({"op":"move_clip","clip":c.id,"start":c.start+g.delta,"track":self.project.tracks[g.row].id}),
            Mode::Head=>json!({"op":"trim","clip":c.id,"head":g.delta}),
            Mode::Tail=>json!({"op":"trim","clip":c.id,"tail":-g.delta}),
        })
    }
    pub fn inspector(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let button = |label: &str, op: Value| {
            t.control(label).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, _, _, _| s.manual_review(op.clone())),
            )
        };
        let mut panel = div().flex().flex_col().gap_2();
        let empty = crate::titles::empty(&self.project);
        if !empty.is_empty() && self.duration > 0. {
            panel = panel.child(button(
                &format!("Remove empty tracks ({})", empty.len()),
                Value::Array(empty),
            ));
        }
        if let Some([a, b]) = self.manual.range {
            panel = panel
                .child(
                    div()
                        .text_color(rgb(t.accent))
                        .child(format!("IN  {a:.3}    OUT  {b:.3}    Δ {:.3}s", b - a)),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .cursor_pointer()
                                .text_color(rgb(t.accent))
                                .child("▶ Range")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |s, _, _, _| {
                                        if s.player.is_some() && b > a {
                                            s.seek(a);
                                            s.toggle();
                                            s.manual.stop_at = Some(b);
                                        }
                                    }),
                                ),
                        )
                        .child(button(
                            "Cut all tracks",
                            json!({"op":"cut","start":a,"end":b}),
                        ))
                        .child(div().cursor_pointer().child("Clear").on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|s, _, _, _| {
                                s.manual.range = None;
                                s.manual.stop_at = None;
                            }),
                        )),
                );
        }
        let Some((r, i)) = self.manual.selected else {
            return panel.child("Select a clip below. Shift-drag to mark a range.");
        };
        let track = &self.project.tracks[r];
        let c = &track.clips[i];
        let (row, start, len) = self.ghost().unwrap_or((r, c.start, c.duration));
        panel = panel
            .child(
                div()
                    .text_color(rgb(t.accent))
                    .child(format!("{}   /   {}", self.project.tracks[row].id, c.id)),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .children([("START", start), ("DURATION", len)].map(|(name, value)| {
                        div()
                            .flex_1()
                            .p_2()
                            .rounded_md()
                            .bg(rgb(t.raised))
                            .child(div().text_xs().text_color(rgb(t.muted)).child(name))
                            .child(format!("{value:.3} s"))
                    })),
            )
            .child(format!(
                "Source  {}    In  {:.3}s",
                c.asset.as_deref().unwrap_or("Generated"),
                c.source_in
            ));
        panel = panel.child(
            div()
                .mt_2()
                .pt_2()
                .border_t_1()
                .border_color(rgb(t.line))
                .text_xs()
                .text_color(rgb(t.muted))
                .child("CLIP PROPERTIES"),
        );
        for (key, label, value, step) in [
            ("gain_db", "Gain dB", &c.gain_db, 1.),
            ("opacity", "Opacity", &c.opacity, 0.05),
        ] {
            let Animated::Fixed(v) = value else {
                panel = panel.child(format!("{label}  ·  Keyframed"));
                continue;
            };
            let mut line = div()
                .flex()
                .gap_2()
                .items_center()
                .child(div().flex_1().child(format!("{label}    {v:.2}")));
            for (sign, d) in [("−", -step), ("+", step)] {
                let next = if key == "opacity" {
                    (v + d).clamp(0., 1.)
                } else {
                    v + d
                };
                line = line.child(button(
                    sign,
                    json!({"op":"set","clip":c.id,"fields":{(key):next}}),
                ));
            }
            panel = panel.child(line);
        }
        let mut line = div().flex().gap_2();
        let at = snap(self.pos(), self.project.output.fps.as_f64());
        if at > c.start && at < c.start + c.duration {
            line = line.child(button(
                "Split here",
                json!({"op":"split","clip":c.id,"at":at}),
            ));
        }
        panel
            .child(line.child(button("Remove", json!({"op":"remove_clip","clip":c.id}))))
            .child("Drag a clip to move it or its edges to trim. Shift-drag for a range.")
    }
}
#[cfg(test)]
mod tests {
    use super::{Mode, bounds, ordered, snap};
    #[test]
    fn trims_preserve_opposite_edge() {
        assert_eq!(bounds(Mode::Head, 2., 4., 1.), (3., 3.));
        assert_eq!(bounds(Mode::Tail, 2., 4., -1.), (2., 3.));
        assert_eq!(bounds(Mode::Move, 2., 4., 1.), (3., 4.));
    }
    #[test]
    fn reverse_range_snaps() {
        assert_eq!(ordered(snap(2.01, 30.), snap(0.99, 30.)), [1., 2.]);
    }
}
