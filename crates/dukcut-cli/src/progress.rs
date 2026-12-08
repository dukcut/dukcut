//! How a command tells how far it is while it runs.
//!
//! With `--json --progress`, stdout carries one JSON object per line, each
//! with an `event` and `t` (seconds since the command started): `started`
//! first, then `plan`, `stage`, `progress` and `note` as they come, and
//! last `done` (the command's usual answer), `failed` (its usual failure)
//! or `cancelled`. `watch` renders again and again: each render's `plan`,
//! `stage`, `progress` and `note` lines come between `watch`'s own events
//! (which then carry `t` too), its counts start again for each render
//! while `t` runs on from the start of the command, and nothing is written
//! while it waits for a change. Without `--json`, a render draws one line on stderr
//! that updates in place when stderr is a terminal (or prints a line now
//! and then with `--progress` when it is not).
//!
//! Work in many threads only counts into atomics; every line is written by
//! whoever holds the one lock, whole and flushed, so lines never tear or
//! interleave. A ticker thread writes `progress` at most four times a
//! second while it moves, and at least once a second while the command
//! runs, so a silent stdout means the process is gone.

use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use dukcut_core::Issue;
use dukcut_engine::progress::{Plan, Stage, Watch};
use serde::Serialize;
use serde_json::Value;

use crate::output::{
    CancelledEvent, CancelledName, FailedEvent, FailedName, No, NoteEvent, NoteName, PlanEvent,
    PlanName, ProgressEvent, ProgressName, StageEvent, StageName, StartedEvent, StartedName,
};

/// Most `progress` lines per second, and the longest silence while running.
const EVERY: Duration = Duration::from_millis(250);
const HEARTBEAT: Duration = Duration::from_secs(1);
/// Without a terminal, how often a plain line is printed.
const PLAIN_EVERY: Duration = Duration::from_secs(10);
/// How long the work must have gone before its rate gives an ETA.
const ETA_AFTER: Duration = Duration::from_secs(1);

static REPORTER: OnceLock<Reporter> = OnceLock::new();

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// JSON lines on stdout.
    Json,
    /// A line on stderr redrawn in place.
    Terminal,
    /// A line on stderr now and then.
    Plain,
}

struct Reporter {
    started: Instant,
    mode: Mode,
    /// Units done, and of them those that took work (frames encoded).
    done: AtomicI64,
    worked: AtomicI64,
    state: Mutex<State>,
    stop: AtomicBool,
}

struct State {
    command: String,
    stage: String,
    /// What is being counted: its total, its name, and how many units of
    /// the counters make one (1000 for seconds counted in milliseconds).
    total: Option<i64>,
    unit: &'static str,
    scale: f64,
    /// Units that will take work, for the ETA.
    work: Option<i64>,
    /// When the first worked unit was counted, and how many there were.
    working: Option<(Instant, i64)>,
    /// When the last line was written, and the count of the last progress.
    said: Instant,
    told: Option<i64>,
    /// No more lines: the answer has been given.
    over: bool,
    /// A terminal line is on screen.
    drawn: bool,
    /// Between two renders of `watch`: nothing to count, nothing to write.
    idle: bool,
}

/// Starts reporting for `command` when `--progress` asks (or, without
/// `--json`, when stderr is a terminal), writing `started`.
pub fn begin(command: &str, json: bool, asked: bool) {
    let mode = match (json, asked) {
        (true, true) => Mode::Json,
        (true, false) => return,
        (false, _) if std::io::stderr().is_terminal() => Mode::Terminal,
        (false, true) => Mode::Plain,
        (false, false) => return,
    };
    let started = Instant::now();
    let reporter = Reporter {
        started,
        mode,
        done: AtomicI64::new(0),
        worked: AtomicI64::new(0),
        state: Mutex::new(State {
            command: command.to_owned(),
            stage: command.to_owned(),
            total: None,
            unit: "frames",
            scale: 1.0,
            work: None,
            working: None,
            said: started,
            told: None,
            over: false,
            drawn: false,
            idle: false,
        }),
        stop: AtomicBool::new(false),
    };
    if REPORTER.set(reporter).is_err() {
        return;
    }
    let Some(reporter) = REPORTER.get() else {
        return;
    };
    if mode == Mode::Json {
        let mut state = reporter.lock();
        let t = reporter.t();
        let event = StartedEvent {
            event: StartedName,
            t,
            command: command.to_owned(),
        };
        write_line(&mut state, &event);
    }
    std::thread::spawn(|| {
        let Some(reporter) = REPORTER.get() else {
            return;
        };
        while !reporter.stop.load(Ordering::Relaxed) {
            std::thread::sleep(EVERY);
            reporter.tick();
        }
    });
}

