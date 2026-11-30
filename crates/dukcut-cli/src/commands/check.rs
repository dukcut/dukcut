//! `check`: likely mistakes in a project.

use std::collections::HashMap;

use anyhow::Result;
use dukcut_engine::check::{self, CheckOptions};

use crate::cli::CheckArgs;
use crate::common::{frames, load_variant, optional_range};
use crate::output::{self, Checked, CheckedAudio, Yes};

/// `dukcut check`.
pub fn check_command(args: &CheckArgs, as_json: bool) -> Result<()> {
    let CheckArgs {
        project,
        range,
        no_pictures,
        no_audio,
        only,
        skip,
        all,
        variant,
        preset_for,
    } = args;
    let timeline = load_variant(project, variant.as_deref())?;
    // Without --variant, every variant is made to see that it can be.
    let mut variants = Vec::new();
    if variant.is_none()
        && let Ok(read) = dukcut_engine::read(project)
    {
        for name in read.variants.keys() {
            if let Err(issues) = dukcut_engine::resolve_variant(&read, project, name) {
                variants.extend(issues);
            }
        }
    }
    let range = optional_range(&timeline, range)?;
    let options = CheckOptions {
        frames: range.map(|range| frames(&timeline, range)),
        pictures: !no_pictures,
        audio: !no_audio,
        only: only.clone(),
        skip: skip.clone(),
        cache: Some(check::cache_folder(project)),
        preset: *preset_for,
        variants,
    };
    let check::Report {
        findings,
        audio,
        ignored,
    } = check::inspect(&timeline, &options)?;
    if as_json {
        let tenth = |value: f64| (value * 10.0).round() / 10.0;
        let audio = audio.map(|audio| CheckedAudio {
            loudness: audio.integrated.map(tenth),
            peak_db: tenth(audio.peak_db),
            before_normalization: audio.before_normalization.map(tenth),
        });
        output::print(&Checked {
            ok: Yes,
            findings,
            audio,
            ignored,
        });
    } else {
        print_findings(&findings, *all);
        if let Some(audio) = audio {
            let loudness = match audio.integrated {
                Some(lufs) => format!("{lufs:.1} LUFS"),
                None => "too quiet to measure".into(),
            };
            let before = match audio.before_normalization {
                Some(lufs) => format!(" ({lufs:.1} LUFS before normalization)"),
                None => String::new(),
            };
            println!("audio  {loudness}, peak {:.1} dBFS{before}", audio.peak_db);
        }
        let ignored = match ignored {
            0 => String::new(),
            n => format!(" ({n} ignored by check.ignore)"),
        };
        if findings.is_empty() {
            println!("ok  nothing found{ignored}");
        } else if !ignored.is_empty() {
            println!("ok {ignored}");
        }
    }
    Ok(())
}

/// Prints findings one by one, earliest first. Of more than three of one
/// code on one track (or on none), only the first two are listed and the
/// rest summed up, unless `all`.
fn print_findings(findings: &[check::Finding], all: bool) {
    let group = |finding: &check::Finding| (finding.code, finding.track.clone());
    let mut sizes: HashMap<(&str, Option<String>), Vec<&check::Finding>> = HashMap::new();
    for finding in findings {
        sizes.entry(group(finding)).or_default().push(finding);
    }
    let mut printed: HashMap<(&str, Option<String>), usize> = HashMap::new();
    for finding in findings {
        let key = group(finding);
        let members = &sizes[&key];
        let count = printed.entry(key.clone()).or_default();
        *count += 1;
        let level = match finding.level {
            check::Level::Warning => "warn",
            check::Level::Info => "note",
        };
        if all || members.len() <= 3 || *count <= 2 {
            println!(
                "{level}  {}  {:.3}-{:.3}  {}",
                finding.code, finding.start, finding.end, finding.message
            );
            println!("      fix: {}", finding.hint);
        } else if *count == 3 {
            let rest = &members[2..];
            let on = match &key.1 {
                Some(track) => format!(" on track {track}"),
                None => String::new(),
            };
            println!(
                "{level}  {}  {:.3}-{:.3}  … and {} more{on} (--all or --json lists them)",
                finding.code,
                rest[0].start,
                rest[rest.len() - 1].end,
                rest.len()
            );
        }
    }
}
