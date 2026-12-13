mod cli;
mod commands;
mod common;
mod output;
mod progress;
mod runlog;

use std::process::ExitCode;
use std::time::Instant;

use anyhow::Result;
use clap::{CommandFactory, FromArgMatches};
use cli::{Cli, Command};
use commands::{
    bench, check, edit, info, init, motion, options, render, rhythm, skills, stills, template,
    templates, update, watch, words,
};
use common::{Invalid, report};

/// Exit status when the project or the requested edit is at fault, so callers
/// can tell "fix your input" from "something else went wrong".
const INVALID: u8 = 2;

fn main() -> ExitCode {
    // SVT-AV1 prints a banner to stderr unless told to keep to warnings.
    if std::env::var_os("SVT_LOG").is_none() {
        // SAFETY: no other thread exists yet to read the environment.
        unsafe { std::env::set_var("SVT_LOG", "2") };
    }
    let started = Instant::now();
    let parsed = Cli::command()
        .try_get_matches()
        .and_then(|matches| Ok((Cli::from_arg_matches(&matches)?, matches)));
    let (cli, matches) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => {
            // Help and --version are not failures; a mistyped command is.
            if error.use_stderr() {
                let message = error.to_string();
                let first = message.lines().next().unwrap_or_default();
                let first = first.strip_prefix("error: ").unwrap_or(first);
                runlog::write("", 2, started.elapsed(), Some(first), &[]);
            }
            error.exit();
        }
    };
    // `skills install` and the like are named in full.
    let mut names = Vec::new();
    let mut at = &matches;
    while let Some((name, inner)) = at.subcommand() {
        names.push(name);
        at = inner;
    }
    let command = names.join(" ");
    let running = runlog::begin(&command);
    progress::begin(&command, cli.json, cli.progress);
    let outcome = run(&cli);
    let cancelled = match &outcome {
        Err(error) if error.is::<dukcut_engine::progress::Cancelled>() => {
            progress::signals::caught()
        }
        _ => None,
    };
    let (exit, error, issues) = match &outcome {
        Ok(()) => (0, None, &[][..]),
        // Stopped by SIGINT or SIGTERM: what was finished is kept, and the
        // exit status is the one the signal would have given.
        Err(_) if cancelled.is_some() => {
            let signal = cancelled.unwrap_or_default();
            let exit = progress::signals::exit(signal);
            let name = progress::signals::name(signal);
            if progress::json() {
                progress::cancelled(exit, name);
            } else {
                progress::clear();
                eprintln!("cancelled by {name}: finished pieces stay in the cache");
            }
            (exit, Some(format!("cancelled by {name}")), &[][..])
        }
        Err(error) => match error.downcast_ref::<Invalid>() {
            Some(Invalid(issues)) => {
                if progress::json() {
                    progress::failed(INVALID, &error.to_string(), issues);
                } else {
                    progress::clear();
                    report(issues, cli.json);
                }
                (INVALID, Some(error.to_string()), issues.as_slice())
            }
            None => {
                let message = format!("{error:#}");
                progress::clear();
                if progress::json() {
                    progress::failed(1, &message, &[]);
                } else if cli.json {
                    let answer = output::ErrorAnswer {
                        ok: output::No,
                        error: message.clone(),
                    };
                    output::print(&answer);
                } else {
                    eprintln!("error: {message}");
                }
                (1, Some(message), &[][..])
            }
        },
    };
    progress::end();
    runlog::write(&command, exit, started.elapsed(), error.as_deref(), issues);
    drop(running);
    ExitCode::from(exit)
}