/// Whether events are written as JSON lines, so the answer goes as `done`.
pub fn json() -> bool {
    REPORTER
        .get()
        .is_some_and(|reporter| reporter.mode == Mode::Json)
}

/// Names what the command is doing now.
pub fn stage(stage: &str) {
    let Some(reporter) = REPORTER.get() else {
        return;
    };
    let mut state = reporter.lock();
    if state.stage == stage || state.over {
        return;
    }
    state.stage = stage.to_owned();
    if reporter.mode == Mode::Json {
        let event = StageEvent {
            event: StageName,
            t: reporter.t(),
            stage: stage.to_owned(),
        };
        write_line(&mut state, &event);
    }
}

/// Sets what is counted: `total` units of `unit`, all of them work.
pub fn total(total: f64, unit: &'static str, scale: f64) {
    let Some(reporter) = REPORTER.get() else {
        return;
    };
    let mut state = reporter.lock();
    let total = (total * scale).round() as i64;
    (state.total, state.unit, state.scale, state.work) = (Some(total), unit, scale, Some(total));
}

/// Sets how far it is, in units of [`total`], all of it work.
pub fn reached(done: f64) {
    let Some(reporter) = REPORTER.get() else {
        return;
    };
    let scale = reporter.lock().scale;
    let done = (done * scale).round() as i64;
    let before = reporter.done.fetch_max(done, Ordering::Relaxed);
    if done > before {
        reporter.count_work(done - before);
    }
}

/// For a command that renders more than once (`watch`): a render begins,
/// counted from nothing; `t` runs on from the start of the command.
pub fn resume() {
    let Some(reporter) = REPORTER.get() else {
        return;
    };
    let mut state = reporter.lock();
    reporter.done.store(0, Ordering::Relaxed);
    reporter.worked.store(0, Ordering::Relaxed);
    (state.total, state.unit, state.scale) = (None, "frames", 1.0);
    (state.work, state.working, state.told) = (None, None, None);
    state.said = Instant::now();
    state.idle = false;
}

/// The render that [`resume`] began has ended: its last count is written
/// (so it ends at fraction 1 when it finished), the terminal line cleared,
/// and nothing more is written until the next one; the command is now
/// doing `stage`.
pub fn pause(stage: &str) {
    let Some(reporter) = REPORTER.get() else {
        return;
    };
    let mut state = reporter.lock();
    if !state.over && !state.idle && reporter.mode == Mode::Json && state.total.is_some() {
        let done = reporter.done.load(Ordering::Relaxed);
        if state.told != Some(done) {
            reporter.progress(&mut state, done);
        }
    }
    if state.drawn {
        eprint!("\r\x1b[K");
        state.drawn = false;
    }
    (state.total, state.work) = (None, None);
    state.stage = stage.to_owned();
    state.idle = true;
}

/// Writes a line of the command's own (`watch`'s events) with `t` added,
/// when events are JSON lines: `None` when they are not, else whether
/// stdout took it.
pub fn event(event: &impl Serialize) -> Option<bool> {
    let reporter = REPORTER
        .get()
        .filter(|reporter| reporter.mode == Mode::Json)?;
    let mut state = reporter.lock();
    let mut line = serde_json::to_value(event).ok()?;
    if let Value::Object(map) = &mut line {
        map.insert("t".into(), reporter.t().into());
    }
    Some(write_line(&mut state, &line))
}

