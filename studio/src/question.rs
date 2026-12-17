//! A question is a conversation turn, never an edit or a setup approval.
use crate::{Studio, theme::Palette};
use gpui::{prelude::*, *};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    question: String,
    #[serde(default)]
    options: Vec<String>,
}

pub fn parse(message: &str) -> Option<Question> {
    let text = message.trim();
    let body = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|s| s.strip_suffix("```"))
        .unwrap_or(text)
        .trim();
    if body.starts_with('{') {
        let mut q: Question = serde_json::from_str(body).ok()?;
        if q.question.trim().is_empty() {
            return None;
        }
        let mut seen = std::collections::HashSet::new();
        q.options = q
            .options
            .into_iter()
            .map(|o| o.trim().to_owned())
            .filter(|o| !o.is_empty() && o.chars().count() <= 120 && seen.insert(o.to_lowercase()))
            .take(4)
            .collect();
        return Some(q);
    }
    // Keep a free answer available if a provider falls back to plain text.
    (text.ends_with('?')
        && !text.starts_with("You   ")
        && !text.starts_with("```")
        && text.len() < 600)
        .then(|| Question {
            question: text.into(),
            options: vec![],
        })
}

impl Question {
    pub fn card(self, active: bool, t: Palette, cx: &mut Context<Studio>) -> Div {
        let mut card = div()
            .mb_2()
            .rounded_lg()
            .p_3()
            .bg(rgb(t.raised))
            .border_1()
            .border_color(rgb(if active { t.accent } else { t.line }))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(t.accent))
                    .mb_1()
                    .child("PREGUNTA"),
            )
            .child(crate::markdown::render(&self.question, t));
        if !active {
            return card;
        }
        for choice in self.options {
            card = card.child(
                div()
                    .mt_2()
                    .rounded_md()
                    .px_3()
                    .py_2()
                    .bg(rgb(t.tint))
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(choice.clone()))
                    .child(div().text_color(rgb(t.accent)).child("↗"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, _, _, cx| {
                            s.submit(Some(choice.clone()));
                            cx.notify();
                        }),
                    ),
            );
        }
        card.child(
            div()
                .mt_2()
                .child(t.control("Escribir respuesta…").on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.focus_composer = true;
                        cx.notify();
                    }),
                )),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::parse;
    #[test]
    fn separates_questions_from_edits() {
        let msg = "```json\n{\"question\":\"¿Formato?\",\"options\":[\"Vertical\",\" vertical \",\"\",\"Horizontal\"]}\n```";
        assert_eq!(parse(msg).unwrap().options, ["Vertical", "Horizontal"]);
        assert!(crate::review::parse(msg).unwrap().is_none());
        assert!(parse(r#"{"question":"Apply?","ops":[]}"#).is_none());
        assert!(parse(r#"{"question":"Confirm?","setup":{}}"#).is_none());
        assert!(parse("You   ¿Formato?").is_none());
        assert!(parse("¿Qué quieres crear?").unwrap().options.is_empty());
    }
    #[test]
    #[ignore = "Sends synthetic project setup to signed-in agents"]
    fn live_questions() -> anyhow::Result<()> {
        let (tx, _rx) = std::sync::mpsc::channel();
        for claude in [false, true] {
            let prompt = format!(
                "{}\n{}\nRequest: Vamos a configurar un proyecto guiado. Pregúntame en qué plataforma lo publicaré antes de continuar.",
                crate::review::INSTRUCTIONS,
                crate::session::GUIDE
            );
            let reply = crate::jobs::agent(claude, prompt, &tx)?;
            let q = parse(&reply).expect("Expected question");
            eprintln!(
                "{}: {} {:?}",
                crate::models::AGENTS[claude as usize],
                q.question,
                q.options
            );
            assert!(q.options.len() >= 2);
        }
        Ok(())
    }
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct Preview {
    id: String,
    caption: String,
    font: String,
    sample: String,
    colors: Vec<String>,
    layers: Vec<Layer>,
}
#[derive(serde::Deserialize)]
struct Layer {
    color: String,
    path: String,
}
#[derive(serde::Deserialize)]
struct Group {
    question: String,
    options: Vec<String>,
    #[serde(default)]
    previews: Vec<Preview>,
}
#[derive(serde::Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Board {
    answer: String,
    images: Vec<Preview>,
    questions: Vec<Group>,
}

pub fn board(text: &str) -> Option<Board> {
    let body = text
        .trim()
        .trim_start_matches("```json")
        .trim_matches('`')
        .trim();
    if !body.starts_with('{') {
        return None;
    }
    let b: Board = serde_json::from_str(body).ok()?;
    if b.questions.len() > 6
        || b.questions
            .iter()
            .any(|q| q.question.trim().is_empty() || !(1..=5).contains(&q.options.len()))
        || (b.questions.is_empty() && b.answer.is_empty() && b.images.is_empty())
    {
        return None;
    }
    Some(b)
}
fn color(hex: &str) -> Option<u32> {
    let s = hex.strip_prefix('#')?;
    (s.len() == 6)
        .then(|| u32::from_str_radix(s, 16).ok())
        .flatten()
}
impl Preview {
    // Accept only path geometry and opaque fills, never arbitrary SVG or external resources.
    fn illustration(&self) -> Option<std::sync::Arc<RenderImage>> {
        use resvg::{tiny_skia, usvg};
        use std::{cell::RefCell, collections::HashMap, sync::Arc};
        thread_local! {static CACHE:RefCell<HashMap<String,Arc<RenderImage>>>=RefCell::default();}
        if !(1..=24).contains(&self.layers.len()) {
            return None;
        }
        let mut svg = String::from(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="480" height="270" viewBox="0 0 160 90">"#,
        );
        for layer in &self.layers {
            if layer.path.len() > 4096
                || !layer
                    .path
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" .,+-".contains(&b))
            {
                return None;
            }
            svg.push_str(&format!(
                r##"<path fill="#{:06x}" d="{}"/>"##,
                color(&layer.color)?,
                layer.path
            ));
        }
        svg.push_str("</svg>");
        let id = dukcut_core::sha256::hex(svg.as_bytes());
        if let Some(hit) = CACHE.with_borrow(|c| c.get(&id).cloned()) {
            return Some(hit);
        }
        let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).ok()?;
        let mut pix = tiny_skia::Pixmap::new(480, 270)?;
        resvg::render(&tree, tiny_skia::Transform::identity(), &mut pix.as_mut());
        let mut bytes = pix.take();
        for p in bytes.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        let frame = image::Frame::new(image::RgbaImage::from_raw(480, 270, bytes)?);
        let picture = Arc::new(RenderImage::new([frame]));
        CACHE.with_borrow_mut(|cache| {
            if cache.len() >= 48 {
                cache.clear();
            }
            cache.insert(id, picture.clone());
        });
        Some(picture)
    }
    fn render(&self, s: &Studio, t: Palette, cx: &mut Context<Studio>) -> Div {
        let mut d = div().mt_2().flex().flex_col().gap_1();
        let source: Option<ImageSource> = crate::research::image_path(&s.chat_path(), &self.id)
            .filter(|p| p.is_file())
            .map(Into::into)
            .or_else(|| self.illustration().map(Into::into));
        if let Some(source) = source {
            d = d.child(
                div()
                    .cursor_pointer()
                    .child(
                        img(source.clone())
                            .w_full()
                            .h(px(155.))
                            .object_fit(ObjectFit::Contain)
                            .rounded_md(),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, _, window, cx| {
                            s.editor().blur(false);
                            s.focus.focus(window);
                            s.reference = Some(source.clone());
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            );
        } else if !self.id.is_empty() {
            d = d.child(
                div()
                    .text_xs()
                    .text_color(rgb(t.muted))
                    .child("Captura no disponible"),
            );
        }
        let colors = self
            .colors
            .iter()
            .filter_map(|c| color(c))
            .take(6)
            .collect::<Vec<_>>();
        if !self.sample.is_empty() || !self.font.is_empty() {
            let font = match self.font.as_str() {
                "Georgia" | "Helvetica Neue" | "Menlo" | "Avenir Next" | "Times New Roman"
                | "Verdana" | "Palatino" | "Futura" => self.font.clone(),
                _ => "Helvetica Neue".into(),
            };
            let bg = colors.first().copied().unwrap_or(t.panel);
            let light = ((bg >> 16) * 299 + ((bg >> 8) & 255) * 587 + (bg & 255) * 114) > 140000;
            let fg = colors
                .get(1)
                .copied()
                .unwrap_or(if light { 0x101014 } else { 0xffffff });
            d = d
                .child(
                    div()
                        .rounded_md()
                        .p_3()
                        .bg(rgb(bg))
                        .text_color(rgb(fg))
                        .font_family(font.clone())
                        .text_xl()
                        .child(if self.sample.is_empty() {
                            "Aa · 0123".into()
                        } else {
                            self.sample.clone()
                        }),
                )
                .child(div().text_xs().text_color(rgb(t.muted)).child(font));
        }
        if !colors.is_empty() {
            d = d.child(
                div().flex().rounded_sm().overflow_hidden().children(
                    colors
                        .into_iter()
                        .map(|v| div().h(px(16.)).flex_1().bg(rgb(v))),
                ),
            );
        }
        if !self.caption.is_empty() {
            d = d.child(
                div()
                    .text_xs()
                    .text_color(rgb(t.muted))
                    .child(self.caption.clone()),
            );
        }
        d
    }
}
impl Board {
    pub fn selected(&self, choices: &[Option<usize>]) -> String {
        self.questions
            .iter()
            .zip(choices)
            .filter_map(|(q, c)| Some(format!("{} — {}", q.question, q.options.get((*c)?)?)))
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn response(&self, choices: &[Option<usize>]) -> Option<String> {
        self.questions
            .iter()
            .enumerate()
            .map(|(i, q)| {
                Some(format!(
                    "{} — {}",
                    q.question,
                    q.options.get((*choices.get(i)?)?)?
                ))
            })
            .collect::<Option<Vec<_>>>()
            .map(|v| v.join("\n"))
    }
    pub fn card(self, active: bool, s: &Studio, cx: &mut Context<Studio>) -> Div {
        let t = s.theme;
        let mut d = div()
            .mb_2()
            .p_3()
            .rounded_lg()
            .bg(rgb(t.raised))
            .border_1()
            .border_color(rgb(if active && !self.questions.is_empty() {
                t.accent
            } else {
                t.line
            }));
        if !self.answer.is_empty() {
            d = d.child(crate::markdown::render(&self.answer, t));
        }
        for preview in self.images.iter().take(6) {
            d = d.child(preview.render(s, t, cx));
        }
        for (i, q) in self.questions.iter().enumerate() {
            d = d
                .child(
                    div()
                        .mt_3()
                        .mb_1()
                        .text_xs()
                        .text_color(rgb(t.accent))
                        .child(format!("PREGUNTA {} / {}", i + 1, self.questions.len())),
                )
                .child(crate::markdown::render(&q.question, t));
            for (j, label) in q.options.iter().enumerate() {
                let checked = active && s.answers.get(i) == Some(&Some(j));
                d = d.child(
                    div()
                        .mt_2()
                        .p_2()
                        .rounded_md()
                        .bg(rgb(if checked { t.tint } else { t.panel }))
                        .border_1()
                        .border_color(rgb(if checked { t.accent } else { t.line }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().flex_1().min_w_0().child(label.clone()))
                                .when(checked, |d| d.child("✓")),
                        )
                        .when_some(q.previews.get(j), |d, p| d.child(p.render(s, t, cx)))
                        .when(active, |d| {
                            d.cursor_pointer()
                                .hover(move |d| d.bg(rgb(t.hover)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |s, _, _, cx| {
                                        if s.answers.len() <= i {
                                            s.answers.resize(i + 1, None);
                                        }
                                        s.answers[i] = Some(j);
                                        s.save_chat(true);
                                        cx.notify();
                                    }),
                                )
                        }),
                );
            }
        }
        if active && !self.questions.is_empty() {
            let reply = self.response(&s.answers);
            let count = self.questions.len();
            let filled = s.answers.iter().take(count).flatten().count();
            let button = if let Some(reply) = reply {
                t.primary("Enviar respuestas").on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _, _, cx| {
                        s.submit(Some(reply.clone()));
                        cx.notify();
                    }),
                )
            } else {
                div()
                    .text_xs()
                    .text_color(rgb(t.muted))
                    .child(format!("{filled} de {count}"))
            };
            d = d.child(
                div()
                    .mt_3()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(button)
                    .child(t.control("Escribir respuesta…").text_xs().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, _, cx| {
                            s.focus_composer = true;
                            cx.notify();
                        }),
                    )),
            );
        }
        #[cfg(feature = "review-smoke")]
        if active && let Some(f) = &s.fixture {
            let positions = f.board.clone();
            return d.on_children_prepainted(move |bounds, _, _| *positions.borrow_mut() = bounds);
        }
        d
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn visual_decisions() {
    let text = r##"{"answer":"Concepto","questions":[{"question":"Tipo","options":["Serif","Mono"],"previews":[{"font":"Georgia","sample":"Hola"},{"font":"Menlo"}]},{"question":"Color","options":["Verde","Rojo"],"previews":[{"colors":["#11aa88"]}]}]}"##;
    let b = board(text).unwrap();
    assert!(crate::review::parse(text).unwrap().is_none());
    assert!(b.response(&[Some(1)]).is_none());
    assert_eq!(
        b.response(&[Some(1), Some(0)]).unwrap(),
        "Tipo — Mono\nColor — Verde"
    );
    assert_eq!(b.selected(&[None, Some(1)]), "Color — Rojo");
    assert!(board(r#"{"answer":"No","ops":[]}"#).is_none());
    let mut sample = Preview {
        layers: vec![Layer {
            color: "#12ab34".into(),
            path: "M0 0H160V90H0Z".into(),
        }],
        ..Default::default()
    };
    assert!(sample.illustration().is_some());
    sample.layers[0].path.push_str("<image/>");
    assert!(sample.illustration().is_none());
}