fn run(cli: &Cli) -> Result<()> {
    let as_json = cli.json;
    match &cli.command {
        Command::Init { dir, video } => {
            init::init_command(dir.as_deref(), video.as_deref(), as_json)
        }
        Command::Probe { file, fps } => info::probe_command(file, *fps, as_json),
        Command::Analyze(args) => rhythm::analyze_command(args, as_json),
        Command::Sync { files } => commands::sync::sync_command(files, as_json),
        Command::Fetch(args) => commands::fetch::fetch_command(args, as_json),
        Command::Relink(args) => commands::relink::relink_command(args, as_json),
        Command::Transcribe(args) => words::transcribe_command(args, as_json),
        Command::Correct(args) => words::correct_command(args, as_json),
        Command::Transcripts(cli::TranscriptsCommand::Merge(args)) => {
            commands::speakers::merge_command(args, as_json)
        }
        Command::Validate { project, variant } => {
            info::validate_command(project, variant.as_deref(), as_json)
        }
        Command::Describe {
            project,
            at,
            clip,
            range,
            variant,
        } => info::describe_command(project, at, clip, range, variant.as_deref(), as_json),
        Command::Reframe {
            project,
            variant,
            clips,
            smooth,
            sheet,
        } => motion::reframe_command(
            project,
            variant.as_deref(),
            clips,
            *smooth,
            sheet.as_deref(),
            as_json,
        ),
        Command::Track {
            project,
            clip,
            at,
            point,
            range,
            size,
            tolerance,
            all,
        } => motion::track_command(
            project,
            &motion::TrackArgs {
                clip,
                at,
                point: *point,
                range,
                size: *size,
                tolerance: *tolerance,
                all: *all,
            },
            as_json,
        ),
        Command::Beats {
            project,
            clip,
            range,
            what,
            every,
        } => rhythm::beats_command(
            project,
            clip,
            range.as_deref(),
            what.pick(),
            *every,
            as_json,
        ),
        Command::Markers {
            project,
            variant,
            chapters: false,
            ..
        } => info::markers_command(project, variant.as_deref(), as_json),
        Command::Markers {
            project,
            variant,
            chapters: true,
            range,
        } => info::chapters_command(project, variant.as_deref(), range, as_json),
        Command::Words {
            project,
            range,
            clip,
            find,
            fillers,
            cut,
            pad,
            speaker,
            dialogue,
        } => words::words_command(
            project,
            range,
            clip,
            &words::Finding {
                phrases: find,
                fillers: *fillers,
                cut: *cut,
                pad: *pad,
                speakers: speaker,
                dialogue: *dialogue,
            },
            as_json,
        ),
        Command::Edit {
            project,
            ops,
            dry_run,
            preview,
        } => edit::edit_command(project, ops, *dry_run, preview.as_deref(), as_json),
        Command::Subtitles(args) => words::subtitles_command(args, as_json),
        Command::Undo { project } => edit::history_command(project, -1, "undo", as_json),
        Command::Redo { project } => edit::history_command(project, 1, "redo", as_json),
        Command::Diff { old, new, image } => stills::diff_command(old, new, image, as_json),
        Command::Frame {
            project,
            at,
            output,
            width,
            variant,
        } => stills::frame_command(project, at, output, *width, variant.as_deref(), as_json),
        Command::Sheet(args) => stills::sheet_command(args, as_json),
        Command::Options(args) => options::options_command(args, as_json),
        Command::Choose {
            project,
            dir,
            option,
            dry_run,
        } => options::choose_command(project, dir, option, *dry_run, as_json),
        Command::Check(args) => check::check_command(args, as_json),
        Command::Render { args, progressive } => {
            render::render_command(args, as_json, *progressive)
        }
        Command::Composite {
            recipe,
            out,
            python,
        } => render::composite(recipe, out, python, as_json),
        Command::Cycles {
            source,
            out,
            python,
            options,
        } => render::cycles(source, out, python, options, as_json),
        Command::Watch(args) => watch::watch_command(args, as_json),
        Command::Bench(args) => bench::bench_command(args, as_json),
        Command::Template {
            template: path,
            vars,
            set,
            output,
            list,
        } => template::fill_template(
            path,
            vars.as_deref(),
            set,
            output.as_deref(),
            *list,
            as_json,
        ),
        Command::Templates(command) => templates::templates_command(command, as_json),
        Command::Presets => info::presets_command(as_json),
        Command::Encoders => info::encoders_command(as_json),
        Command::Measure { project } => info::measure_command(project, as_json),
        Command::Fonts { query, project } => {
            info::fonts_command(query.as_deref(), project.as_deref(), as_json)
        }
        Command::Schema {
            ops,
            transcript,
            answers,
        } => info::schema_command(*ops, *transcript, *answers),
        Command::Update { tag } => update::update_command(tag.as_deref(), as_json),
        Command::Skills(command) => skills::skills_command(command, as_json),
    }
}
