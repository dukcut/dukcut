use super::notice::{Notice, Unreadable};
use super::{Event, Layout, Studio, rect, review};
use anyhow::{Context as _, Result, ensure};
use dukcut_core::{Project, TrackKind, sha256};
use gpui::{prelude::*, *};
use serde_json::json;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    New,
    Open,
    Import,
    Export,
}

fn extension(mut path: PathBuf, ext: &str) -> Result<PathBuf> {
    if path.extension().is_none() {
        path.set_extension(ext);
    }
    ensure!(
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ext)),
        "Choose a .{ext} file"
    );
    ensure!(
        !path.try_exists()?,
        "Choose a new filename. Existing files are protected."
    );
    Ok(path)
}
pub fn create(path: PathBuf) -> Result<PathBuf> {
    let path = extension(path, "json")?;
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    tmp.write_all(br#"{"version":1,"output":{"width":1920,"height":1080,"fps":30},"assets":{},"tracks":[{"id":"V1","kind":"video","clips":[]},{"id":"A1","kind":"audio","clips":[]}]}"#)?;
    tmp.persist_noclobber(&path)?;
    Ok(path)
}
fn check(path: &Path, rev: &str) -> Result<String> {
    let text = fs::read_to_string(path)?;
    ensure!(
        sha256::hex(text.as_bytes()) == rev,
        "Project changed. Reload before continuing."
    );
    Ok(text)
}
fn export(path: &Path, rev: &str, out: PathBuf) -> Result<PathBuf> {
    let out = extension(out, "mp4")?;
    check(path, rev)?;
    let tmp = tempfile::Builder::new()
        .suffix(".mp4")
        .tempfile_in(out.parent().unwrap())?;
    review::run(
        review::cli()
            .arg("render")
            .arg(path)
            .args(["--codec", "h264", "-o"])
            .arg(tmp.path()),
    )?;
    check(path, rev)?;
    tmp.persist_noclobber(&out)?;
    Ok(out)
}
fn import(
    path: &Path,
    rev: &str,
    files: Vec<PathBuf>,
    reuse: Option<String>,
    image: PathBuf,
) -> Result<review::Proposal> {
    let raw = check(path, rev)?;
    let p = Project::parse(&raw)?;
    let data: serde_json::Value = serde_json::from_str(&raw)?;
    let first = &data["tracks"][0]["clips"][0];
    let placeholder = first["id"] == "placeholder"
        && first["note"] == "placeholder: remove it when the first real clip is added"
        && first["text"]["content"] == crate::workspace::video_name(path);
    let base = path.parent().unwrap();
    let mut ops = vec![];
    if placeholder {
        ops.push(json!({"op":"remove_clip","clip":"placeholder"}));
    }
    let mut lanes = [None, None];
    let mut next = 1;
    for file in files {
        let info = review::run(review::cli().arg("probe").arg(&file))
            .with_context(|| Unreadable(file.clone()))?;
        let audio = info["video"].is_null();
        anyhow::ensure!(!audio || !info["audio"].is_null(), Unreadable(file.clone()));
        let duration = if info["still"] == true {
            4.
        } else {
            info["duration"]
                .as_f64()
                .filter(|d| *d > 0.)
                .context("Unknown media duration")?
        };
        let (track, start) = lanes[audio as usize].get_or_insert_with(|| {
            if let Some(t) = p.tracks.iter().find(|t| {
                matches!(t.kind, TrackKind::Audio) == audio
                    && (audio || !crate::titles::label_track(&t.id))
            }) {
                (
                    t.id.clone(),
                    t.clips
                        .iter()
                        .filter(|c| !placeholder || c.id != "placeholder")
                        .map(|c| c.start + c.duration)
                        .fold(0., f64::max),
                )
            } else {
                let prefix = if audio { "A" } else { "V" };
                let id = (1..)
                    .map(|n| format!("{prefix}{n}"))
                    .find(|id| !p.tracks.iter().any(|t| t.id == *id))
                    .unwrap();
                let mut lane =
                    json!({"op":"add_track","id":id,"kind":if audio{"audio"}else{"video"}});
                if !audio {
                    lane["index"] = json!(0);
                }
                ops.push(lane);
                (id, 0.)
            }
        });
        let id = if let Some(id) = &reuse {
            id.clone()
        } else {
            let id = loop {
                let id = format!("media{next}");
                next += 1;
                if !p.assets.contains_key(&id) {
                    break id;
                }
            };
            let source = file
                .strip_prefix(base)
                .unwrap_or(&file)
                .to_str()
                .context("Invalid file name")?;
            ops.push(json!({"op":"add_asset","id":id,"path":source}));
            id
        };
        ops.push(json!({"op":"add_clip","track":track,"clip":{"asset":id,"start":*start,"duration":duration}}));
        *start += duration;
    }
    review::validate(path, rev.into(), serde_json::to_string(&ops)?, image)
}
impl Studio {
    pub(super) fn open_file(&mut self, path: PathBuf) -> Result<()> {
        ensure!(!self.busy, "Wait for the agent to finish");
        let path = path.canonicalize()?;
        let notes = review::load(&path)?;
        self.save_chat(true);
        let previous = std::mem::replace(&mut self.path, path);
        if let Err(e) = self.reload(true) {
            self.path = previous;
            return Err(e);
        }
        self.notes_open = false;
        self.removed_mark = None;
        self.annotations = notes;
        self.notice = None;
        self.workspace = None;
        self.restore_chat();
        self.note = None;
        self.resume = 0.;
        self.project_input.blur(true);
        self.welcome = false;
        self.library = false;
        self.exported = None;
        if let Err(err) = self.recents.update(&self.path, true) {
            self.notice = Some(Notice::error(
                "Couldn’t update recent projects",
                err.to_string(),
            ));
        }
        Ok(())
    }
    fn report(&mut self, msg: String) {
        self.notice = Some(Notice::info(msg));
    }
    pub(super) fn picked(
        &mut self,
        action: Action,
        mut files: Vec<PathBuf>,
        reuse: Option<String>,
    ) -> Result<()> {
        if files.is_empty() {
            return Ok(());
        }
        ensure!(
            !self.busy && self.proposal.is_none(),
            "Complete the current review first"
        );
        self.blur();
        match action {
            Action::New => {
                let root = files.remove(0);
                crate::session::init(&root)?;
                return self.show_project(&root);
            }
            Action::Open => {
                let path = files.remove(0);
                return if path.is_dir() {
                    self.show_project(&path)
                } else {
                    self.open_file(path)
                };
            }
            _ => {}
        }
        self.busy = true;
        self.exported = None;
        self.notice = Some(Notice::progress(if action == Action::Export {
            "Exporting video…"
        } else {
            "Checking media…"
        }));
        let path = self.path.clone();
        let revision = self.revision.clone();
        let tx = self.tx.clone();
        self.serial += 1;
        let image = self
            ._cache
            .path()
            .join(format!("import-{}.png", self.serial));
        std::thread::spawn(move || {
            let result = if action == Action::Export {
                export(&path, &revision, files.remove(0)).map(Event::Exported)
            } else {
                import(&path, &revision, files, reuse, image).map(Event::Review)
            };
            let _ = tx.send(result.unwrap_or_else(|e| Event::Notice(Notice::file(action, e))));
            let _ = tx.send(Event::Done);
        });
        Ok(())
    }
    pub(super) fn choose(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.busy || self.proposal.is_some() {
            self.report("Finish the current operation first.".into());
            return;
        }
        if self.project_form().is_some() {
            return;
        }
        if matches!(action, Action::Import | Action::Export) && self.welcome {
            self.report("Create or open a project first.".into());
            return;
        }
        if action == Action::Export && self.duration == 0. {
            self.report("Add media before exporting.".into());
            return;
        }
        if let Some(p) = &mut self.player {
            p.play(false)
        }
        let dir = if action == Action::Export
            && let Some(dest) = crate::session::export_dir(&self.path)
            && dest.is_dir()
        {
            dest
        } else if self.welcome {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
        } else {
            self.path.parent().unwrap().to_owned()
        };
        cx.spawn(async move |this, cx| {
            let result: Result<Vec<PathBuf>> = async {
                if matches!(action, Action::Open | Action::Import) {
                    Ok(cx
                        .update(|app| {
                            app.prompt_for_paths(PathPromptOptions {
                                files: true,
                                directories: action == Action::Open,
                                multiple: action == Action::Import,
                                prompt: Some(
                                    if action == Action::Import {
                                        "Import"
                                    } else {
                                        "Open project"
                                    }
                                    .into(),
                                ),
                            })
                        })?
                        .await??
                        .unwrap_or_default())
                } else {
                    Ok(cx
                        .update(|app| {
                            app.prompt_for_new_path(
                                &dir,
                                Some(if action == Action::New {
                                    "Untitled"
                                } else {
                                    "movie.mp4"
                                }),
                            )
                        })?
                        .await??
                        .into_iter()
                        .collect())
                }
            }
            .await;
            let _ = this.update(cx, |s, cx| {
                if let Err(e) = result.and_then(|files| s.picked(action, files, None)) {
                    s.notice = Some(Notice::file(action, e))
                }
                cx.notify()
            });
        })
        .detach();
    }
    pub(super) fn show_library(&mut self) {
        self.library = true;
        self.compare = false;
        if let Some(player) = self.player.as_mut() {
            player.play(false)
        }
        if self.catalog.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.catalog = Some(rx);
        let dir = self.preview_dir.clone();
        let assets: Vec<_> = self
            .project
            .assets
            .iter()
            .map(|(id, a)| (id.clone(), self.path.parent().unwrap().join(&a.path)))
            .collect();
        std::thread::spawn(move || {
            for (i, (id, file)) in assets.into_iter().enumerate() {
                if !file.is_file() {
                    continue;
                }
                let thumb = dir.path().join(format!("asset-{i}.jpg"));
                let Ok(info) = review::run(review::cli().arg("probe").arg(&file)) else {
                    continue;
                };
                let label = if info["still"] == true {
                    "STILL".into()
                } else {
                    format!(
                        "{}  ·  {:.2}s",
                        if info["video"].is_null() {
                            "AUDIO"
                        } else {
                            "VIDEO"
                        },
                        info["duration"].as_f64().unwrap_or_default()
                    )
                };
                let ok = !info["video"].is_null()
                    && review::tool("ffmpeg")
                        .args(["-nostdin", "-v", "error", "-i"])
                        .arg(file)
                        .args([
                            "-frames:v",
                            "1",
                            "-vf",
                            "scale=160:90:force_original_aspect_ratio=decrease",
                        ])
                        .arg(&thumb)
                        .output()
                        .is_ok_and(|o| o.status.success())
                    && thumb.is_file();
                if tx.send((id, (label, ok.then_some(thumb)))).is_err() {
                    break;
                }
            }
        });
    }
    pub fn toolbar(&self, l: Layout, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let control = |label: &str| t.control(label);
        let switch = control(self.mode.label()).on_mouse_down(
            MouseButton::Left,
            cx.listener(|s, _, _, cx| {
                s.mode = s.mode.next();
                cx.notify()
            }),
        );
        let width = if self.welcome && !self.project_chat() {
            l.width
        } else {
            l.split
        };
        let mut bar = rect(0., 0., width, 42.)
            .id("toolbar")
            .overflow_x_scroll()
            .whitespace_nowrap()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .bg(rgb(t.panel))
            .border_b_1()
            .border_color(rgb(t.line))
            .child(t.logo(26., width < 870.))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(t.accent))
                    .child("STUDIO"),
            )
            .child(div().mx_1().w(px(1.)).h(px(18.)).bg(rgb(t.line)));
        if self.welcome {
            return bar.child(div().flex_1()).child(switch);
        }
        let root = crate::workspace::recent_path(&self.path);
        let grouped = root != self.path;
        if grouped {
            let root = root.to_owned();
            bar = bar.child(control("‹  Project").on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, _, _, cx| {
                    if let Err(e) = s.show_project(&root) {
                        s.project_error(e)
                    }
                    cx.notify()
                }),
            ));
        }
        for (label, action) in [
            ("New", Action::New),
            ("Open", Action::Open),
            ("+ Import", Action::Import),
        ] {
            if grouped && action != Action::Import {
                continue;
            }
            bar = bar.child(control(label).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, _, _, cx| s.choose(action, cx)),
            ));
        }
        bar = bar
            .child(
                control(&format!("Media  {}", self.project.assets.len())).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, _| {
                        if s.library {
                            s.library = false
                        } else {
                            s.show_library()
                        }
                    }),
                ),
            )
            .child(div().flex_1().truncate().text_center().child(if grouped {
                format!(
                    "{}   /   {}",
                    self.name,
                    crate::workspace::video_name(&self.path)
                )
            } else {
                self.name.clone()
            }));
        if width > 1060. {
            bar = bar.child(div().text_xs().text_color(rgb(t.muted)).child(format!(
                "{} × {}    {} fps",
                self.project.output.width, self.project.output.height, self.project.output.fps
            )));
        }
        if let Some(out) = self.exported.clone() {
            bar = bar.child(control("Reveal").on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, _, cx| cx.reveal_path(&out)),
            ));
        }
        bar.child(switch)
            .child(t.primary("Export  ↗").on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| s.choose(Action::Export, cx)),
            ))
    }
    pub fn media_view(&self, l: Layout, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let control = |label: &str| t.control(label);
        let mut view = rect(0., 42., l.split, l.top - 94.)
            .bg(rgb(t.bg))
            .flex()
            .flex_col()
            .p_6()
            .gap_3();
        if self.welcome {
            // The short timeline mirrors the editor's frames, waveform and playhead.
            let width = (l.width - 70.).clamp(260., 510.);
            let mut strip = div()
                .relative()
                .overflow_hidden()
                .w(px(width))
                .h(px(84.))
                .mb_5();
            for i in 0..72 {
                let step = width / 72.;
                let h = 4. + ((i as f32 * 0.65).sin() * (i as f32 * 0.17).cos()).abs() * 26.;
                let ink = if (19..48).contains(&i) {
                    t.accent
                } else {
                    t.line
                };
                strip = strip.child(
                    rect(step * i as f32, 55. - h / 2., (step - 2.).max(1.), h)
                        .rounded_sm()
                        .bg(rgb(ink)),
                );
            }
            for (a, b, color) in [
                (0., 0.26, t.raised),
                (0.26, 0.67, t.tint),
                (0.67, 1., t.raised),
            ] {
                strip = strip.child(
                    rect(a * width, 10., (b - a) * width - 3., 20.)
                        .rounded_md()
                        .bg(rgb(color))
                        .border_1()
                        .border_color(rgb(t.line)),
                );
            }
            strip = strip
                .child(rect(width * 0.54, 3., 2., 76.).bg(rgb(t.accent)))
                .child(
                    rect(width * 0.54 - 4., 0., 10., 9.)
                        .rounded_sm()
                        .bg(rgb(t.accent)),
                );
            let mut home = rect(0., 42., l.width, l.height - 42.)
                .bg(rgb(t.bg))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_4()
                .child(t.logo(82., false))
                .child(
                    div()
                        .text_color(rgb(t.accent))
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .child("S T U D I O"),
                )
                .when(self.recents.empty() && l.height > 490., |d| d.child(strip))
                .child(
                    div()
                        .flex()
                        .gap_3()
                        .child(
                            t.primary("＋   New project     ⌘N")
                                .py_3()
                                .px_5()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|s, _, _, cx| s.choose(Action::New, cx)),
                                ),
                        )
                        .child(
                            control("Open project     ⌘O")
                                .py_3()
                                .px_5()
                                .border_1()
                                .border_color(rgb(t.line))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|s, _, _, cx| s.choose(Action::Open, cx)),
                                ),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(t.muted))
                        .child("Choose a new folder and set up your project in chat"),
                );
            if !self.recents.empty() {
                home = home.child(self.recent_view(
                    (l.width - 70.).clamp(260., 580.),
                    (l.height - 380.).clamp(70., 330.),
                    cx,
                ));
            }
            if self.notice.is_some() {
                home = home.child(self.notice_view(cx).w(px(width)));
            }
            return home;
        }
        if self.project.assets.is_empty() {
            return view
                .items_center()
                .justify_center()
                .child(t.logo(44., true))
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::BOLD)
                        .child("Add your first source"),
                )
                .child(
                    div()
                        .text_color(rgb(t.muted))
                        .child("Video, audio and still images · linked in place"),
                )
                .child(t.primary("＋  Import files    ⌘I").py_2().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| s.choose(Action::Import, cx)),
                ));
        }
        let mut list = div().id("assets").flex_1().min_h_0().overflow_y_scroll();
        for (id, asset) in &self.project.assets {
            let file = self.path.parent().unwrap().join(&asset.path);
            let count = self
                .project
                .tracks
                .iter()
                .flat_map(|t| &t.clips)
                .filter(|c| c.asset.as_ref() == Some(id))
                .count();
            let mut preview = div()
                .w(px(86.))
                .h(px(48.))
                .rounded_md()
                .overflow_hidden()
                .bg(rgb(t.bg))
                .flex()
                .items_center()
                .justify_center();
            let mut detail = id.to_string();
            if let Some((label, thumb)) = self.cards.get(id) {
                detail = format!("{id}   /   {label}");
                if let Some(path) = thumb {
                    preview =
                        preview.child(img(path.clone()).size_full().object_fit(ObjectFit::Contain))
                } else {
                    preview = preview.child("♫")
                }
            }
            let mut item = div()
                .mb_2()
                .p_3()
                .rounded_lg()
                .bg(rgb(t.panel))
                .border_1()
                .border_color(rgb(t.line))
                .hover(move |d| d.border_color(rgb(t.accent)))
                .flex()
                .items_center()
                .gap_3()
                .child(preview)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(asset.path.clone()))
                        .child(div().text_color(rgb(t.accent)).text_xs().child(detail)),
                )
                .child(
                    div()
                        .rounded_md()
                        .text_xs()
                        .text_color(rgb(t.muted))
                        .bg(rgb(t.raised))
                        .px_2()
                        .py_1()
                        .child(format!("{count} uses")),
                );
            if file.is_file() {
                let source = file.clone();
                let id = id.clone();
                item = item
                    .child(control("Reveal").on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, _, _, cx| cx.reveal_path(&source)),
                    ))
                    .child(t.primary("+ Append").on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, _, _, _| {
                            if let Err(e) =
                                s.picked(Action::Import, vec![file.clone()], Some(id.clone()))
                            {
                                s.notice = Some(Notice::file(Action::Import, e))
                            }
                        }),
                    ));
            } else {
                item = item.child("Unavailable")
            }
            list = list.child(item);
        }
        view = view.child(
            div()
                .flex()
                .justify_between()
                .child(div().text_xl().child("Media library"))
                .child(control("Back to video").on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, _| s.library = false),
                )),
        );
        view.child(list)
    }
}
#[cfg(test)]
mod tests {
    use super::{Project, create, export, import, review, sha256};
    use std::{fs, process::Command};
    #[test]
    fn new_project_is_empty_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let p = create(dir.path().join("new")).unwrap();
        assert_eq!(p.extension().unwrap(), "json");
        let project = Project::parse(&fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(project.tracks.len(), 2);
        fs::write(&p, "keep").unwrap();
        assert!(create(p.clone()).is_err());
        assert_eq!(fs::read_to_string(p).unwrap(), "keep");
    }
    #[test]
    #[ignore = "Uses ffmpeg, ffprobe and the local DukCut CLI"]
    fn media_roundtrip() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let d = dir.path();
        let path = create(d.join("cut.json"))?;
        let mut files = vec![];
        for (name, input) in [
            ("test video.mp4", "testsrc2=size=320x180:rate=30"),
            ("sound.wav", "sine=frequency=400"),
            ("still.png", "color=blue:size=320x180"),
        ] {
            let file = d.join(name);
            let mut cmd = Command::new("ffmpeg");
            cmd.args(["-v", "error", "-f", "lavfi", "-i", input, "-t", "1"]);
            if name.ends_with("png") {
                cmd.args(["-frames:v", "1"]);
            }
            assert!(cmd.arg(&file).status()?.success());
            files.push(file);
        }
        let rev = || sha256::hex(&fs::read(&path).unwrap());
        let before = rev();
        let proposal = import(&path, &before, files.clone(), None, d.join("first.png"))?;
        assert_eq!(rev(), before);
        review::apply(&path, &proposal)?;
        let p = Project::parse(&fs::read_to_string(&path)?)?;
        assert_eq!(p.assets.len(), 3);
        assert_eq!(p.tracks[0].clips.len(), 2);
        assert_eq!(p.tracks[1].clips.len(), 1);
        let second = import(
            &path,
            &rev(),
            vec![files[0].clone()],
            Some("media1".into()),
            d.join("again.png"),
        )?;
        review::apply(&path, &second)?;
        let out = export(&path, &rev(), d.join("result"))?;
        let info = review::run(review::cli().arg("probe").arg(&out))?;
        assert_eq!(info["video"]["width"], 1920);
        assert_eq!(info["video"]["codec"], "h264");
        assert!(info["audio"].is_object());
        assert_eq!(info["duration"], 6.);
        assert!(export(&path, &rev(), out).is_err());
        assert!(export(&path, &before, d.join("stale.mp4")).is_err());
        Ok(())
    }
}