/// Clears the terminal line, before the command prints its own.
pub fn clear() {
    let Some(reporter) = REPORTER.get() else {
        return;
    };
    let mut state = reporter.lock();
    if state.drawn {
        eprint!("\r\x1b[K");
        state.drawn = false;
    }
}

/// Writes the command's answer as the last line, `done`.
pub fn done(answer: Value) {
    let Some(reporter) = REPORTER.get() else {
        return;
    };
    let mut state = reporter.finish();
    let mut line = serde_json::Map::new();
    line.insert("event".into(), "done".into());
    line.insert("t".into(), reporter.t().into());
    match answer {
        Value::Object(answer) => line.extend(answer),
        other => {
            line.insert("answer".into(), other);
        }
    }
    write_line(&mut state, &Value::Object(line));
    state.over = true;
}

/// Writes the command's failure as the last line, `failed`.
pub fn failed(exit: u8, error: &str, issues: &[Issue]) {
    let Some(reporter) = REPORTER.get() else {
        return;
    };
    let mut state = reporter.finish();
    let event = FailedEvent {
        event: FailedName,
        t: reporter.t(),
        ok: No,
        exit,
        error: error.to_owned(),
        issues: issues.to_vec(),
    };
    write_line(&mut state, &event);
    state.over = true;
}

/// Writes that the command stopped on `signal`, as the last line.
pub fn cancelled(exit: u8, signal: &str) {
    let Some(reporter) = REPORTER.get() else {
        return;
    };
    let mut state = reporter.finish();
    let done = reporter.done.load(Ordering::Relaxed) as f64 / state.scale;
    let event = CancelledEvent {
        event: CancelledName,
        t: reporter.t(),
        ok: No,
        exit,
        signal: signal.to_owned(),
        stage: state.stage.clone(),
        done: state.total.map(|_| done),
    };
    write_line(&mut state, &event);
    state.over = true;
}

/// Stops the ticker and clears the terminal line, when there is no answer
/// to give as `done` (a command that prints none with `--json`).
pub fn end() {
    if json() {
        let unanswered = REPORTER.get().is_some_and(|reporter| !reporter.lock().over);
        if unanswered {
            done(serde_json::json!({"ok": true}));
        }
    }
    if let Some(reporter) = REPORTER.get() {
        drop(reporter.finish());
    }
}

impl Reporter {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Seconds since the start, to the millisecond. Read under the lock,
    /// so the lines' `t` never goes back.
    fn t(&self) -> f64 {
        (self.started.elapsed().as_secs_f64() * 1000.0).round() / 1000.0
    }

    fn count_work(&self, units: i64) {
        let worked = self.worked.fetch_add(units, Ordering::Relaxed) + units;
        if worked == units {
            let mut state = self.lock();
            state.working.get_or_insert((Instant::now(), worked));
        }
    }

