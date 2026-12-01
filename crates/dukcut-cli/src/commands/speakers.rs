//! Who speaks in a transcript: `correct --speaker/--rename/--name/
//! --by-channel` and `transcripts merge`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::Result;
use dukcut_core::Issue;
use dukcut_core::speakers::{self, Input, Said};
use dukcut_core::transcript::Transcript;

use super::words::{read_transcript, transcript_file, write_checked};
use crate::cli::{CorrectArgs, MergeArgs};
use crate::common::Invalid;
use crate::output::{self, BleedWord, MergedAnswer, SpeakerWords, SpeakersAnswer, UnsureTurn, Yes};

fn invalid(message: String, hint: &str) -> anyhow::Error {
    let issue = Issue {
        hint: Some(hint.into()),
        ..Issue::new("invalid_argument", "", message)
    };
    Invalid::from(issue).into()
}

/// `A=B`, split at the first `=`, both sides trimmed and not empty.
fn pair<'a>(flag: &str, text: &'a str, example: &str) -> Result<(&'a str, &'a str)> {
    match text.split_once('=') {
        Some((a, b)) if !a.trim().is_empty() && !b.trim().is_empty() => Ok((a.trim(), b.trim())),
        _ => Err(invalid(
            format!("{flag} {text:?}: write {example}"),
            &format!("e.g. {flag} '{example}'"),
        )),
    }
}

/// `dukcut correct` with speaker flags.
pub fn label_command(args: &CorrectArgs, as_json: bool) -> Result<()> {
    let file = transcript_file(&args.transcript);
    let range = match &args.range {
        Some(text) => {
            let parsed = text.split_once(':').and_then(|(a, b)| {
                let (a, b) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
                (a.is_finite() && b.is_finite() && b > a).then_some((a, b))
            });
            Some(parsed.ok_or_else(|| {
                invalid(
                    format!("--range {text}: START:END in seconds of the media file"),
                    "e.g. --range 12.5:40",
                )
            })?)
        }
        None => None,
    };
    let channels = match &args.by_channel {
        Some(text) => {
            let ids: Vec<&str> = text.split(',').map(str::trim).collect();
            match ids.as_slice() {
                [left, right] if !left.is_empty() && !right.is_empty() && left != right => {
                    Some([left.to_string(), right.to_string()])
                }
                _ => {
                    return Err(invalid(
                        format!(
                            "--by-channel {text:?}: name the speaker on the left and the one on the right"
                        ),
                        "e.g. --by-channel ana,ben",
                    ));
                }
            }
        }
        None => None,
    };
    if !(args.margin.is_finite() && args.margin >= 0.0) {
        return Err(invalid(
            format!("--margin {}: decibels, 0 or more", args.margin),
            "e.g. --margin 6",
        ));
    }
    let renames = args
        .rename
        .iter()
        .map(|text| pair("--rename", text, "S1=ana"))
        .collect::<Result<Vec<_>>>()?;
    let names = args
        .name
        .iter()
        .map(|text| pair("--name", text, "ana=Ana Ruiz"))
        .collect::<Result<Vec<_>>>()?;
    let mut made = read_transcript(&file)?;
    let before = made.clone();
    let mut notes = Vec::new();
    let (mut labelled, mut relabelled) = (0, 0);
    if let Some(speaker) = &args.speaker {
        let speaker = speaker.trim();
        if speaker.is_empty() {
            return Err(invalid(
                "--speaker: the id is empty".into(),
                "e.g. --speaker ana",
            ));
        }
        let pick = made.pick(range, &args.find);
        (labelled, relabelled) = made.label(speaker, |index, _| pick[index]);
        if labelled == 0 {
            notes.push(match (&range, args.find.is_empty()) {
                (Some((a, b)), true) => format!("no word is said within {a}-{b}s"),
                (_, false) => format!("no word found for {:?}", args.find),
                _ => "the transcript has no words".into(),
            });
        }
    }
    if let Some(ids) = &channels {
        let media = args
            .media
            .clone()
            .unwrap_or_else(|| args.transcript.clone());
        let json = media
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
        if json || !media.is_file() {
            return Err(invalid(
                format!(
                    "--by-channel needs the recording: {} is not one",
                    media.display()
                ),
                "give the media file as TRANSCRIPT (its transcript is beside it), or --media FILE",
            ));
        }
        let (levels, _) = dukcut_engine::speakers::levels_cached(&media)?;
        let times: Vec<(f64, f64)> = made.words().map(|w| (w.start, w.end)).collect();
        let found = dukcut_engine::speakers::by_channel(&levels, &times, args.margin);
        let said: Vec<Said> = found
            .iter()
            .map(|channel| Said {
                speaker: Some(ids[channel.channel].clone()),
                unsure: channel.unsure,
            })
            .collect();
        relabelled = made
            .words_said()
            .zip(&said)
            .filter(|((_, old), new)| old.is_some_and(|old| Some(old) != new.speaker.as_deref()))
            .count();
        labelled = said.len();
        made.segments = speakers::resegment(&made.segments, &said);
        let unsure = found.iter().filter(|c| c.unsure).count();
        if labelled > 0 && unsure * 2 > labelled {
            notes.push(format!(
                "{unsure} of {labelled} words are about as loud on both channels: is each person on a channel of their own? A mono file has the same sound on both"
            ));
        }
    }
    let mut renamed = 0;
    for (from, to) in &renames {
        renamed += made.rename(from, to).map_err(|error| {
            invalid(
                format!("--rename {from}={to}: {error}"),
                "see the speakers with `dukcut correct TRANSCRIPT --name ID=NAME --dry-run`",
            )
        })?;
    }
    for (id, name) in &names {
        made.speakers.entry(id.to_string()).or_default().name = Some(name.to_string());
        if !made
            .segments
            .iter()
            .any(|s| s.speaker.as_deref() == Some(id))
        {
            notes.push(format!("no segment is said by {id:?} yet"));
        }
    }
    let output = args.output.clone().unwrap_or_else(|| file.clone());
    let saved = !args.dry_run && (made != before || args.output.is_some());
    if saved {
        write_checked(&output, &made.to_json())?;
    }
    if made != before {
        notes.push("captions added with `dukcut subtitles` before this keep their old speakers: remove their track and add them again".into());
    }
    let answer = speakers_answer(
        &made,
        file,
        output,
        saved,
        (labelled, relabelled, renamed),
        notes,
    );
    if as_json {
        output::print(&answer);
        return Ok(());
    }
    for (id, speaker) in &answer.speakers {
        let name = speaker
            .name
            .as_ref()
            .map_or(String::new(), |name| format!(" ({name})"));
        let unsure = match speaker.unsure {
            0 => String::new(),
            count => format!(", {count} unsure"),
        };
        println!("speaker  {id}{name}  {} words{unsure}", speaker.words);
    }
    for turn in &answer.unsure {
        println!(
            "  unsure  {:>9.3}-{:.3}  {}  {}",
            turn.start, turn.end, turn.speaker, turn.text
        );
    }
    let what = format!("{labelled} words labelled, {} segments", answer.segments);
    match (saved, args.dry_run) {
        (true, _) => println!("speakers  {}  {what}", answer.output.display()),
        (false, true) => println!(
            "dry run  {}  {what}, nothing written",
            answer.file.display()
        ),
        (false, false) => println!("unchanged  {}  {what}", answer.file.display()),
    }
    answer
        .notes
        .iter()
        .for_each(|note| println!("note  {note}"));
    Ok(())
}

