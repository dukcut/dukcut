//! `analyze` and `beats`: what is in a media file, and the beats of a clip
//! where it plays them.

use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::beats::{self, Pick, Rhythm};
use dukcut_core::{Issue, marker};
use dukcut_engine::analyze;
use dukcut_engine::edits::Media;

use crate::cli::AnalyzeArgs;
use crate::common::{Invalid, argument_issue, load, round};
use crate::output::{self, Analyzed, AnalyzedRhythm, BeatsAnswer, Stretch, Yes};

/// `dukcut analyze`.
pub fn analyze_command(args: &AnalyzeArgs, as_json: bool) -> Result<()> {
    let AnalyzeArgs {
        file,
        silence_db,
        min_silence,
        scene_threshold,
        no_silence,
        no_scenes,
        no_loudness,
        no_beats,
        all,
    } = args;
    let info =
        dukcut_media::probe(file).with_context(|| format!("cannot read {}", file.display()))?;
    let silences = match info.audio.is_some() && !no_silence {
        true => {
            let (mut found, _) =
                analyze::silences_cached(file, *silence_db, &analyze::analysis_folder(file))?;
            found.retain(|(start, end)| end - start >= *min_silence);
            found
        }
        false => Vec::new(),
    };
    let scenes = match info.video.is_some() && !no_scenes {
        true => analyze::scenes_cached(file, *scene_threshold, &analyze::analysis_folder(file))?.0,
        false => Vec::new(),
    };
    let loudness = match info.audio.is_some() && !no_loudness {
        true => analyze::loudness(file)?,
        false => None,
    };
    let rhythm = match info.audio.is_some() && !no_beats {
        true => Some(analyze::rhythm(file)?),
        false => None,
    };
    if as_json {
        output::print(&Analyzed {
            duration: info.duration,
            silences: silences
                .iter()
                .map(|(start, end)| Stretch {
                    start: round(*start),
                    end: round(*end),
                })
                .collect(),
            scenes: scenes.iter().map(|scene| round(scene.time)).collect(),
            gradual_scenes: (scenes.iter())
                .filter(|scene| scene.gradual)
                .map(|scene| round(scene.time))
                .collect(),
            loudness: loudness.map(|lufs| (lufs * 10.0).round() / 10.0),
            rhythm: rhythm.as_ref().map(AnalyzedRhythm::of),
        });
    } else {
        println!("duration  {}", info.duration);
        if let Some(lufs) = loudness {
            println!("loudness  {lufs:.1} LUFS");
        }
        if let Some(rhythm) = &rhythm {
            print_rhythm(rhythm, *all);
        }
        for (start, end) in &silences {
            println!("silence   {start:.3}-{end:.3}  {:.3}s", end - start);
        }
        for scene in &scenes {
            match scene.gradual {
                true => println!("scene     {:.3}  gradual", scene.time),
                false => println!("scene     {:.3}", scene.time),
            }
        }
        let pulse = rhythm.as_ref().is_some_and(|r| !r.onsets.is_empty());
        if silences.is_empty() && scenes.is_empty() && !pulse {
            println!("nothing found");
        }
    }
    Ok(())
}

/// How many beats and accents the text answers list before saying how
/// to see the rest.
const LISTED: usize = 16;

/// `times`, at most [`LISTED`] of them unless `all`, as one line of text.
fn time_list(times: &[f64], all: bool) -> String {
    let shown = match all {
        true => times.len(),
        false => times.len().min(LISTED),
    };
    let mut line = times[..shown]
        .iter()
        .map(|t| format!("{t:.3}"))
        .collect::<Vec<_>>()
        .join(" ");
    if shown < times.len() {
        line.push_str(&format!(" ... {} more", times.len() - shown));
    }
    line
}

/// The tempo line of a rhythm: `124.0 BPM, confidence 0.62` and how
/// steady it is.
fn tempo_text(rhythm: &Rhythm) -> String {
    match rhythm.tempo {
        Some(bpm) => {
            let steadiness = match rhythm.tempo_range {
                Some([low, high]) => format!(", varies {low:.1}-{high:.1}"),
                None => String::new(),
            };
            let low = match rhythm.confidence < 0.3 {
                true => " (low: check the beats)",
                false => "",
            };
            format!(
                "{bpm:.1} BPM, confidence {:.2}{low}{steadiness}",
                rhythm.confidence
            )
        }
        None => format!(
            "none: no steady pulse (confidence {:.2})",
            rhythm.confidence
        ),
    }
}

/// The rhythm part of `analyze`'s text answer.
fn print_rhythm(rhythm: &Rhythm, all: bool) {
    println!("tempo     {}", tempo_text(rhythm));
    if let (Some(first), Some(last)) = (rhythm.beats.first(), rhythm.beats.last()) {
        match (rhythm.meter, rhythm.beats.iter().find(|b| b.downbeat())) {
            (Some(meter), Some(down)) => println!(
                "bars      {meter} beats a bar, first downbeat {:.3}",
                down.time
            ),
            _ => println!("bars      not told apart"),
        }
        println!(
            "beats     {} from {:.3} to {:.3}",
            rhythm.beats.len(),
            first.time,
            last.time
        );
        let times: Vec<f64> = rhythm.beats.iter().map(|b| b.time).collect();
        println!("          {}", time_list(&times, all));
    }
    let accents: Vec<f64> = rhythm
        .onsets
        .iter()
        .filter(|o| o.accent)
        .map(|o| o.time)
        .collect();
    if !accents.is_empty() {
        println!("accents   {}  {}", accents.len(), time_list(&accents, all));
    }
    if !rhythm.onsets.is_empty() {
        println!(
            "onsets    {}  (--json lists them with their strength)",
            rhythm.onsets.len()
        );
    }
}

