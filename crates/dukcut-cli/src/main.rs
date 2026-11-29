mod cli;
mod commands;
mod common;
mod output;

use std::process::ExitCode;

use anyhow::Result;
use clap::Parser;
use cli::{Cli, Command};
use commands::{bench, check, edit, info, render, rhythm, skills, stills, template, update, words};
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
    let cli = Cli::parse();
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => match error.downcast_ref::<Invalid>() {
            Some(Invalid(issues)) => {
                report(issues, cli.json);
                ExitCode::from(INVALID)
            }
            None => {
                if cli.json {
                    let answer = output::ErrorAnswer {
                        ok: output::No,
                        error: format!("{error:#}"),
                    };
                    output::print(&answer);
                } else {
                    eprintln!("error: {error:#}");
                }
                ExitCode::FAILURE
            }
        },
    }
}

fn run(cli: &Cli) -> Result<()> {
    let as_json = cli.json;
    match &cli.command {
        Command::Probe { file } => info::probe_command(file, as_json),
        Command::Analyze(args) => rhythm::analyze_command(args, as_json),
        Command::Transcribe(args) => words::transcribe_command(args, as_json),
        Command::Validate { project } => info::validate_command(project, as_json),
        Command::Describe {
            project,
            at,
            clip,
            range,
        } => info::describe_command(project, at, clip, range, as_json),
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
        Command::Markers { project } => info::markers_command(project, as_json),
        Command::Words {
            project,
            range,
            clip,
            find,
        } => words::words_command(project, range, clip, find, as_json),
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
        } => stills::frame_command(project, at, output, *width, as_json),
        Command::Sheet(args) => stills::sheet_command(args, as_json),
        Command::Check(args) => check::check_command(args, as_json),
        Command::Render(args) => render::render_command(args, as_json),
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
        Command::Schema {
            ops,
            transcript,
            answers,
        } => info::schema_command(*ops, *transcript, *answers),
        Command::Update { tag } => update::update_command(tag.as_deref(), as_json),
        Command::Skills(command) => skills::skills_command(command, as_json),
    }
}
