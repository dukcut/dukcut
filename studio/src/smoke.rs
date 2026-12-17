//! Opt-in GUI regression run. The fixture owns the only project this test can edit.
use super::Studio;
use gpui::Context;
use std::time::Instant;
pub struct Fixture {
    dir: tempfile::TempDir,
    stage: u8,
    pub painted: std::rc::Rc<std::cell::Cell<bool>>,
    started: Instant,
}
impl Fixture {
    pub fn new() -> anyhow::Result<Self> {
        let test = Self {
            dir: tempfile::tempdir()?,
            stage: 0,
            painted: Default::default(),
            started: Instant::now(),
        };
        std::fs::write(
            test.path(),
            r##"{"version":1,"output":{"width":640,"height":360,"fps":30},"tracks":[{"id":"V1","kind":"video","clips":[{"id":"intro","shape":{"size":[1,1],"color":"#114499"},"start":0,"duration":4},{"id":"outro","shape":{"size":[1,1],"color":"#00aaaa"},"start":4,"duration":4}]},{"id":"V2","kind":"video","clips":[]}]}"##,
        )?;
        Ok(test)
    }
    pub fn measuring_typing(&self) -> bool {
        self.stage == 41
    }
    pub fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("sample.json")
    }
    pub fn tick(&mut self, s: &mut Studio, cx: &mut Context<Studio>) {
        let dir = self.dir.path().canonicalize().unwrap();
        assert!(
            s.path == dir.join("sample.json")
                || s.path == dir.join("fresh/videos/main/project.json")
        );
        use super::files::Action;
        if self.started.elapsed().as_secs() > 30 {
            eprintln!("Review failed at stage {}: {:?}", self.stage, s.messages);
            std::process::exit(1);
        }
        let ready = s.player.as_ref().is_some_and(|p| p.frame.is_some()) && !s.busy;
        match self.stage {
            0 if ready && std::env::var_os("DUKCUT_COMPOSER_TEST").is_some() => {
                s.focus_composer = true;
                self.stage = 40;
            }
            40 if s.chat.focused() => {
                s.chat.typing_test();
                self.stage = 41;
            }
            41 if s.chat.typing_done() => {
                assert_eq!(s.chat.text().len(), 251);
                cx.quit();
            }
            0 if ready && std::env::var_os("DUKCUT_LASER_TEST").is_some() => {
                self.stage = 17;
            }
            0 if ready => {
                s.mode = super::theme::Mode::Light;
                s.welcome = true;
                self.stage = 18;
            }
            18 => {
                s.mode = super::theme::Mode::Dark;
                self.stage = 19;
            }
            19 => {
                s.welcome = false;
                s.annotations
                    .push(super::Note::new(1., [0.2, 0.2, 0.6, 0.7]));
                s.edit_note(0);
                s.note_input.set("Trim last second");
                s.send();
                assert_eq!(
                    super::review::load(&s.path).unwrap()[0].text,
                    "Trim last second"
                );
                self.stage = 1;
            }
            1 if ready && s.pending.is_none() => {
                let l = super::Layout::new(1200., 780., 366., 216., 16. / 9.);
                s.begin_timeline(l, l.split * 3. / 8., 600., true);
                s.move_pointer(l, l.split / 8., 600.);
                s.finish_drag();
                assert_eq!(s.manual.range, Some([1., 3.]));
                s.begin_timeline(l, l.split - 3., 700., false);
                s.move_pointer(l, l.split * 7. / 8. - 3., 700.);
                assert_eq!(s.ghost(), Some((0, 4., 3.)));
                assert_eq!(s.manual.selected, Some((0, 1)));
                self.stage = 10;
            }
            10 => {
                s.finish_drag();
                self.stage = 2;
            }
            2 if s.compare => {
                self.stage = 3;
            }
            3 if s.compare => {
                s.change("apply");
                self.stage = 4;
            }
            4 if ready && s.duration == 7. && s.pending.is_none() => {
                s.change("undo");
                self.stage = 5;
            }
            5 if ready && s.duration == 8. && s.pending.is_none() => {
                s.change("redo");
                self.stage = 6;
            }
            6 if ready && s.duration == 7. && s.pending.is_none() => {
                let l = super::Layout::new(1200., 780., 366., 216., 16. / 9.);
                s.begin_timeline(l, l.split * 0.7, 700., false);
                s.move_pointer(l, l.split * 0.7, 734.);
                assert_eq!(s.ghost(), Some((1, 4., 3.)));
                s.finish_drag();
                self.stage = 7;
            }
            7 if ready && s.proposal.is_some() => {
                s.change("apply");
                self.stage = 8;
            }
            8 if ready && s.project.tracks[1].clips.len() == 1 => {
                s.manual_review(
                    serde_json::json!({"op":"set","clip":"outro","fields":{"opacity":0.75}}),
                );
                self.stage = 9;
            }
            9 if ready && s.proposal.is_some() => {
                s.change("apply");
                self.stage = 11;
            }
            11 if ready
                && matches!(
                    s.project.tracks[1].clips[0].opacity,
                    dukcut_core::project::Animated::Fixed(0.75)
                ) =>
            {
                s.picked(
                    Action::Export,
                    vec![self.dir.path().join("source.mp4")],
                    None,
                )
                .unwrap();
                self.stage = 12;
            }
            12 if s.exported.is_some() && !s.busy => {
                s.picked(Action::New, vec![self.dir.path().join("fresh")], None)
                    .unwrap();
                self.stage = 13;
            }
            13 if s.chat.focused() => {
                assert_eq!(s.duration, 3.);
                assert!(s.chat.focused());
                let file = self.dir.path().join("incident-report.md");
                std::fs::write(&file, "# A document, not media").unwrap();
                s.picked(Action::Import, vec![file], None).unwrap();
                assert!(s.notice.as_ref().unwrap().is_progress());
                self.stage = 20;
            }
            20 if !s.busy => {
                assert!(s.notice.as_ref().unwrap().is_import_error());
                assert!(s.messages.len() == 1 && s.history.len() == 1 && s.proposal.is_none());
                self.stage = 21;
            }
            21 => {
                s.picked(
                    Action::Import,
                    vec![self.dir.path().join("source.mp4")],
                    None,
                )
                .unwrap();
                self.stage = 14;
            }
            14 if !s.busy && s.proposal.is_some() => {
                s.change("apply");
                self.stage = 15;
            }
            15 if ready => {
                s.mode = super::theme::Mode::Light;
                s.show_library();
                self.stage = 16;
            }
            16 if s.cards.values().any(|(_, image)| image.is_some()) => {
                self.stage = 17;
            }
            17 => {
                s.library = false;
                self.stage = 33;
            }
            33 => {
                let [x, y, w, h] = super::Layout::new(1200., 780., 366., 216., 16. / 9.).video;
                s.chat.pointer(x + w * 0.6, y + h * 0.3, 0);
                s.chat.pointer(x + w * 0.8, y + h * 0.5, 1);
                s.chat.pointer(x + w * 0.65, y + h * 0.47, 1);
                self.stage = 34;
            }
            34 if self.painted.replace(false) => {
                assert!(s.annotations[0].points.len() >= 3);
                assert!(matches!(s.drag, Some(super::Drag::Laser)));
                let [x, y, w, h] = super::Layout::new(1200., 780., 366., 216., 16. / 9.).video;
                s.chat.pointer(x + w * 0.65, y + h * 0.47, 2);
                self.stage = 35;
            }
            35 if s.drag.is_none() && self.painted.get() => {
                assert_eq!(
                    super::review::load(&s.path).unwrap()[0].points,
                    s.annotations[0].points
                );
                let [x, y, w, h] = super::Layout::new(1200., 780., 366., 216., 16. / 9.).video;
                assert_eq!(s.pending_mark, Some(0));
                assert!(s.citation.is_none());
                s.chat.set("Haz zoom aquí");
                s.chat.click(x + w * 0.7, y + h * 0.3 - 25.);
                s.messages.push("You   **Zoom** aquí".into());
                s.messages.push("## Propuesta\n- *Inicio* en `0.57s`\n- Zoom al **115%**\n\n> Vista previa\n\n```text\nV1\n```".into());
                s.chat_scroll.scroll_to_bottom();
                self.stage = 24;
            }
            24 if s.citation == Some(0) && s.chat.focused() => {
                assert_eq!(s.chat.text(), "Haz zoom aquí");
                assert_eq!(s.annotations.len(), 1);
                assert!(s.pending_mark.is_none());
                if std::env::var_os("DUKCUT_LASER_TEST").is_some() {
                    eprintln!("Laser citation OK");
                    cx.quit();
                    return;
                }
                let point = s.models.controls.borrow()[usize::from(!s.claude)].center();
                s.chat.click(point.x.into(), point.y.into());
                self.stage = 28;
            }
            28 if s.models.changes.len() == 1 => {
                let point = s.models.controls.borrow()[2].center();
                s.chat.click(point.x.into(), point.y.into());
                self.stage = 29;
            }
            29 if s.models.rows.borrow().len() > 1 => {
                let point = s.models.rows.borrow()[1].center();
                s.chat.click(point.x.into(), point.y.into());
                self.stage = 30;
            }
            30 if s.models.changes.len() == 2 => {
                assert!(s.models.selected[s.claude as usize].is_some());
                assert!(!s.models.open);
                assert_eq!(s.history.len(), 1);
                assert_eq!(s.models.changes[0].0, s.messages.len());
                assert_eq!(s.chat.text(), "Haz zoom aquí");
                assert_eq!(s.citation, Some(0));
                eprintln!("Agent & model clicks OK: {:?}", s.models.changes);
                let target = s.annotations[s.citation.unwrap()].target();
                s.toggle_resolved(0);
                assert!(s.citation.is_none() && s.visible_marks().next().is_none());
                assert!(super::review::load(&s.path).unwrap()[0].resolved);
                s.toggle_resolved(0);
                assert_eq!(s.visible_marks().count(), 1);
                eprintln!("Citar OK: click, draft, focus, resolve, reopen");
                assert!((target[0] - 0.4).abs() < 0.001 && (target[1] + 0.2).abs() < 0.001);
                let ops = r#"[{"op":"punch_in","track":"v1","range":[0.5666666666666667,1.5666666666666667],"scale":1.15,"ramp":0.2}]"#;
                let mut p = super::review::validate(
                    &s.path,
                    s.revision.clone(),
                    super::titles::plan(ops, Some(target), s.project.clone()).unwrap(),
                    self.dir.path().join("zoom.png"),
                )
                .unwrap();
                p.summary = Some("Zoom del 15 %".into());
                assert!(super::review::description(&p).contains("0.57 – 1.57"));
                p.movie =
                    super::review::zoom_preview(&s.path, &p, self.dir.path().join("zoom.mp4"))
                        .unwrap();
                assert!(p.movie.is_some());
                s.tx.send(super::Event::Review(p)).unwrap();
                self.stage = 22;
            }
            22 if s
                .audition
                .as_ref()
                .is_some_and(|(p, _)| p.frame.is_some() && p.position > 0.8) =>
            {
                assert_eq!(
                    s.revision,
                    dukcut_core::sha256::hex(&std::fs::read(&s.path).unwrap())
                );
                s.change("apply");
                self.stage = 23;
            }
            23 if ready && s.proposal.is_none() => {
                assert!(std::fs::read_to_string(&s.path).unwrap().contains("1.15"));
                s.picked(Action::Open, vec![self.path()], None).unwrap();
                assert_eq!(s.annotations.len(), 1);
                s.chat.set(&"Borrador largo con acentos y 🎬. ".repeat(100));
                self.stage = 25;
            }
            25 => {
                s.chat.exercise();
                self.stage = 26;
            }
            26 => {
                assert_eq!(
                    s.chat.text(),
                    "Borrador largo con acentos y 🎬. ".repeat(100)
                );
                s.blur();
                s.manual.inspect = true;
                self.stage = 27;
            }
            27 => {
                assert!(!s.chat.focused());
                assert_eq!(
                    s.chat.text(),
                    "Borrador largo con acentos y 🎬. ".repeat(100)
                );
                s.manual.inspect = false;
                s.chat.set("");
                s.messages = vec!["Prior message".repeat(140)];
                s.busy = true;
                s.notice = None;
                s.show_request(format!("You   {}", "Haz un zoom aquí. ".repeat(14)), false);
                self.stage = 31;
            }
            31 if s
                .agent_progress
                .is_some_and(|(_, start)| start.elapsed().as_millis() > 300) =>
            {
                assert_eq!(s.agent_progress.unwrap().0, "Thinking…");
                assert!(s.notice.is_none());
                let scroll = &s.chat_scroll;
                let bounds = scroll.bounds();
                let message = scroll.bounds_for_item(1).unwrap();
                let status = scroll.bounds_for_item(2).unwrap();
                let dy = scroll.offset().y;
                let controls = s.models.controls.borrow()[0];
                eprintln!(
                    "Chat viewport {bounds:?} message {message:?} status {status:?} offset {dy:?} controls {controls:?}"
                );
                assert!(dy < gpui::px(0.));
                assert!(message.top() + dy >= bounds.top() - gpui::px(1.));
                assert!(message.bottom() <= status.top());
                assert!(status.bottom() + dy <= bounds.bottom() - gpui::px(6.));
                assert!(bounds.bottom() <= controls.top());
                s.tx.send(super::Event::Log("Ready".into())).unwrap();
                s.tx.send(super::Event::Done).unwrap();
                self.stage = 32;
            }
            32 if !s.busy => {
                assert!(s.agent_progress.is_none());
                assert_eq!(s.messages.last().unwrap(), "Ready");
                eprintln!(
                    "Studio OK: edits, export, new, import, library thumbnail, reopen, notes, composer"
                );
                cx.quit();
            }
            _ => {}
        }
    }
}

