//! Show the playhead first. Prepare the rest of the composite independently.
use crate::{
    Notice,
    jobs::{self, Event},
    live, review,
};
use dukcut_core::Project;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    time::Duration,
};
use tempfile::TempDir;

pub struct Preview {
    pub events: Receiver<Event>,
    pub seek: Option<Sender<f64>>,
    _alive: Arc<()>,
}
fn window(t: f64, duration: f64, fps: f64) -> (f64, f64) {
    let start = ((t - 0.25).clamp(0., (duration - 2.).max(0.)) * fps).floor() / fps;
    (start, (start + 2.).min(duration))
}
fn scale(project: &Project) -> f64 {
    (1280. / project.output.width.max(project.output.height) as f64).min(1.)
}
struct Source {
    path: PathBuf,
    dir: Arc<TempDir>,
    duration: f64,
    fps: f64,
    scale: f64,
    width: u32,
    tx: Sender<Event>,
}
impl Source {
    fn early(&self, time: f64, n: usize) {
        let poster = self.dir.path().join(format!("at-{n}.png"));
        if review::run(
            review::cli()
                .arg("frame")
                .arg(&self.path)
                .args([
                    "--at",
                    &time.to_string(),
                    "--width",
                    &self.width.to_string(),
                    "-o",
                ])
                .arg(&poster),
        )
        .is_ok()
            && self.tx.send(Event::Poster(poster, time)).is_err()
        {
            return;
        }
        if self.duration <= 5. {
            return;
        }
        let (start, end) = window(time, self.duration, self.fps);
        let out = self.dir.path().join(format!("first-{n}.mp4"));
        if review::run(
            review::cli()
                .arg("render")
                .arg(&self.path)
                .args([
                    "--range",
                    &format!("{start}:{end}"),
                    "--scale",
                    &self.scale.to_string(),
                    "--preset",
                    "ultrafast",
                    "--keyint",
                    "15",
                    "-o",
                ])
                .arg(&out),
        )
        .is_ok()
        {
            let _ = self.tx.send(Event::First(out, start, end));
        }
    }
}
pub fn start(
    path: &Path,
    dir: Arc<TempDir>,
    project: &Project,
    duration: f64,
    resume: f64,
    direct: bool,
) -> Preview {
    let (tx, events) = channel();
    let (seek, requests) = channel();
    let alive = Arc::new(());
    let cancel = Arc::downgrade(&alive);
    let preview = Preview {
        events,
        seek: Some(seek),
        _alive: alive,
    };
    if duration == 0. {
        return preview;
    }
    let source = Source {
        path: path.to_owned(),
        dir: dir.clone(),
        duration,
        fps: project.output.fps.as_f64(),
        scale: scale(project),
        width: (project.output.width as f64 * scale(project)).clamp(1., 960.) as u32,
        tx: tx.clone(),
    };
    std::thread::spawn(move || {
        if direct && let Ok(cuts) = live::plan(&source.path) {
            if tx.send(Event::Direct(cuts.clone())).is_ok()
                && let Err(e) = jobs::strips(&cuts, dir.path(), duration, &tx)
            {
                let _ = tx.send(Event::Notice(Notice::error(
                    "Timeline unavailable",
                    e.to_string(),
                )));
            }
            return;
        }
        let path = source.path.clone();
        let scale = source.scale;
        source.early(requests.try_iter().last().unwrap_or(resume), 0);
        if cancel.strong_count() == 0 {
            return;
        }

        std::thread::spawn(move || {
            let mut n = 0;
            while let Ok(t) = requests.recv() {
                std::thread::sleep(Duration::from_millis(60));
                let mut time = t;
                loop {
                    match requests.try_recv() {
                        Ok(t) => time = t,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    }
                }
                n += 1;
                source.early(time, n);
            }
        });
        if let Err(e) = jobs::preview(&path, dir.path(), duration, &tx, scale, cancel) {
            let _ = tx.send(Event::PreviewError(format!("Preview: {e}")));
        }
    });
    preview
}
#[cfg(test)]
mod tests {
    #[test]
    fn aligned_range() {
        for t in [0., 1.5, 2., 153.76, 299.96] {
            let (start, end) = super::window(t, 300., 30.);
            assert!(start <= t && t < end && end <= 300.);
            assert!((start * 30. - (start * 30.).round()).abs() < 1e-6);
        }
    }
}