    /// Stops the ticker, writes the last count if it moved, and clears the
    /// terminal line; the lock is kept for the last line.
    fn finish(&self) -> MutexGuard<'_, State> {
        self.stop.store(true, Ordering::Relaxed);
        let mut state = self.lock();
        if !state.over && self.mode == Mode::Json && state.total.is_some() {
            let done = self.done.load(Ordering::Relaxed);
            if state.told != Some(done) {
                self.progress(&mut state, done);
            }
        }
        if state.drawn {
            eprint!("\r\x1b[K");
            state.drawn = false;
        }
        state
    }

    fn tick(&self) {
        let mut state = self.lock();
        if state.over || state.idle {
            return;
        }
        let done = self.done.load(Ordering::Relaxed);
        match self.mode {
            Mode::Json => {
                let moved = state.told != Some(done);
                if moved || state.said.elapsed() >= HEARTBEAT {
                    self.progress(&mut state, done);
                }
            }
            // Only a count is worth drawing; a command that counts nothing
            // has its own way of telling a person (or none).
            Mode::Terminal if state.total.is_some() => {
                let line = self.line(&state, done);
                eprint!("\r\x1b[K{line}");
                state.drawn = true;
            }
            Mode::Plain if state.total.is_some() && state.said.elapsed() >= PLAIN_EVERY => {
                eprintln!("{}", self.line(&state, done));
                state.said = Instant::now();
            }
            _ => {}
        }
    }

    /// The fraction done, the rate of the work and the seconds it still
    /// needs: from the units that took work only, so what came free (the
    /// cache, copies) does not make it look faster than it is.
    fn measure(&self, state: &State, done: i64) -> (Option<f64>, Option<f64>, Option<f64>) {
        let Some(total) = state.total else {
            return (None, None, None);
        };
        let fraction = match total {
            0 => 1.0,
            total => (done as f64 / total as f64).min(1.0),
        };
        let worked = self.worked.load(Ordering::Relaxed);
        let rate = state.working.and_then(|(since, first)| {
            let seconds = since.elapsed().as_secs_f64();
            (seconds >= ETA_AFTER.as_secs_f64() && worked > first)
                .then(|| (worked - first) as f64 / seconds / state.scale)
        });
        let eta = rate.and_then(|rate| {
            let left = (state.work? - worked).max(0) as f64 / state.scale;
            (rate > 0.0).then(|| round(left / rate))
        });
        (Some(fraction), rate.map(round), eta)
    }

    fn progress(&self, state: &mut State, done: i64) {
        let (fraction, rate, eta) = self.measure(state, done);
        let event = ProgressEvent {
            event: ProgressName,
            t: self.t(),
            stage: state.stage.clone(),
            done: state.total.map(|_| done as f64 / state.scale),
            total: state.total.map(|total| total as f64 / state.scale),
            unit: state.total.map(|_| state.unit.to_owned()),
            fraction: fraction.map(|fraction| (fraction * 10_000.0).floor() / 10_000.0),
            rate,
            eta,
        };
        state.told = Some(done);
        write_line(state, &event);
    }

    fn line(&self, state: &State, done: i64) -> String {
        let (fraction, rate, eta) = self.measure(state, done);
        let mut line = format!(
            "{}  {:>3.0}%  {:.0} of {:.0} {}  [{}]",
            state.command,
            100.0 * fraction.unwrap_or(0.0),
            done as f64 / state.scale,
            state.total.unwrap_or(0) as f64 / state.scale,
            state.unit,
            state.stage
        );
        if let Some(rate) = rate {
            line.push_str(&format!("  {rate:.1}/s"));
        }
        if let Some(eta) = eta {
            line.push_str(&format!("  {:.0}s left", eta));
        }
        line
    }
}

fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// Writes `line` as one line of JSON on stdout, whole, and flushes it:
/// whether stdout took it.
fn write_line(state: &mut State, line: &impl Serialize) -> bool {
    let Ok(value) = serde_json::to_value(line) else {
        return false;
    };
    let mut text = value.to_string();
    text.push('\n');
    let mut stdout = std::io::stdout().lock();
    let written = stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush());
    state.said = Instant::now();
    written.is_ok()
}

/// A render's [`Watch`]: its plan and stages become events, its frames the
/// count, and a caught signal asks it to stop.
pub struct Watcher;

impl Watch for Watcher {
    fn plan(&self, plan: &Plan) {
        let Some(reporter) = REPORTER.get() else {
            return;
        };
        let mut state = reporter.lock();
        (state.total, state.unit, state.scale) = (Some(plan.frames), "frames", 1.0);
        state.work = Some(plan.encode_frames);
        if reporter.mode == Mode::Json {
            let event = PlanEvent {
                event: PlanName,
                t: reporter.t(),
                frames: plan.frames,
                encode_frames: plan.encode_frames,
                cached_frames: plan.cached_frames,
                copied_frames: plan.copied_frames,
                pieces: plan.pieces,
                cached_pieces: plan.cached_pieces,
                workers: plan.workers,
                one_pass: plan.one_pass,
                sound: match plan.sound_cached {
                    None => "none",
                    Some(true) => "cached",
                    Some(false) => "encode",
                }
                .to_owned(),
            };
            write_line(&mut state, &event);
        }
    }

