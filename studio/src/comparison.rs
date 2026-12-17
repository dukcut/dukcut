//! Matched full-size stills of the original and the uncommitted timeline.
use crate::{Drag, Layout, Studio, duration_of, rect, review, theme};
use anyhow::{Result, ensure};
use dukcut_core::{Project, TrackKind, edit, project::Clip};
use gpui::{prelude::*, *};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Default)]
pub struct Comparison {
    pub frames: Vec<Pair>,
    pub focus: Option<f64>,
    pub lines: Vec<String>,
    pub duration: f64,
    pub error: Option<String>,
}
#[derive(Debug)]
pub struct Pair {
    pub time: f64,
    pub before: Option<PathBuf>,
    pub after: Option<PathBuf>,
}
#[derive(Default, Clone, Copy, PartialEq)]
pub enum Mode {
    Before,
    #[default]
    After,
    Split,
}
pub struct Viewer {
    pub mode: Mode,
    pub index: usize,
    pub fraction: f32,
    pub details: bool,
}
impl Default for Viewer {
    fn default() -> Self {
        Self {
            mode: Mode::After,
            index: 0,
            fraction: 0.5,
            details: false,
        }
    }
}
fn clock(time: f64) -> String {
    let cs = (time * 100.).round() as u64;
    format!("{:02}:{:02}.{:02}", cs / 6000, cs / 100 % 60, cs % 100)
}
fn title(c: &Clip) -> String {
    if let Some(t) = &c.text {
        return format!("«{}»", t.content);
    }
    if c.composition.is_some() {
        return "Ilustración".into();
    }
    if c.shape.is_some() {
        return "Gráfico".into();
    }
    "Clip".into()
}
fn changes(before: &Project, after: &Project, focus: Option<f64>) -> (Vec<String>, Vec<f64>) {
    let mut lines = vec![];
    let mut ranges = vec![];
    let old = before
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .collect::<Vec<_>>();
    let new = after
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .collect::<Vec<_>>();
    let tracks = |p: &Project| {
        p.tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(move |c| (c.id.clone(), t.id.clone())))
            .collect::<std::collections::HashMap<_, _>>()
    };
    let original_tracks = tracks(before);
    let proposed_tracks = tracks(after);
    let by_id = new
        .iter()
        .map(|c| (&c.id, *c))
        .collect::<std::collections::HashMap<_, _>>();
    let mut matched = std::collections::HashSet::new();
    for a in &old {
        let same = by_id.get(&a.id).copied();
        let replacement = || {
            new.iter().copied().find(|b| {
                a.text.is_some()
                    && b.text.is_some()
                    && a.start == b.start
                    && a.duration == b.duration
                    && !matched.contains(&b.id)
                    && !original_tracks.contains_key(&b.id)
            })
        };
        let b = same.or_else(replacement);
        if let Some(b) = b {
            matched.insert(b.id.clone());
            let moved = original_tracks[&a.id] != proposed_tracks[&b.id];
            if *a == b && !moved {
                continue;
            }
            let label = if title(a) != title(b) {
                format!("{}  →  {}", title(a), title(b))
            } else if a.start != b.start {
                format!("{} · {} → {}", title(a), clock(a.start), clock(b.start))
            } else if a.duration != b.duration {
                format!("{} · {:.2} s → {:.2} s", title(a), a.duration, b.duration)
            } else if moved {
                format!(
                    "{} · {} → {}",
                    title(a),
                    original_tracks[&a.id],
                    proposed_tracks[&b.id]
                )
            } else if a.position != b.position {
                format!("Nueva posición de {}", title(a))
            } else if a.opacity != b.opacity {
                "Cambio de opacidad".into()
            } else if a.gain_db != b.gain_db {
                "Cambio de volumen".into()
            } else if a.scale != b.scale {
                "Cambio de escala".into()
            } else {
                format!("Ajuste de {}", title(b))
            };
            let span = if a.start == b.start && a.duration != b.duration {
                let cut = a.start + a.duration.min(b.duration);
                ranges.push(((cut - 0.1).max(a.start), 0.05));
                (
                    a.start + a.duration.min(b.duration),
                    (a.duration - b.duration).abs(),
                )
            } else {
                (b.start, b.duration)
            };
            ranges.push(span);
            lines.push(format!(
                "{label}\n{} – {}",
                clock(b.start),
                clock(b.start + b.duration)
            ));
        } else {
            ranges.push((a.start, a.duration));
            lines.push(format!("Se elimina {} · {}", title(a), clock(a.start)));
        }
    }
    for b in new.iter().filter(|b| !matched.contains(&b.id)) {
        ranges.push((b.start, b.duration));
        lines.push(format!(
            "Se añade {}\n{} – {}",
            title(b),
            clock(b.start),
            clock(b.start + b.duration)
        ));
    }
    if before.output != after.output {
        lines.push(format!(
            "Formato · {} × {} · {} fps",
            after.output.width,
            after.output.height,
            after.output.fps.as_f64()
        ));
        ranges.push((0., duration_of(after).unwrap_or_default()));
    }
    if before.tracks.len() > after.tracks.len() {
        lines.push(format!(
            "Pistas eliminadas · {}",
            before.tracks.len() - after.tracks.len()
        ));
    }
    let mut times = vec![];
    if let Some(f) = focus
        && ranges.iter().any(|(a, d)| f >= *a && f < a + d)
    {
        times.push(f);
    }
    for factor in [0.5, 0.1, 0.9] {
        for &(a, d) in &ranges {
            let t = a + d * factor;
            if times.len() < 4 && !times.iter().any(|v| (v - t).abs() < 0.1) {
                times.push(t);
            }
        }
    }
    times.sort_by(f64::total_cmp);
    (lines, times)
}

