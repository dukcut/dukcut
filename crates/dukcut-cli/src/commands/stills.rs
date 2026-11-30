//! `frame`, `sheet` and `diff`: pictures of a project, and what changed
//! between two versions of it.

use std::path::{Path, PathBuf};

use anyhow::Result;
use dukcut_core::diff;
use dukcut_engine::stills;

use crate::cli::SheetArgs;
use crate::common::{
    Invalid, compare_at, frame_at, frames, load, load_variant, optional_range, report, time_arg,
};
use crate::output::{self, Compared, FrameAnswer, SheetAnswer, Yes};

/// `dukcut diff`.
pub fn diff_command(old: &Path, new: &Path, image: &Option<PathBuf>, as_json: bool) -> Result<()> {
    let (before, after) = match (dukcut_engine::read(old), dukcut_engine::read(new)) {
        (Ok(before), Ok(after)) => (before, after),
        // When both are at fault, the problems of each are reported in turn.
        (Err(first), Err(second)) => {
            report(&first, as_json);
            return Err(Invalid(second).into());
        }
        (Err(issues), _) | (_, Err(issues)) => return Err(Invalid(issues).into()),
    };
    let changes = diff::diff(&before, &after);
    let pictured = match image {
        Some(path) => {
            let timeline = load(new)?;
            compare_at(&before, old, &timeline, path)?
        }
        None => false,
    };
    if as_json {
        output::print(&Compared {
            ok: Yes,
            changes,
            image: image.clone().filter(|_| pictured),
        });
    } else {
        changes.iter().for_each(|line| println!("{line}"));
        if changes.is_empty() {
            println!("no change");
        }
        if let Some(path) = image {
            match pictured {
                true => println!("image  {}  (top: before, bottom: after)", path.display()),
                false => println!("image  nothing to show: no frame changed"),
            }
        }
    }
    Ok(())
}

/// `dukcut frame`.
pub fn frame_command(
    project: &Path,
    at: &str,
    output: &Path,
    width: Option<u32>,
    variant: Option<&str>,
    as_json: bool,
) -> Result<()> {
    let timeline = load_variant(project, variant)?;
    let at = time_arg(&timeline, "--at", at)?;
    let frame = frame_at(&timeline, at);
    let image = stills::frame(&timeline, frame, width)?;
    image.save_png(output)?;
    let seconds = timeline.fps.frame_time(frame).as_secs_f64();
    if as_json {
        output::print(&FrameAnswer {
            ok: Yes,
            output: output.to_path_buf(),
            time: seconds,
            frame,
            width: image.width,
            height: image.height,
        });
    } else {
        println!(
            "frame  {}  {seconds:.3}s (frame {frame}), {}x{}",
            output.display(),
            image.width,
            image.height
        );
    }
    Ok(())
}

/// `dukcut sheet`.
pub fn sheet_command(args: &SheetArgs, as_json: bool) -> Result<()> {
    let SheetArgs {
        project,
        output,
        range,
        count,
        cuts,
        markers,
        columns,
        width,
        variant,
    } = args;
    let timeline = load_variant(project, variant.as_deref())?;
    let range = optional_range(&timeline, range)?;
    let within = range.map_or(0..timeline.frames, |range| frames(&timeline, range));
    let cells = match (cuts, markers) {
        (true, _) => stills::cuts(&timeline, within),
        (_, true) => stills::marked(&timeline, within),
        _ => stills::spread(&timeline, within, *count),
    };
    anyhow::ensure!(
        !cells.is_empty(),
        "there are no {} in that range",
        if *markers {
            "markers on the timeline"
        } else {
            "cuts"
        }
    );
    // Pairs of before/after frames read best side by side.
    let columns = if *cuts { columns / 2 * 2 } else { *columns }.max(1);
    let image = stills::sheet(&timeline, &cells, columns, *width)?;
    image.save_png(output)?;
    let labels: Vec<&str> = cells.iter().map(|cell| cell.label.as_str()).collect();
    if as_json {
        output::print(&SheetAnswer {
            ok: Yes,
            output: output.clone(),
            columns,
            cells: labels.iter().map(|label| label.to_string()).collect(),
            width: image.width,
            height: image.height,
        });
    } else {
        println!(
            "sheet  {}  {} frames in {columns} columns, {}x{}",
            output.display(),
            cells.len(),
            image.width,
            image.height
        );
        println!("cells  {}", labels.join(" | "));
    }
    Ok(())
}
