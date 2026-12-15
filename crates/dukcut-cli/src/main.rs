mod cli;
mod commands;
mod common;
mod mcp;
mod output;
mod progress;
mod runlog;

use std::process::ExitCode;
use std::time::Instant;

use anyhow::Result;
use clap::error::ErrorKind;
use clap::{ArgMatches, CommandFactory, FromArgMatches};
use dukcut_core::Issue;

use cli::{Cli, Command};
use commands::{
    bench, check, edit, info, init, motion, options, render, rhythm, skills, stills, template,
    templates, update, watch, words,
};
use common::{Invalid, report};

/// Exit status when the arguments, project or requested edit are at fault.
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
        Err(error) => return usage_error(error, started),
    };
    // No CLI progress or JSON envelopes may enter the stdio transport.
    let serving = matches!(cli.command, Command::Mcp { .. });
    if serving && (cli.json || cli.progress) {
        return usage_error(
            Cli::command().error(
                ErrorKind::ArgumentConflict,
                "mcp speaks JSON-RPC and cannot use --json or --progress",
            ),
            started,
        );
    }
    let command = command_name(&matches);
    let running = runlog::begin(&command);
    if !serving {
        progress::begin(&command, cli.json, cli.progress);
    }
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
            let message = format!("cancelled by {name}");
            if progress::json() {
                progress::cancelled(exit, name);
            } else if cli.json && !matches!(&cli.command, Command::Watch(_)) {
                output::print(&output::ErrorAnswer {
                    ok: output::No,
                    error: message.clone(),
                });
            } else {
                progress::clear();
                eprintln!("{message}: finished pieces stay in the cache");
            }
            (exit, Some(message), &[][..])
        }
        Err(error) => match error.downcast_ref::<Invalid>() {
            Some(Invalid(issues)) => {
                let message = error.to_string();
                report_invalid(issues, &message, cli.json);
                (INVALID, Some(message), issues.as_slice())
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

fn usage_error(error: clap::Error, started: Instant) -> ExitCode {
    // Explicit help and version requests keep clap's successful text output.
    if !error.use_stderr() {
        error.exit();
    }
    let rendered = error.to_string();
    let message = rendered.strip_prefix("error: ").unwrap_or(&rendered);
    // The parser can fail before reaching a global flag. Look for the flags
    // before `--`, which begins positional arguments such as a file name.
    let mut json = false;
    let mut progress = false;
    for arg in std::env::args_os().skip(1).take_while(|arg| arg != "--") {
        json |= arg == "--json";
        progress |= arg == "--progress";
    }
    if !json {
        let first = message.lines().next().unwrap_or_default();
        runlog::write("", INVALID, started.elapsed(), Some(first), &[]);
        error.exit();
    }

    let command = Cli::command()
        .ignore_errors(true)
        .try_get_matches()
        .map(|matches| command_name(&matches))
        .unwrap_or_default();
    let help = if command.is_empty() {
        "dukcut --help".to_owned()
    } else {
        format!("dukcut {command} --help")
    };
    let message = if error.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand {
        // clap prints the help screen for an incomplete command group.
        let name = if command.is_empty() {
            "dukcut"
        } else {
            &command
        };
        format!("'{name}' requires a subcommand but one was not provided")
    } else {
        // Keep multiline diagnostics such as the list of missing arguments.
        message
            .split("\n\n")
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_owned()
    };
    let issues = [Issue {
        hint: Some(format!("Run {help} for usage.")),
        ..Issue::new("invalid_argument", "", &message)
    }];
    progress::begin(&command, json, progress);
    report_invalid(&issues, &message, json);
    progress::end();
    runlog::write(
        &command,
        INVALID,
        started.elapsed(),
        Some(&message),
        &issues,
    );
    ExitCode::from(INVALID)
}

fn command_name(matches: &ArgMatches) -> String {
    // `skills install` and the like are named in full.
    let mut names = Vec::new();
    let mut at = matches;
    while let Some((name, inner)) = at.subcommand() {
        names.push(name);
        at = inner;
    }
    names.join(" ")
}

fn report_invalid(issues: &[Issue], message: &str, json: bool) {
    if progress::json() {
        progress::failed(INVALID, message, issues);
    } else {
        progress::clear();
        report(issues, json);
    }
}

fn run(cli: &Cli) -> Result<()> {
    let as_json = cli.json;
    match &cli.command {
        Command::Mcp {
            project,
            allow_edits,
        } => mcp::serve(project, *allow_edits),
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
        Command::Context { project } => commands::context::context_command(project, as_json),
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
            idempotency_key,
            if_revision,
        } => edit::edit_command(
            project,
            ops,
            *dry_run,
            preview.as_deref(),
            edit::cli_reply(as_json),
            idempotency_key.as_deref(),
            if_revision.as_deref(),
        ),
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
            record_only,
        } => options::choose_command(project, dir, option, *dry_run, *record_only, as_json),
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
        Command::Capabilities => info::capabilities_command(as_json),
        Command::Schema(args) => info::schema_command(args),
        Command::Update { tag } => update::update_command(tag.as_deref(), as_json),
        Command::Skills(command) => skills::skills_command(command, as_json),
    }
}
