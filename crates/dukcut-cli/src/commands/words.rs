//! `transcribe`, `words` and `subtitles`: what is said, in a media file and
//! on the timeline.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use dukcut_core::edit::Op;
use dukcut_core::transcript::{self, Transcript};
use dukcut_core::words::{self, CueOptions, Spoken};
use dukcut_core::{Issue, srt};
use dukcut_engine::transcribe;
use serde_json::{Value, json};

use super::edit::apply_ops;
use crate::cli::{CaptionStyle, SubtitlesArgs, TranscribeArgs};
use crate::common::{Invalid, load, optional_range, round};
use crate::output::{self, Found, Line, Match, SpokenWord, Transcribed, Unheard, WordsAnswer, Yes};

/// `dukcut transcribe`.
pub fn transcribe_command(args: &TranscribeArgs, as_json: bool) -> Result<()> {
    let TranscribeArgs {
        media,
        import,
        output,
        language,
        model,
        threads,
        translate,
        prompt,
    } = args;
    anyhow::ensure!(
        media.is_file(),
        "cannot read {}: no such file",
        media.display()
    );
    anyhow::ensure!(
        import.is_none() || prompt.is_none(),
        "--prompt steers speech recognition; a transcript given with --import is converted as it is"
    );
    let made = match import {
        Some(file) => {
            let text = std::fs::read_to_string(file)
                .with_context(|| format!("cannot read {}", file.display()))?;
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let format = transcript::Format::detect(&name, &text)
                .map_err(|error| anyhow::anyhow!("{}: {error}", file.display()))?;
            let mut made = transcript::import(&text, format).map_err(|error| {
                anyhow::anyhow!("{} ({}): {error}", file.display(), format.name())
            })?;
            if language.is_some() {
                made.language = language.clone();
            }
            made
        }
        None => {
            let model = model
                .clone()
                .or_else(|| std::env::var_os(transcribe::MODEL_VARIABLE).map(PathBuf::from));
            let model = match (transcribe::AVAILABLE, model) {
                (true, None) => anyhow::bail!(
                    "no speech recognition model: pass --model or set {}; download one with `curl -LO https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin` (English) or ggml-base.bin (any language)",
                    transcribe::MODEL_VARIABLE
                ),
                (_, model) => model.unwrap_or_default(),
            };
            let progress = Progress::new();
            let options = transcribe::Options {
                model,
                language: language.clone(),
                threads: *threads,
                translate: *translate,
                prompt: prompt.clone(),
                progress: Some(progress.reporter()),
            };
            let made = transcribe::transcribe(media, &options);
            progress.finish(made.is_ok());
            made?
        }
    };
    let output = output.clone().unwrap_or_else(|| {
        let mut name = media.as_os_str().to_owned();
        name.push(".transcript.json");
        PathBuf::from(name)
    });
    std::fs::write(&output, made.to_json())
        .with_context(|| format!("cannot write {}", output.display()))?;
    let count = made.words().count();
    let estimated = made.words().filter(|word| word.estimated).count();
    let end = made.words().map(|word| word.end).fold(0.0, f64::max);
    if as_json {
        output::print(&Transcribed {
            ok: Yes,
            output,
            language: made.language,
            origin: made.origin,
            segments: made.segments.len(),
            words: count,
            estimated_words: estimated,
            end,
        });
    } else {
        println!(
            "transcript  {}  {} segments, {count} words to {end:.3}s{}",
            output.display(),
            made.segments.len(),
            made.language
                .as_ref()
                .map_or(String::new(), |language| format!(", language {language}"))
        );
        if let Some(origin) = &made.origin {
            println!("origin      {origin}");
        }
        if estimated > 0 {
            println!(
                "estimated   {estimated} of the words have times guessed from their segment's, not measured"
            );
        }
        for segment in made.segments.iter().take(3) {
            println!("{:>10.3}  {}", segment.start, segment.text);
        }
        if made.segments.len() > 3 {
            println!("       ...  `dukcut words` shows them on a project's timeline");
        }
    }
    Ok(())
}