fn speakers_answer(
    made: &Transcript,
    file: PathBuf,
    output: PathBuf,
    saved: bool,
    (labelled, relabelled, renamed): (usize, usize, usize),
    notes: Vec<String>,
) -> SpeakersAnswer {
    let mut speakers: BTreeMap<String, SpeakerWords> = BTreeMap::new();
    for (id, speaker) in &made.speakers {
        speakers.insert(
            id.clone(),
            SpeakerWords {
                name: speaker.name.clone(),
                words: 0,
                unsure: 0,
            },
        );
    }
    let mut unsure = Vec::new();
    for segment in &made.segments {
        let Some(id) = &segment.speaker else { continue };
        let entry = speakers.entry(id.clone()).or_insert(SpeakerWords {
            name: None,
            words: 0,
            unsure: 0,
        });
        entry.words += segment.words.len();
        if segment.speaker_unsure {
            entry.unsure += segment.words.len();
            unsure.push(UnsureTurn {
                start: segment.start,
                end: segment.end,
                speaker: id.clone(),
                text: segment.text.clone(),
            });
        }
    }
    SpeakersAnswer {
        ok: Yes,
        file,
        output,
        saved,
        labelled,
        relabelled,
        renamed,
        segments: made.segments.len(),
        speakers,
        unsure,
        notes,
    }
}

