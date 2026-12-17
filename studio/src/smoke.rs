//! Opt-in GUI regression run. The fixture owns the only project this test can edit.
use super::Studio;
use gpui::Context;
use std::time::Instant;
pub struct Fixture {
    dir: tempfile::TempDir,
    stage: u8,
    started: Instant,
}
impl Fixture {
    pub fn new() -> anyhow::Result<Self> {
        let test = Self {
            dir: tempfile::tempdir()?,
            stage: 0,
            started: Instant::now(),
        };
        std::fs::write(
            test.path(),
            r##"{"version":1,"output":{"width":640,"height":360,"fps":30},"tracks":[{"id":"V1","kind":"video","clips":[{"id":"intro","shape":{"size":[1,1],"color":"#114499"},"start":0,"duration":4},{"id":"outro","shape":{"size":[1,1],"color":"#00aaaa"},"start":4,"duration":4}]},{"id":"V2","kind":"video","clips":[]}]}"##,
        )?;
        Ok(test)
    }
    pub fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("sample.json")
    }
    pub fn tick(&mut self, s: &mut Studio, cx: &mut Context<Studio>) {
        assert_eq!(
            s.path.parent().unwrap(),
            self.dir.path().canonicalize().unwrap()
        );
        use super::files::Action;
        if self.started.elapsed().as_secs() > 30 {
            eprintln!("Review failed at stage {}: {:?}", self.stage, s.messages);
            std::process::exit(1);
        }
        let ready = s.player.as_ref().is_some_and(|p| p.frame.is_some()) && !s.busy;
        match self.stage {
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
                s.draft = "Trim last second".into();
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
                s.picked(Action::New, vec![self.dir.path().join("fresh.json")], None)
                    .unwrap();
                self.stage = 13;
            }
            13 => {
                assert_eq!(s.duration, 0.);
                let file = self.dir.path().join("incident-report.md");
                std::fs::write(&file, "# A document, not media").unwrap();
                s.picked(Action::Import, vec![file], None).unwrap();
                assert!(s.notice.as_ref().unwrap().is_progress());
                self.stage = 20;
            }
            20 if !s.busy => {
                assert!(s.notice.as_ref().unwrap().is_import_error());
                assert!(s.messages.is_empty() && s.history.is_empty() && s.proposal.is_none());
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
                let ops = r#"[{"op":"punch_in","track":"V1","range":[0.5666666666666667,1.5666666666666667],"scale":1.15,"ramp":0.2}]"#;
                let mut p = super::review::validate(
                    &s.path,
                    s.revision.clone(),
                    ops.into(),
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
                eprintln!(
                    "Studio OK: edits, export, new, import, library thumbnail, reopen, notes"
                );
                cx.quit();
            }
            _ => {}
        }
    }
}
