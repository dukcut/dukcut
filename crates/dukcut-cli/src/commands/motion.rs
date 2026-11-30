//! `track`: a point of a clip's footage, followed through it.

use std::path::Path;

use anyhow::Result;
use dukcut_core::motion::{TrackRequest, thin};

use crate::common::{load, optional_range, round, time_arg};
use crate::output::{self, TrackAnswer, TrackKey, Yes};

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
