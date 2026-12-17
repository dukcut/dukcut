//! Transient UI feedback is separate from the conversation and agent history.
use super::{Studio, files::Action};
use gpui::{prelude::*, *};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Debug)]
pub struct Unreadable(pub PathBuf);
impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cannot import {}", self.0.display())
    }
}
#[derive(PartialEq)]
enum Kind {
    Progress,
    Info,
    Success,
    Error,
}
pub struct Notice {
    kind: Kind,
    title: String,
    body: String,
    details: Option<String>,
    retry: bool,
    copied: bool,
    expires: Option<Instant>,
}
impl Notice {
    fn new(kind: Kind, title: impl Into<String>, body: impl Into<String>) -> Self {
        let expires = matches!(kind, Kind::Success | Kind::Info)
            .then(|| Instant::now() + Duration::from_secs(5));
        Self {
            kind,
            title: title.into(),
            body: body.into(),
            details: None,
            retry: false,
            copied: false,
            expires,
        }
    }
    pub fn progress(label: &str) -> Self {
        Self::new(Kind::Progress, label, "")
    }
    pub fn info(label: impl Into<String>) -> Self {
        Self::new(Kind::Info, label, "")
    }
    pub fn success(title: &str, body: impl Into<String>) -> Self {
        Self::new(Kind::Success, title, body)
    }
    pub fn error(title: &str, details: String) -> Self {
        let body = if details.contains("revision_conflict") || details.contains("Project changed") {
            "Reload the project and review your changes again."
        } else if details.contains("Nothing to undo") {
            "There are no earlier edits."
        } else if details.contains("Nothing to redo") {
            "There are no edits to redo."
        } else if details.contains("Choose a new filename") {
            "Choose a new filename to keep the existing file."
        } else if details.contains("Permission denied") {
            "Check that Studio has access to the file and its folder."
        } else if details.contains("Choose a .json") {
            "Choose a filename ending in .json."
        } else if details.contains("Choose a .mp4") {
            "Choose a filename ending in .mp4."
        } else {
            match title {
                "Import failed" => "Check that the files are playable and try again.",
                "Export failed" => "Check the destination folder and available space.",
                "Project not found" => {
                    "Use Open project to locate it, or remove it from this list."
                }
                "Couldn’t open project" => "Choose a valid DukCut JSON project.",
                "Edit rejected" => "Check the clip boundaries and track overlaps.",
                "Preview unavailable" => "Check the source files, then reload the project.",
                "Agent request failed" => "Check your agent session and try again.",
                _ => "Copy the technical details for troubleshooting.",
            }
        };
        let mut n = Self::new(Kind::Error, title, body);
        n.details = Some(details);
        n
    }
    pub fn file(action: Action, e: anyhow::Error) -> Self {
        let title = match action {
            Action::Import => "Import failed",
            Action::Export => "Export failed",
            Action::New => "Couldn’t create project",
            Action::Open => "Couldn’t open project",
        };
        let mut n = Self::error(title, format!("{e:#}"));
        if let Some(Unreadable(path)) = e.downcast_ref::<Unreadable>() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let name = if name.chars().count() > 36 {
                format!(
                    "{}…{}",
                    name.chars().take(21).collect::<String>(),
                    name.chars()
                        .skip(name.chars().count() - 12)
                        .collect::<String>()
                )
            } else {
                name.into_owned()
            };
            n.title = "Can’t import this file".into();
            n.body = format!("“{name}” couldn’t be read. Choose a video, audio file or image.");
            n.retry = true;
        }
        n
    }
    #[cfg(feature = "review-smoke")]
    pub fn is_import_error(&self) -> bool {
        self.kind == Kind::Error
            && self.retry
            && self.body.contains("incident-report.md")
            && !self.body.contains('/')
    }
    pub fn is_progress(&self) -> bool {
        self.kind == Kind::Progress
    }
    pub fn expired(&self) -> bool {
        self.expires.is_some_and(|t| Instant::now() >= t)
    }
}
impl Studio {
    pub fn notice_view(&self, cx: &mut Context<Self>) -> Div {
        let Some(n) = &self.notice else { return div() };
        let t = self.theme;
        let (icon, color) = match n.kind {
            Kind::Progress => ("◌", t.accent),
            Kind::Success => ("✓", t.accent),
            Kind::Info => ("i", t.accent),
            Kind::Error => ("!", t.alert),
        };
        let mut card = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_lg()
            .bg(rgb(t.raised))
            .border_l_2()
            .border_color(rgb(color))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_color(rgb(color))
                            .font_weight(FontWeight::BOLD)
                            .child(icon),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_color(rgb(t.fg))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(n.title.clone()),
                    )
                    .when(n.kind != Kind::Progress, |row| {
                        row.child(
                            div()
                                .cursor_pointer()
                                .px_1()
                                .text_color(rgb(t.muted))
                                .hover(move |d| d.text_color(rgb(t.fg)))
                                .child("×")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|s, _, _, cx| {
                                        s.notice = None;
                                        cx.notify()
                                    }),
                                ),
                        )
                    }),
            );
        if !n.body.is_empty() {
            card = card.child(
                div()
                    .text_sm()
                    .text_color(rgb(t.muted))
                    .child(n.body.clone()),
            )
        }
        if n.details.is_some() {
            let mut actions = div().flex().items_center().gap_2();
            if n.retry {
                actions = actions.child(t.primary("Choose files").text_xs().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| s.choose(Action::Import, cx)),
                ))
            }
            card = card.child(
                actions.child(
                    t.control(if n.copied {
                        "Copied ✓"
                    } else {
                        "Copy details"
                    })
                    .text_xs()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, _, cx| {
                            if let Some(n) = &mut s.notice
                                && let Some(raw) = &n.details
                            {
                                cx.write_to_clipboard(ClipboardItem::new_string(raw.clone()));
                                n.copied = true;
                                cx.notify();
                            }
                        }),
                    ),
                ),
            );
        }
        card
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Notice, Unreadable};
    #[test]
    fn import_error_keeps_diagnostics_out_of_ui() {
        let raw = r#"{"error":"cannot read /Users/test/Downloads/incidente-2026-12-09-reporte.md: Invalid data found when processing input","ok":false}"#;
        let err = anyhow::anyhow!("{raw}").context(Unreadable(
            "/Users/test/Downloads/incidente-2026-12-09-reporte.md".into(),
        ));
        let n = Notice::file(Action::Import, err);
        assert!(n.retry && !n.is_progress() && n.expires.is_none());
        assert_eq!(n.body.matches("incidente-2026-12-09-reporte.md").count(), 1);
        assert!(!n.body.contains(['/', '{']));
        assert!(n.details.unwrap().contains(raw));
    }
    #[test]
    fn progress_is_distinct_from_timed_confirmation() {
        assert!(Notice::progress("Checking media…").is_progress());
        let done = Notice::success("Export complete", "movie.mp4");
        assert!(!done.is_progress() && done.expires.is_some());
    }
}