fn still(project: &Project, path: &Path, time: f64, out: PathBuf) -> Result<Option<PathBuf>> {
    if time >= duration_of(project)?
        || !project
            .tracks
            .iter()
            .any(|t| t.kind == TrackKind::Video && !t.clips.is_empty())
    {
        return Ok(None);
    }
    let w = project.output.width;
    let width = w
        .min(1440)
        .min((1440. * w as f64 / project.output.height as f64).round() as u32)
        .max(1);
    review::run(
        review::cli()
            .arg("frame")
            .arg(path)
            .args([
                "--at",
                &time.to_string(),
                "--width",
                &width.to_string(),
                "-o",
            ])
            .arg(&out),
    )?;
    Ok(Some(out))
}
pub fn build(
    path: &Path,
    revision: &str,
    ops: &str,
    base: &Path,
    focus: Option<f64>,
) -> Result<Comparison> {
    let text = fs::read_to_string(path)?;
    ensure!(
        dukcut_core::sha256::hex(text.as_bytes()) == revision,
        "Project changed"
    );
    let before = Project::parse(&text)?;
    let mut after = before.clone();
    let raw: Vec<serde_json::Value> = serde_json::from_str(ops)?;
    let zoom = raw.iter().find(|op| op["op"] == "punch_in").and_then(|op| {
        let a = op["range"][0].as_f64()?;
        let b = op["range"][1].as_f64()?;
        Some((a + b) * 0.5)
    });
    let focus = zoom.or(focus);
    for op in serde_json::from_str::<Vec<edit::Op>>(ops)? {
        edit::apply(&mut after, &op).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    }
    let (lines, times) = changes(&before, &after, focus);
    let mut preview = Comparison {
        lines,
        focus,
        duration: duration_of(&after)?,
        ..Default::default()
    };
    if times.is_empty() {
        return Ok(preview);
    }
    // Keep relative asset paths valid. The saved project is never rewritten.
    let temp = tempfile::Builder::new()
        .prefix(".studio-review-")
        .suffix(".json")
        .tempfile_in(path.parent().unwrap())?;
    fs::write(temp.path(), after.to_json())?;
    for (index, time) in times.into_iter().enumerate() {
        let a = still(
            &before,
            path,
            time,
            base.with_extension(format!("{index}-before.png")),
        );
        let b = still(
            &after,
            temp.path(),
            time,
            base.with_extension(format!("{index}-after.png")),
        );
        match (a, b) {
            (Ok(None), Ok(None)) => {}
            (Ok(before), Ok(after)) => preview.frames.push(Pair {
                time,
                before,
                after,
            }),
            (Err(e), _) | (_, Err(e)) => {
                preview.error = Some(e.to_string());
                break;
            }
        }
    }
    Ok(preview)
}

