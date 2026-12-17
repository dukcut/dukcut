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

pub const AGENTS: [&str; 2] = ["Codex", "Claude Code"];
#[derive(Default)]
pub struct Picker {
    pub selected: [Option<String>; 2],
    pub changes: Vec<(usize, String)>,
    pub open: bool,
    #[cfg(feature = "review-smoke")]
    pub controls: std::rc::Rc<std::cell::RefCell<Vec<Bounds<Pixels>>>>,
    #[cfg(feature = "review-smoke")]
    pub rows: std::rc::Rc<std::cell::RefCell<Vec<Bounds<Pixels>>>>,
    catalogs: [Option<Result<Vec<String>>>; 2],
    pending: [Option<mpsc::Receiver<Result<Vec<String>>>>; 2],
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
fn ids(models: &Value, claude: bool) -> Result<Vec<String>> {
    let mut list = vec![];
    for m in models.as_array().context("Missing model list")? {
        let field = if claude { "resolvedModel" } else { "model" };
        if let Some(id) = m[field]
            .as_str()
            .filter(|id| !id.is_empty() && *id != "default")
            && !list.iter().any(|s| s == id)
        {
            list.push(id.to_owned())
        }
    }
    ensure!(!list.is_empty(), "No available models");
    Ok(list)
}
pub fn discover(claude: bool) -> Result<Vec<String>> {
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
        let read = || -> Result<Vec<String>> {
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
    pub(super) fn select_agent(&mut self, claude: bool, model: Option<String>) {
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
        } else {
            self.models.open = false;
            return;
        };
        self.claude = claude;
        self.models.selected[next] = model;
        self.models.open = false;
        self.models.changes.push((self.messages.len(), change));
        self.chat_scroll.scroll_to_bottom();
    }
    pub(super) fn model_picker(&self, cx: &mut gpui::Context<Self>) -> Div {
        let t = self.theme;
        let i = self.claude as usize;
        let toggle = t
            .control(&format!(
                "{}  {}",
                self.models.label(self.claude),
                if self.models.open { "▴" } else { "▾" }
            ))
            .text_xs()
            .truncate()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    if !s.busy {
                        s.models.open = !s.models.open;
                        if s.models.open {
                            s.models.load(s.claude);
                        }
                        cx.notify();
                    }
                }),
            );
        let mut view = div().flex().flex_col().gap_1();
        if self.models.open {
            let row = |id: Option<String>, cx: &mut gpui::Context<Self>| {
                let checked = self.models.selected[i] == id;
                t.control(&format!(
                    "{}  {}",
                    if checked { "✓" } else { "  " },
                    id.as_deref().unwrap_or("Default")
                ))
                .text_xs()
                .bg(rgb(if checked { t.tint } else { t.raised }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _, _, cx| {
                        s.select_agent(i == 1, id.clone());
                        cx.notify();
                    }),
                )
            };
            let options = div();
            #[cfg(feature = "review-smoke")]
            let options = if self.fixture.is_some()
                && self.models.catalogs[i].as_ref().is_some_and(Result::is_ok)
            {
                let rows = self.models.rows.clone();
                options.on_children_prepainted(move |bounds, _, _| *rows.borrow_mut() = bounds)
            } else {
                options
            };
            let mut list = options
                .id(("model-options", i))
                .overflow_y_scroll()
                .max_h(px(156.))
                .child(row(None, cx));
            list = match &self.models.catalogs[i] {
                Some(Ok(ids)) => list.children(ids.iter().map(|id| row(Some(id.clone()), cx))),
                _ => list.child(div().p_2().text_xs().text_color(rgb(t.muted)).child(
                    if self.models.pending[i].is_some() {
                        "Loading models…"
                    } else {
                        "Couldn’t list models. Check CLI sign-in and reopen."
                    },
                )),
            };
            view = view.child(
                div()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(t.line))
                    .bg(rgb(t.raised))
                    .p_1()
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .text_color(rgb(t.muted))
                            .child(format!("{}  ·  Models", AGENTS[i])),
                    )
                    .child(list),
            );
        }
        let controls = div();
        #[cfg(feature = "review-smoke")]
        let controls = if self.fixture.is_some() {
            let positions = self.models.controls.clone();
            controls.on_children_prepainted(move |bounds, _, _| *positions.borrow_mut() = bounds)
        } else {
            controls
        };
        view.child(
            controls
                .flex()
                .gap_1()
                .items_center()
                .children(AGENTS.iter().enumerate().map(|(index, name)| {
                    t.control(name)
                        .text_xs()
                        .bg(rgb(if i == index { t.tint } else { t.panel }))
                        .text_color(rgb(if i == index { t.accent } else { t.muted }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, _, _, cx| {
                                s.select_agent(index == 1, s.models.selected[index].clone());
                                cx.notify();
                            }),
                        )
                }))
                .child(toggle),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{AGENTS, Result, discover, ensure, ids, json, mpsc};
    #[test]
    fn distinct_concrete_models() {
        assert_eq!(ids(&json!([{"value":"default","resolvedModel":"opus-1"},{"value":"opus","resolvedModel":"opus-1"}]),true).unwrap(),["opus-1"]);
        assert_eq!(
            ids(&json!([{"model":"gpt-test"}]), false).unwrap(),
            ["gpt-test"]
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
            ensure!(list.iter().any(|s| s == requested), "Missing {requested}");
            let prompt = if claude {
                format!(
                    "Previous assistant message: {history}. Repeat that message exactly, without formatting. No tools."
                )
            } else {
                "Reply only DUKCUT-271. No tools.".into()
            };
            history = crate::jobs::with_images(claude, Some(requested), prompt, &tx, &[])?;
            ensure!(
                history.contains("DUKCUT-271"),
                "Unexpected reply from {requested}"
            );
            eprintln!("{requested} OK");
        }
        Ok(())
    }
}
