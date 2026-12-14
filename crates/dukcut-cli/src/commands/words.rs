//! `transcribe`, `correct`, `words` and `subtitles`: what is said, in a media file and
//! on the timeline.

use std::ops::Range;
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

use super::edit::Editing;
use crate::cli::{CaptionStyle, CorrectArgs, SubtitlesArgs, TranscribeArgs};
use crate::common::{Invalid, load, optional_range, round};
use crate::output::{
    self, CorrectedAnswer, Correction, CorrectionRule, CutRanges, CutRangesOp, Exported, Found,
    Line, Match, SpokenWord, SubtitleFormat, Transcribed, Turn, Unheard, UnsureAnswer, UnsureWord,
    WordsAnswer, Yes,
};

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
            crate::progress::stage("transcribing");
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

/// `dukcut correct`.
pub fn correct_command(args: &CorrectArgs, as_json: bool) -> Result<()> {
    if args.speaker.is_some()
        || !args.rename.is_empty()
        || !args.name.is_empty()
        || args.by_channel.is_some()
    {
        return super::speakers::label_command(args, as_json);
    }
    let CorrectArgs {
        transcript: given,
        replace,
        unsure,
        dry_run,
        output: out,
        ..
    } = args;
    let invalid = |message: String, hint: &str| -> anyhow::Error {
        let issue = Issue {
            hint: Some(hint.into()),
            ..Issue::new("invalid_argument", "", message)
        };
        Invalid::from(issue).into()
    };
    // Rules are checked before anything is read.
    let rules = replace
        .iter()
        .map(|rule| transcript::Replacement::parse(rule))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| {
            invalid(
                format!("--replace {error}"),
                "write --replace 'FROM=TO', e.g. 'de grefg=TheGrefg', or 'um=' to remove the words",
            )
        })?;
    if let Some(below) = unsure
        && !(0.0..=1.0).contains(below)
    {
        return Err(invalid(
            format!("--unsure {below}: a probability is from 0 to 1"),
            "e.g. --unsure 0.5",
        ));
    }
    let file = transcript_file(given);
    let mut made = read_transcript(&file)?;
    if let Some(below) = *unsure {
        return print_unsure(&made, &file, below, as_json);
    }
    let mut counts = Vec::new();
    let mut changes = Vec::new();
    for (index, rule) in rules.iter().enumerate() {
        let done = made.replace(rule);
        counts.push(CorrectionRule {
            from: rule.from.clone(),
            to: rule.to.clone(),
            count: done.len(),
        });
        changes.extend(done.into_iter().map(|change| Correction {
            rule: index,
            start: change.start,
            end: change.end,
            from: change.from,
            to: change.to,
        }));
    }
    let output = out.clone().unwrap_or_else(|| file.clone());
    let saved = !dry_run && (!changes.is_empty() || out.is_some());
    if saved {
        write_checked(&output, &made.to_json())?;
    }
    let mut notes = Vec::new();
    if !changes.is_empty() {
        notes.push(
            "captions added with `dukcut subtitles` before this keep the old spelling: to redo them, remove their track (dukcut edit PROJECT '{\"op\":\"remove_track\",\"id\":\"subs\"}') and run `dukcut subtitles PROJECT` again".to_string(),
        );
    }
    if as_json {
        output::print(&CorrectedAnswer {
            ok: Yes,
            file,
            output,
            saved,
            replacements: changes.len(),
            rules: counts,
            changes,
            notes,
        });
        return Ok(());
    }
    for change in &changes {
        let to = match change.to.is_empty() {
            true => "(removed)",
            false => change.to.as_str(),
        };
        println!("{:>10.3}  {} -> {to}", change.start, change.from);
    }
    for rule in counts.iter().filter(|rule| rule.count == 0) {
        println!("not found  {:?}", rule.from);
    }
    let count = match changes.len() {
        1 => "1 replacement".to_string(),
        count => format!("{count} replacements"),
    };
    match (saved, *dry_run) {
        (true, _) => println!("corrected  {}  {count}", output.display()),
        (false, true) => println!("dry run  {}  {count}, nothing written", file.display()),
        (false, false) => println!("unchanged  {}  {count}", file.display()),
    }
    notes.iter().for_each(|note| println!("note  {note}"));
    Ok(())
}

/// The transcript `given` names: the file itself, or for a media file the
/// transcript `transcribe` writes beside it.
pub(crate) fn transcript_file(given: &Path) -> PathBuf {
    let mut beside = given.as_os_str().to_owned();
    beside.push(".transcript.json");
    let beside = PathBuf::from(beside);
    let json = given
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
    match !json && beside.is_file() {
        true => beside,
        false => given.to_path_buf(),
    }
}

/// Reads and checks the transcript at `file`.
pub(crate) fn read_transcript(file: &Path) -> Result<Transcript> {
    let text =
        std::fs::read_to_string(file).with_context(|| format!("cannot read {}", file.display()))?;
    Transcript::parse(&text).map_err(|error| {
        anyhow::anyhow!(
            "{}: {error} (`dukcut transcribe <media> --import FILE` converts other tools' transcripts)",
            file.display()
        )
    })
}