/// Progress of speech recognition on stderr, which can take minutes: on a
/// terminal one line rewritten in place every second, otherwise a line
/// every tenth of the way, and at least every half minute. Then how long
/// it took against the length of the sound. Never on stdout, where `--json`
/// answers go.
struct Progress {
    started: Instant,
    terminal: bool,
    state: Arc<Mutex<Heard>>,
    stop: Arc<AtomicBool>,
    ticker: Option<std::thread::JoinHandle<()>>,
}

/// How far recognition has got, as last told.
#[derive(Default)]
struct Heard {
    done: f64,
    total: f64,
    /// The last tenth of the way written as a line.
    tenth: i64,
    /// When the last line was written.
    said: Option<Instant>,
}

impl Heard {
    fn line(&self, started: Instant) -> String {
        let percent = match self.total > 0.0 {
            true => 100.0 * self.done / self.total,
            false => 0.0,
        };
        format!(
            "transcribing {percent:>3.0}%  {:.0}s of {:.0}s  {}",
            self.done,
            self.total,
            clock(started.elapsed().as_secs_f64())
        )
    }
}

impl Progress {
    fn new() -> Self {
        use std::io::IsTerminal;
        let (started, terminal) = (Instant::now(), std::io::stderr().is_terminal());
        let state: Arc<Mutex<Heard>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        // whisper tells how far it is once per 30 s window of sound, which
        // can take minutes: in between, the time keeps moving.
        let ticker = {
            let (state, stop) = (state.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    std::thread::park_timeout(Duration::from_secs(1));
                    let Ok(mut heard) = state.lock() else { return };
                    if stop.load(Ordering::Relaxed) || heard.total == 0.0 {
                        continue;
                    }
                    if terminal {
                        eprint!("\r\x1b[K{}", heard.line(started));
                    } else if heard.said.is_none_or(|said| said.elapsed().as_secs() >= 30) {
                        eprintln!("{}", heard.line(started));
                        heard.said = Some(Instant::now());
                    }
                }
            })
        };
        Progress {
            started,
            terminal,
            state,
            stop,
            ticker: Some(ticker),
        }
    }

    fn reporter(&self) -> transcribe::Reporter {
        let (started, terminal, state) = (self.started, self.terminal, self.state.clone());
        transcribe::Reporter(Arc::new(move |transcribe::Progress { done, total }| {
            let Ok(mut heard) = state.lock() else { return };
            if heard.total == 0.0 {
                eprintln!("transcribing {total:.1}s of sound…");
                heard.said = Some(Instant::now());
            }
            (heard.done, heard.total) = (done, total);
            let tenth = (10.0 * done / total.max(1e-9)).floor() as i64;
            if terminal {
                eprint!("\r\x1b[K{}", heard.line(started));
            } else if tenth > heard.tenth && tenth < 10 {
                heard.tenth = tenth;
                heard.said = Some(Instant::now());
                eprintln!("{}", heard.line(started));
            }
        }))
    }

    /// Stops telling, and says how fast it went when it went well.
    fn finish(mut self, ok: bool) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(ticker) = self.ticker.take() {
            ticker.thread().unpark();
            let _ = ticker.join();
        }
        if self.terminal {
            eprint!("\r\x1b[K");
        }
        let total = self.state.lock().map_or(0.0, |heard| heard.total);
        let elapsed = self.started.elapsed().as_secs_f64();
        if ok && total > 0.0 {
            eprintln!(
                "transcribed {total:.1}s of sound in {}: real-time factor {:.2} ({})",
                clock(elapsed),
                elapsed / total,
                match elapsed <= total {
                    true => format!("{:.1}x faster than real time", total / elapsed.max(1e-3)),
                    false => format!("{:.1}x slower than real time", elapsed / total),
                }
            );
        }
    }
}

