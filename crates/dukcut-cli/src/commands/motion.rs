//! `track`: a point of a clip's footage, followed through it; `reframe`:
//! where the frame of another aspect goes over it.

use std::path::Path;

use anyhow::Result;
use dukcut_core::motion::{Behaviour, TrackRequest, thin};

use crate::common::{load, optional_range, round, time_arg};
use crate::output::{self, ReframeAnswer, TrackAnswer, TrackKey, Yes};

/// What `dukcut track` was asked.
pub struct TrackArgs<'a> {
    pub clip: &'a str,
    pub at: &'a str,
    pub point: [f64; 2],
    pub range: &'a Option<String>,
    pub size: f64,
    pub tolerance: f64,
    pub all: bool,
}

/// `dukcut track`.
pub fn track_command(path: &Path, args: &TrackArgs, as_json: bool) -> Result<()> {
    let timeline = load(path)?;
    let at = time_arg(&timeline, "--at", args.at)?;
    let range = optional_range(&timeline, args.range)?;
    anyhow::ensure!(args.tolerance > 0.0, "--tolerance must be above 0 pixels");
    anyhow::ensure!(
        (0.01..=0.5).contains(&args.size),
        "--size must be from 0.01 to 0.5 of the footage's height"
    );
    let project = dukcut_engine::read(path).map_err(crate::common::Invalid)?;
    let track = dukcut_engine::motion::track(
        &project,
        path,
        &TrackRequest {
            clip: args.clip.to_string(),
            at,
            point: args.point,
            range,
            size: args.size,
        },
    )?;
    let times: Vec<f64> = track.samples.iter().map(|s| s.time).collect();
    let values: Vec<Vec<f64>> = track.samples.iter().map(|s| s.position.to_vec()).collect();
    let tolerance = [
        2.0 * args.tolerance / timeline.width as f64,
        2.0 * args.tolerance / timeline.height as f64,
    ];
    let keys: Vec<TrackKey> = thin(&times, &values, &tolerance)
        .into_iter()
        .map(|i| TrackKey {
            time: round(times[i]),
            position: track.samples[i].position,
        })
        .collect();
    if as_json {
        output::print(&TrackAnswer {
            ok: Yes,
            clip: args.clip.to_string(),
            at,
            point: args.point,
            frames: track.samples.len(),
            keys,
            samples: match args.all {
                true => track.samples,
                false => Vec::new(),
            },
            lost: track.lost,
            cached: track.cached,
        });
        return Ok(());
    }
    println!(
        "{}  followed on {} frames{}{}",
        args.clip,
        track.samples.len(),
        match (track.samples.first(), track.samples.last()) {
            (Some(a), Some(b)) => format!(" from {:.3} to {:.3}", a.time, b.time),
            _ => String::new(),
        },
        if track.cached {
            " (kept from before)"
        } else {
            ""
        }
    );
    match args.all {
        true => {
            for s in &track.samples {
                println!(
                    "  {:>9.3}  [{:.4}, {:.4}]  source [{:.1}, {:.1}]  like {:.2}",
                    s.time, s.position[0], s.position[1], s.source[0], s.source[1], s.confidence
                );
            }
        }
        false => {
            println!("{} keys:", keys.len());
            for key in &keys {
                println!(
                    "  {:>9.3}  [{:.4}, {:.4}]",
                    key.time, key.position[0], key.position[1]
                );
            }
        }
    }
    for lost in &track.lost {
        println!(
            "lost {} at {:.3}: {}",
            lost.direction, lost.time, lost.reason
        );
    }
    Ok(())
}

/// `dukcut reframe`.
pub fn reframe_command(
    path: &Path,
    variant: Option<&str>,
    clips: &[String],
    smooth: f64,
    sheet: Option<&Path>,
    as_json: bool,
) -> Result<()> {
    let project = dukcut_engine::read(path).map_err(crate::common::Invalid)?;
    let clips = (!clips.is_empty()).then_some(clips);
    let request =
        dukcut_core::edit::reframe_request(&project, variant, clips, smooth).map_err(|error| {
            match error.hint {
                Some(hint) => anyhow::anyhow!("{}\nhint: {hint}", error.message),
                None => anyhow::anyhow!("{}", error.message),
            }
        })?;
    let started = std::time::Instant::now();
    let planning = dukcut_engine::motion::planning(&project, path, &request)?;
    let seconds = round(started.elapsed().as_secs_f64());
    if let Some(file) = sheet {
        dukcut_engine::motion::reframe::sheet(&planning, 24, 320)?.save_png(file)?;
    }
    let plan = &planning.reframe;
    let notes = dukcut_core::edit::reframe_notes(plan, variant);
    if as_json {
        output::print(&ReframeAnswer {
            ok: Yes,
            variant: variant.map(str::to_string),
            shots: plan.shots.clone(),
            notes,
            covered: plan.covered.clone(),
            sheet: sheet.map(|file| file.display().to_string()),
            cached: plan.cached,
            seconds,
        });
        return Ok(());
    }
    println!(
        "{} shot{}{}, planned in {seconds:.2}s{}",
        plan.shots.len(),
        if plan.shots.len() == 1 { "" } else { "s" },
        match variant {
            Some(name) => format!(" for variant {name}"),
            None => String::new(),
        },
        if plan.cached {
            " (kept from before)"
        } else {
            ""
        }
    );
    for shot in &plan.shots {
        let word = match shot.behaviour {
            Behaviour::Locked => "locked",
            Behaviour::Pan => "pan",
            Behaviour::Cut => "cut",
            Behaviour::Centred => "centred",
        };
        println!(
            "  {:>8.3}-{:<8.3} {:<8} {:<7} confidence {:.2}  inside {:>3.0}%{}{}",
            shot.start,
            shot.end,
            shot.clip,
            word,
            shot.confidence,
            shot.inside * 100.0,
            if shot.two { "  two subjects" } else { "" },
            if shot.low { "  LOOK" } else { "" }
        );
        let path: Vec<String> = shot
            .path
            .iter()
            .map(|key| format!("{:.2}:[{:.3}, {:.3}]", key.time, key.at[0], key.at[1]))
            .collect();
        println!("      {}", path.join("  "));
    }
    for id in &plan.covered {
        println!("clip {id} is shown whole (`fit: contain`): the edit makes it cover the canvas");
    }
    if let Some(file) = sheet {
        println!("sheet {}", file.display());
    }
    if plan.shots.iter().any(|shot| shot.low) {
        println!("{}", notes.last().expect("a note"));
    }
    Ok(())
}
