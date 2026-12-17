//! Local, most-recently-opened projects. Never enumerate or modify project folders.
use crate::{Notice, Studio, files::Action};
use anyhow::Result;
use gpui::{prelude::*, *};
use std::{
    fs,
    path::{Path, PathBuf},
};

const LIMIT: usize = 10;
pub struct Recents {
    file: Option<PathBuf>,
    entries: Vec<PathBuf>,
    #[cfg(feature = "review-smoke")]
    pub test: Option<crate::smoke::RecentTest>,
}
impl Recents {
    pub fn load(file: Option<PathBuf>) -> Self {
        let mut entries = vec![];
        if let Some(file) = &file
            && let Ok(data) = fs::read(file)
            && let Ok(paths) = serde_json::from_slice::<Vec<PathBuf>>(&data)
        {
            for path in paths {
                let path = crate::workspace::recent_path(&path).to_owned();
                if path.is_absolute() && !entries.contains(&path) {
                    entries.push(path)
                }
                if entries.len() == LIMIT {
                    break;
                }
            }
        }
        Self {
            file,
            entries,
            #[cfg(feature = "review-smoke")]
            test: None,
        }
    }
    pub fn start() -> Self {
        #[cfg(feature = "review-smoke")]
        if let Some(dir) = std::env::var_os("DUKCUT_RECENT_TEST") {
            let dir = PathBuf::from(dir).canonicalize().expect("test directory");
            let mut recent = Self::load(Some(dir.join("recent.json")));
            recent.test = Some(crate::smoke::RecentTest::new(dir));
            return recent;
        }
        if std::env::var_os("DUKCUT_SMOKE").is_some()
            || std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--review-smoke"))
        {
            return Self::load(None);
        }
        Self::load(std::env::var_os("HOME").map(|home| {
            PathBuf::from(home).join("Library/Application Support/DukCut Studio/recent.json")
        }))
    }
    pub fn empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn update(&mut self, path: &Path, add: bool) -> Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let path = crate::workspace::recent_path(path);
        let dir = file.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut entries = self.entries.clone();
        entries.retain(|p| p != path);
        if add {
            entries.insert(0, path.to_owned());
            entries.truncate(LIMIT);
        }
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&mut tmp, &entries)?;
        tmp.as_file().sync_all()?;
        tmp.persist(file)?;
        self.entries = entries;
        Ok(())
    }
}
fn title(path: &Path) -> String {
    let base = if path.ends_with("videos/main/project.json") {
        path.ancestors().nth(3).unwrap_or(path)
    } else if path.ends_with("project.json") {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    base.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
impl Studio {
    pub(super) fn recent_view(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let list = div();
        #[cfg(feature = "review-smoke")]
        let list = if let Some(test) = &self.recents.test {
            let rows = test.rows.clone();
            list.on_children_prepainted(move |bounds, _, _| *rows.borrow_mut() = bounds)
        } else {
            list
        };
        let rows = list
            .id("recent-projects")
            .max_h(px(height))
            .overflow_y_scroll()
            .children(self.recents.entries.iter().map(|path| {
                let open = path.clone();
                let forget = path.clone();
                let location = if path.is_dir() {
                    path
                } else {
                    path.parent().unwrap_or(path)
                }
                .to_string_lossy()
                .into_owned();
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .mb_1()
                    .p_1()
                    .rounded_lg()
                    .bg(rgb(t.raised))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .rounded_md()
                            .hover(move |d| d.bg(rgb(t.hover)))
                            .flex()
                            .items_center()
                            .gap_3()
                            .p_2()
                            .child(
                                div()
                                    .rounded_md()
                                    .bg(rgb(t.tint))
                                    .text_color(rgb(t.accent))
                                    .px_2()
                                    .py_1()
                                    .child("▶"),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(title(path)),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_xs()
                                            .text_color(rgb(t.muted))
                                            .child(location),
                                    ),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |s, _, _, cx| {
                                    if let Err(e) = s.picked(Action::Open, vec![open.clone()], None)
                                    {
                                        s.notice = Some(if !open.exists() {
                                            Notice::error(
                                                "Project not found",
                                                open.display().to_string(),
                                            )
                                        } else {
                                            Notice::file(Action::Open, e)
                                        });
                                    }
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        t.control("Remove")
                            .text_xs()
                            .text_color(rgb(t.muted))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |s, _, _, cx| {
                                    if let Err(err) = s.recents.update(&forget, false) {
                                        s.notice = Some(Notice::error(
                                            "Couldn’t update recent projects",
                                            err.to_string(),
                                        ));
                                    }
                                    cx.notify();
                                }),
                            ),
                    )
            }));
        div()
            .w(px(width))
            .child(
                div()
                    .mb_2()
                    .text_color(rgb(t.muted))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("RECENT PROJECTS"),
            )
            .child(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::{LIMIT, Recents, title};
    #[test]
    fn restart_order_limit_and_forget() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("history/recent.json");
        let load = || Recents::load(Some(file.clone()));
        let mut recent = load();
        let path = |i: usize| dir.path().join(format!("cut {i}.json"));
        for i in 0..=LIMIT {
            recent.update(&path(i), true)?;
        }
        recent.update(&path(1), true)?;
        let mut recent = load();
        assert_eq!(recent.entries.len(), LIMIT);
        assert_eq!(recent.entries[0], path(1));
        assert_eq!(recent.entries[1], path(LIMIT));
        assert!(!recent.entries.contains(&path(0)));
        std::fs::write(path(1), "keep")?;
        recent.update(&path(1), false)?;
        assert!(!load().entries.contains(&path(1)));
        assert_eq!(std::fs::read_to_string(path(1))?, "keep");
        assert_eq!(
            title(&dir.path().join("Vídeo nuevo/videos/main/project.json")),
            "Vídeo nuevo"
        );
        std::fs::write(&file, "broken")?;
        assert!(load().empty());
        Ok(())
    }
}
