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
            r##"{"version":1,"output":{"width":640,"height":360,"fps":30},"tracks":[{"id":"V1","kind":"video","clips":[{"id":"intro","shape":{"size":[1,1],"color":"#114499"},"start":0,"duration":4},{"id":"outro","shape":{"size":[1,1],"color":"#00aaaa"},"start":4,"duration":4}]}]}"##,
        )?;
        Ok(test)
    }
    pub fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("sample.json")
    }
    pub fn tick(&mut self, s: &mut Studio, cx: &mut Context<Studio>) {
        assert_eq!(s.path, self.path().canonicalize().unwrap());
        if self.started.elapsed().as_secs() > 30 {
            eprintln!("Review failed at stage {}: {:?}", self.stage, s.messages);
            std::process::exit(1);
        }
        let ready = s.player.as_ref().is_some_and(|p| p.frame.is_some()) && !s.busy;
        match self.stage {
            0 if ready => {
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
                let p = super::review::validate(
                    &s.path,
                    s.revision.clone(),
                    r#"[{"op":"trim","clip":"outro","tail":1}]"#.into(),
                    self.dir.path().join("comparison.png"),
                )
                .unwrap();
                s.tx.send(super::Event::Review(p)).unwrap();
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
                eprintln!(
                    "Review OK: note, comparison, apply, undo, redo. {:?}",
                    s.messages
                );
                cx.quit();
            }
            _ => {}
        }
    }
}
