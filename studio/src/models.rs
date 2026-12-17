//! Query the signed-in CLIs in isolated directories. No prompts or config writes.
use crate::{Studio, review};
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    process::Stdio,
    sync::mpsc,
    time::Duration,
};

#[derive(Clone, Debug)]
struct Model {
    id: String,
    name: String,
    levels: Vec<String>,
}
#[derive(Default, Clone, serde::Deserialize, serde::Serialize)]
pub struct Preferences {
    pub effort: [Option<String>; 2],
    favorites: std::collections::BTreeSet<(usize, String)>,
}
#[derive(Default)]
struct Menu {
    provider: usize,
    model: Option<String>,
    effort: Option<String>,
    query: String,
    favorites: bool,
}
fn level(s: &str) -> String {
    match s {
        "xhigh" => "Extra high".into(),
        "auto" => "Auto".into(),
        _ => {
            let mut v = s.to_owned();
            if let Some(c) = v.get_mut(..1) {
                c.make_ascii_uppercase();
            }
            v
        }
    }
}
pub const AGENTS: [&str; 2] = ["Codex", "Claude Code"];
#[derive(Default)]
pub struct Picker {
    pub selected: [Option<String>; 2],
    pub changes: Vec<(usize, String)>,
    pub open: bool,
    pub prefs: Preferences,
    menu: Menu,
    #[cfg(feature = "review-smoke")]
    pub controls: std::rc::Rc<std::cell::RefCell<Vec<Bounds<Pixels>>>>,
    #[cfg(feature = "review-smoke")]
    pub rows: std::rc::Rc<std::cell::RefCell<Vec<Bounds<Pixels>>>>,
    catalogs: [Option<Result<Vec<Model>>>; 2],
    pending: [Option<mpsc::Receiver<Result<Vec<Model>>>>; 2],
}
impl Picker {
    pub fn label(&self, claude: bool) -> String {
        self.selected[claude as usize]
            .as_deref()
            .unwrap_or("Default")
            .to_owned()
    }
    fn load(&mut self, claude: bool) {
        let i = claude as usize;
        if self.pending[i].is_some() {
            return;
        }
        self.catalogs[i] = None;
        let (tx, rx) = mpsc::channel();
        self.pending[i] = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(discover(claude));
        });
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        for i in 0..2 {
            if let Some(rx) = &self.pending[i]
                && let Ok(result) = rx.try_recv()
            {
                self.catalogs[i] = Some(result);
                self.pending[i] = None;
                changed = true;
            }
        }
        changed
    }
}
fn ids(models: &Value, claude: bool) -> Result<Vec<Model>> {
    let mut list = vec![];
    for m in models.as_array().context("Missing model list")? {
        let field = if claude { "resolvedModel" } else { "model" };
        let Some(id) = m[field]
            .as_str()
            .filter(|id| !id.is_empty() && *id != "default")
        else {
            continue;
        };
        let name = m["displayName"]
            .as_str()
            .filter(|n| !n.starts_with("Default"))
            .unwrap_or(id);
        let levels = m[if claude {
            "supportedEffortLevels"
        } else {
            "supportedReasoningEfforts"
        }]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            if claude {
                v.as_str()
            } else {
                v["reasoningEffort"].as_str()
            }
        })
        .map(str::to_owned)
        .collect();
        let model = Model {
            id: id.into(),
            name: name.into(),
            levels,
        };
        if let Some(existing) = list.iter_mut().find(|v: &&mut Model| v.id == id) {
            if existing.name == id {
                *existing = model;
            }
        } else {
            list.push(model);
        }
    }
    ensure!(!list.is_empty(), "No available models");
    Ok(list)
}
fn discover(claude: bool) -> Result<Vec<Model>> {
    let dir = tempfile::tempdir()?;
    let mut cmd = review::tool(if claude { "claude" } else { "codex" });
    if claude {
        cmd.args([
            "-p",
            "--verbose",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--no-session-persistence",
            "--tools",
            "",
        ]);
    } else {
        cmd.arg("app-server");
    }
    let mut child = cmd
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let read = || -> Result<Vec<Model>> {
            let init = if claude {
                json!({"type":"control_request","request_id":"init","request":{"subtype":"initialize"}})
            } else {
                json!({"method":"initialize","id":1,"params":{"clientInfo":{"name":"dukcut_studio","version":"0.1"}}})
            };
            writeln!(input, "{init}")?;
            for line in BufReader::new(output).lines() {
                let Ok(v) = serde_json::from_str::<Value>(&line?) else {
                    continue;
                };
                if claude
                    && v["type"] == "control_response"
                    && v["response"]["request_id"] == "init"
                {
                    return ids(&v["response"]["response"]["models"], true);
                }
                if !claude && v["id"] == 1 {
                    writeln!(input, "{}", json!({"method":"initialized"}))?;
                    writeln!(
                        input,
                        "{}",
                        json!({"method":"model/list","id":2,"params":{"limit":100}})
                    )?;
                }
                if !claude && v["id"] == 2 {
                    return ids(&v["result"]["data"], false);
                }
            }
            anyhow::bail!("CLI closed before listing models")
        };
        let _ = tx.send(read());
    });
    let result = rx.recv_timeout(Duration::from_secs(15));
    let _ = child.kill();
    let _ = child.wait();
    result?
}