/// `dukcut transcripts merge`.
pub fn merge_command(args: &MergeArgs, as_json: bool) -> Result<()> {
    if args.speaker.len() != args.files.len() {
        return Err(invalid(
            format!(
                "{} files and {} --speaker: give one --speaker per file, in their order",
                args.files.len(),
                args.speaker.len()
            ),
            "e.g. dukcut transcripts merge ana.wav ben.wav --speaker ana --speaker ben -o both.json",
        ));
    }
    let mut seen = std::collections::HashSet::new();
    if let Some(twice) = args.speaker.iter().find(|id| !seen.insert(id.as_str())) {
        return Err(invalid(
            format!("--speaker {twice} is given twice"),
            "each file is one person's",
        ));
    }
    let mut offsets: BTreeMap<String, f64> = BTreeMap::new();
    for text in &args.offset {
        let (id, seconds) = pair("--offset", text, "ben=2.21")?;
        let seconds: f64 = seconds
            .parse()
            .ok()
            .filter(|s: &f64| s.is_finite())
            .ok_or_else(|| {
                invalid(
                    format!("--offset {text}: SECONDS is not a number"),
                    "e.g. --offset ben=-0.835",
                )
            })?;
        if !args.speaker.iter().any(|s| s == id) {
            return Err(invalid(
                format!("--offset {text}: no --speaker {id}"),
                &format!("speakers: {}", args.speaker.join(", ")),
            ));
        }
        offsets.insert(id.to_string(), seconds);
    }
    let inputs = args
        .files
        .iter()
        .zip(&args.speaker)
        .map(|(given, speaker)| {
            Ok(Input {
                transcript: read_transcript(&transcript_file(given))?,
                speaker: speaker.clone(),
                offset: offsets.get(speaker).copied().unwrap_or(0.0),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let (merged, report) = speakers::merge(&inputs);
    if !args.dry_run {
        write_checked(&args.output, &merged.to_json())?;
    }
    let mut notes = Vec::new();
    if report.before_start > 0 {
        notes.push(format!(
            "{} words would start before 0 with their offset and are left out: is the offset's sign right? `dukcut sync FIRST OTHER` gives OTHER's",
            report.before_start
        ));
    }
    if merged.language.is_none() && inputs.iter().any(|i| i.transcript.language.is_some()) {
        notes.push("the transcripts name different languages: the merged one names none".into());
    }
    if !report.bleed.is_empty() {
        notes.push("bleed is told apart by recognition's confidence alone: check the dropped words with `dukcut words PROJECT --dialogue`".into());
    }
    let answer = MergedAnswer {
        ok: Yes,
        output: args.output.clone(),
        saved: !args.dry_run,
        segments: merged.segments.len(),
        words: report.words.clone(),
        bleed: report
            .bleed
            .iter()
            .map(|bleed| BleedWord {
                start: bleed.start,
                end: bleed.end,
                text: bleed.text.clone(),
                kept: bleed.kept.clone(),
                dropped: bleed.dropped.clone(),
            })
            .collect(),
        before_start: report.before_start,
        notes,
    };
    if as_json {
        output::print(&answer);
        return Ok(());
    }
    print_merge(&answer, &merged, args.dry_run);
    Ok(())
}

fn print_merge(answer: &MergedAnswer, merged: &Transcript, dry_run: bool) {
    for (id, words) in &answer.words {
        println!("speaker  {id}  {words} words");
    }
    for bleed in &answer.bleed {
        println!(
            "  bleed  {:>9.3}  {:?} from {}'s mic is {}'s, dropped",
            bleed.start, bleed.text, bleed.dropped, bleed.kept
        );
    }
    for segment in merged.segments.iter().take(4) {
        println!(
            "{:>10.3}  {}  {}",
            segment.start,
            segment.speaker.as_deref().unwrap_or("?"),
            segment.text
        );
    }
    let where_ = answer.output.display();
    match dry_run {
        true => println!(
            "dry run  {where_}  {} segments, nothing written",
            answer.segments
        ),
        false => println!("merged  {where_}  {} segments", answer.segments),
    }
    answer
        .notes
        .iter()
        .for_each(|note| println!("note  {note}"));
}

/// Whether `speaker` (an id or a name, any case) is one of `wanted`.
pub fn wanted(speaker: Option<&str>, name: Option<&str>, wanted: &[String]) -> bool {
    wanted.iter().any(|want| {
        [speaker, name]
            .into_iter()
            .flatten()
            .any(|have| have.eq_ignore_ascii_case(want.trim()))
    })
}
