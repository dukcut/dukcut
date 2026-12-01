//! The run log: one JSON line per run of `dukcut`, appended to
//! `runs.jsonl` in `dukcut/` under the system's temporary directory (`/tmp`
//! on Linux), so what was run, how long it took, what it measured and why
//! it failed can be read back later. `DUKCUT_LOG=off` turns it off and
//! `DUKCUT_LOG=DIR` writes it to `DIR` instead. Writing it never fails a run.
//!
//! The line is written when a run ends, so a run the system kills (out of
//! memory, say) would leave none. Commands that can run long therefore hold
//! a locked file in `running/` while they run; a later run that can lock one
//! of those knows its owner is gone, and writes its line for it, marked
//! `killed`, without `exit` or `elapsed`.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dukcut_core::Issue;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// When the log is larger than this, it becomes `runs.1.jsonl` (replacing
/// the one before) and a new one is started.
const LIMIT: u64 = 16 << 20;

/// What the command measured, for its line of the log.
static METRICS: Mutex<Option<Value>> = Mutex::new(None);

/// Keeps `metrics` for this run's line of the log.
pub fn metrics(metrics: Value) {
    if let Ok(mut slot) = METRICS.lock() {
        *slot = Some(metrics);
    }
}

/// Commands that can run long enough to be killed, which hold a file in
/// `running/` while they run. `watch` runs until it is stopped: SIGINT and
/// SIGTERM end it cleanly, with a line of its own (exit status 130 or
/// 143), so only a watch killed otherwise is logged as `killed`.
const LONG: &[&str] = &[
    "render",
    "watch",
    "check",
    "analyze",
    "transcribe",
    "frame",
    "sheet",
    "bench",
];

/// What is known of a run when it starts.
#[derive(Serialize, Deserialize)]
struct Start {
    time: String,
    version: String,
    pid: u32,
    cwd: String,
    args: Vec<String>,
    command: String,
}

impl Start {
    fn now(command: &str) -> Self {
        Start {
            time: utc(SystemTime::now()),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            pid: std::process::id(),
            cwd: std::env::current_dir()
                .map(|dir| dir.display().to_string())
                .unwrap_or_default(),
            args: std::env::args_os()
                .skip(1)
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect(),
            command: command.to_owned(),
        }
    }
}

#[derive(Serialize)]
struct Line<'a> {
    #[serde(flatten)]
    start: Start,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    elapsed: Option<f64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    killed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'a str>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    issues: Vec<IssueAt<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    metrics: Option<Value>,
}

#[derive(Serialize)]
struct IssueAt<'a> {
    code: &'a str,
    path: &'a str,
}

/// A run in progress: its locked file in `running/`, removed when it ends.
pub struct Running(Option<(File, PathBuf)>);

impl Drop for Running {
    fn drop(&mut self) {
        if let Some((_file, path)) = self.0.take() {
            // Removed before the lock goes with the file, so no other run
            // can take it for a dead one.
            let _ = fs::remove_file(path);
        }
    }
}

/// Starts this run: writes the lines of runs that were killed, and, for a
/// command that can run long, keeps a locked file that says it is running
/// until the result is dropped.
pub fn begin(command: &str) -> Running {
    let Some(dir) = directory() else {
        return Running(None);
    };
    let running = dir.join("running");
    sweep(&dir, &running);
    if !LONG.contains(&command) {
        return Running(None);
    }
    Running(hold(&running, &Start::now(command)).ok())
}

/// Writes this run's start into a new file in `running` and locks it.
fn hold(running: &Path, start: &Start) -> std::io::Result<(File, PathBuf)> {
    create(running)?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = running.join(format!("{}-{nanos}.json", start.pid));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    if file.try_lock().is_err() {
        let _ = fs::remove_file(&path);
        return Err(std::io::Error::other("could not lock"));
    }
    file.write_all(&serde_json::to_vec(start)?)?;
    Ok((file, path))
}

/// Writes a `killed` line for every file in `running` whose run is gone,
/// which is when its lock can be taken, and removes the file.
fn sweep(dir: &Path, running: &Path) {
    let Ok(entries) = fs::read_dir(running) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file) = File::open(&path) else {
            continue;
        };
        // Held by a run still going, or being swept by another run.
        if file.try_lock().is_err() {
            continue;
        }
        // Swept and removed by another run between our open and our lock.
        if fs::metadata(&path).is_err() {
            continue;
        }
        if let Ok(start) = serde_json::from_slice::<Start>(&fs::read(&path).unwrap_or_default()) {
            let line = Line {
                start,
                exit: None,
                elapsed: None,
                killed: true,
                error: Some("ended without finishing: killed (out of memory, say) or crashed"),
                issues: Vec::new(),
                metrics: None,
            };
            let _ = append(dir.to_owned(), &line);
        }
        let _ = fs::remove_file(&path);
    }
}

/// Appends this run's line: the command (empty when the arguments did not
/// parse), its exit status, how long it ran, and why it failed.
pub fn write(command: &str, exit: u8, elapsed: Duration, error: Option<&str>, issues: &[Issue]) {
    let Some(dir) = directory() else { return };
    let line = Line {
        start: Start::now(command),
        exit: Some(exit),
        elapsed: Some((elapsed.as_secs_f64() * 1000.0).round() / 1000.0),
        killed: false,
        error,
        issues: issues
            .iter()
            .map(|issue| IssueAt {
                code: issue.code,
                path: &issue.path,
            })
            .collect(),
        metrics: METRICS.lock().ok().and_then(|mut slot| slot.take()),
    };
    let _ = append(dir, &line);
}

/// Where the log goes, or `None` when it is turned off.
fn directory() -> Option<PathBuf> {
    match std::env::var_os("DUKCUT_LOG") {
        None => Some(std::env::temp_dir().join("dukcut")),
        Some(value) if value.is_empty() || value == "off" || value == "0" => None,
        Some(value) => Some(PathBuf::from(value)),
    }
}

/// Creates `dir`, readable only by its owner: the arguments and paths are
/// nobody else's business on a shared /tmp.
fn create(dir: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

fn append(dir: PathBuf, line: &Line) -> std::io::Result<()> {
    create(&dir)?;
    let path = dir.join("runs.jsonl");
    if fs::metadata(&path).is_ok_and(|meta| meta.len() > LIMIT) {
        fs::rename(&path, dir.join("runs.1.jsonl"))?;
    }
    let mut text = serde_json::to_string(line)?;
    text.push('\n');
    // One write of the whole line, so runs side by side don't interleave.
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(text.as_bytes())
}

/// `time` in UTC as ISO 8601, to the millisecond.
fn utc(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = since.as_secs() as i64;
    let (days, of_day) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Days to a civil date (Howard Hinnant's `civil_from_days`).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        of_day / 3600,
        of_day / 60 % 60,
        of_day % 60,
        since.subsec_millis()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_reads_like_a_calendar() {
        let at = |seconds: u64, millis: u64| {
            utc(UNIX_EPOCH + Duration::from_secs(seconds) + Duration::from_millis(millis))
        };
        assert_eq!(at(0, 0), "1970-01-01T00:00:00.000Z");
        assert_eq!(at(951_782_400, 5), "2000-02-29T00:00:00.005Z");
        assert_eq!(at(1_795_950_245, 120), "2026-11-29T11:04:05.120Z");
    }
}