impl Studio {
    pub fn comparison_screen(&self, l: Layout, pair: &Pair, cx: &mut Context<Self>) -> Div {
        let w = l.split;
        let h = l.top - 94.;
        let frame = |source: &Option<PathBuf>| {
            let area = rect(0., 0., w, h).bg(rgb(theme::DARK.bg));
            if let Some(file) = source {
                area.child(img(file.clone()).size_full().object_fit(ObjectFit::Contain))
            } else {
                area.flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(theme::DARK.muted))
                    .child("Sin imagen en este instante")
            }
        };
        let mut screen = rect(0., 42., w, h);
        match self.viewer.mode {
            Mode::After => screen.child(frame(&pair.after)),
            Mode::Before => screen.child(frame(&pair.before)),
            Mode::Split => {
                let x = w * self.viewer.fraction;
                screen = screen
                    .child(frame(&pair.after))
                    .child(rect(0., 0., x, h).child(frame(&pair.before)))
                    .child(rect(x - 1., 0., 2., h).bg(rgb(0xffffff)))
                    .child(
                        rect(x - 15., h / 2. - 15., 30., 30.)
                            .rounded_full()
                            .bg(rgb(0xffffff))
                            .text_color(rgb(0x191922))
                            .flex()
                            .justify_center()
                            .items_center()
                            .child("↔"),
                    );
                for (left, label) in [(10., "Antes"), (w - 84., "Después")] {
                    screen = screen.child(
                        rect(left, 10., 74., 25.)
                            .rounded_md()
                            .bg(rgba(0x12121ee0))
                            .text_color(rgb(0xffffff))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .child(label),
                    );
                }
                screen.cursor_col_resize().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                        s.drag = Some(Drag::Wipe);
                        s.move_pointer(l, e.position.x.into(), 0.);
                        cx.notify();
                    }),
                )
            }
        }
    }
    pub fn step_comparison(&mut self, next: bool) {
        if let Some(p) = &self.proposal {
            let count = p.preview.frames.len();
            if count > 0 {
                self.viewer.index = (self.viewer.index + if next { 1 } else { count - 1 }) % count;
            }
        }
    }
    pub fn comparison_controls(&self, l: Layout, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let frames = &self.proposal.as_ref().unwrap().preview.frames;
        let mut bar = rect(0., l.top - 48., l.split, 42.)
            .bg(rgb(t.panel))
            .flex()
            .gap_1()
            .items_center()
            .justify_center();
        #[cfg(feature = "review-smoke")]
        if let Some(f) = &self.fixture {
            let controls = f.comparison.clone();
            bar = bar.on_children_prepainted(move |bounds, _, _| *controls.borrow_mut() = bounds);
        }
        for (mode, name) in [
            (Mode::Before, "Antes"),
            (Mode::Split, "Dividir"),
            (Mode::After, "Después"),
        ] {
            bar = bar.child(
                t.control(name)
                    .text_xs()
                    .when(mode == self.viewer.mode, |d| {
                        d.bg(rgb(t.tint)).text_color(rgb(t.accent))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, _, _, cx| {
                            s.viewer.mode = mode;
                            cx.notify();
                        }),
                    ),
            );
        }
        let count = frames.len();
        let step = |next: bool, cx: &mut Context<Self>| {
            t.control(if next { "›" } else { "‹" }).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, _, _, cx| {
                    s.step_comparison(next);
                    cx.notify();
                }),
            )
        };
        bar.when(count > 1, |d| d.child(step(false, cx)))
            .when(l.split > 350., |d| {
                d.child(
                    div()
                        .text_xs()
                        .px_1()
                        .child(clock(frames[self.viewer.index].time)),
                )
            })
            .when(count > 1, |d| d.child(step(true, cx)))
            .when(count > 1 && l.split > 450., |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.muted))
                        .child(format!("{} de {count}", self.viewer.index + 1)),
                )
            })
    }
    pub fn review_card(&self, p: &review::Proposal, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut card = div()
            .rounded_lg()
            .border_1()
            .border_color(rgb(t.line))
            .bg(rgb(t.raised))
            .p_3()
            .mb_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(t.accent))
                    .child("CAMBIOS SIN APLICAR"),
            );
        if let Some(summary) = &p.summary {
            card = card.child(crate::markdown::render(summary, t));
        }
        for line in p.preview.lines.iter().take(4) {
            let (label, range) = line.split_once('\n').unwrap_or((line, ""));
            card = card.child(
                div()
                    .bg(rgb(t.panel))
                    .rounded_md()
                    .p_2()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(label.to_owned()),
                    )
                    .when(!range.is_empty(), |d| {
                        d.child(
                            div()
                                .mt_1()
                                .text_xs()
                                .text_color(rgb(t.muted))
                                .child(range.to_owned()),
                        )
                    }),
            );
        }
        if p.preview.lines.len() > 4 {
            card = card.child(format!(
                "+ {} cambios en los detalles",
                p.preview.lines.len() - 4
            ));
        }
        if p.preview.duration > 0. {
            let duration = if (self.duration - p.preview.duration).abs() < 0.005 {
                format!("Duración sin cambios · {}", clock(self.duration))
            } else {
                format!(
                    "Duración · {} → {}",
                    clock(self.duration),
                    clock(p.preview.duration)
                )
            };
            card = card.child(div().text_xs().text_color(rgb(t.muted)).child(duration));
        }
        if p.preview.error.is_some() {
            card = card.child("Vista previa incompleta. Consulta los detalles.");
        }
        card = card.child(
            div()
                .text_xs()
                .cursor_pointer()
                .text_color(rgb(t.accent))
                .child(if self.viewer.details {
                    "▾  Ocultar detalles"
                } else {
                    "▸  Ver detalles técnicos"
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.viewer.details = !s.viewer.details;
                        s.chat_scroll.scroll_to_bottom();
                        cx.notify();
                    }),
                ),
        );
        if self.viewer.details {
            for line in p.preview.lines.iter().skip(4) {
                card = card.child(line.clone());
            }
            let details = format!(
                "{}\n{}\n{}",
                review::description(p),
                p.diff,
                p.preview.error.as_deref().unwrap_or("")
            );
            card = card.child(div().text_xs().child(details)).child(
                t.control("Copiar detalles").text_xs().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        if let Some(p) = &s.proposal {
                            cx.write_to_clipboard(ClipboardItem::new_string(format!(
                                "{}\n{}",
                                p.diff, p.ops
                            )));
                        }
                    }),
                ),
            );
        }
        card
    }
}