    fn stage(&self, stage: Stage) {
        self::stage(stage.name());
    }

    fn frames(&self, frames: i64, encoded: bool) {
        let Some(reporter) = REPORTER.get() else {
            return;
        };
        if frames <= 0 {
            return;
        }
        reporter.done.fetch_add(frames, Ordering::Relaxed);
        if encoded {
            reporter.count_work(frames);
        }
    }

    fn note(&self, note: &str) {
        let Some(reporter) = REPORTER.get() else {
            return;
        };
        if reporter.mode == Mode::Json {
            let mut state = reporter.lock();
            let event = NoteEvent {
                event: NoteName,
                t: reporter.t(),
                message: note.to_owned(),
            };
            write_line(&mut state, &event);
        }
    }

    fn cancelled(&self) -> bool {
        signals::caught().is_some()
    }
}

/// Catching SIGINT and SIGTERM while a render runs, so it can stop at the
/// next frame and leave the cache and the output as they should be. A
/// second signal ends the process at once, as it would without this.
pub mod signals {
    use std::sync::atomic::{AtomicI32, Ordering};

    static CAUGHT: AtomicI32 = AtomicI32::new(0);

    /// The exit status of a command stopped by `signal`: 128 plus its
    /// number, as a shell reports it (130 for SIGINT, 143 for SIGTERM).
    pub fn exit(signal: i32) -> u8 {
        (128 + signal).clamp(0, 255) as u8
    }

    pub fn name(signal: i32) -> &'static str {
        match signal {
            2 => "SIGINT",
            15 => "SIGTERM",
            _ => "signal",
        }
    }

    /// The signal caught, if any.
    pub fn caught() -> Option<i32> {
        match CAUGHT.load(Ordering::Relaxed) {
            0 => None,
            signal => Some(signal),
        }
    }

    #[cfg(unix)]
    extern "C" fn on_signal(signal: libc::c_int) {
        // Only what is safe in a signal handler: an atomic, and on the
        // second signal, the default action.
        if CAUGHT.swap(signal, Ordering::Relaxed) != 0 {
            // SAFETY: signal() and raise() are async-signal-safe.
            unsafe {
                libc::signal(signal, libc::SIG_DFL);
                libc::raise(signal);
            }
        }
    }

    #[cfg(windows)]
    const CTRL_C_EVENT: u32 = 0;

    #[cfg(windows)]
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(
            handler: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }

    #[cfg(windows)]
    unsafe extern "system" fn on_ctrl(ctrl_type: u32) -> i32 {
        // Map Ctrl-C to SIGINT (2) and Ctrl-Break/Close/Shutdown to SIGTERM (15).
        let signal = if ctrl_type == CTRL_C_EVENT { 2 } else { 15 };
        if CAUGHT.swap(signal, Ordering::Relaxed) != 0 {
            // Second control event: let Windows terminate the process at once.
            return 0;
        }
        1
    }

    /// Catches SIGINT and SIGTERM (Ctrl-C / Ctrl-Break on Windows) until [`release`].
    pub fn catch() {
        #[cfg(unix)]
        // SAFETY: the handler only touches an atomic and async-signal-safe
        // functions.
        unsafe {
            let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
            libc::signal(libc::SIGINT, handler);
            libc::signal(libc::SIGTERM, handler);
        }
        #[cfg(windows)]
        // SAFETY: `on_ctrl` only touches an atomic.
        unsafe {
            SetConsoleCtrlHandler(Some(on_ctrl), 1);
        }
    }

    /// Lets SIGINT and SIGTERM (or Windows console control events) end the process again.
    pub fn release() {
        #[cfg(unix)]
        // SAFETY: restoring the default action.
        unsafe {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            libc::signal(libc::SIGTERM, libc::SIG_DFL);
        }
        #[cfg(windows)]
        // SAFETY: removing our installed handler.
        unsafe {
            SetConsoleCtrlHandler(Some(on_ctrl), 0);
        }
    }
}