/// Writes a transcript to `path` through a file beside it, read back and
/// checked as a transcript before it takes the place of `path`.
pub(crate) fn write_checked(path: &Path, text: &str) -> Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temporary = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let written = std::fs::write(&temporary, text)
        .with_context(|| format!("cannot write {}", temporary.display()))
        .and_then(|()| {
            let back = std::fs::read_to_string(&temporary)
                .with_context(|| format!("cannot read {}", temporary.display()))?;
            Transcript::parse(&back).map_err(|error| {
                anyhow::anyhow!("the corrected transcript is not valid: {error}")
            })?;
            std::fs::rename(&temporary, path)
                .with_context(|| format!("cannot write {}", path.display()))
        });
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

/// `dukcut correct --unsure`.
fn print_unsure(made: &Transcript, file: &Path, below: f64, as_json: bool) -> Result<()> {
    let rated = made.words().filter(|w| w.probability.is_some()).count();
    let unsure = made.unsure(below);
    if as_json {
        output::print(&UnsureAnswer {
            ok: Yes,
            file: file.to_path_buf(),
            below,
            rated,
            words: unsure
                .into_iter()
                .map(|entry| UnsureWord {
                    probability: entry.word.probability.unwrap_or_default(),
                    text: entry.word.text,
                    start: entry.word.start,
                    end: entry.word.end,
                    before: entry.before,
                    after: entry.after,
                })
                .collect(),
        });
        return Ok(());
    }
    for entry in &unsure {
        let p = entry.word.probability.unwrap_or_default();
        let line = format!("{} [{}] {}", entry.before, entry.word.text, entry.after);
        println!("{:>10.3}  {p:.2}  {}", entry.word.start, line.trim());
    }
    match (rated, unsure.len()) {
        (0, _) => println!(
            "no word of {} has a probability: only speech recognition gives one",
            file.display()
        ),
        (_, 0) => println!("no word under {below}, of {rated}"),
        (_, count) => println!("{count} of {rated} words under {below}"),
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
            // As JSON lines, the count is the seconds of sound heard.
            if crate::progress::json() {
                crate::progress::total(total, "seconds", 1000.0);
                crate::progress::reached(done);
                return;
            }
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

/// What `dukcut words` looks for, and whether to answer with the cut
/// that removes it.
pub struct Finding<'a> {
    pub phrases: &'a [String],
    pub fillers: bool,
    pub cut: bool,
    pub pad: f64,
    /// Only the words of these speakers (ids or names); all when empty.
    pub speakers: &'a [String],
    /// Print the words as a dialogue, turn by turn.
    pub dialogue: bool,
}

impl Finding<'_> {
    fn any(&self) -> bool {
        !self.phrases.is_empty() || self.fillers
    }
}

/// `dukcut words`.
pub fn words_command(
    project: &Path,
    range: &Option<String>,
    clip: &Option<String>,
    finding: &Finding,
    as_json: bool,
) -> Result<()> {
    let invalid = |message: &str, hint: &str| -> anyhow::Error {
        let issue = Issue {
            hint: Some(hint.into()),
            ..Issue::new("invalid_argument", "", message)
        };
        Invalid::from(issue).into()
    };
    if finding.cut && !finding.any() {
        return Err(invalid(
            "--cut removes what --find or --fillers finds; neither was given",
            "e.g. dukcut words PROJECT --fillers --cut, or --find um --find uh --cut",
        ));
    }
    if !(finding.pad.is_finite() && finding.pad >= 0.0) {
        return Err(invalid(
            &format!("--pad {}: seconds of air, 0 or more", finding.pad),
            "e.g. --pad 0.05",
        ));
    }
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
    // Indices into `all` of the words asked about.
    let picked: Vec<usize> = (0..all.len())
        .filter(|&index| {
            let word = &all[index];
            range.is_none_or(|(a, b)| word.end > a && word.start < b)
                && clip
                    .as_ref()
                    .is_none_or(|id| word.clip == *id || word.via.contains(id))
                && (finding.speakers.is_empty()
                    || super::speakers::wanted(
                        word.speaker.as_deref(),
                        word.speaker_name.as_deref(),
                        finding.speakers,
                    ))
        })
        .collect();
    if !finding.speakers.is_empty() && !all.iter().any(|word| word.speaker.is_some()) {
        let issue = Issue {
            hint: Some("say who speaks with `dukcut correct TRANSCRIPT --speaker ID`, or merge one transcript per person with `dukcut transcripts merge`".into()),
            ..Issue::new("invalid_argument", "", "--speaker: no transcript on the timeline says who speaks")
        };
        return Err(Invalid::from(issue).into());
    }
    if finding.any() {
        let languages = languages(&timeline);
        return print_found(&all, &picked, &languages, finding, as_json);
    }
    let picked: Vec<Spoken> = picked.into_iter().map(|index| all[index].clone()).collect();
    let unheard: Vec<_> = unheard
        .into_iter()
        .filter(|entry| {
            clip.as_ref()
                .is_none_or(|id| entry.clip == *id || entry.via.contains(id))
        })
        .collect();
    print_words(as_json, &picked, &unheard, finding.dialogue);
    Ok(())
}