/// Run twice with the same empty temporary directory to test across launches.
pub struct RecentTest {
    dir: std::path::PathBuf,
    pub rows: std::rc::Rc<std::cell::RefCell<Vec<gpui::Bounds<gpui::Pixels>>>>,
    started: Instant,
    clicked: bool,
    create: bool,
}
impl RecentTest {
    pub fn new(dir: std::path::PathBuf) -> Self {
        let create = !dir.join("recent.json").exists();
        Self {
            dir,
            rows: Default::default(),
            started: Instant::now(),
            clicked: false,
            create,
        }
    }
    pub fn tick(&mut self, s: &mut Studio, cx: &mut Context<Studio>) {
        assert!(
            self.started.elapsed().as_secs() < 20,
            "Recent project test timed out"
        );
        let root = self.dir.join("Studio demo");
        if self.create {
            assert!(s.welcome && s.recents.empty());
            s.picked(super::files::Action::New, vec![root.clone()], None)
                .unwrap();
            assert!(self.dir.join("recent.json").is_file());
            eprintln!("Created and recorded {}", s.path.display());
            cx.quit();
        } else if !self.clicked {
            assert!(s.welcome && !s.recents.empty());
            if let Some(row) = self.rows.borrow().first() {
                let p = row.center();
                s.chat.click(p.x.into(), p.y.into());
                self.clicked = true;
            }
        } else if !s.welcome && s.player.as_ref().is_some_and(|p| p.frame.is_some()) {
            assert_eq!(s.path, root.join("videos/main/project.json"));
            assert_eq!(s.name, "Studio demo");
            assert_eq!(s.duration, 3.);
            eprintln!(
                "Reopened from Recent Projects by click and displayed a frame: {}",
                s.path.display()
            );
            cx.quit();
        }
    }
}