#[cfg(test)]
mod tests {
    use super::{changes, review};
    use dukcut_core::Project;
    const ORIGINAL: &str = r#"{"version":1,"output":{"width":960,"height":540,"fps":30},"tracks":[{"id":"label1","kind":"video","clips":[{"id":"c18","text":{"content":"Shipit"},"position":[0,-0.75],"start":0,"duration":3}]},{"id":"label2","kind":"video","clips":[{"id":"c19","text":{"content":"De la idea al lanzamiento."},"position":[0,0.75],"start":0,"duration":3}]}]}"#;
    const OPS: &str = r#"[{"op":"remove_clip","clip":"c18"},{"op":"add_clip","track":"label1","clip":{"text":{"content":"Shipcode"},"position":[0,-0.75],"start":0,"duration":3}}]"#;
    #[test]
    fn title_replacement_is_one_change() {
        let before = Project::parse(ORIGINAL).unwrap();
        let after =
            Project::parse(&ORIGINAL.replace("Shipit", "Shipcode").replace("c18", "c21")).unwrap();
        let (lines, times) = changes(&before, &after, Some(0.97));
        assert_eq!(lines, ["«Shipit»  →  «Shipcode»\n00:00.00 – 00:03.00"]);
        assert!(times.contains(&0.97));
        assert!(times.windows(2).all(|v| v[0] < v[1]));
    }
    #[test]
    #[ignore = "Requires built CLI"]
    fn matched_title_frames() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("project.json");
        std::fs::write(&path, ORIGINAL)?;
        let proposal = review::validate_at(
            &path,
            dukcut_core::sha256::hex(ORIGINAL.as_bytes()),
            OPS.into(),
            dir.path().join("pair.png"),
            Some(0.97),
        )?;
        assert_eq!(proposal.preview.lines.len(), 1);
        let pair = proposal
            .preview
            .frames
            .iter()
            .find(|p| p.time == 0.97)
            .unwrap();
        let before = image::open(pair.before.as_ref().unwrap())?.into_rgb8();
        let after = image::open(pair.after.as_ref().unwrap())?.into_rgb8();
        assert_eq!(before.dimensions(), (960, 540));
        assert_ne!(before, after);
        assert!(
            before
                .enumerate_pixels()
                .all(|(x, y, c)| y < 270 || after.get_pixel(x, y) == c)
        );
        assert_eq!(std::fs::read_to_string(&path)?, ORIGINAL);
        review::apply(&path, &proposal)?;
        let out = dir.path().join("applied.png");
        review::run(
            review::cli()
                .arg("frame")
                .arg(&path)
                .args(["--at", "0.97", "-o"])
                .arg(&out),
        )?;
        assert_eq!(image::open(out)?.into_rgb8(), after);
        Ok(())
    }
}