/// The language of each asset's transcript, by asset id.
fn languages(
    timeline: &dukcut_core::timeline::Timeline,
) -> std::collections::HashMap<String, Option<String>> {
    timeline
        .all_clips()
        .into_iter()
        .filter_map(|(_, clip)| match &clip.source {
            dukcut_core::timeline::Source::Media(media) => {
                let transcript = media.transcript.as_ref()?;
                Some((media.asset.clone(), transcript.language.clone()))
            }
            _ => None,
        })
        .collect()
}

/// `--find` and `--fillers`: where each is said, and with `--cut` the edit
/// that removes them. `all` is every word on the timeline, `picked` the
/// indices of those `--range` and `--clip` keep.
fn print_found(
    all: &[Spoken],
    picked: &[usize],
    languages: &std::collections::HashMap<String, Option<String>>,
    finding: &Finding,
    as_json: bool,
) -> Result<()> {
    let who = |word: &Spoken| match word.via.is_empty() {
        true => word.clip.clone(),
        false => format!("{}/{}", word.via.join("/"), word.clip),
    };
    let said: Vec<&Spoken> = picked.iter().map(|&index| &all[index]).collect();
    // Each match as the phrase and the range of its words in `said`.
    let mut found: Vec<(String, Range<usize>)> = Vec::new();
    let texts: Vec<&str> = said.iter().map(|word| word.text.as_str()).collect();
    for phrase in finding.phrases {
        found.extend(
            words::find_in(&texts, phrase)
                .into_iter()
                .map(|range| (phrase.clone(), range)),
        );
    }
    let mut notes = Vec::new();
    if finding.fillers {
        for (index, word) in said.iter().enumerate() {
            let language = languages.get(&word.asset).cloned().flatten();
            if let Some(filler) = words::filler(&word.text, language.as_deref()) {
                found.push((filler.to_string(), index..index + 1));
            }
        }
        // Assets whose words were looked through without a list of their own.
        let mut without: Vec<String> = said
            .iter()
            .map(|word| word.asset.clone())
            .filter(|asset| {
                let language = languages.get(asset).cloned().flatten();
                !words::fillers(language.as_deref()).1
            })
            .collect();
        without.sort();
        without.dedup();
        for asset in without {
            let why = match languages.get(&asset).cloned().flatten() {
                Some(language) => format!("is in {language:?}, which has no list of fillers"),
                None => "names no language".to_string(),
            };
            notes.push(format!(
                "the transcript of asset {asset} {why}: --fillers looked for {} only",
                words::NEUTRAL_FILLERS.join(", ")
            ));
        }
    }
    // The same words found twice (`--find um --fillers`) are one match.
    found.sort_by_key(|a| (a.1.start, a.1.end));
    found.dedup_by(|a, b| a.1 == b.1);
    let mut matches = Vec::new();
    let mut guessed = 0;
    let mut dropped = Vec::new();
    for (phrase, range) in found {
        let words = &said[range.clone()];
        let (first, last) = (picked[range.start], picked[range.end - 1]);
        let (before, after) = words::neighbours(all, first, last);
        let (start, end) = (words[0].start, words[words.len() - 1].end);
        let cut = words::cut_range(start, end, before, after, finding.pad);
        match cut {
            Some(_) => guessed += words.iter().filter(|w| w.estimated || w.partial).count(),
            None => dropped.push(format!("{start:.3}s")),
        }
        let mut clips: Vec<String> = words.iter().map(|word| who(word)).collect();
        clips.dedup();
        let text: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
        matches.push(Match {
            phrase,
            start,
            end,
            clips,
            text: text.join(" "),
            previous_end: before.map(|side| side.edge),
            next_start: after.map(|side| side.edge),
            cut,
            words: words.iter().map(|word| SpokenWord::from(*word)).collect(),
        });
    }
    if !dropped.is_empty() {
        notes.push(format!(
            "not cut: {} match(es) at {}, with words closer than --pad {} on both sides",
            dropped.len(),
            dropped.join(", "),
            finding.pad
        ));
    }
    if guessed > 0 {
        notes.push(format!(
            "{guessed} of the words cut have guessed times (estimated, or partial: an edit cut into them): listen to those cuts"
        ));
    }
    if !finding.cut {
        if as_json {
            output::print(&Found {
                ok: Yes,
                matches,
                op: None,
                removed: None,
                notes,
            });
            return Ok(());
        }
        for found in &matches {
            println!(
                "{:>9.3}-{:.3}  {}  {}",
                found.start,
                found.end,
                found.clips.join(","),
                found.text
            );
        }
        match matches.len() {
            0 => println!("not found"),
            1 => println!("1 match"),
            count => println!("{count} matches"),
        }
        notes.iter().for_each(|note| println!("note  {note}"));
        return Ok(());
    }
    let looked_for = {
        let mut asked: Vec<String> = finding.phrases.iter().map(|p| format!("{p:?}")).collect();
        if finding.fillers {
            asked.push("fillers".into());
        }
        asked.join(", ")
    };
    anyhow::ensure!(
        !matches.is_empty(),
        "nothing to cut: no match for {looked_for}"
    );
    // In order, overlapping and touching ones joined, as cut_ranges would.
    let mut ranges: Vec<[f64; 2]> = matches.iter().filter_map(|found| found.cut).collect();
    anyhow::ensure!(
        !ranges.is_empty(),
        "nothing to cut: --pad {} leaves nothing of the {} match(es) of {looked_for}",
        finding.pad,
        matches.len()
    );
    ranges.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut joined: Vec<[f64; 2]> = Vec::new();
    for [start, end] in ranges {
        match joined.last_mut() {
            Some(last) if start <= last[1] => last[1] = last[1].max(end),
            _ => joined.push([start, end]),
        }
    }
    let removed = round(joined.iter().map(|[start, end]| end - start).sum());
    let op = CutRanges {
        op: CutRangesOp::CutRanges,
        ranges: joined,
    };
    if as_json {
        output::print(&Found {
            ok: Yes,
            matches,
            op: Some(op),
            removed: Some(removed),
            notes,
        });
        return Ok(());
    }
    // The op alone on stdout, to give to `dukcut edit`; the rest is for
    // whoever reads it.
    let line = serde_json::to_string(&op)?;
    println!("{line}");
    let count = match matches.len() {
        1 => "1 match".to_string(),
        count => format!("{count} matches"),
    };
    eprintln!(
        "cut  {count} in {} range(s), {removed:.3}s out of every track",
        op.ranges.len()
    );
    notes.iter().for_each(|note| eprintln!("note  {note}"));
    Ok(())
}