/// `75.2` as `1m15s`, `9.4` as `9.4s`.
fn clock(seconds: f64) -> String {
    match seconds < 60.0 {
        true => format!("{seconds:.1}s"),
        false => format!(
            "{}m{:02}s",
            (seconds / 60.0) as u64,
            (seconds % 60.0) as u64
        ),
    }
}

/// `dukcut words`.
pub fn words_command(
    project: &Path,
    range: &Option<String>,
    clip: &Option<String>,
    find: &[String],
    as_json: bool,
) -> Result<()> {
    let timeline = load(project)?;
    let range = optional_range(&timeline, range)?;
    let linked = dukcut_engine::read(project)
        .map(|project| {
            project
                .assets
                .values()
                .any(|asset| asset.transcript.is_some())
        })
        .unwrap_or(false);
    if !linked {
        let issue = Issue {
            hint: Some(r#"make one with `dukcut transcribe <media>`, then link it: {"op": "set_asset", "id": "<asset>", "fields": {"transcript": "<media>.transcript.json"}}"#.into()),
            ..Issue::new("no_transcript", "/assets", "no asset of the project names a transcript")
        };
        return Err(Invalid::from(issue).into());
    }
    if let Some(id) = clip {
        let known = timeline.all_clips().into_iter().any(|(_, c)| c.id == *id);
        anyhow::ensure!(known, "no clip named {id:?}");
    }
    let (all, unheard) = words::spoken(&timeline);
    let picked: Vec<Spoken> = all
        .into_iter()
        .filter(|word| range.is_none_or(|(a, b)| word.end > a && word.start < b))
        .filter(|word| {
            clip.as_ref()
                .is_none_or(|id| word.clip == *id || word.via.contains(id))
        })
        .collect();
    let unheard: Vec<_> = unheard
        .into_iter()
        .filter(|entry| {
            clip.as_ref()
                .is_none_or(|id| entry.clip == *id || entry.via.contains(id))
        })
        .collect();
    print_words(as_json, &picked, &unheard, find);
    Ok(())
}

/// Prints what `dukcut words` found: lines of words, or where each phrase
/// of `find` is said.
fn print_words(as_json: bool, said: &[Spoken], unheard: &[words::Unheard], find: &[String]) {
    let who = |word: &Spoken| match word.via.is_empty() {
        true => word.clip.clone(),
        false => format!("{}/{}", word.via.join("/"), word.clip),
    };
    if !find.is_empty() {
        let mut matches = Vec::new();
        for phrase in find {
            for found in words::find(said, phrase) {
                let first = &said[found.start];
                let last = &said[found.end - 1];
                let mut clips: Vec<String> = said[found.clone()].iter().map(who).collect();
                clips.dedup();
                // The pauses around it, to cut it with the silence after it.
                let before = found.start.checked_sub(1).map(|i| said[i].end);
                let after = said.get(found.end).map(|word| word.start);
                let text: Vec<&str> = said[found.clone()]
                    .iter()
                    .map(|w| w.text.as_str())
                    .collect();
                matches.push((
                    first.start,
                    last.end,
                    phrase,
                    clips,
                    text.join(" "),
                    before,
                    after,
                    found,
                ));
            }
        }
        matches.sort_by(|a, b| a.0.total_cmp(&b.0));
        if as_json {
            let matches = matches
                .into_iter()
                .map(
                    |(start, end, phrase, clips, text, before, after, found)| Match {
                        phrase: phrase.clone(),
                        start,
                        end,
                        clips,
                        text,
                        previous_end: before,
                        next_start: after,
                        words: said[found].iter().map(SpokenWord::from).collect(),
                    },
                )
                .collect();
            output::print(&Found { ok: Yes, matches });
        } else {
            for (start, end, _, clips, text, ..) in &matches {
                println!("{start:>9.3}-{end:.3}  {}  {text}", clips.join(","));
            }
            match matches.len() {
                0 => println!("not found"),
                1 => println!("1 match"),
                count => println!("{count} matches"),
            }
        }
        return;
    }
    let lines = words::lines(said, 1.0);
    if as_json {
        let lines = lines
            .iter()
            .map(|line| {
                let text: Vec<&str> = said[line.words.clone()]
                    .iter()
                    .map(|w| w.text.as_str())
                    .collect();
                Line {
                    start: line.start,
                    end: line.end,
                    clip: who(&said[line.words.start]),
                    text: text.join(" "),
                }
            })
            .collect();
        let unheard = unheard
            .iter()
            .map(|entry| Unheard {
                clip: entry.clip.clone(),
                via: entry.via.clone(),
                reason: entry.reason,
                words: entry.words,
            })
            .collect();
        output::print(&WordsAnswer {
            ok: Yes,
            words: said.iter().map(SpokenWord::from).collect(),
            lines,
            unheard,
        });
        return;
    }
    for line in &lines {
        let words = &said[line.words.clone()];
        let text: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
        let note = match words.iter().any(|w| w.estimated) {
            true => "  (times estimated)",
            false => "",
        };
        println!(
            "{:>9.3}  {}  {}{note}",
            line.start,
            who(&words[0]),
            text.join(" ")
        );
    }
    if said.is_empty() {
        println!("no words");
    }
    for entry in unheard {
        let clip = match entry.via.is_empty() {
            true => entry.clip.clone(),
            false => format!("{}/{}", entry.via.join("/"), entry.clip),
        };
        match entry.reason {
            "frozen" => println!("  unheard  {clip}  a freeze frame says nothing"),
            "reversed" => println!(
                "  unheard  {clip}  played backwards: {} words not heard",
                entry.words
            ),
            reason => println!(
                "  unheard  {clip}  {reason}: {} words not heard",
                entry.words
            ),
        }
    }
}

/// The timed words the cues are made of, when they come from a
/// transcript: text, start, end and whether the time is a guess.
type Timed = Vec<(String, f64, f64, bool)>;

/// Subtitles, each with the indices of its words in the [`Timed`] words.
type Cues = Vec<(srt::Cue, Vec<usize>)>;

/// `dukcut subtitles`.
pub fn subtitles_command(args: &SubtitlesArgs, as_json: bool) -> Result<()> {
    let SubtitlesArgs {
        project,
        file,
        track,
        size,
        y,
        offset,
        no_background,
        max_chars,
        max_words,
        pause,
        words: with_words,
        style: caption_style,
        active_color,
        font,
        color,
        outline,
        outline_color,
        upper,
        dry_run,
        preview,
    } = args;
    let options = CueOptions {
        max_chars: *max_chars,
        max_words: *max_words,
        pause: *pause,
        ..CueOptions::default()
    };
    // Where the timeline ends before the captions are added: they must not
    // run past it (a caption's shortest length would otherwise lengthen the
    // video with frames of text over nothing).
    let timeline = load(project).ok();
    let (mut cues, timed) = subtitle_cues(
        project,
        timeline.as_ref(),
        file.as_deref(),
        *with_words,
        &options,
    )?;
    let ends = timeline
        .as_ref()
        .map(|timeline| {
            let frame = 1.0 / timeline.fps.as_f64();
            (timeline.duration().as_secs_f64(), frame)
        })
        .filter(|(end, _)| *end > 0.0);
    let (mut shortened, mut dropped) = (0, 0);
    if let Some((end, frame)) = ends {
        // Floored to the millisecond, so rounding cannot pass the last frame.
        let last = ((end - offset) * 1000.0).floor() / 1000.0;
        cues.retain_mut(|(cue, _)| {
            // Less than a frame left: no time to be seen.
            if cue.start > last - frame {
                dropped += 1;
                return false;
            }
            if cue.end > last {
                cue.end = last;
                shortened += 1;
            }
            true
        });
    }
    if *with_words && timed.is_empty() {
        anyhow::bail!(
            "--words needs word times: a transcript, or the words on the timeline (no FILE)"
        );
    }
    let active = match active_color {
        Some(color) => Some(
            dukcut_core::project::Color::try_from(color.clone())
                .map_err(|error| anyhow::anyhow!("--active-color: {error}"))?,
        ),
        None => None,
    };
    // The look every caption shares, checked here so a bad value is named
    // by its flag.
    let mut look = serde_json::Map::new();
    if let Some(font) = font {
        look.insert("font".into(), json!(font));
    }
    for (flag, field, value) in [
        ("--color", "color", color),
        ("--outline-color", "outline_color", outline_color),
    ] {
        if let Some(value) = value {
            let parsed = dukcut_core::project::Color::try_from(value.clone())
                .map_err(|error| anyhow::anyhow!("{flag}: {error}"))?;
            look.insert(field.into(), json!(String::from(parsed)));
        }
    }
    if let Some(outline) = outline {
        anyhow::ensure!(
            (0.0..=1.0).contains(outline),
            "--outline: {outline} is not a fraction of the letter height from 0 to 1"
        );
        look.insert("outline".into(), json!(outline));
    }
    let case = |text: &str| match *upper {
        true => text.to_uppercase(),
        false => text.to_string(),
    };
    let name = file
        .as_ref()
        .map_or("the timeline".into(), |f| f.display().to_string());
    anyhow::ensure!(
        dropped == 0 || !cues.is_empty(),
        "every subtitle of {name} starts after the timeline ends"
    );
    anyhow::ensure!(!cues.is_empty(), "{name} has no subtitles");
    let existing = dukcut_engine::read(project)
        .map(|project| project.tracks.iter().any(|existing| existing.id == *track))
        .unwrap_or(true);
    let mut ops = Vec::new();
    if !existing {
        ops.push(json!({"op": "add_track", "id": track, "kind": "video"}));
    }
    let mut estimated = 0;
    for (number, (cue, said)) in cues.iter().enumerate() {
        let mut style = json!({"content": case(&cue.text), "size": size});
        if !no_background {
            style["background"] = json!("#000000");
        }
        for (field, value) in &look {
            style[field] = value.clone();
        }
        if *with_words {
            let duration = round(cue.end - cue.start);
            let mut local = caption_words(&timed, said, cue.start, duration);
            for word in &mut local {
                word["text"] = json!(case(word["text"].as_str().unwrap_or_default()));
            }
            estimated += said.iter().filter(|&&index| timed[index].3).count();
            // The words are the text: written once.
            style.as_object_mut().unwrap().remove("content");
            style["words"] = json!(local);
            if let Some(karaoke) = karaoke(*caption_style, active) {
                style["karaoke"] = karaoke;
            }
        }
        let clip = json!({
            "id": format!("{track}_{}", number + 1),
            "text": style,
            "start": round(cue.start + offset),
            "duration": round(cue.end - cue.start),
            "position": [0, y],
        });
        ops.push(json!({"op": "add_clip", "track": track, "clip": clip}));
    }
    let ops: Vec<Op> = serde_json::from_value(Value::Array(ops))?;
    let mut notes: Vec<String> = match estimated {
        0 => Vec::new(),
        count => vec![format!(
            "{count} of the words have estimated times (from subtitles or segments, not measured): their highlighting is a guess"
        )],
    };
    if shortened + dropped > 0 {
        let end = ends.unwrap_or_default().0;
        notes.push(match (shortened, dropped) {
            (shortened, 0) => format!(
                "{shortened} caption(s) cut short to end with the timeline at {end:.3}s"
            ),
            (0, dropped) => format!(
                "{dropped} caption(s) left out: they would start after the timeline ends at {end:.3}s"
            ),
            (shortened, dropped) => format!(
                "{shortened} caption(s) cut short and {dropped} left out, to end with the timeline at {end:.3}s"
            ),
        });
    }
    apply_ops(project, &ops, *dry_run, preview.as_deref(), &notes, as_json)
}

/// The subtitles of `file`, or without one those of what is said on the
/// timeline of `project`, and the timed words they are made of (none for
/// subtitles without word times).
fn subtitle_cues(
    project: &Path,
    timeline: Option<&dukcut_core::timeline::Timeline>,
    file: Option<&Path>,
    with_words: bool,
    options: &CueOptions,
) -> Result<(Cues, Timed)> {
    let from_words = |said: Timed| {
        let cues = words::cues_with_words(said.iter().map(|w| (w.0.as_str(), w.1, w.2)), options);
        (cues, said)
    };
    let Some(file) = file else {
        let timeline = match timeline {
            Some(timeline) => timeline,
            None => &load(project)?,
        };
        let (said, _) = words::spoken(timeline);
        anyhow::ensure!(
            !said.is_empty(),
            "nothing is said on the timeline: no clip that is heard plays an asset with a transcript; see `dukcut words`"
        );
        return Ok(from_words(
            said.into_iter()
                .map(|w| (w.text, w.start, w.end, w.estimated))
                .collect(),
        ));
    };
    let text =
        std::fs::read_to_string(file).with_context(|| format!("cannot read {}", file.display()))?;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let fail = |error: String| anyhow::anyhow!("{}: {error}", file.display());
    let plain = |cues: Vec<srt::Cue>| -> (Cues, Timed) {
        let cues = cues.into_iter().map(|cue| (cue, Vec::new())).collect();
        (cues, Vec::new())
    };
    Ok(match transcript::Format::detect(&name, &text) {
        Ok(transcript::Format::Vtt) => plain(srt::parse_vtt(&text).map_err(fail)?),
        Ok(transcript::Format::Dukcut) => {
            let made = Transcript::parse(&text).map_err(fail)?;
            from_words(
                made.words()
                    .map(|w| (w.text.clone(), w.start, w.end, w.estimated))
                    .collect(),
            )
        }
        Ok(transcript::Format::WhisperCpp | transcript::Format::OpenAi) => {
            anyhow::bail!(
                "{} is another tool's transcript; convert it first with `dukcut transcribe <media> --import {}`",
                file.display(),
                file.display()
            )
        }
        // Anything else is read as SubRip, as it always was.
        Ok(transcript::Format::Srt) | Err(_) => {
            anyhow::ensure!(
                !with_words,
                "{} has no word times; --words needs a transcript or the words on the timeline (`dukcut transcribe <media> --import {}` estimates them)",
                file.display(),
                file.display()
            );
            plain(srt::parse(&text).map_err(fail)?)
        }
    })
}

/// The words `said` of a subtitle that starts at `start` (timeline
/// seconds) and lasts `duration`, as a text clip's `words`: in seconds
/// from the clip's start, each ending by the time the next starts.
fn caption_words(timed: &Timed, said: &[usize], start: f64, duration: f64) -> Vec<Value> {
    let mut words: Vec<(String, f64, f64)> = Vec::new();
    for &index in said {
        let (text, from, to, _) = &timed[index];
        let from = round((from - start).max(0.0));
        let to = round(to - start).max(from).min(duration);
        if from >= duration {
            continue;
        }
        if let Some(last) = words.last_mut() {
            // Overlapping times (as recognizers sometimes give) are cut
            // where the next word starts.
            last.2 = last.2.min(from).max(last.1);
            if from < last.2 {
                continue;
            }
        }
        words.push((text.trim().to_string(), from, to));
    }
    words
        .into_iter()
        .map(|(text, start, end)| json!({"text": text, "start": start, "end": end}))
        .collect()
}

/// The `karaoke` of a caption in `style`, `None` for plain.
fn karaoke(style: CaptionStyle, active: Option<dukcut_core::project::Color>) -> Option<Value> {
    let mut karaoke = match style {
        CaptionStyle::Plain => return None,
        CaptionStyle::Karaoke => json!({}),
        CaptionStyle::Pop => json!({"entrance": "pop", "active_scale": 1.1}),
        CaptionStyle::Pill => json!({"active_color": "#ffffff", "active_background": "#7c3aed"}),
    };
    if let Some(color) = active {
        karaoke["active_color"] = json!(String::from(color));
    }
    Some(karaoke)
}
