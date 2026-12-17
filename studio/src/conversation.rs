//! Project-local Studio state. Never modify the edit revision to save chat.
use crate::{Notice, Studio, session};
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    messages: Vec<String>,
    history: Vec<String>,
    draft: String,
    #[serde(default)]
    answers: Vec<Option<usize>>,
    citation: Option<usize>,
    claude: bool,
    selected: [Option<String>; 2],
    #[serde(default)]
    prefs: crate::models::Preferences,
    changes: Vec<(usize, String)>,
    reactions: BTreeMap<usize, String>,
    reply: Option<usize>,
}
fn file(path: &Path) -> PathBuf {
    path.parent()
        .unwrap()
        .join(".dukcut/studio")
        .join(path.file_name().unwrap())
        .with_added_extension("chat.json")
}
impl Saved {
    fn read(path: &Path) -> Result<Option<Self>> {
        let f = file(path);
        if !f.try_exists()? {
            return Ok(None);
        }
        let data: Self = serde_json::from_slice(&fs::read(&f)?)
            .with_context(|| format!("Invalid chat in {}", f.display()))?;
        ensure!(
            data.messages.len() == data.history.len(),
            "Chat history is incomplete"
        );
        Ok(Some(data))
    }
    fn write(&self, path: &Path) -> Result<()> {
        let f = file(path);
        let dir = f.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut tmp, self)?;
        tmp.as_file().sync_all()?;
        tmp.persist(f)?;
        Ok(())
    }
}
#[derive(Default)]
pub struct Conversation {
    reactions: BTreeMap<usize, String>,
    pub reply: Option<usize>,
    last_draft: String,
    last_citation: Option<usize>,
    checked: Option<Instant>,
    blocked: bool,
}
fn excerpt(message: &str) -> String {
    let text = serde_json::from_str::<serde_json::Value>(
        message
            .trim()
            .trim_start_matches("```json")
            .trim_end_matches("```")
            .trim(),
    )
    .ok();
    let s = text
        .as_ref()
        .and_then(|v| {
            v["summary"].as_str().or(v["question"]
                .as_str()
                .or(v["answer"].as_str())
                .or(v["questions"][0]["question"].as_str()))
        })
        .unwrap_or(message);
    let mut short = s.chars().take(100).collect::<String>().replace('\n', " ");
    if short.len() < s.len() {
        short.push('…');
    }
    short
}
impl Studio {
    pub fn restore_chat(&mut self) {
        self.conversation = Conversation::default();
        let (name, greeting) = if self.workspace.is_some() {
            (String::new(), vec![crate::workspace::GREETING.to_owned()])
        } else {
            session::start(&self.path)
        };
        self.name = name;
        let saved = Saved::read(&self.chat_path())
            .unwrap_or_else(|e| {
                self.conversation.blocked = true;
                self.notice = Some(Notice::error(
                    "Couldn’t restore chat · saving paused",
                    e.to_string(),
                ));
                None
            })
            .unwrap_or_else(|| Saved {
                history: greeting.clone(),
                messages: greeting,
                claude: std::env::var("DUKCUT_AGENT").as_deref() == Ok("claude"),
                ..Default::default()
            });
        self.reference = None;
        self.answers = saved.answers;
        self.messages = saved.messages;
        self.history = saved.history;
        self.claude = saved.claude;
        self.models.selected = saved.selected;
        self.models.prefs = saved.prefs;
        self.models.changes = saved.changes;
        self.models.open = false;
        self.chat.set(&saved.draft);
        self.citation = saved
            .citation
            .filter(|&i| self.annotations.get(i).is_some_and(|n| !n.resolved));
        self.conversation.last_draft = saved.draft;
        self.conversation.last_citation = self.citation;
        self.conversation.reactions = saved.reactions;
        self.conversation.reply = saved.reply.filter(|&i| i < self.messages.len());
        self.focus_composer = !self.messages.is_empty() || !self.conversation.last_draft.is_empty();
        self.chat_scroll.scroll_to_bottom();
    }
    pub fn save_chat(&mut self, force: bool) {
        if (self.welcome && self.workspace.is_none()) || self.conversation.blocked {
            return;
        }
        if !force
            && self
                .conversation
                .checked
                .is_some_and(|t| t.elapsed().as_millis() < 500)
        {
            return;
        }
        self.conversation.checked = Some(Instant::now());
        let draft = self.chat.text();
        if !force
            && draft == self.conversation.last_draft
            && self.citation == self.conversation.last_citation
        {
            return;
        }
        let saved = Saved {
            messages: self.messages.clone(),
            history: self.history.clone(),
            draft,
            answers: self.answers.clone(),
            citation: self.citation,
            claude: self.claude,
            selected: self.models.selected.clone(),
            prefs: self.models.prefs.clone(),
            changes: self.models.changes.clone(),
            reactions: self.conversation.reactions.clone(),
            reply: self.conversation.reply,
        };
        if let Err(e) = saved.write(&self.chat_path()) {
            self.notice = Some(Notice::error("Couldn’t save chat", e.to_string()));
        } else {
            self.conversation.last_draft = saved.draft;
            self.conversation.last_citation = self.citation;
        }
    }
    pub fn reaction_bar(&self, index: usize, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .mt_2()
            .text_xs();
        let enabled = !self.busy && self.proposal.is_none();
        for emoji in ["👍", "❤️", "😂", "🤔", "👎"] {
            let selected = self
                .conversation
                .reactions
                .get(&index)
                .is_some_and(|v| v == emoji);
            row = row.child(
                div()
                    .rounded_md()
                    .px_1()
                    .py_1()
                    .text_sm()
                    .when(selected, |d| {
                        d.bg(rgb(t.tint)).border_1().border_color(rgb(t.accent))
                    })
                    .when(enabled && !selected, |d| {
                        d.cursor_pointer()
                            .hover(move |d| d.bg(rgb(t.hover)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |s, _, _, cx| {
                                    s.react(index, emoji);
                                    cx.notify();
                                }),
                            )
                    })
                    .child(emoji),
            );
        }
        if enabled {
            row = row.child(
                div()
                    .text_color(rgb(t.muted))
                    .cursor_pointer()
                    .hover(move |d| d.text_color(rgb(t.accent)))
                    .child("↩ Responder")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, _, _, cx| {
                            s.conversation.reply = Some(index);
                            s.focus_composer = true;
                            s.save_chat(true);
                            cx.notify();
                        }),
                    ),
            );
        }
        row
    }
    pub fn react(&mut self, index: usize, emoji: &str) {
        if self.busy
            || self.proposal.is_some()
            || (self.duration == 0. && !self.project_chat())
            || index >= self.messages.len()
        {
            return;
        }
        self.conversation.reactions.insert(index, emoji.to_owned());
        self.submit_turn(Some(emoji.into()), Some(index));
    }
    pub fn reply_banner(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        div()
            .flex()
            .gap_2()
            .items_center()
            .text_xs()
            .text_color(rgb(t.accent))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(format!("↩ {}", excerpt(&self.messages[i]))),
            )
            .child(t.control("×").on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    s.conversation.reply = None;
                    s.save_chat(true);
                    cx.notify();
                }),
            ))
    }
    pub fn quote(&self, i: usize) -> String {
        format!("↩ {}\n\n", excerpt(&self.messages[i]))
    }
}

