#![allow(unexpected_cfgs)]
mod files;
mod jobs;
mod live;
mod manual;
mod notice;
use notice::Notice;
mod review;
#[cfg(feature = "review-smoke")]
mod smoke;
mod theme;
use review::{Note, Proposal};
mod player;
use dukcut_core::Project;
use gpui::{prelude::*, *};
use jobs::Event;
use player::Player;
use serde_json::json;
use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, Sender, channel},
    time::Instant,
};

fn rect(x: f32, y: f32, w: f32, h: f32) -> Div {
    div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(w.max(0.)))
        .h(px(h.max(0.)))
        .overflow_hidden()
}
#[derive(Clone, Copy)]
struct Layout {
    width: f32,
    height: f32,
    split: f32,
    top: f32,
    video: [f32; 4],
}
impl Layout {
    fn new(w: f32, h: f32, side: f32, bottom: f32, aspect: f32) -> Self {
        let split = (w - side).clamp(w * 0.3, w * 0.8);
        let top = (h - bottom).clamp(h * 0.35, h * 0.85);
        let vh = (top - 96.).max(1.).min(split / aspect);
        let vw = vh * aspect;
        Self {
            width: w,
            height: h,
            split,
            top,
            video: [(split - vw) / 2., 42. + (top - 96. - vh) / 2., vw, vh],
        }
    }
    fn normalized(self, x: f32, y: f32) -> [f32; 2] {
        let [l, t, w, h] = self.video;
        [((x - l) / w).clamp(0., 1.), ((y - t) / h).clamp(0., 1.)]
    }
}
#[derive(Clone, Copy)]
enum Drag {
    Side,
    Bottom,
    Seek,
    Clip(manual::Gesture),
    Range(f64),
    Box([f32; 2]),
}
type Card = (String, Option<PathBuf>);
struct Studio {
    audition: Option<(Player, f64)>,
    notice: Option<Notice>,
    theme: theme::Palette,
    mode: theme::Mode,
    hover_time: Option<f64>,
    cinema: bool,
    direct: bool,
    loading: Instant,
    partial: Option<f64>,
    cards: std::collections::HashMap<String, Card>,
    catalog: Option<Receiver<(String, Card)>>,
    welcome: bool,
    library: bool,
    exported: Option<PathBuf>,
    manual: manual::Manual,
    project: Project,
    name: String,
    duration: f64,
    focus: FocusHandle,
    _cache: tempfile::TempDir,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    player: Option<Player>,
    images: Vec<PathBuf>,
    peaks: Vec<f32>,
    side: f32,
    bottom: f32,
    drag: Option<Drag>,
    zoom: f64,
    offset: f64,
    annotations: Vec<Note>,
    path: PathBuf,
    revision: String,
    proposal: Option<Proposal>,
    note: Option<usize>,
    preview_rx: Receiver<Event>,
    preview_dir: std::sync::Arc<tempfile::TempDir>,
    resume: f64,
    notes_open: bool,
    compare: bool,
    serial: u64,
    draft: String,
    messages: Vec<String>,
    history: Vec<String>,
    typing: bool,
    busy: bool,
    claude: bool,
    stats: String,
    pending: Option<Instant>,
    latency: String,
    status: String,
    smoke: Option<Instant>,
    #[cfg(feature = "review-smoke")]
    fixture: Option<smoke::Fixture>,
    frames: usize,
}
impl Studio {
    fn pos(&self) -> f64 {
        if let Some((p, start)) = &self.audition {
            return start + p.position;
        }
        self.player.as_ref().map_or(0., |p| p.position)
    }
    fn seek(&mut self, t: f64) {
        self.audition = None;
        self.manual.stop_at = None;
        self.compare = false;
        if let Some(end) = self.partial
            && t >= end
        {
            self.resume = t;
            if let Some(p) = &mut self.player {
                p.play(false)
            }
            return;
        }
        self.resume = 0.;
        if let Some(p) = &mut self.player {
            p.seek(t.clamp(
                0.,
                (self.duration - 1. / self.project.output.fps.as_f64()).max(0.),
            ));
            self.pending = Some(Instant::now());
        }
    }
    fn play_proposal(&mut self) {
        if let Some((path, start)) = self.proposal.as_ref().and_then(|p| p.movie.as_ref()) {
            self.compare = false;
            self.library = false;
            self.manual.stop_at = None;
            if let Some(p) = &mut self.player {
                p.play(false)
            }
            let mut player = Player::new(path);
            player.play(true);
            self.audition = Some((player, *start));
        }
    }
    fn toggle(&mut self) {
        if let Some((p, _)) = &mut self.audition {
            p.play(!p.playing);
            return;
        }
        self.manual.stop_at = None;
        self.compare = false;
        if self.pos() >= self.duration - 0.001 {
            self.seek(0.)
        }
        if let Some(p) = &mut self.player {
            p.play(!p.playing)
        }
    }
    fn zoom(&mut self, factor: f64) {
        (self.zoom, self.offset) =
            zoom_at(self.duration, self.pos(), self.offset, self.zoom, factor);
    }
    fn move_pointer(&mut self, l: Layout, x: f32, y: f32) {
        match self.drag {
            Some(Drag::Clip(_) | Drag::Range(_)) => self.update_manual(l, x, y),
            Some(Drag::Side) => self.side = l.width - x,
            Some(Drag::Bottom) => self.bottom = l.height - y,
            Some(Drag::Seek) => self
                .seek(self.offset + self.duration / self.zoom * (x / l.split).clamp(0., 1.) as f64),
            Some(Drag::Box([a, b])) => {
                let [c, d] = l.normalized(x, y);
                if let Some(v) = self.annotations.last_mut() {
                    v.rect = [a.min(c), b.min(d), a.max(c), b.max(d)];
                }
            }
            None => {}
        }
    }
    fn send(&mut self) {
        if let Some(i) = self.note.take() {
            self.annotations[i].text = std::mem::take(&mut self.draft);
            self.persist();
            self.typing = false;
            return;
        }
        if self.duration == 0.
            || self.busy
            || self.proposal.is_some()
            || self.draft.trim().is_empty()
        {
            return;
        }
        self.manual.inspect = false;
        self.notes_open = false;
        self.notice = None;
        self.busy = true;
        let clips: Vec<_> = self
            .project
            .tracks
            .iter()
            .flat_map(|track| {
                track
                    .clips
                    .iter()
                    .map(|c| json!([track.id, c.id, c.start, c.duration]))
            })
            .collect();
        let question = std::mem::take(&mut self.draft);
        let prompt = format!(
            "{}\n{}\nRequest: {}",
            review::INSTRUCTIONS,
            json!({"selected_clip":self.manual.selected.map(|(r,i)|&self.project.tracks[r].clips[i].id),"range":self.manual.range,"playhead":self.pos(),"clips_track_id_start_duration":clips,"annotations":self.annotations,"history":self.history}),
            question
        );
        self.history.push(format!("You   {question}"));
        self.messages.push(format!("You   {question}"));
        let tx = self.tx.clone();
        let claude = self.claude;
        let path = self.path.clone();
        let revision = self.revision.clone();
        self.serial += 1;
        let image = self
            ._cache
            .path()
            .join(format!("review-{}.png", self.serial));
        std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<()> {
                let answer = jobs::agent(claude, prompt, &tx)?;
                if let Some((summary, ops)) = review::parse(&answer)? {
                    tx.send(Event::Notice(Notice::progress("Validating edits…")))?;
                    let movie = image.with_extension("mp4");
                    let mut p = review::validate(&path, revision, ops, image)?;
                    p.summary = Some(summary);
                    match review::zoom_preview(&path, &p, movie) {
                        Ok(m) => p.movie = m,
                        Err(e) => tx.send(Event::Notice(Notice::error(
                            "Zoom preview failed",
                            e.to_string(),
                        )))?,
                    }
                    tx.send(Event::Review(p))?;
                }
                Ok(())
            })();
            if let Err(e) = result {
                let _ = tx.send(Event::Notice(Notice::error(
                    "Agent request failed",
                    format!("{e:#}"),
                )));
            }
            let _ = tx.send(Event::Done);
        });
    }
    fn persist(&mut self) {
        if let Err(e) = review::save(&self.path, &self.annotations) {
            self.manual.inspect = false;
            self.notes_open = false;
            self.notice = Some(Notice::error("Couldn’t save notes", e.to_string()))
        }
    }
    fn finish_drag(&mut self) {
        let drag = self.drag.take();
        if let Some(Drag::Clip(g)) = drag {
            self.drop_clip(g)
        }
        if matches!(drag, Some(Drag::Range(_))) && self.manual.range.is_some_and(|[a, b]| a >= b) {
            self.manual.range = None;
        }
        if matches!(drag, Some(Drag::Box(_))) {
            self.notes_open = true;
            self.persist();
        }
    }
    fn blur(&mut self) {
        if self.note.is_some() {
            self.send()
        }
        self.typing = false;
    }
    fn edit_note(&mut self, i: usize) {
        self.blur();
        self.notes_open = true;
        self.seek(self.annotations[i].time);
        self.note = Some(i);
        self.typing = true;
        self.draft = self.annotations[i].text.clone();
    }
    fn change(&mut self, action: &'static str) {
        if self.busy {
            return;
        }
        if (action == "apply") != self.proposal.is_some() {
            return;
        }
        self.blur();
        self.manual.inspect = false;
        self.notes_open = false;
        let path = self.path.clone();
        let revision = self.revision.clone();
        if let Some((_, start)) = self.proposal.as_ref().and_then(|p| p.movie.clone()) {
            self.seek(start)
        }
        let proposal = self.proposal.take();
        self.compare = false;
        self.notice = None;
        self.busy = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<()> {
                if let Some(p) = proposal {
                    review::apply(&path, &p)?;
                } else if action != "reload" {
                    anyhow::ensure!(
                        dukcut_core::sha256::hex(&std::fs::read(&path)?) == revision,
                        "Project changed. Reload first."
                    );
                    let report = review::run(review::cli().arg(action).arg(&path))?;
                    anyhow::ensure!(report["moved"] == true, "Nothing to {action}");
                }
                tx.send(Event::Reload)?;
                Ok(())
            })();
            if let Err(e) = result {
                let _ = tx.send(Event::Notice(Notice::error(
                    "Project update failed",
                    format!("{action}: {e:#}"),
                )));
            }
            let _ = tx.send(Event::Done);
        });
    }
    fn reload(&mut self) -> anyhow::Result<()> {
        let text = std::fs::read_to_string(&self.path)?;
        let project = Project::parse(&text)?;
        let duration = duration_of(&project)?;
        let dir = std::sync::Arc::new(tempfile::tempdir()?);
        self.resume = self
            .pos()
            .min((duration - 1. / project.output.fps.as_f64()).max(0.));
        self.player = None;
        self.cinema = false;
        self.hover_time = None;
        self.direct = false;
        self.partial = None;
        self.loading = Instant::now();
        self.images.clear();
        self.peaks.clear();
        self.pending = None;
        self.duration = duration;
        self.offset = 0.;
        self.zoom = 1.;
        self.manual = Default::default();
        self.drag = None;
        self.project = project;
        self.revision = dukcut_core::sha256::hex(text.as_bytes());
        self.status = "Updating preview…".into();
        self.preview_rx = start_preview(self.path.clone(), dir.clone(), duration, true);
        self.catalog = None;
        self.cards.clear();
        self.library = false;
        self.preview_dir = dir;
        Ok(())
    }
    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.modifiers.platform && k.key == "q" {
            cx.quit();
            return;
        }
        if k.modifiers.platform {
            use files::Action;
            let action = match k.key.as_str() {
                "n" => Some(Action::New),
                "o" => Some(Action::Open),
                "i" => Some(Action::Import),
                "e" => Some(Action::Export),
                _ => None,
            };
            if let Some(action) = action {
                self.choose(action, cx);
                return;
            }
        }
        if self.welcome {
            return;
        }
        if self.library && k.key == "escape" {
            self.library = false;
            cx.notify();
            return;
        }
        if self.typing {
            match k.key.as_str() {
                "escape" => {
                    self.typing = false;
                    if self.note.take().is_some() {
                        self.draft.clear()
                    }
                }
                "enter" => self.send(),
                "backspace" => {
                    self.draft.pop();
                }
                "v" if k.modifiers.platform => {
                    if let Some(s) = cx.read_from_clipboard().and_then(|v| v.text()) {
                        self.draft.push_str(&s)
                    }
                }
                "space" => self.draft.push(' '),
                _ => {
                    if let Some(s) = &k.key_char {
                        self.draft.push_str(s)
                    }
                }
            }
        } else {
            match k.key.as_str() {
                "f" if self.player.is_some() => {
                    self.cinema = !self.cinema;
                    self.library = false;
                    self.compare = false;
                }
                "escape" if self.cinema => self.cinema = false,
                "home" => self.seek(0.),
                "end" => self.seek(self.duration),
                "m" if self.player.is_some() => {
                    self.cinema = false;
                    self.annotations
                        .push(Note::new(self.pos(), [0., 0., 1., 1.]));
                    self.persist();
                    self.edit_note(self.annotations.len() - 1);
                }
                "space" => self.toggle(),
                "left" => self.seek(self.pos() - 1. / self.project.output.fps.as_f64()),
                "right" => self.seek(self.pos() + 1. / self.project.output.fps.as_f64()),
                "=" | "+" => self.zoom(2.),
                "-" => self.zoom(0.5),
                "backspace" => {
                    self.annotations.pop();
                    self.persist();
                }
                "enter" => self.typing = true,
                _ => {}
            }
        }
        cx.notify()
    }
    fn fallback(&mut self) {
        self.direct = false;
        self.resume = self.pos().max(self.resume);
        self.player = None;
        self.status = "Preparing compatible preview…".into();
        self.preview_rx = start_preview(
            self.path.clone(),
            self.preview_dir.clone(),
            self.duration,
            false,
        );
    }
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.notice.as_ref().is_some_and(Notice::expired) {
            self.notice = None;
        }
        if let Some(rx) = &self.catalog {
            self.cards.extend(rx.try_iter());
        }
        while let Ok(e) = self.rx.try_recv().or_else(|_| self.preview_rx.try_recv()) {
            match e {
                Event::Exported(path) => {
                    self.notice = Some(Notice::success(
                        "Export complete",
                        path.file_name().unwrap_or_default().to_string_lossy(),
                    ));
                    self.exported = Some(path);
                }
                Event::Review(p) => {
                    self.library = false;
                    self.compare = p.image.is_some();
                    self.cinema = false;
                    self.proposal = Some(p);
                    self.play_proposal();
                    self.manual.inspect = false;
                    self.notes_open = false;
                    if let Some(player) = &mut self.player {
                        player.play(false)
                    }
                }
                Event::Reload => {
                    if let Err(e) = self.reload() {
                        self.notice = Some(Notice::error("Couldn’t reload project", e.to_string()))
                    }
                }
                Event::Notice(n) => self.notice = Some(n),
                Event::Direct(cuts) => {
                    self.direct = true;
                    self.loading = Instant::now();
                    self.player = Player::direct(&cuts);
                    if self.player.is_none() {
                        self.fallback()
                    } else {
                        self.status = "Opening sources…".into();
                        if self.resume > 0. {
                            self.seek(self.resume);
                            self.resume = 0.;
                        }
                    }
                }
                Event::First(path, end) => {
                    if self.resume < end {
                        self.partial = Some(end);
                        self.player = Some(Player::new(&path));
                        if self.resume > 0. {
                            self.seek(self.resume);
                            self.resume = 0.;
                        }
                    }
                }
                Event::Ready(path) => {
                    let playing = self.player.as_ref().is_some_and(|p| p.playing);
                    if self.partial.take().is_some() && self.resume == 0. {
                        self.resume = self.player.as_ref().map_or(0., |p| p.position);
                    }
                    self.player = Some(Player::new(&path));
                    self.status = "Loading video…".into();
                    if self.resume > 0. && self.audition.is_none() {
                        self.seek(self.resume);
                        self.resume = 0.;
                    }
                    if playing {
                        self.toggle();
                    }
                }
                Event::Strip(images, peaks) => {
                    if !images.is_empty() {
                        self.images = images
                    }
                    if !peaks.is_empty() {
                        self.peaks = peaks
                    }
                }
                Event::Log(s) => {
                    self.history.push(s.clone());
                    self.messages.push(s)
                }
                Event::Delta(s) => {
                    if let Some(msg) = self.history.last_mut() {
                        msg.push_str(&s);
                    }
                    if let Some(last) = self.messages.last_mut() {
                        last.push_str(&s)
                    }
                }
                Event::PreviewError(s) => {
                    if self.player.is_none() {
                        self.status = "Preview failed · see details in panel".into();
                    }
                    self.notice = Some(Notice::error("Preview unavailable", s));
                }
                Event::Done => {
                    self.busy = false;
                    if self.notice.as_ref().is_some_and(Notice::is_progress) {
                        self.notice = None;
                    }
                }
                Event::Stats(s) => self.stats = s,
            }
        }
        if let Some(p) = &mut self.player {
            match p.poll() {
                Ok(true) => {
                    self.frames += 1;
                    self.status.clear();
                    if (p.displayed - p.position).abs() <= 1. / self.project.output.fps.as_f64()
                        && let Some(at) = self.pending.take()
                    {
                        if self.smoke.is_some() {
                            eprintln!("target={} decoded={}", p.position, p.displayed);
                        }
                        self.latency = format!("Seek {} ms", at.elapsed().as_millis());
                    }
                }
                Err(_) if self.direct => self.fallback(),
                Ok(false)
                    if self.direct && p.frame.is_none() && self.loading.elapsed().as_secs() > 5 =>
                {
                    self.fallback()
                }
                Err(e) => self.status = e.into(),
                _ => {}
            }
        }
        if let Some((player, _)) = &mut self.audition
            && let Err(e) = player.poll()
        {
            self.audition = None;
            self.notice = Some(Notice::error("Preview unavailable", e.into()));
        }
        if let Some(end) = self.manual.stop_at
            && self.pos() >= end
        {
            self.seek((end - 1. / self.project.output.fps.as_f64()).max(0.));
        }
        if self.drag.is_none()
            && (self.pos() < self.offset || self.pos() > self.offset + self.duration / self.zoom)
        {
            self.offset = self.pos().min(self.duration - self.duration / self.zoom);
        }
        #[cfg(feature = "review-smoke")]
        if let Some(mut f) = self.fixture.take() {
            f.tick(self, cx);
            self.fixture = Some(f);
        }
        if let Some(start) = self.smoke {
            if self.partial.is_none()
                && self.frames == 1
                && self.pending.is_none()
                && self.latency.is_empty()
            {
                self.seek(self.duration / 2.);
                self.zoom(2.);
                if std::env::var_os("DUKCUT_SMOKE_AGENT").is_some() {
                    self.notice = None;
                    self.busy = true;
                    let tx = self.tx.clone();
                    let claude = self.claude;
                    std::thread::spawn(move || {
                        if let Err(e) =
                            jobs::agent(claude, "No tools. Reply only READY.".into(), &tx)
                        {
                            let _ = tx.send(Event::Log(e.to_string()));
                        }
                        let _ = tx.send(Event::Done);
                    });
                }
            }
            if !self.latency.is_empty()
                && self.player.as_ref().is_some_and(|p| !p.playing)
                && self.frames >= 2
                && self.frames < 4
            {
                self.toggle()
            }
            if start.elapsed().as_secs() > 30
                || (self.frames > 30
                    && !self.busy
                    && !self.peaks.is_empty()
                    && !self.stats.is_empty())
            {
                eprintln!(
                    "direct={} frames={} position={} thumbs={} peaks={} {} {} {} {:?}",
                    self.direct,
                    self.frames,
                    self.pos(),
                    self.images.len(),
                    self.peaks.len(),
                    self.latency,
                    self.stats,
                    self.status,
                    self.messages
                );
                cx.quit();
            }
        }
    }
}
impl Studio {
    fn timeline(&self, l: Layout) -> Div {
        let t = self.theme;
        let w = l.split;
        if self.duration == 0. {
            return rect(0., l.top, w, l.height - l.top)
                .bg(rgb(t.panel))
                .flex()
                .justify_center()
                .items_center()
                .text_color(rgb(t.muted))
                .child("TIMELINE    /    Import media to begin");
        }
        let scale = (self.zoom / self.duration) as f32 * w;
        let x = |t: f64| (t - self.offset) as f32 * scale;
        let mut bar = rect(0., l.top, w, l.height - l.top)
            .bg(rgb(t.panel))
            .cursor_pointer();
        let divisions = (w / 110.).floor().max(2.) as usize;
        for i in 0..divisions * 5 {
            let at = w * i as f32 / (divisions * 5) as f32;
            let major = i % 5 == 0;
            bar = bar.child(
                rect(
                    at,
                    if major { 12. } else { 22. },
                    1.,
                    if major { 16. } else { 6. },
                )
                .bg(rgb(if major { t.muted } else { t.line })),
            );
            if major {
                let tick =
                    self.offset + self.duration / self.zoom * i as f64 / (divisions * 5) as f64;
                bar = bar.child(
                    rect(at + 5., 3., 102., 20.)
                        .text_xs()
                        .text_color(rgb(t.muted))
                        .child(format!(
                            "{:02}:{:05.2}",
                            (tick / 60.).floor() as u64,
                            tick % 60.
                        )),
                );
            }
        }
        bar = bar
            .child(rect(0., 80., w, 40.).bg(rgb(t.bg)))
            .child(rect(0., 100., w, 1.).bg(rgb(t.line)));
        let span = w * self.zoom as f32 / self.images.len().max(1) as f32;
        for (i, path) in self.images.iter().enumerate() {
            let left = x(0.) + i as f32 * span;
            if left < w && left + span > 0. {
                bar = bar.child(
                    rect(left, 30., span, 48.)
                        .child(img(path.clone()).size_full().object_fit(ObjectFit::Cover)),
                );
            }
        }
        let n = (w / 4.).max(1.) as usize;
        if !self.peaks.is_empty() {
            for i in 0..n {
                let index = |j: usize| {
                    ((self.offset / self.duration + j as f64 / (n as f64 * self.zoom))
                        * self.peaks.len() as f64) as usize
                };
                let a = index(i).min(self.peaks.len() - 1);
                let b = index(i + 1).clamp(a + 1, self.peaks.len());
                let h = self.peaks[a..b].iter().copied().fold(0., f32::max).sqrt() * 36.;
                bar =
                    bar.child(rect(i as f32 * 4., 100. - h / 2., 2., h.max(1.)).bg(rgb(t.accent)));
            }
        }
        let row = manual::row_height(l, self.project.tracks.len());
        for (i, track) in self.project.tracks.iter().enumerate() {
            let lane = 122. + row * i as f32;
            bar = bar.child(
                rect(0., lane, w, row - 2.)
                    .bg(rgb(t.raised))
                    .pl_2()
                    .text_xs()
                    .text_color(rgb(t.muted))
                    .child(if track.clips.is_empty() {
                        track.id.clone()
                    } else {
                        String::new()
                    }),
            );
            for (j, c) in track.clips.iter().enumerate() {
                let a = x(c.start).max(0.);
                let b = x(c.start + c.duration).min(w);
                if b > a {
                    bar = bar.child(
                        rect(a, 122. + row * i as f32, b - a - 1., row - 2.)
                            .bg(rgb(if self.manual.selected == Some((i, j)) {
                                t.accent
                            } else {
                                if matches!(track.kind, dukcut_core::TrackKind::Audio) {
                                    t.audio
                                } else {
                                    t.track
                                }
                            }))
                            .flex()
                            .items_center()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(if self.manual.selected == Some((i, j)) {
                                t.bg
                            } else {
                                t.fg
                            }))
                            .border_x_2()
                            .border_color(rgb(t.accent))
                            .rounded_sm()
                            .pl_2()
                            .child(format!("{}   ·   {}", track.id, c.id))
                            .when(b - a > 180., |d| {
                                d.child(div().flex_1())
                                    .child(div().pr_2().child(format!("{:.2} s", c.duration)))
                            }),
                    );
                }
            }
        }
        if let Some([a, b]) = self.manual.range {
            bar = bar.child(
                rect(x(a), 0., x(b) - x(a), l.height - l.top)
                    .bg(rgba((t.accent << 8) | 0x36))
                    .border_x_2()
                    .border_color(rgb(t.accent)),
            );
        }
        if let Some((r, start, len)) = self.ghost() {
            bar = bar.child(
                rect(
                    x(start),
                    122. + row * r as f32,
                    len as f32 * scale,
                    row - 2.,
                )
                .bg(rgba((t.tint << 8) | 0xee))
                .border_1()
                .border_color(rgb(t.accent))
                .child(format!("  {start:.3} → {:.3}", start + len)),
            );
        }
        for (i, note) in self.annotations.iter().enumerate() {
            bar = bar.child(
                rect(x(note.time), 12., 20., 18.)
                    .bg(rgb(t.accent))
                    .text_color(rgb(t.bg))
                    .child(format!(" {}", i + 1)),
            );
        }
        if let Some(tip) = self.hover_time
            && self.drag.is_none()
        {
            let at = x(tip);
            bar = bar
                .child(rect(at, 0., 1., l.height - l.top).bg(rgba((t.fg << 8) | 0x66)))
                .child(
                    rect((at + 5.).min(w - 82.), 2., 78., 23.)
                        .rounded_md()
                        .bg(rgb(t.raised))
                        .text_center()
                        .child(format!("{tip:.3}s")),
                );
        }
        let head = x(self.pos()).clamp(0., w.max(2.) - 2.);
        bar.child(rect(head, 0., 2., l.height - l.top).bg(rgb(t.alert)))
            .child(
                rect(head - 5., 0., 12., 10.)
                    .rounded_b_md()
                    .bg(rgb(t.alert)),
            )
    }
}
impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.tick(cx);
        self.theme = self.mode.resolve(window.appearance());
        let t = self.theme;
        if self
            .audition
            .as_ref()
            .map(|(p, _)| p)
            .or(self.player.as_ref())
            .is_some_and(|p| p.playing)
            || self.pending.is_some_and(|t| t.elapsed().as_secs() < 1)
        {
            window.request_animation_frame();
        }
        let s = window.viewport_size();
        let l = Layout::new(
            s.width.into(),
            s.height.into(),
            self.side,
            self.bottom,
            self.project.output.width as f32 / self.project.output.height as f32,
        );
        if self.welcome {
            return div()
                .size_full()
                .relative()
                .bg(rgb(t.panel))
                .text_sm()
                .text_color(rgb(t.fg))
                .track_focus(&self.focus)
                .on_key_down(cx.listener(Self::key))
                .child(self.toolbar(l, cx))
                .child(self.media_view(l, cx));
        }
        if self.cinema
            && let Some(frame) = self
                .audition
                .as_ref()
                .map(|(p, _)| p)
                .or(self.player.as_ref())
                .and_then(|p| p.frame.clone())
        {
            return div()
                .relative()
                .size_full()
                .bg(rgb(0x000000))
                .track_focus(&self.focus)
                .on_key_down(cx.listener(Self::key))
                .child(surface(frame).size_full())
                .child(
                    rect(16., 16., 196., 32.)
                        .rounded_md()
                        .bg(rgba(0x09090bdd))
                        .text_color(rgb(t.accent))
                        .text_center()
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|s, _, _, _| s.cinema = false),
                        )
                        .child("Esc   ·   Back to editor"),
                )
                .child(
                    rect(16., l.height - 46., 200., 32.)
                        .rounded_md()
                        .bg(rgba(0x09090bdd))
                        .text_color(rgb(0xffffff))
                        .text_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, cx.listener(|s, _, _, _| s.toggle()))
                        .child(format!(
                            "{}    {:.3} / {:.3}",
                            if self.player.as_ref().unwrap().playing {
                                "Ⅱ"
                            } else {
                                "▶"
                            },
                            self.pos(),
                            self.duration
                        )),
                );
        }
        let [x, y, w, h] = l.video;
        let mut screen = rect(x, y, w, h)
            .bg(rgb(theme::DARK.bg))
            .text_color(rgb(theme::DARK.fg))
            .child(self.status.clone());
        if let Some(frame) = self
            .audition
            .as_ref()
            .map(|(p, _)| p)
            .or(self.player.as_ref())
            .and_then(|p| p.frame.clone())
        {
            screen = screen.child(surface(frame).size_full());
        }
        for (i, note) in self.annotations.iter().enumerate() {
            if note.resolved || (note.time - self.pos()).abs() > 0.15 {
                continue;
            }
            let coord = |j: usize| note.rect[j];
            screen = screen.child(
                rect(
                    coord(0) * w,
                    coord(1) * h,
                    ((coord(2) - coord(0)) * w).max(6.),
                    ((coord(3) - coord(1)) * h).max(6.),
                )
                .border_2()
                .border_color(rgb(t.accent))
                .text_color(rgb(t.accent))
                .child(format!(" {}", i + 1)),
            );
        }
        let side = l.width - l.split - 6.;
        if self.compare
            && let Some(path) = self.proposal.as_ref().and_then(|p| p.image.as_ref())
        {
            screen = rect(0., 42., l.split, l.top - 94.)
                .bg(rgb(theme::DARK.bg))
                .text_color(rgb(theme::DARK.fg))
                .child(img(path.clone()).size_full().object_fit(ObjectFit::Contain))
                .child(
                    rect(10., 4., 260., 24.)
                        .text_color(rgb(t.accent))
                        .child("BEFORE    /    AFTER"),
                );
        }
        let button = |label: &str| t.control(label);
        let mut log = div()
            .id(if self.manual.inspect && !self.notes_open {
                "inspector"
            } else if self.notes_open {
                "notes"
            } else if self.proposal.is_some() {
                "review"
            } else {
                "log"
            })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if self.manual.inspect && !self.notes_open {
            log = log.child(self.inspector(cx));
        } else if self.notes_open {
            if self.annotations.is_empty() {
                log = log.child("Press M or draw on the video to add a note.")
            }
            for (i, n) in self.annotations.iter().enumerate() {
                let label = format!(
                    "{}    {:.3}s   {}",
                    i + 1,
                    n.time,
                    if n.resolved { "✓" } else { "" }
                );
                log = log.child(
                    div()
                        .mb_3()
                        .p_2()
                        .rounded_md()
                        .bg(rgb(t.raised))
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .child(button(&label).text_color(rgb(t.accent)).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, _| this.edit_note(i)),
                                ))
                                .child(
                                    button(if n.resolved { "Reopen" } else { "Resolve" })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, _| {
                                                this.annotations[i].resolved =
                                                    !this.annotations[i].resolved;
                                                this.persist()
                                            }),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .mt_1()
                                .cursor_text()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, _| this.edit_note(i)),
                                )
                                .child(if n.text.is_empty() {
                                    "Add a comment…".into()
                                } else {
                                    n.text.clone()
                                }),
                        ),
                );
            }
        } else {
            if let Some(p) = &self.proposal {
                log = log.child(
                    div()
                        .bg(rgb(t.tint))
                        .rounded_md()
                        .p_2()
                        .mb_3()
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(t.accent))
                                .child("PROPOSED  ·  NOT SAVED"),
                        )
                        .child(p.summary.clone().unwrap_or_default())
                        .child(review::description(p))
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(t.muted))
                                .child(p.diff.lines().last().unwrap_or_default().to_owned()),
                        )
                        .child(t.control("Copy technical details").text_xs().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|s, _, _, cx| {
                                if let Some(p) = &s.proposal {
                                    cx.write_to_clipboard(ClipboardItem::new_string(format!(
                                        "{}\n{}",
                                        p.diff, p.ops
                                    )))
                                }
                            }),
                        )),
                );
            }
            if self.messages.is_empty() && self.proposal.is_none() {
                log=log.child(div().mt_5().p_3().flex().flex_col().gap_2().child(t.logo(34.,true)).child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("Direct the edit")).child(div().text_sm().text_color(rgb(t.muted)).child("Select a clip or mark a range, then describe your edit. You can review changes before applying them.")));
            }
            for msg in self.messages.iter().rev() {
                let summary;
                let msg = if let Ok(Some((text, _))) = review::parse(msg) {
                    if self.proposal.as_ref().and_then(|p| p.summary.as_ref()) == Some(&text) {
                        continue;
                    }
                    summary = text;
                    &summary
                } else if msg.trim_start().starts_with('{')
                    || msg.trim_start().starts_with("```json")
                {
                    continue;
                } else {
                    msg
                };
                let user = msg.strip_prefix("You   ");
                log = log.child(
                    div()
                        .mb_2()
                        .rounded_lg()
                        .p_3()
                        .bg(rgb(if user.is_some() { t.tint } else { t.raised }))
                        .when(user.is_some(), |d| {
                            d.child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(t.accent))
                                    .mb_1()
                                    .child("YOU"),
                            )
                        })
                        .child(user.unwrap_or(msg).to_owned()),
                );
            }
        }
        let mut actions = div().flex().gap_2();
        if let Some(p) = &self.proposal {
            actions = actions
                .child(t.primary("Apply").on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, _| this.change("apply")),
                ))
                .child(button("Discard").on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, _| {
                        this.audition = None;
                        this.proposal = None;
                        this.compare = false;
                        this.notice = Some(Notice::info("Proposal discarded"))
                    }),
                ));
            if p.movie.is_some() {
                actions = actions.child(button("Replay").on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, _| s.play_proposal()),
                ));
            }
            if p.image.is_some() {
                actions = actions.child(
                    button(if self.compare { "Video" } else { "Compare" }).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| {
                            this.audition = None;
                            this.compare = !this.compare
                        }),
                    ),
                );
            }
        } else {
            for (name, action) in [("Undo", "undo"), ("Redo", "redo"), ("Reload", "reload")] {
                actions = actions.child(button(name).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, _| this.change(action)),
                ));
            }
        }
        let panel =
            rect(l.split + 6., 0., side, l.height)
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .bg(rgb(t.panel))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(
                            button(if self.busy {
                                "Working…"
                            } else if self.proposal.is_some() {
                                "Review"
                            } else if self.claude {
                                "Claude Code"
                            } else {
                                "Codex"
                            })
                            .bg(rgb(if self.notes_open || self.manual.inspect {
                                t.panel
                            } else {
                                t.tint
                            }))
                            .text_color(rgb(if self.notes_open || self.manual.inspect {
                                t.muted
                            } else {
                                t.accent
                            }))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| {
                                    this.blur();
                                    this.manual.inspect = false;
                                    this.notes_open = false
                                }),
                            ),
                        )
                        .child(
                            button("Inspector")
                                .bg(rgb(if self.manual.inspect && !self.notes_open {
                                    t.tint
                                } else {
                                    t.panel
                                }))
                                .text_color(rgb(if self.manual.inspect && !self.notes_open {
                                    t.accent
                                } else {
                                    t.muted
                                }))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, _| {
                                        this.blur();
                                        this.notes_open = false;
                                        this.manual.inspect = true
                                    }),
                                ),
                        )
                        .child(
                            button(&format!("Notes  {}", self.annotations.len()))
                                .bg(rgb(if self.notes_open { t.tint } else { t.panel }))
                                .text_color(rgb(if self.notes_open { t.accent } else { t.muted }))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, _| this.notes_open = true),
                                ),
                        ),
                )
                .child(div().h(px(1.)).bg(rgb(t.line)))
                .when(self.notice.is_some(), |p| p.child(self.notice_view(cx)))
                .child(log)
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.muted))
                        .child(format!("{} {}", self.latency, self.stats)),
                )
                .child(actions)
                .child(
                    div()
                        .bg(rgb(t.raised))
                        .border_1()
                        .border_color(rgb(if self.typing { t.accent } else { t.line }))
                        .rounded_md()
                        .p_2()
                        .max_h(px(100.))
                        .overflow_hidden()
                        .min_h(px(58.))
                        .text_color(rgb(if self.draft.is_empty() { t.muted } else { t.fg }))
                        .cursor_text()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, _| this.typing = true),
                        )
                        .child(if self.draft.is_empty() {
                            if self.note.is_some() {
                                "Write a note…".into()
                            } else {
                                "Describe an edit…".into()
                            }
                        } else {
                            self.draft.clone()
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_xs().text_color(rgb(t.muted)).child(
                            if self.note.is_some() {
                                "Esc to cancel"
                            } else if self.proposal.is_some() {
                                "Review pending"
                            } else {
                                "M   Add note"
                            },
                        ))
                        .when(self.note.is_some() || self.proposal.is_none(), |d| {
                            d.child(
                                t.primary(if self.note.is_some() {
                                    "Save note  ↵"
                                } else {
                                    "Send  ↵"
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, _| this.send()),
                                ),
                            )
                        }),
                );
        let playing = self
            .audition
            .as_ref()
            .map(|(p, _)| p)
            .or(self.player.as_ref())
            .is_some_and(|p| p.playing);
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(rgb(t.bg))
            .text_color(rgb(t.fg))
            .text_sm()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                let hover =
                    (e.position.y >= px(l.top) && e.position.x < px(l.split) && this.duration > 0.)
                        .then(|| {
                            this.offset
                                + this.duration / this.zoom * f32::from(e.position.x) as f64
                                    / l.split as f64
                        });
                if this.hover_time != hover {
                    this.hover_time = hover;
                    cx.notify();
                }
                if this.drag.is_some() {
                    this.move_pointer(l, e.position.x.into(), e.position.y.into());
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.finish_drag()),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.finish_drag()),
            )
            .child(self.toolbar(l, cx))
            .child(if self.library || (self.duration == 0. && !self.compare) {
                self.media_view(l, cx)
            } else {
                div()
            })
            .when(
                !self.library && (self.duration > 0. || self.compare),
                |root| {
                    root.child(screen.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, _| {
                            if this.compare {
                                return;
                            }
                            this.blur();
                            if let Some(p) = &mut this.player {
                                p.play(false)
                            } else {
                                return;
                            }
                            let [a, b] = l.normalized(e.position.x.into(), e.position.y.into());
                            this.annotations.push(Note::new(this.pos(), [a, b, a, b]));
                            this.drag = Some(Drag::Box([a, b]));
                        }),
                    ))
                },
            )
            .child(
                rect(0., l.top - 48., l.split, 42.)
                    .bg(rgb(t.panel))
                    .border_t_1()
                    .border_color(rgb(t.line))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .when(l.split > 620., |bar| {
                        bar.child(
                            div()
                                .cursor_pointer()
                                .text_color(rgb(t.muted))
                                .child("⛶  F")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|s, _, _, _| {
                                        s.blur();
                                        s.cinema = s.player.is_some();
                                    }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .rounded_md()
                            .px_3()
                            .py_1()
                            .bg(rgb(t.tint))
                            .hover(move |d| d.bg(rgb(t.hover)))
                            .cursor_pointer()
                            .text_color(rgb(t.accent))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| {
                                    this.blur();
                                    this.toggle()
                                }),
                            )
                            .child(if playing { "Ⅱ   Pause" } else { "▶   Play" }),
                    )
                    .child(div().text_color(rgb(t.fg)).child(format!(
                        "{:07.3}   /   {:.3} s",
                        self.pos(),
                        self.duration
                    )))
                    .child(
                        div()
                            .text_xs()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(t.tint))
                            .text_color(rgb(t.accent))
                            .child(if self.audition.is_some() {
                                "PROPOSED"
                            } else if self.direct {
                                "● LIVE"
                            } else if self.partial.is_some() {
                                "0–2s · BUILDING"
                            } else if self.player.is_none() {
                                "PREVIEW"
                            } else {
                                "COMPOSITE"
                            }),
                    )
                    .child(
                        div()
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| this.zoom(0.5)),
                            )
                            .child("  −  "),
                    )
                    .child(format!("{}×", self.zoom))
                    .child(
                        div()
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| this.zoom(2.)),
                            )
                            .child("  +  "),
                    ),
            )
            .child(panel)
            .child(
                rect(l.split, 0., 6., l.height)
                    .bg(rgb(t.line))
                    .cursor_col_resize()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.drag = Some(Drag::Side)),
                    ),
            )
            .child(
                rect(0., l.top - 6., l.split, 6.)
                    .bg(rgb(t.line))
                    .cursor_row_resize()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.drag = Some(Drag::Bottom)),
                    ),
            )
            .child(self.timeline(l).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, _| {
                    if this.duration == 0. {
                        return;
                    }
                    this.library = false;
                    this.begin_timeline(
                        l,
                        e.position.x.into(),
                        e.position.y.into(),
                        e.modifiers.shift,
                    );
                }),
            ))
    }
}
fn zoom_at(duration: f64, position: f64, offset: f64, zoom: f64, factor: f64) -> (f64, f64) {
    let anchor = (position - offset) * zoom;
    let next = (zoom * factor).clamp(1., 64.);
    (
        next,
        (position - anchor / next).clamp(0., duration - duration / next),
    )
}
fn duration_of(project: &Project) -> anyhow::Result<f64> {
    let duration = project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .map(|c| c.start + c.duration)
        .fold(0., f64::max);
    anyhow::ensure!(
        duration.is_finite()
            && duration >= 0.
            && project.output.width > 0
            && project.output.height > 0,
        "Invalid timeline"
    );
    Ok(duration)
}
fn start_preview(
    path: PathBuf,
    dir: std::sync::Arc<tempfile::TempDir>,
    duration: f64,
    direct: bool,
) -> Receiver<Event> {
    let (worker, rx) = channel();
    if duration == 0. {
        return rx;
    }
    std::thread::spawn(move || {
        if direct && let Ok(cuts) = live::plan(&path) {
            if worker.send(Event::Direct(cuts.clone())).is_ok()
                && let Err(e) = jobs::strips(&cuts, dir.path(), duration, &worker)
            {
                let _ = worker.send(Event::Notice(Notice::error(
                    "Timeline unavailable",
                    e.to_string(),
                )));
            }
            return;
        }
        if duration > 5. {
            let first = dir.path().join("first.mp4");
            if review::run(
                review::cli()
                    .arg("render")
                    .arg(&path)
                    .args([
                        "--range",
                        "0:2",
                        "--preset",
                        "ultrafast",
                        "--keyint",
                        "15",
                        "-o",
                    ])
                    .arg(&first),
            )
            .is_ok()
                && worker.send(Event::First(first, 2.)).is_err()
            {
                return;
            }
        }
        if let Err(e) = jobs::preview(&path, dir.path(), duration, &worker) {
            let _ = worker.send(Event::PreviewError(format!("Preview: {e}")));
        }
    });
    rx
}
fn main() -> anyhow::Result<()> {
    #[cfg(feature = "review-smoke")]
    let fixture =
        if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--review-smoke")) {
            Some(smoke::Fixture::new()?)
        } else {
            None
        };
    let cache = tempfile::tempdir()?;
    let welcome = std::env::args_os().nth(1).is_none();
    let path = match std::env::args_os().nth(1) {
        Some(p) => PathBuf::from(p),
        None => files::create(cache.path().join("Untitled.json"))?,
    };
    #[cfg(feature = "review-smoke")]
    let path = fixture.as_ref().map(smoke::Fixture::path).unwrap_or(path);
    let path = path.canonicalize()?;
    let help = review::cli().args(["edit", "--help"]).output()?;
    anyhow::ensure!(
        String::from_utf8_lossy(&help.stdout).contains("--if-revision"),
        "Studio requires DukCut with --if-revision. Run cargo build --bin dukcut from the repository root or set DUKCUT_BIN."
    );
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let text = std::fs::read_to_string(&path)?;
    let revision = dukcut_core::sha256::hex(text.as_bytes());
    let project = Project::parse(&text)?;
    let annotations = review::load(&path)?;
    let duration = duration_of(&project)?;

    let preview_dir = std::sync::Arc::new(tempfile::tempdir()?);
    let (tx, rx) = channel();
    let preview_rx = start_preview(path.clone(), preview_dir.clone(), duration, true);
    let metrics = tx.clone();
    std::thread::spawn(move || jobs::stats(metrics));
    Application::new().run(move |cx| {
        cx.on_window_closed(|cx| cx.quit()).detach();
        let bounds = Bounds::centered(None, size(px(1200.), px(780.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(window);
                    cx.spawn(async move |this, cx| {
                        loop {
                            Timer::after(std::time::Duration::from_millis(100)).await;
                            if this.update(cx, |_, cx| cx.notify()).is_err() {
                                break;
                            }
                        }
                    })
                    .detach();
                    Studio {
                        audition: None,
                        notice: None,
                        theme: theme::DARK,
                        mode: Default::default(),
                        hover_time: None,
                        cinema: false,
                        direct: false,
                        loading: Instant::now(),
                        partial: None,
                        cards: Default::default(),
                        catalog: None,
                        welcome,
                        library: false,
                        exported: None,
                        manual: Default::default(),
                        project,
                        name,
                        duration,
                        focus,
                        _cache: cache,
                        tx,
                        rx,
                        player: None,
                        images: vec![],
                        peaks: vec![],
                        side: 366.,
                        bottom: 216.,
                        drag: None,
                        zoom: 1.,
                        offset: 0.,
                        annotations,
                        path,
                        revision,
                        preview_rx,
                        preview_dir,
                        proposal: None,
                        note: None,
                        notes_open: false,
                        compare: false,
                        resume: 0.,
                        serial: 0,
                        draft: String::new(),
                        messages: vec![],
                        history: vec![],
                        typing: false,
                        busy: false,
                        claude: std::env::var("DUKCUT_AGENT").as_deref() == Ok("claude"),
                        stats: String::new(),
                        pending: None,
                        latency: String::new(),
                        status: "Rendering preview…".into(),
                        #[cfg(feature = "review-smoke")]
                        fixture,
                        smoke: std::env::var_os("DUKCUT_SMOKE").map(|_| Instant::now()),
                        frames: 0,
                    }
                })
            },
        )
        .unwrap();
        cx.activate(true);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Layout, zoom_at};
    #[test]
    fn zoom_preserves_playhead_and_resets_to_fit() {
        let (zoom, offset) = zoom_at(20., 15., 0., 1., 4.);
        assert_eq!((15. - offset) * zoom, 15.);
        assert_eq!(zoom_at(20., 15., offset, zoom, 0.1), (1., 0.));
        assert_eq!(zoom_at(20., 15., offset, zoom, 100.).0, 64.);
    }
    #[test]
    fn coordinates_exclude_letterboxing_and_clamp_drag() {
        for aspect in [9. / 16., 16. / 9.] {
            let l = Layout::new(1200., 780., 330., 216., aspect);
            let [x, y, w, h] = l.video;
            assert_eq!(l.normalized(x - 50., y - 20.), [0., 0.]);
            assert_eq!(l.normalized(x + w + 10., y + h + 10.), [1., 1.]);
            let center = l.normalized(x + w / 2., y + h / 2.);
            assert!(center.iter().all(|v| (v - 0.5).abs() < 0.0001));
        }
    }
}