/// The words as turns of a dialogue: a new turn wherever the speaker
/// changes (and where the clip changes, for words no transcript gives a
/// speaker).
fn turns(said: &[Spoken]) -> Vec<Turn> {
    let mut turns: Vec<Turn> = Vec::new();
    for (index, word) in said.iter().enumerate() {
        let joins = index > 0 && {
            let before = &said[index - 1];
            before.speaker == word.speaker && (word.speaker.is_some() || before.clip == word.clip)
        };
        match turns.last_mut() {
            Some(turn) if joins => {
                turn.end = word.end;
                turn.text.push(' ');
                turn.text.push_str(&word.text);
            }
            _ => turns.push(Turn {
                speaker: word.speaker.clone(),
                name: word.speaker_name.clone(),
                start: word.start,
                end: word.end,
                text: word.text.clone(),
            }),
        }
    }
    turns
}

/// `75.2` as `1:15`, `3725` as `1:02:05`.
fn minutes(seconds: f64) -> String {
    let whole = seconds.max(0.0).floor() as u64;
    match whole >= 3600 {
        true => format!("{}:{:02}:{:02}", whole / 3600, whole / 60 % 60, whole % 60),
        false => format!("{}:{:02}", whole / 60, whole % 60),
    }
}

/// Prints the words `dukcut words` lists, line by line.
fn print_words(as_json: bool, said: &[Spoken], unheard: &[words::Unheard], dialogue: bool) {
    let who = |word: &Spoken| match word.via.is_empty() {
        true => word.clip.clone(),
        false => format!("{}/{}", word.via.join("/"), word.clip),
    };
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
                    speaker: said[line.words.start].speaker.clone(),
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
            turns: dialogue.then(|| turns(said)),
        });
        return;
    }
    if dialogue {
        for (index, turn) in turns(said).iter().enumerate() {
            if index > 0 {
                println!();
            }
            let who = turn.name.as_deref().unwrap_or("(unknown)");
            println!("{who} {}  {}", minutes(turn.start), turn.text);
        }
        if said.is_empty() {
            println!("no words");
        }
        return;
    }
    for line in &lines {
        let words = &said[line.words.clone()];
        let text: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
        let note = match words.iter().any(|w| w.estimated) {
            true => "  (times estimated)",
            false => "",
        };
        let speaker = match &words[0].speaker_name {
            Some(name) => format!("{name}: "),
            None => String::new(),
        };
        println!(
            "{:>9.3}  {}  {speaker}{}{note}",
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
/// transcript: text, start, end, whether the time is a guess, and who
/// says it.
type Timed = Vec<(String, f64, f64, bool, Option<String>)>;

/// The speakers of the transcripts the cues come from, by id.
type Speakers = std::collections::BTreeMap<String, transcript::Speaker>;

/// Subtitles, each with the indices of its words in the [`Timed`] words.
type Cues = Vec<(srt::Cue, Vec<usize>)>;

/// Subtitles placed on the timeline, cut to end with it.
struct Placed {
    cues: Cues,
    timed: Timed,
    speakers: Speakers,
    /// Where the timeline ends, and the length of a frame, in seconds.
    ends: Option<(f64, f64)>,
    /// Subtitles cut short to end with the timeline.
    shortened: usize,
    /// Subtitles left out: they would start after it ends.
    dropped: usize,
}

/// The subtitles of `args.file`, or without one those of the words on
/// the timeline, as `dukcut subtitles` places them: broken into cues by
/// `--pause`, `--max-chars` and `--max-words`, shifted by `--offset`, and
/// none past the end of the timeline. `--export` makes its cues here too,
/// so a file and the captions made with the same flags agree.
fn placed_cues(
    args: &SubtitlesArgs,
    timeline: Option<&dukcut_core::timeline::Timeline>,
) -> Result<Placed> {
    let options = CueOptions {
        max_chars: args.max_chars,
        max_words: args.max_words,
        pause: args.pause,
        ..CueOptions::default()
    };
    let offset = args.offset;
    let (mut cues, timed, speakers) = subtitle_cues(
        &args.project,
        timeline,
        args.file.as_deref(),
        args.words,
        &options,
    )?;
    let ends = timeline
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
    if args.words && timed.is_empty() {
        anyhow::bail!(
            "--words needs word times: a transcript, or the words on the timeline (no FILE)"
        );
    }
    let name = args
        .file
        .as_ref()
        .map_or("the timeline".into(), |f| f.display().to_string());
    anyhow::ensure!(
        dropped == 0 || !cues.is_empty(),
        "every subtitle of {name} starts after the timeline ends"
    );
    anyhow::ensure!(!cues.is_empty(), "{name} has no subtitles");
    Ok(Placed {
        cues,
        timed,
        speakers,
        ends,
        shortened,
        dropped,
    })
}

/// What `placed_cues` cut at the end of the timeline, said as a note.
fn end_note(placed: &Placed) -> Option<String> {
    let end = placed.ends.unwrap_or_default().0;
    Some(match (placed.shortened, placed.dropped) {
        (0, 0) => return None,
        (shortened, 0) => {
            format!("{shortened} caption(s) cut short to end with the timeline at {end:.3}s")
        }
        (0, dropped) => format!(
            "{dropped} caption(s) left out: they would start after the timeline ends at {end:.3}s"
        ),
        (shortened, dropped) => format!(
            "{shortened} caption(s) cut short and {dropped} left out, to end with the timeline at {end:.3}s"
        ),
    })
}

/// `dukcut subtitles`.
pub fn subtitles_command(args: &SubtitlesArgs, as_json: bool) -> Result<()> {
    if let Some(out) = &args.export {
        return export_subtitles(args, out, as_json);
    }
    if args.check {
        return super::cues::check_command(args, as_json);
    }
    let SubtitlesArgs {
        project,
        track,
        use_style,
        size,
        y,
        offset,
        no_background,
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
        ..
    } = args;
    // A style that does not exist is named before anything is worked out.
    let editing = Editing::open(project, *dry_run)?;
    let read = editing.project();
    if let (Some(name), Ok(read)) = (use_style, &read)
        && !read.styles.contains_key(name)
    {
        let known: Vec<&str> = read.styles.keys().map(String::as_str).collect();
        let issue = Issue {
            hint: Some(match known.is_empty() {
                true => r#"the project has no styles; define one first: {"op": "add_style", "id": "caption", "fields": {"size": 0.07}}"#.into(),
                false => format!("styles: {}", known.join(", ")),
            }),
            ..Issue::new("unknown_style", "", format!("--use {name}: no style named {name:?}"))
        };
        return Err(Invalid::from(issue).into());
    }
    // Captions of a speaker with a style of their own.
    let mut by_speaker: Vec<(String, String)> = Vec::new();
    for given in &args.use_speaker {
        match given.split_once('=') {
            Some((id, style)) if !id.trim().is_empty() && !style.trim().is_empty() => {
                by_speaker.push((id.trim().to_string(), style.trim().to_string()))
            }
            _ => {
                let issue = Issue {
                    hint: Some("e.g. --use-speaker ana=host".into()),
                    ..Issue::new(
                        "invalid_argument",
                        "",
                        format!("--use-speaker {given:?}: write ID=STYLE"),
                    )
                };
                return Err(Invalid::from(issue).into());
            }
        }
    }
    // A translation is checked before it is used.
    let mut notes = super::cues::checked_notes(args)?;
    // A cue file says its language, which its track keeps.
    let language = args.language.clone().or_else(|| {
        let file = args.file.as_ref()?;
        let text = std::fs::read_to_string(file).ok()?;
        dukcut_core::cues::CueFile::detect(&text)
            .then(|| super::cues::file_language(file))
            .flatten()
    });
    // Where the timeline ends before the captions are added: they must not
    // run past it (a caption's shortest length would otherwise lengthen the
    // video with frames of text over nothing).
    let timeline = load(project).ok();
    let placed = placed_cues(args, timeline.as_ref())?;
    let (cues, timed) = (&placed.cues, &placed.timed);
    // The style each speaker's captions use, and their color.
    let speaker_name = |id: &str| {
        placed
            .speakers
            .get(id)
            .and_then(|speaker| speaker.name.clone())
            .unwrap_or_else(|| id.to_string())
    };
    let speaker_style = |id: &str| -> Option<String> {
        let name = speaker_name(id);
        by_speaker
            .iter()
            .find(|(want, _)| want.eq_ignore_ascii_case(id) || want.eq_ignore_ascii_case(&name))
            .map(|(_, style)| style.clone())
            .or_else(|| placed.speakers.get(id).and_then(|s| s.style.clone()))
    };
    if let Ok(read) = &read {
        let mut wanted: Vec<(String, String)> = by_speaker
            .iter()
            .map(|(id, style)| (format!("--use-speaker {id}={style}"), style.clone()))
            .collect();
        for (id, speaker) in &placed.speakers {
            if let Some(style) = &speaker.style {
                wanted.push((format!("speaker {id} of the transcript"), style.clone()));
            }
        }
        if let Some((what, style)) = wanted
            .into_iter()
            .find(|(_, style)| !read.styles.contains_key(style))
        {
            let known: Vec<&str> = read.styles.keys().map(String::as_str).collect();
            let issue = Issue {
                hint: Some(match known.is_empty() {
                    true => format!(
                        r##"the project has no styles; define it first: {{"op": "add_style", "id": "{style}", "fields": {{"color": "#ffd166"}}}}"##
                    ),
                    false => format!("styles: {}", known.join(", ")),
                }),
                ..Issue::new(
                    "unknown_style",
                    "",
                    format!("{what}: no style named {style:?}"),
                )
            };
            return Err(Invalid::from(issue).into());
        }
        for (id, _) in &by_speaker {
            let said = cues.iter().any(|(cue, _)| {
                cue.speaker.as_deref().is_some_and(|speaker| {
                    speaker.eq_ignore_ascii_case(id)
                        || speaker_name(speaker).eq_ignore_ascii_case(id)
                })
            });
            if !said {
                notes.push(format!("--use-speaker {id}: no caption is said by {id:?}"));
            }
        }
    }
    let mut speaker_colors = std::collections::BTreeMap::new();
    for (id, speaker) in &placed.speakers {
        if let Some(value) = &speaker.color {
            let parsed = dukcut_core::project::Color::try_from(value.clone())
                .map_err(|error| anyhow::anyhow!("speaker {id}'s color: {error}"))?;
            speaker_colors.insert(id.clone(), String::from(parsed));
        }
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
    let existing = read
        .as_ref()
        .map(|project| project.tracks.iter().any(|existing| existing.id == *track))
        .unwrap_or(true);
    if let (Some(language), Ok(project)) = (&language, &read) {
        let others: Vec<String> = project
            .tracks
            .iter()
            .filter(|other| other.id != *track && !other.clips.is_empty())
            .filter_map(|other| {
                let theirs = other.language.as_ref()?;
                (theirs != language).then(|| format!("{} ({theirs})", other.id))
            })
            .collect();
        if !others.is_empty() {
            notes.push(format!(
                "the captions of {} are drawn too: to render one language per video, give each a variant that removes the other tracks (see docs/variants.md), or export them as subtitle files with --export",
                others.join(", ")
            ));
        }
    }
    // With a style, the clips carry only what the flags given say; the
    // style is the rest of their look.
    let size = match use_style {
        Some(_) => *size,
        None => Some(size.unwrap_or(0.05)),
    };
    let caption_style = match (use_style, caption_style, active_color) {
        (Some(_), None, None) => None,
        (_, style, _) => Some(style.unwrap_or(CaptionStyle::Karaoke)),
    };
    let mut ops = Vec::new();
    if !existing {
        ops.push(json!({"op": "add_track", "id": track, "kind": "video"}));
    }
    if let Some(language) = &language {
        ops.push(json!({"op": "set_track", "track": track, "fields": {"language": language}}));
    }
    let mut estimated = 0;
    for (number, (cue, said)) in cues.iter().enumerate() {
        let speaker = cue.speaker.as_deref();
        let prefix = match (args.names, speaker) {
            (true, Some(id)) => format!("{}: ", speaker_name(id).to_uppercase()),
            _ => String::new(),
        };
        let mut style = json!({"content": format!("{prefix}{}", case(&cue.text))});
        // A speaker's style takes the place of --use for their captions.
        let own = speaker.and_then(speaker_style);
        let chosen = own.as_ref().or(use_style.as_ref());
        if let Some(name) = chosen {
            style["style"] = json!(name);
        }
        let size = match (own.is_some(), size) {
            (true, _) => args.size,
            (false, size) => size,
        };
        if let Some(size) = size {
            style["size"] = json!(size);
        }
        if !no_background && chosen.is_none() {
            style["background"] = json!("#000000");
        }
        if let Some(color) = speaker.and_then(|id| speaker_colors.get(id))
            && own.is_none()
        {
            style["color"] = json!(color);
        }
        for (field, value) in &look {
            style[field] = value.clone();
        }
        if *with_words {
            let duration = round(cue.end - cue.start);
            let mut local = caption_words(timed, said, cue.start, duration);
            for word in &mut local {
                word["text"] = json!(case(word["text"].as_str().unwrap_or_default()));
            }
            estimated += said.iter().filter(|&&index| timed[index].3).count();
            // The words are the text: written once.
            style.as_object_mut().unwrap().remove("content");
            style["words"] = json!(local);
            let caption_style = match (own.is_some(), args.style, active_color) {
                (true, None, None) => None,
                _ => caption_style,
            };
            if let Some(karaoke) = caption_style.and_then(|style| karaoke(style, active)) {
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
    if estimated > 0 {
        notes.push(format!(
            "{estimated} of the words have estimated times (from subtitles or segments, not measured): their highlighting is a guess"
        ));
    }
    notes.extend(end_note(&placed));
    editing.apply_ops(&ops, preview.as_deref(), &notes, as_json)
}

/// `dukcut subtitles --export`: the subtitles of the timeline (or of
/// FILE) written to an .srt, .vtt or .json cue file; the project is left
/// as it is.
fn export_subtitles(args: &SubtitlesArgs, out: &Path, as_json: bool) -> Result<()> {
    let extension = out
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase());
    let format = match extension.as_deref() {
        Some("srt") => SubtitleFormat::Srt,
        Some("vtt") => SubtitleFormat::Vtt,
        Some("json") => SubtitleFormat::Json,
        _ => {
            let issue = Issue {
                hint: Some("name a file ending in .srt, .vtt or .json".into()),
                ..Issue::new(
                    "invalid_argument",
                    "",
                    format!(
                        "--export {}: the format is picked by the extension, .srt, .vtt or .json (cues to translate)",
                        out.display()
                    ),
                )
            };
            return Err(Invalid::from(issue).into());
        }
    };
    let timeline = load(&args.project)?;
    let range = optional_range(&timeline, &args.range)?;
    let project = dukcut_engine::read(&args.project).ok();
    let (mut cues, notes, speakers, language) = match &args.from {
        Some(track) => {
            let language = project
                .as_ref()
                .and_then(|project| project.tracks.iter().find(|t| t.id == *track))
                .and_then(|track| track.language.clone());
            (
                track_cues(&timeline, track)?,
                Vec::new(),
                Speakers::new(),
                language,
            )
        }
        None => {
            let placed = placed_cues(args, Some(&timeline))?;
            let notes = end_note(&placed).into_iter().collect();
            let language = match &args.file {
                Some(file) => super::cues::file_language(file),
                None => timeline_language(&timeline),
            };
            (
                placed.cues.into_iter().map(|(cue, _)| cue).collect(),
                notes,
                placed.speakers,
                language,
            )
        }
    };
    if args.upper {
        cues.iter_mut()
            .for_each(|cue| cue.text = cue.text.to_uppercase());
    }
    if let Some((from, to)) = range {
        // Times from the start of the range, as in the video `render
        // --range` makes of it.
        cues = cues
            .into_iter()
            .filter(|cue| cue.end > from && cue.start < to)
            .map(|cue| srt::Cue {
                start: cue.start.max(from) - from,
                end: cue.end.min(to) - from,
                ..cue
            })
            .collect();
    }
    let mut cues = srt::tidy(&cues);
    anyhow::ensure!(
        !cues.is_empty(),
        "no subtitles within --range {}",
        args.range.as_deref().unwrap_or_default()
    );
    if format != SubtitleFormat::Json {
        // Players show each line as it is: long ones are broken here, and
        // speakers are named as the transcript names them.
        let limits = dukcut_core::cues::Limits::default();
        for cue in &mut cues {
            cue.text = dukcut_core::cues::wrap(&cue.text, limits.line(&cue.text)).join("\n");
            if let Some(id) = &cue.speaker {
                let name = speakers.get(id).and_then(|speaker| speaker.name.clone());
                cue.speaker = Some(name.unwrap_or_else(|| id.clone()));
            }
        }
    }
    let text = match format {
        SubtitleFormat::Srt => srt::write(&cues),
        SubtitleFormat::Vtt => srt::write_vtt(&cues),
        SubtitleFormat::Json => dukcut_core::cues::CueFile::of(&cues, language.clone()).to_json(),
    };
    std::fs::write(out, text).with_context(|| format!("cannot write {}", out.display()))?;
    let end = cues.last().map_or(0.0, |cue| cue.end);
    if as_json {
        output::print(&Exported {
            ok: Yes,
            output: out.to_path_buf(),
            format,
            cues: cues.len(),
            end,
            language,
            notes,
        });
    } else {
        println!(
            "subtitles  {}  {} cues to {end:.3}s",
            out.display(),
            cues.len()
        );
        notes.iter().for_each(|note| println!("note  {note}"));
    }
    Ok(())
}

/// The text clips of `track` as cues: each clip's content (or its words
/// joined) while the clip is on the timeline.
fn track_cues(timeline: &dukcut_core::timeline::Timeline, track: &str) -> Result<Vec<srt::Cue>> {
    let has_text = |clips: &[dukcut_core::timeline::Clip]| {
        clips
            .iter()
            .any(|clip| matches!(clip.source, dukcut_core::timeline::Source::Text { .. }))
    };
    let with_text: Vec<&str> = timeline
        .tracks
        .iter()
        .filter(|track| has_text(&track.clips))
        .map(|track| track.id.as_str())
        .collect();
    let hint = match with_text.is_empty() {
        true => "no track has text clips; `dukcut subtitles PROJECT` adds them, or leave out --from to export the words on the timeline".to_string(),
        false => format!("tracks with text clips: {}", with_text.join(", ")),
    };
    let fail = |message: String| -> anyhow::Error {
        let issue = Issue {
            hint: Some(hint.clone()),
            ..Issue::new("invalid_argument", "", message)
        };
        Invalid::from(issue).into()
    };
    let Some(found) = timeline.tracks.iter().find(|found| found.id == track) else {
        return Err(fail(format!("--from {track}: no track named {track:?}")));
    };
    let seconds = |frame: i64| timeline.fps.frame_time(frame).as_secs_f64();
    let cues: Vec<srt::Cue> = found
        .clips
        .iter()
        .filter_map(|clip| match &clip.source {
            dukcut_core::timeline::Source::Text { text, .. } => Some(srt::Cue {
                start: seconds(clip.start_frame),
                end: seconds(clip.end_frame),
                text: match text.content.trim().is_empty() {
                    true => dukcut_core::project::joined(&text.words),
                    false => text.content.clone(),
                },
                speaker: None,
            }),
            _ => None,
        })
        .filter(|cue| !cue.text.trim().is_empty())
        .collect();
    if cues.is_empty() {
        return Err(fail(format!("--from {track}: the track has no text clips")));
    }
    Ok(cues)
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
) -> Result<(Cues, Timed, Speakers)> {
    let from_words = |said: Timed, speakers: Speakers| {
        let cues = words::cues_of_speakers(
            said.iter()
                .map(|w| (w.0.as_str(), w.1, w.2, w.4.as_deref())),
            options,
        );
        (cues, said, speakers)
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
                .map(|w| (w.text, w.start, w.end, w.estimated, w.speaker))
                .collect(),
            timeline_speakers(timeline),
        ));
    };
    let text =
        std::fs::read_to_string(file).with_context(|| format!("cannot read {}", file.display()))?;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let fail = |error: String| anyhow::anyhow!("{}: {error}", file.display());
    let plain = |cues: Vec<srt::Cue>| -> (Cues, Timed, Speakers) {
        let cues = cues.into_iter().map(|cue| (cue, Vec::new())).collect();
        (cues, Vec::new(), Speakers::new())
    };
    if dukcut_core::cues::CueFile::detect(&text) {
        anyhow::ensure!(
            !with_words,
            "{} is a cue file, without word times; --words needs a transcript or the words on the timeline",
            file.display()
        );
        let cues = dukcut_core::cues::CueFile::parse(&text).map_err(fail)?;
        // Its speakers are the ids of the transcripts it was exported from.
        let (cues, timed, _) = plain(cues.subtitles());
        let speakers = match timeline {
            Some(timeline) => timeline_speakers(timeline),
            None => load(project)
                .map(|t| timeline_speakers(&t))
                .unwrap_or_default(),
        };
        return Ok((cues, timed, speakers));
    }
    Ok(match transcript::Format::detect(&name, &text) {
        Ok(transcript::Format::Vtt) => plain(srt::parse_vtt(&text).map_err(fail)?),
        Ok(transcript::Format::Dukcut) => {
            let made = Transcript::parse(&text).map_err(fail)?;
            from_words(
                made.words_said()
                    .map(|(w, speaker)| {
                        (
                            w.text.clone(),
                            w.start,
                            w.end,
                            w.estimated,
                            speaker.map(String::from),
                        )
                    })
                    .collect(),
                made.speakers.clone(),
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

/// The language every transcript of the timeline's assets names, when
/// they name one and the same.
fn timeline_language(timeline: &dukcut_core::timeline::Timeline) -> Option<String> {
    let mut found: Option<Option<String>> = None;
    for (_, clip) in timeline.all_clips() {
        if let dukcut_core::timeline::Source::Media(media) = &clip.source
            && let Some(transcript) = &media.transcript
        {
            match &found {
                None => found = Some(transcript.language.clone()),
                Some(language) if *language != transcript.language => return None,
                _ => {}
            }
        }
    }
    found.flatten()
}

/// The speakers the transcripts of the timeline's assets name, by id:
/// the first entry for an id wins.
fn timeline_speakers(timeline: &dukcut_core::timeline::Timeline) -> Speakers {
    let mut speakers = Speakers::new();
    for (_, clip) in timeline.all_clips() {
        if let dukcut_core::timeline::Source::Media(media) = &clip.source
            && let Some(transcript) = &media.transcript
        {
            for (id, speaker) in &transcript.speakers {
                speakers
                    .entry(id.clone())
                    .or_insert_with(|| speaker.clone());
            }
        }
    }
    speakers
}

/// The words `said` of a subtitle that starts at `start` (timeline
/// seconds) and lasts `duration`, as a text clip's `words`: in seconds
/// from the clip's start, each ending by the time the next starts.
fn caption_words(timed: &Timed, said: &[usize], start: f64, duration: f64) -> Vec<Value> {
    let mut words: Vec<(String, f64, f64)> = Vec::new();
    for &index in said {
        let (text, from, to, _, _) = &timed[index];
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