/// `dukcut beats`.
pub fn beats_command(
    path: &Path,
    id: &str,
    range: Option<&str>,
    what: Pick,
    every: u32,
    as_json: bool,
) -> Result<()> {
    // Validated first, so the clip's asset is known to be readable.
    load(path)?;
    let project = dukcut_engine::read(path).map_err(|issues| {
        anyhow::anyhow!(
            "{}",
            issues
                .iter()
                .map(|i| i.message.clone())
                .collect::<Vec<_>>()
                .join("; ")
        )
    })?;
    let Some((scope, clip)) = beats::find_clip(&project, id) else {
        let known: Vec<&str> = project.clips().map(|(_, c)| c.id.as_str()).collect();
        let issue = Issue {
            hint: Some(format!("clips: {}", known.join(", "))),
            ..Issue::new(
                "invalid_argument",
                "",
                format!("--clip {id}: no clip named {id:?}"),
            )
        };
        return Err(Invalid::from(issue).into());
    };
    let Some(asset) = clip
        .asset
        .as_ref()
        .and_then(|a| project.assets.get(a).map(|x| (a, x)))
    else {
        let issue = Issue {
            hint: Some("name the clip that plays the music".into()),
            ..Issue::new(
                "invalid_argument",
                "",
                format!("--clip {id}: the clip plays no media file"),
            )
        };
        return Err(Invalid::from(issue).into());
    };
    let within = range
        .map(|text| {
            marker::range(text, &marker::place(&project, scope))
                .map_err(|error| Invalid::from(argument_issue("--range", text, error)))
        })
        .transpose()?;
    anyhow::ensure!(every >= 1, "--every must be 1 or more");
    let media = Media::new(path);
    let (rhythm, cached) = media.rhythm_of(&asset.1.path)?;
    let inside = |placed: &beats::Placed| {
        within.is_none_or(|(from, to)| placed.time >= from - 1e-9 && placed.time < to)
    };
    let picked: Vec<beats::Placed> = beats::place(clip, &rhythm, what, every)
        .into_iter()
        .filter(inside)
        .collect();
    let accents: Vec<beats::Placed> = beats::place(clip, &rhythm, Pick::Accents, 1)
        .into_iter()
        .filter(inside)
        .collect();
    let onsets: Vec<beats::Placed> = beats::place(clip, &rhythm, Pick::Onsets, 1)
        .into_iter()
        .filter(inside)
        .collect();
    // The pace on the timeline, when the clip plays at one fixed speed.
    let speed = clip.speed.fixed().map(f64::abs);
    let timeline_tempo = rhythm
        .tempo
        .zip(speed)
        .map(|(bpm, speed)| (bpm * speed * 100.0).round() / 100.0);
    let missing = beats::missing(&rhythm, what);
    let on = match scope {
        Some(composition) => format!("composition {composition}"),
        None => "project".to_string(),
    };
    if as_json {
        output::print(&BeatsAnswer {
            ok: Yes,
            clip: id.to_string(),
            asset: asset.0.clone(),
            path: asset.1.path.clone(),
            timeline: on,
            cached,
            tempo: rhythm.tempo,
            timeline_tempo,
            confidence: rhythm.confidence,
            tempo_range: rhythm.tempo_range,
            meter: rhythm.meter,
            what,
            beats: picked,
            onsets,
            missing,
        });
        return Ok(());
    }
    let mut head = format!("{id}  {}  tempo {}", asset.1.path, tempo_text(&rhythm));
    if let (Some(at), Some(speed)) = (timeline_tempo, speed)
        && speed != 1.0
    {
        head.push_str(&format!(", {at:.1} BPM on the timeline at speed {speed}"));
    }
    if let Some(meter) = rhythm.meter {
        head.push_str(&format!(", {meter} beats a bar"));
    }
    if scope.is_some() {
        head.push_str(&format!(", in the seconds of {on}"));
    }
    if cached {
        head.push_str(" (kept from before)");
    }
    println!("{head}");
    if let Some(why) = &missing {
        println!("no {}: {why}", what.name());
    } else if picked.is_empty() {
        println!("no {} where the clip plays", what.name());
    } else if what == Pick::Beats && rhythm.meter.is_some() && every == 1 {
        // A line per bar.
        let mut line = String::new();
        let mut bar = None;
        for placed in &picked {
            if placed.bar != bar {
                if !line.is_empty() {
                    println!("{line}");
                }
                line = format!("bar {:<4}", placed.bar.unwrap_or(0));
                // A bar cut into: its first beats are not played.
                for _ in 1..placed.position.unwrap_or(1) {
                    line.push_str("        -");
                }
                bar = placed.bar;
            }
            line.push_str(&format!(" {:>8.3}", placed.time));
        }
        println!("{line}");
    } else {
        for row in picked.chunks(8) {
            let label = format!("{} {}", what.prefix(), row[0].number);
            let times: Vec<String> = row.iter().map(|p| format!("{:>8.3}", p.time)).collect();
            println!("{label:<10}{}", times.join(" "));
        }
    }
    if what != Pick::Accents && !accents.is_empty() {
        let times: Vec<f64> = accents.iter().map(|p| p.time).collect();
        println!("accents   {}", time_list(&times, true));
    }
    let count = match what {
        Pick::Onsets => String::new(),
        _ => format!(", {} onsets (--what onsets)", onsets.len()),
    };
    println!("{} {}{count}", picked.len(), what.name());
    Ok(())
}
