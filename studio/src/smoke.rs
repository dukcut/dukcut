//! Opt-in GUI regression run. The fixture owns the only project this test can edit.
use super::Studio;
use gpui::Context;
use std::time::Instant;
pub struct Fixture {
    dir: tempfile::TempDir,
    stage: u8,
    pub comparison: std::rc::Rc<std::cell::RefCell<Vec<gpui::Bounds<gpui::Pixels>>>>,
    pub board: std::rc::Rc<std::cell::RefCell<Vec<gpui::Bounds<gpui::Pixels>>>>,
    pub painted: std::rc::Rc<std::cell::Cell<bool>>,
    started: Instant,
}
impl Fixture {
    pub fn new() -> anyhow::Result<Self> {
        let test = Self {
            dir: tempfile::tempdir()?,
            stage: 0,
            comparison: Default::default(),
            board: Default::default(),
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
            0 if ready && s.complete && std::env::var_os("DUKCUT_DELETE_TEST").is_some() => {
                s.seek(6.);
                s.reload(false).unwrap();
                self.started = Instant::now();
                self.stage = 70;
            }
            70 if s.poster.is_some() || ready => {
                eprintln!(
                    "First visual after reload {:?} at {:.2}",
                    self.started.elapsed(),
                    s.pos()
                );
                assert!((s.pos() - 6.).abs() < 0.04);
                self.stage = 71;
            }
            71 if ready && (s.player.as_ref().unwrap().displayed - 6.).abs() < 0.04 => {
                eprintln!(
                    "Playable after reload {:?}, decoded {:.2}",
                    self.started.elapsed(),
                    s.player.as_ref().unwrap().displayed
                );
                self.stage = 17;
            }
            72 if s.annotations.is_empty() => {
                assert!(
                    s.pending_mark.is_none() && super::review::load(&s.path).unwrap().is_empty()
                );
                s.notes_open = true;
                self.stage = 73;
            }
            73 => {
                s.chat.click(950., 73.);
                self.stage = 74;
            }
            74 if s.annotations.len() == 1 => {
                assert_eq!(super::review::load(&s.path).unwrap().len(), 1);
                s.add_mark(super::Note::new(6., [0., 0., 0.1, 0.1]));
                s.citation = Some(1);
                s.toggle_resolved(0);
                s.hide_resolved = false;
                self.stage = 75;
            }
            75 => {
                s.chat.click(1140., 116.);
                self.stage = 76;
            }
            76 if s.annotations.len() == 1 => {
                assert_eq!(s.annotations[0].number, 2);
                assert_eq!(s.citation, Some(0));
                assert_eq!(super::review::load(&s.path).unwrap()[0].number, 2);
                s.delete_mark(0);
                assert_eq!(s.citation, None);
                assert_eq!(s.chat.text(), "Haz zoom aquí");
                eprintln!(
                    "Delete stroke, restore, delete resolved note, preserve remaining citation and draft OK"
                );
                cx.quit();
            }
            0 if ready && std::env::var_os("DUKCUT_COMPARE_TEST").is_some() => {
                s.manual_review(
                    serde_json::json!({"op":"set","clip":"intro","fields":{"opacity":0.3}}),
                );
                self.stage = 60;
            }
            60..=62 if self.comparison.borrow().len() >= 6 => {
                use super::comparison::Mode;
                let index = match self.stage {
                    60 => {
                        assert!(matches!(s.viewer.mode, Mode::After));
                        0
                    }
                    61 => {
                        assert!(matches!(s.viewer.mode, Mode::Before));
                        5
                    }
                    _ => {
                        assert_eq!(s.viewer.index, 1);
                        1
                    }
                };
                let point = self.comparison.borrow()[index].center();
                s.chat.click(point.x.into(), point.y.into());
                self.stage += 1;
            }
            63 if matches!(s.viewer.mode, super::comparison::Mode::Split) => {
                s.chat.pointer(417., 260., 0);
                s.chat.pointer(640., 260., 1);
                s.chat.pointer(640., 260., 2);
                self.stage = 64;
            }
            64 if s.viewer.fraction > 0.7 => {
                assert!(s.annotations.is_empty());
                assert!(s.drag.is_none());
                assert_eq!(
                    s.revision,
                    dukcut_core::sha256::hex(&std::fs::read(&s.path).unwrap())
                );
                eprintln!("Before, after, step, draggable split and revision OK");
                cx.quit();
            }
            0 if ready && std::env::var_os("DUKCUT_BOARD_TEST").is_some() => {
                s.chat.set("Borrador");
                s.tx.send(super::Event::Log(r##"{"questions":[{"question":"Tipo","options":["Serif","Mono"],"previews":[{"font":"Georgia","sample":"Shipcode"},{"font":"Menlo","sample":"Shipcode"}]},{"question":"Color","options":["Verde","Azul"],"previews":[{"colors":["#116622","#eeeeee"]},{"colors":["#123388"]}]}]}"##.into())).unwrap();
                self.stage = 50;
            }
            50 if !self.board.borrow().is_empty() => {
                s.chat_scroll.set_offset(Default::default());
                self.stage = 51;
            }
            51..=53 if self.board.borrow().len() >= 9 => {
                let i = match self.stage {
                    51 => 2,
                    52 => 7,
                    _ => 8,
                };
                let item = self.board.borrow()[i];
                let y: f32 = item.center().y.into();
                let x: f32 = item.left().into();
                if self.stage == 52 && s.answers.first() != Some(&Some(0)) {
                    return;
                }
                if self.stage == 53 && s.answers.get(1) != Some(&Some(1)) {
                    return;
                }
                eprintln!(
                    "stage {} item {item:?} offset {:?}",
                    self.stage,
                    s.chat_scroll.offset()
                );
                if self.stage == 52 && s.chat_scroll.offset().y == gpui::px(0.) {
                    s.chat_scroll.scroll_to_bottom();
                    return;
                }
                s.chat.click(x + 45., y);
                self.stage += 1;
            }
            54 if !s.busy && s.messages.len() == 2 => {
                assert_eq!(s.chat.text(), "Borrador");
                assert_eq!(s.messages[1], "You   Tipo — Serif\nColor — Azul");
                eprintln!("Visual questions, combined reply and draft OK");
                self.board.borrow_mut().clear();
                s.tx.send(super::Event::Log(r##"{"images":[{"layers":[{"color":"#ffeebb","path":"M0 0H160V90H0Z"}],"caption":"Concepto"}]}"##.into())).unwrap();
                self.stage = 55;
            }
            55 if !self.board.borrow().is_empty() => {
                let center = self.board.borrow()[0].center();
                s.chat.click(center.x.into(), center.y.into());
                self.stage = 56;
            }
            56 if s.reference.is_some() => {
                s.chat.click(220., 250.);
                self.stage = 57;
            }
            57 if s.reference.is_none() => {
                assert!(s.annotations.is_empty());
                eprintln!("Expanded and closed graphic without marking the video");
                cx.quit();
            }
            0 if ready && std::env::var_os("DUKCUT_QUESTION_TEST").is_some() => {
                s.messages = vec![
                    "Prior message".repeat(140),
                    "You   Hola".into(),
                    "Ready".into(),
                ];
                s.chat_scroll.scroll_to_bottom();
                s.history = s.messages.clone();
                self.stage = 32;
            }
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
            0 if ready
                && (std::env::var_os("DUKCUT_LASER_TEST").is_some()
                    || std::env::var_os("DUKCUT_MODEL_TEST").is_some()) =>
            {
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
                assert!(s.workspace.is_some());
                s.open_file(self.dir.path().join("fresh/videos/main/project.json"))
                    .unwrap();
                self.stage = 13;
            }
            13 if s.chat.focused() => {
                assert_eq!(s.duration, 3.);
                assert!(s.chat.text().is_empty());
                assert!(s.models.changes.is_empty());
                assert_eq!(s.messages, [super::session::WELCOME]);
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
                if std::env::var_os("DUKCUT_DELETE_TEST").is_some() {
                    s.chat.click(x + w * 0.7 + 67., y + h * 0.3 - 25.);
                    self.stage = 72;
                    return;
                }
                s.chat.click(x + w * 0.7, y + h * 0.3 - 25.);
                s.messages.push("You   **Zoom** aquí".into());
                s.messages.push("## Propuesta\n- *Inicio* en `0.57s`\n- Zoom al **115%**\n\n> Vista previa\n\n```text\nV1\n```".into());
                s.history = s.messages.clone();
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
                let point = s.models.controls.borrow()[0].center();
                s.chat.click(point.x.into(), point.y.into());
                self.stage = 28;
            }
            28 if s.models.open => {
                s.chat.click(670., if s.claude { 175. } else { 210. });
                self.stage = 29;
            }
            29 if s.models.rows.borrow().len() > 2 => {
                s.chat.filter_test();
                self.stage = 48;
            }
            48 if s.models.rows.borrow().len() == 1 => {
                assert_eq!(s.chat.text(), "Haz zoom aquí");
                s.chat.click(1020., 175.);
                self.stage = 49;
            }
            49 if s.models.rows.borrow().len() > 2 => {
                eprintln!("Model search and clear OK");
                let row = s.models.rows.borrow()[1];
                s.chat
                    .click(f32::from(row.right()) - 17., row.center().y.into());
                self.stage = 46;
            }
            46 => {
                s.chat.click(665., 250.);
                self.stage = 47;
            }
            47 if s.models.rows.borrow().len() == 1 => {
                let row = s.models.rows.borrow()[0];
                s.chat
                    .click(f32::from(row.left()) + 45., row.center().y.into());
                self.stage = 44;
            }
            44 => {
                s.chat.click(1090., 249.);
                self.stage = 45;
            }
            45 => {
                s.chat.click(1125., 497.);
                self.stage = 30;
            }
            30 if !s.models.open => {
                assert_eq!(s.models.changes.len(), 1);
                assert_eq!(
                    s.models.prefs.effort[s.claude as usize].as_deref(),
                    Some("low")
                );
                assert!(s.models.selected[s.claude as usize].is_some());
                assert!(!s.models.open);
                assert_eq!(s.history, s.messages);
                assert_eq!(s.models.changes[0].0, s.messages.len());
                assert_eq!(s.chat.text(), "Haz zoom aquí");
                assert_eq!(s.citation, Some(0));
                eprintln!("Agent & model clicks OK: {:?}", s.models.changes);
                if std::env::var_os("DUKCUT_MODEL_TEST").is_some() {
                    cx.quit();
                    return;
                }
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
                s.history = s.messages.clone();
                s.busy = true;
                s.notice = None;
                s.show_request(format!("You   {}", "Haz un zoom aquí. ".repeat(14)), false);
                s.history = s.messages.clone();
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
                s.chat.set("Borrador intacto");
                s.tx.send(super::Event::Log(String::new())).unwrap();
                s.tx.send(super::Event::Delta(r#"{"question":"¿Formato?","#.into()))
                    .unwrap();
                s.tx.send(super::Event::Delta(
                    r#""options":["Vertical","Horizontal"]}"#.into(),
                ))
                .unwrap();
                s.tx.send(super::Event::Done).unwrap();
                self.stage = 36;
            }
            36 | 37 if s.chat_scroll.bounds_for_item(4).is_some() => {
                let card = s.chat_scroll.bounds_for_item(3).unwrap();
                let bottom: f32 = (card.bottom() + s.chat_scroll.offset().y).into();
                let left: f32 = card.left().into();
                if self.stage == 36 {
                    eprintln!("card {card:?} bottom {bottom}");
                    s.chat.click(left + 50., bottom - 68.);
                    self.stage = 37;
                } else if s.chat.focused() {
                    s.chat.click(left + 50., bottom - 113.);
                    self.stage = 38;
                }
            }
            38 if s.messages.last().is_some_and(|m| m == "You   Horizontal") => {
                assert_eq!(s.chat.text(), "Borrador intacto");
                assert_eq!(s.history.last().unwrap(), "You   Horizontal");
                eprintln!("Question card OK: streamed options, focus, reply, draft");
                self.stage = 42;
            }
            42 if !s.busy && s.chat_scroll.bounds_for_item(5).is_some() => {
                let card = s.chat_scroll.bounds_for_item(3).unwrap();
                let bottom: f32 = (card.bottom() + s.chat_scroll.offset().y).into();
                let left: f32 = card.left().into();
                s.chat.click(left + 25., bottom - 26.);
                self.stage = 43;
            }
            43 if !s.busy
                && s.history
                    .last()
                    .is_some_and(|m| m == "You   Reaction to message #4: 👍") =>
            {
                assert_eq!(s.chat.text(), "Borrador intacto");
                assert!(s.messages.last().unwrap().contains("¿Formato?"));
                eprintln!("Reaction click OK");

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
    pub videos: std::rc::Rc<std::cell::RefCell<Vec<gpui::Bounds<gpui::Pixels>>>>,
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
            videos: Default::default(),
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
            assert!(s.project_chat());
            s.chat.set("Configura el tono");
            s.send();
            assert!(s.busy);
            s.poll_updates();
            assert!(!s.busy);
            s.review_brief("Tono frío".into());
            s.finish_form(false).unwrap();
            assert!(!root.join(crate::workspace::BRIEF).exists());
            s.chat.set("Borrador del proyecto");
            let response = r#"{"project_brief":"Tono amable"}"#;
            s.tx.send(super::Event::Log(response.into())).unwrap();
            s.tx.send(super::Event::ProjectBrief(
                crate::workspace::proposal(response).unwrap().unwrap(),
            ))
            .unwrap();
            s.tx.send(super::Event::Done).unwrap();
            s.poll_updates();
            assert_eq!(s.project_input.text(), "Tono amable");
            s.project_input.set("Tono cercano");
            s.finish_form(true).unwrap();
            s.begin_form(crate::workspace::Form::Video);
            s.project_input.set("Trailer");
            s.finish_form(true).unwrap();
            assert!(s.path.ends_with("videos/Trailer/project.json"));
            s.chat.set("Trailer draft");
            s.show_project(&root).unwrap();
            s.open_file(root.join("videos/main/project.json")).unwrap();
            assert!(s.chat.text().is_empty());
            s.show_project(&root).unwrap();
            s.open_file(root.join("videos/Trailer/project.json"))
                .unwrap();
            assert_eq!(s.chat.text(), "Trailer draft");
            s.show_project(&root).unwrap();
            s.open_file(root.join("videos/main/project.json")).unwrap();
            assert!(
                crate::session::Session::read(&s.path)
                    .unwrap()
                    .prompt()
                    .contains("Tono cercano")
            );
            s.chat.set("Borrador privado 🎬");
            s.select_agent(true, Some("test-model".into()));
            s.react(0, "👍");
            assert_eq!(s.chat.text(), "Borrador privado 🎬");
            assert_eq!(
                s.history.last().unwrap(),
                "You   Reaction to message #1: 👍"
            );
            s.chat.set("Último borrador 🎬");
            eprintln!("Created and recorded {}", s.path.display());
            cx.quit();
        } else if !self.clicked {
            assert!(s.welcome && !s.recents.empty());
            if let Some(row) = self.rows.borrow().first() {
                let p = row.center();
                s.chat.click(p.x.into(), p.y.into());
                self.clicked = true;
            }
        } else if s.workspace.is_some() {
            assert_eq!(s.chat.text(), "Borrador del proyecto");
            assert!(
                s.history
                    .iter()
                    .any(|msg| msg.contains("Configura el tono"))
            );
            assert!(!s.history.iter().any(|msg| msg.contains("Trailer draft")));
            if self.videos.borrow().len() == 2 {
                let p = self.videos.borrow()[1].center();
                self.videos.borrow_mut().clear();
                s.chat.click(p.x.into(), p.y.into());
            }
        } else if !s.welcome && s.player.as_ref().is_some_and(|p| p.frame.is_some()) {
            assert_eq!(s.path, root.join("videos/main/project.json"));
            assert_eq!(s.name, "Studio demo");
            assert_eq!(s.duration, 3.);
            assert_eq!(s.chat.text(), "Último borrador 🎬");
            assert_eq!(s.models.label(true), "test-model");
            assert!(s.claude);
            assert_eq!(s.models.changes.len(), 1);
            assert!(s.messages[1].ends_with("👍"));
            assert_eq!(s.history[1], "You   Reaction to message #1: 👍");
            eprintln!("Restored chat, reaction, model and draft");
            eprintln!(
                "Reopened from Recent Projects by click and displayed a frame: {}",
                s.path.display()
            );
            cx.quit();
        }
    }
}