impl Studio {
    #[cfg(feature = "review-smoke")]
    pub(super) fn select_agent(&mut self, claude: bool, model: Option<String>) {
        self.select_model(claude, model, None);
    }
    fn select_model(&mut self, claude: bool, model: Option<String>, effort: Option<String>) {
        if self.busy {
            return;
        }
        let old = self.claude as usize;
        let next = claude as usize;
        let change = if old != next {
            format!("{} → {}", AGENTS[old], AGENTS[next])
        } else if self.models.selected[next] != model {
            format!(
                "{} → {}",
                self.models.label(claude),
                model.as_deref().unwrap_or("Default")
            )
        } else if self.models.prefs.effort[next] != effort {
            format!(
                "{} → {}",
                level(self.models.prefs.effort[next].as_deref().unwrap_or("auto")),
                level(effort.as_deref().unwrap_or("auto"))
            )
        } else {
            self.models.open = false;
            return;
        };
        self.claude = claude;
        self.models.selected[next] = model;
        self.models.prefs.effort[next] = effort;
        self.models.open = false;
        self.models.changes.push((self.messages.len(), change));
        self.save_chat(true);
        self.chat_scroll.scroll_to_bottom();
    }
    fn confirm_model(&mut self) {
        let m = &self.models.menu;
        self.select_model(m.provider == 1, m.model.clone(), m.effort.clone());
    }
    pub fn menu_key(&mut self, k: &Keystroke, cx: &mut gpui::Context<Self>) {
        let q = &mut self.models.menu.query;
        match k.key.as_str() {
            "escape" => self.models.open = false,
            "backspace" => {
                q.pop();
            }
            "enter" => self.confirm_model(),
            "space" if q.len() < 80 => q.push(' '),
            _ if !k.modifiers.platform && !k.modifiers.control => {
                if let Some(s) = k
                    .key_char
                    .as_ref()
                    .or_else(|| (k.key.len() == 1).then_some(&k.key))
                    && q.len() < 80
                {
                    q.push_str(s);
                }
            }
            _ => {}
        }
        cx.notify();
    }
    pub(super) fn model_picker(&self, cx: &mut gpui::Context<Self>) -> Div {
        let t = self.theme;
        let i = self.claude as usize;
        let effort = self.models.prefs.effort[i]
            .as_deref()
            .map(|s| format!(" · {}", level(s)))
            .unwrap_or_default();
        let current = self.models.label(self.claude);
        let name = self.models.catalogs[i]
            .as_ref()
            .and_then(|v| v.as_ref().ok())
            .and_then(|v| v.iter().find(|m| m.id == current))
            .map_or(current.as_str(), |m| m.name.as_str());
        let label = format!("{}  ·  {name}{effort}  ▴", AGENTS[i]);
        let controls = div().flex().items_center().gap_1();
        #[cfg(feature = "review-smoke")]
        let controls = {
            let positions = self.models.controls.clone();
            controls.on_children_prepainted(move |bounds, _, _| *positions.borrow_mut() = bounds)
        };
        controls.child(
            t.control(&label)
                .text_xs()
                .min_w_0()
                .truncate()
                .bg(rgb(t.tint))
                .text_color(rgb(t.accent))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, w, cx| {
                        if s.busy {
                            return;
                        }
                        s.editor().blur(false);
                        s.focus_composer = false;
                        s.focus.focus(w);
                        let i = s.claude as usize;
                        s.models.menu = Menu {
                            provider: i,
                            model: s.models.selected[i].clone(),
                            effort: s.models.prefs.effort[i].clone(),
                            ..Default::default()
                        };
                        s.models.open = true;
                        for claude in [false, true] {
                            s.models.load(claude);
                        }
                        cx.notify();
                    }),
                ),
        )
    }
    pub(super) fn model_menu(&self, l: crate::Layout, cx: &mut gpui::Context<Self>) -> Div {
        let t = self.theme;
        let picker = &self.models;
        let menu = &picker.menu;
        let bottom = (l.height * 0.17).clamp(74., 176.) + 128.;
        let height = (l.height - bottom - 12.).clamp(160., 364.);
        let mut rail = div()
            .w(px(84.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .p_1()
            .gap_1()
            .border_r_1()
            .border_color(rgb(t.line));
        for (i, name) in ["Codex", "Claude", "★  Fav."].into_iter().enumerate() {
            let active = if menu.favorites {
                i == 2
            } else {
                menu.provider == i
            };
            rail = rail.child(
                t.control(name)
                    .text_xs()
                    .py_2()
                    .when(active, |d| d.bg(rgb(t.tint)).text_color(rgb(t.accent)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, _, _, cx| {
                            let p = &mut s.models;
                            p.menu.favorites = i == 2;
                            p.menu.query.clear();
                            if i < 2 {
                                p.menu.provider = i;
                                p.menu.model = p.selected[i].clone();
                                p.menu.effort = p.prefs.effort[i].clone();
                            }
                            cx.notify();
                        }),
                    ),
            );
        }
        let options = div().flex_1().min_h_0();
        #[cfg(feature = "review-smoke")]
        let options = {
            let rows = picker.rows.clone();
            options.on_children_prepainted(move |bounds, _, _| *rows.borrow_mut() = bounds)
        };
        let mut list = options
            .id(("models", if menu.favorites { 2 } else { menu.provider }))
            .overflow_y_scroll();
        let query = menu.query.to_lowercase();
        let mut count = 0;
        for (i, _) in AGENTS.iter().enumerate() {
            if !menu.favorites && i != menu.provider {
                continue;
            }
            let models = picker.catalogs[i].as_ref().and_then(|v| v.as_ref().ok());
            for m in std::iter::once(None).chain(models.into_iter().flatten().map(Some)) {
                let id = m.map(|m| m.id.clone());
                let key = (i, id.clone().unwrap_or_default());
                let star = picker.prefs.favorites.contains(&key);
                if menu.favorites && !star {
                    continue;
                }
                let name = m.map_or("Default", |m| m.name.as_str());
                let keywords = format!("{} {name} {}", AGENTS[i], key.1).to_lowercase();
                if !query.split_whitespace().all(|word| keywords.contains(word)) {
                    continue;
                }
                count += 1;
                let active = menu.provider == i && menu.model == id;
                let label = if menu.favorites {
                    format!("{} · {name}", AGENTS[i])
                } else {
                    name.to_string()
                };
                let row = div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_md()
                    .px_2()
                    .h(px(34.))
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .when(active, |d| d.bg(rgb(t.tint)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .py_2()
                            .truncate()
                            .cursor_pointer()
                            .child(label)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |s, _, _, cx| {
                                    let p = &mut s.models;
                                    p.menu.provider = i;
                                    p.menu.effort = if p.selected[i] == id {
                                        p.prefs.effort[i].clone()
                                    } else {
                                        None
                                    };
                                    p.menu.model = id.clone();
                                    cx.notify();
                                }),
                            ),
                    )
                    .when(active, |d| {
                        d.child(div().text_color(rgb(t.accent)).child("✓"))
                    })
                    .child(
                        div()
                            .cursor_pointer()
                            .px_1()
                            .text_color(rgb(if star { 0xffac36 } else { t.muted }))
                            .child(if star { "★" } else { "☆" })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |s, _, _, cx| {
                                    let fav = &mut s.models.prefs.favorites;
                                    if !fav.remove(&key) {
                                        fav.insert(key.clone());
                                    }
                                    s.save_chat(true);
                                    cx.notify();
                                }),
                            ),
                    );
                list = list.child(row);
            }
            if models.is_none() {
                list = list.child(div().p_2().text_color(rgb(t.muted)).child(
                    if picker.pending[i].is_some() {
                        "Cargando…"
                    } else {
                        "Revisa el acceso al CLI y vuelve a abrir."
                    },
                ));
            }
        }
        if count == 0 {
            list = list.child(div().p_2().text_color(rgb(t.muted)).child(
                if menu.favorites && query.is_empty() {
                    "Marca modelos con ☆"
                } else {
                    "Sin resultados"
                },
            ));
        }
        let search = div()
            .h(px(40.))
            .flex()
            .items_center()
            .border_b_1()
            .border_color(rgb(t.accent))
            .mb_1()
            .text_color(rgb(if query.is_empty() { t.muted } else { t.fg }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(if query.is_empty() {
                        "⌕   Buscar modelos…".into()
                    } else {
                        format!("⌕   {}│", menu.query)
                    }),
            )
            .when(!query.is_empty(), |d| {
                d.child(div().cursor_pointer().px_2().child("×").on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.models.menu.query.clear();
                        cx.notify();
                    }),
                ))
            });
        let center = div()
            .flex_1()
            .min_w_0()
            .px_2()
            .flex()
            .flex_col()
            .child(search)
            .child(list);
        let mut right = div()
            .w(px(144.))
            .flex_shrink_0()
            .border_l_1()
            .border_color(rgb(t.line))
            .px_2()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(40.))
                    .flex()
                    .items_center()
                    .text_color(rgb(t.muted))
                    .border_b_1()
                    .border_color(rgb(t.line))
                    .child("Razonamiento"),
            );
        let mut levels = div().flex_1().min_h_0().id("efforts").overflow_y_scroll();
        let model = picker.catalogs[menu.provider]
            .as_ref()
            .and_then(|v| v.as_ref().ok())
            .and_then(|v| v.iter().find(|m| Some(&m.id) == menu.model.as_ref()));
        for effort in std::iter::once(None).chain(
            model
                .into_iter()
                .flat_map(|m| m.levels.iter().cloned().map(Some)),
        ) {
            let checked = menu.effort == effort;
            levels = levels.child(
                div()
                    .flex()
                    .justify_between()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(move |d| d.bg(rgb(t.hover)))
                    .p_2()
                    .child(level(effort.as_deref().unwrap_or("auto")))
                    .when(checked, |d| {
                        d.child(div().text_color(rgb(t.accent)).child("✓"))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, _, _, cx| {
                            s.models.menu.effort = effort.clone();
                            cx.notify();
                        }),
                    ),
            );
        }
        right = right.child(levels);
        let footer = div()
            .border_t_1()
            .border_color(rgb(t.line))
            .flex()
            .items_center()
            .gap_2()
            .p_2()
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_color(rgb(t.muted))
                    .child(format!(
                        "{} · {}",
                        AGENTS[menu.provider],
                        menu.model.as_deref().unwrap_or("Default")
                    )),
            )
            .child(t.control("Cancelar").text_xs().on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    s.models.open = false;
                    cx.notify();
                }),
            ))
            .child(t.primary("Usar modelo").text_xs().on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    s.confirm_model();
                    cx.notify();
                }),
            ));
        let popup = div()
            .absolute()
            .right(px(14.))
            .bottom(px(bottom))
            .w(px((l.width - 28.).min(558.)))
            .h(px(height))
            .rounded_lg()
            .shadow_lg()
            .overflow_hidden()
            .bg(rgb(t.raised))
            .border_1()
            .border_color(rgb(t.line))
            .flex()
            .flex_col()
            .text_xs()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(rail)
                    .child(center)
                    .child(right),
            )
            .child(footer);
        div()
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    s.models.open = false;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(popup)
    }
}
#[cfg(test)]
mod tests {
    use super::{AGENTS, Result, discover, ensure, ids, json, mpsc};
    #[test]
    fn distinct_concrete_models() {
        assert_eq!(ids(&json!([{"value":"default","resolvedModel":"opus-1"},{"value":"opus","resolvedModel":"opus-1"}]),true).unwrap()[0].id,"opus-1");
        assert_eq!(
            ids(&json!([{"model":"gpt-test"}]), false).unwrap()[0].id,
            "gpt-test"
        );
    }

    #[test]
    #[ignore = "Queries signed-in catalogs and sends a synthetic prompt to each provider"]
    fn live_model_switch() -> Result<()> {
        let (tx, _rx) = mpsc::channel();
        let mut history = String::new();
        for (claude, requested) in [(false, "gpt-6-luna"), (true, "claude-haiku-5-5")] {
            let list = discover(claude)?;
            eprintln!("{}: {} models", AGENTS[claude as usize], list.len());
            ensure!(
                list.iter().any(|s| s.id == requested),
                "Missing {requested}"
            );
            let prompt = if claude {
                format!(
                    "Previous assistant message: {history}. Repeat that message exactly, without formatting. No tools."
                )
            } else {
                "Reply only DUKCUT-271. No tools.".into()
            };
            history = crate::jobs::with_images(
                claude,
                Some(requested),
                Some("low"),
                prompt,
                &tx,
                &[],
                false,
            )?;
            ensure!(
                history.contains("DUKCUT-271"),
                "Unexpected reply from {requested}"
            );
            eprintln!("{requested} OK");
        }
        Ok(())
    }
}