#[cfg(test)]
mod tests {
    use super::{Saved, file};
    #[test]
    fn isolated_chats() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let a = dir.path().join("a.json");
        let b = dir.path().join("b.json");
        let saved = Saved {
            messages: vec!["Idea".into()],
            history: vec!["Idea".into()],
            draft: "Hola 🎬".into(),
            citation: Some(0),
            reply: Some(0),
            reactions: [(0, "❤️".into())].into(),
            ..Default::default()
        };
        saved.write(&a)?;
        assert!(Saved::read(&b)?.is_none());
        let chat = Saved::read(&a)?.unwrap();
        assert_eq!(chat.reactions[&0], "❤️");
        assert_eq!(chat.draft, saved.draft);
        assert_eq!(chat.reply, Some(0));
        assert_eq!(chat.citation, Some(0));
        std::fs::write(file(&a), "{")?;
        assert!(Saved::read(&a).is_err());
        Ok(())
    }
    #[test]
    #[ignore = "Sends synthetic feedback to signed-in agents"]
    fn live_reaction() -> anyhow::Result<()> {
        let (tx, _rx) = std::sync::mpsc::channel();
        for claude in [false, true] {
            let sample = serde_json::json!({"history":["You   ¿Qué paleta sugieres?","Turquesa y coral para el verano.","You   ¿Y el sonido?","Guitarra acústica."],"reply_to":{"message_number":2,"message":"Turquesa y coral para el verano.","reaction":"👎"}});
            let answer = crate::jobs::agent(
                claude,
                format!("{}\n{sample}\nRequest: 👎", crate::review::INSTRUCTIONS),
                &tx,
            )?;
            eprintln!("{} {answer}", crate::models::AGENTS[claude as usize]);
            assert!(!answer.is_empty() && crate::review::parse(&answer)?.is_none());
        }
        Ok(())
    }
}
