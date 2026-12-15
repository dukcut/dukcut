//! `options` and `choose`: the same moment of a project with different
//! edits applied, side by side for the user to pick one, and the pick
//! applied and written down.
//!
//! A round of options is a directory: a picture of each option (and a clip
//! of it, for a stretch), `sheet.png` with them all, `index.html` to look
//! at them in a browser, and `options.json`, which keeps the edits of each
//! and which one was chosen, for later sessions to read.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::edit::{self, Op};
use dukcut_core::{Issue, Project, Timeline};
use dukcut_engine::edits::Media;
use dukcut_engine::image::Image;
use dukcut_engine::progress::Cancelled;
use dukcut_engine::{EncodeOptions, RenderOptions, stills};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cli::OptionsArgs;
use crate::commands::edit::{Editing, cli_reply};
use crate::commands::render::PREVIEW_PRESET;
use crate::common::{Hinted, Invalid, frame_at, frames, optional_range, time_arg};
use crate::output::{self, OptionAnswer, OptionsAnswer, Yes};
use crate::progress::{self, Watcher, signals};

const RECORD: &str = "options.json";
const PAGE: &str = "index.html";
const SHEET: &str = "sheet.png";
const GENERATING: &str = ".dukcut-generating";

/// What `options.json` keeps of a round.
#[derive(Serialize, Deserialize)]
struct Round {
    /// Distinguish even identical reruns in the same directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generation: Option<String>,
    /// What is being chosen, as the page's heading says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    /// The moment shown, as `--at` or `--range` named it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    range: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<String>,
    options: Vec<Choice>,
    /// The id of the option `dukcut choose` applied; null until then.
    chosen: Option<String>,
    /// Advance on every selection, including choices made on other projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selection_version: Option<u64>,
}

#[derive(Serialize, Deserialize)]
struct Choice {
    /// `a`, `b`, `c`…, in the order given.
    id: String,
    label: String,
    /// The edit operations that make this option of the project.
    ops: Vec<Value>,
    /// Its picture, a file beside `options.json`.
    image: String,
    /// Its clip, when the round shows a stretch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    video: Option<String>,
}

fn invalid(message: String, hint: &str) -> Invalid {
    Issue::new("invalid_argument", "", message)
        .with_hint(hint)
        .into()
}

/// One `--try LABEL=OPS`: the label, and the operations as they were
/// written (kept in the record) and as edits.
fn parse_try(text: &str) -> Result<(String, Vec<Value>, Vec<Op>), Invalid> {
    const HINT: &str = "--try 'LABEL=OPS', where OPS is one JSON operation, an array of them, \
                        or a file that holds them: --try 'Serif={\"op\":\"set_style\",…}'";
    let Some((label, ops)) = text.split_once('=') else {
        return Err(invalid(format!("--try {text}: no `=`"), HINT));
    };
    let (label, ops) = (label.trim(), ops.trim());
    if label.is_empty() {
        return Err(invalid(format!("--try {text}: no label"), HINT));
    }
    let read;
    let json = match ops.starts_with(['{', '[']) {
        true => ops,
        false => {
            read = std::fs::read_to_string(ops).map_err(|error| {
                invalid(format!("--try {label}: cannot read {ops}: {error}"), HINT)
            })?;
            read.as_str()
        }
    };
    let failed = |error: String| {
        Invalid::from(
            Issue::new("invalid_ops", "", format!("--try {label}: {error}"))
                .with_hint("run `dukcut schema --ops` for the operations and their fields"),
        )
    };
    let value: Value = serde_json::from_str(json)
        .map_err(|error| failed(format!("operations are not valid JSON: {error}")))?;
    let list = match value {
        Value::Array(list) => list,
        single => vec![single],
    };
    let parsed = list
        .iter()
        .enumerate()
        .map(|(index, op)| {
            serde_json::from_value(op.clone())
                .map_err(|error| failed(format!("operation {index}: {error}")))
        })
        .collect::<Result<Vec<Op>, Invalid>>()?;
    Ok((label.to_string(), list, parsed))
}

/// The project with `ops` applied, resolved: one option's timeline.
fn timeline_with(
    project: &Project,
    path: &Path,
    variant: Option<&str>,
    label: &str,
    ops: &[Op],
) -> Result<Timeline, Invalid> {
    let mut changed = project.clone();
    let context = Media::new(path);
    for (index, op) in ops.iter().enumerate() {
        edit::apply_in(&mut changed, op, &mut Vec::new(), &context).map_err(|error| {
            Invalid::from(Issue {
                hint: error.hint,
                ..Issue::new(
                    "edit_failed",
                    format!("/{index}"),
                    format!("--try {label}: {}", error.message),
                )
            })
        })?;
    }
    let named = |issues: Vec<Issue>| {
        Invalid(
            issues
                .into_iter()
                .map(|issue| Issue {
                    message: format!("--try {label}: {}", issue.message),
                    ..issue
                })
                .collect(),
        )
    };
    match variant {
        Some(name) => dukcut_engine::resolve_variant(&changed, path, name),
        None => dukcut_engine::resolve(&changed, path),
    }
    .map_err(named)
}

/// Serialize round generation, selection and repair across record replacements.
fn lock_round(dir: &Path) -> Result<std::fs::File> {
    let lock = std::fs::File::options()
        .create(true)
        .append(true)
        .read(true)
        .open(dir.join(".dukcut-round.lock"))?;
    lock.lock()?;
    Ok(lock)
}

/// `dukcut options`.
pub fn options_command(args: &OptionsArgs, as_json: bool) -> Result<()> {
    let OptionsArgs {
        project: path,
        output: dir,
        at,
        range,
        tries,
        title,
        scale,
        variant,
    } = args;
    let mut options: Vec<(String, Vec<Value>, Vec<Op>)> = Vec::new();
    for text in tries {
        let (label, raw, ops) = parse_try(text)?;
        if options.iter().any(|(other, ..)| *other == label) {
            return Err(invalid(
                format!("--try {label}: two options have this label"),
                "give each option its own label",
            )
            .into());
        }
        options.push((label, raw, ops));
    }
    if options.len() > 26 {
        return Err(invalid(
            format!("{} options: at most 26", options.len()),
            "a person chooses well between two to six",
        )
        .into());
    }
    let project = dukcut_engine::read(path).map_err(Invalid)?;
    // Every option is made before any is drawn: a mistake in the last one
    // costs no render.
    let timelines = options
        .iter()
        .map(|(label, _, ops)| timeline_with(&project, path, variant.as_deref(), label, ops))
        .collect::<Result<Vec<_>, Invalid>>()?;

    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let _lock = lock_round(dir)?;
    let cache = (path.parent())
        .unwrap_or(Path::new(""))
        .join(".dukcut")
        .join("cache");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let mut round = Round {
        generation: Some(format!("{}-{}", now.as_nanos(), std::process::id())),
        title: title.clone(),
        at: at.clone(),
        range: range.clone(),
        variant: variant.clone(),
        options: Vec::new(),
        chosen: None,
        selection_version: None,
    };
    let mut cells = Vec::new();
    signals::catch();
    for (n, ((label, raw, _), timeline)) in options.into_iter().zip(&timelines).enumerate() {
        let id = char::from(b'a' + n as u8).to_string();
        progress::stage(&format!("option {id}"));
        // A marker may sit elsewhere in each option, so each reads its own.
        let (still, stretch) = match (at, optional_range(timeline, range)?) {
            (Some(at), _) => (frame_at(timeline, time_arg(timeline, "--at", at)?), None),
            (None, Some(range)) => {
                let stretch = frames(timeline, range);
                if stretch.is_empty() {
                    return Err(invalid(
                        format!(
                            "--range {}: no frame of option {label} is in it",
                            args.range.as_deref().unwrap_or_default()
                        ),
                        "name a stretch inside the timeline, START:END in seconds or markers",
                    )
                    .into());
                }
                ((stretch.start + stretch.end) / 2, Some(stretch))
            }
            (None, None) => unreachable!("clap asks for --at or --range"),
        };
        let (width, _) = dukcut_engine::preview::size(timeline.width, timeline.height, *scale);
        let image = format!("{id}.png");
        let frame = stills::frame(timeline, still, Some(width))?;
        if n == 0 {
            // Preview names are reused. Invalidate the old record just before
            // replacing media, even if this process stops before publication.
            crate::common::write_atomic(dir, GENERATING, b"")?;
        }
        frame.save_png(&dir.join(&image))?;
        cells.push((
            format!("{id}  {label}"),
            stills::frame(timeline, still, Some(SHEET_CELL))?,
        ));
        let video = match stretch {
            Some(stretch) => {
                let video = format!("{id}.mp4");
                let options = RenderOptions {
                    encode: EncodeOptions {
                        preset: (*scale < 1.0).then(|| PREVIEW_PRESET.into()),
                        ..Default::default()
                    },
                    frames: Some(stretch),
                    cache: Some(cache.clone()),
                    scale: *scale,
                    ..Default::default()
                };
                progress::resume();
                let rendered =
                    dukcut_engine::render_with(timeline, &dir.join(&video), &options, &Watcher);
                // Stopped, the `cancelled` line says where the render was.
                if !rendered
                    .as_ref()
                    .is_err_and(|error| error.is::<Cancelled>())
                {
                    progress::pause("options");
                }
                rendered?;
                Some(video)
            }
            None => None,
        };
        round.options.push(Choice {
            id,
            label,
            ops: raw,
            image,
            video,
        });
    }
    signals::release();
    progress::clear();
    sheet(&cells).save_png(&dir.join(SHEET))?;
    write(dir, &round)?;
    std::fs::remove_file(dir.join(GENERATING))?;

    let answers: Vec<OptionAnswer> = round
        .options
        .iter()
        .map(|option| OptionAnswer {
            id: option.id.clone(),
            label: option.label.clone(),
            image: dir.join(&option.image),
            video: option.video.as_ref().map(|video| dir.join(video)),
        })
        .collect();
    if as_json {
        output::print(&OptionsAnswer {
            ok: Yes,
            output: dir.clone(),
            page: dir.join(PAGE),
            sheet: dir.join(SHEET),
            record: dir.join(RECORD),
            options: answers,
        });
    } else {
        for option in &answers {
            let shown = option.video.as_ref().unwrap_or(&option.image);
            println!(
                "option  {}  {}  {}",
                option.id,
                option.label,
                shown.display()
            );
        }
        println!("page    {}", dir.join(PAGE).display());
        println!("sheet   {}", dir.join(SHEET).display());
    }
    Ok(())
}

/// `dukcut choose`.
pub fn choose_command(
    project: &Path,
    dir: &Path,
    option: &str,
    dry_run: bool,
    record_only: bool,
    as_json: bool,
) -> Result<()> {
    let _lock = (!dry_run).then(|| lock_round(dir)).transpose()?;
    if dir.join(GENERATING).try_exists()? {
        return Err(invalid(
            "incomplete options round".into(),
            "rerun options to finish regenerating the previews before choosing",
        )
        .into());
    }
    let record = dir.join(RECORD);
    let text = std::fs::read_to_string(&record)
        .with_context(|| format!("cannot read {}", record.display()))?;
    let mut round: Round = serde_json::from_str(&text)
        .with_context(|| format!("{} is not a round of options", record.display()))?;
    let same = |name: &str| name.to_lowercase() == option.to_lowercase();
    let Some(chosen) = (round.options.iter())
        .find(|choice| same(&choice.id))
        .or_else(|| round.options.iter().find(|choice| same(&choice.label)))
    else {
        let known: Vec<String> = (round.options.iter())
            .map(|choice| format!("{} ({})", choice.id, choice.label))
            .collect();
        return Err(invalid(
            format!("{option}: not an option of {}", dir.display()),
            &format!("its options are {}", known.join(", ")),
        )
        .into());
    };
    // NUL reserves this receipt namespace from CLI-supplied edit keys.
    let key = format!(
        "\0choose:{}",
        dukcut_core::sha256::hex(dir.canonicalize()?.as_os_str().as_encoded_bytes())
    );
    let mut editing = Editing::open(project, dry_run)?;
    // A page failure leaves the exact receipted record on disk. A record
    // failure leaves its predecessor. Never repair over a later selection.
    let published = record_only
        && round.chosen.as_ref() == Some(&chosen.id)
        && editing.has_receipt(
            &key,
            &dukcut_core::sha256::hex(&serde_json::to_vec(&round)?),
        );
    if !published {
        round.chosen = Some(chosen.id.clone());
        round.selection_version = Some(
            round
                .selection_version
                .unwrap_or_default()
                .checked_add(1)
                .context("too many selections in this round")?,
        );
    }
    let digest = dukcut_core::sha256::hex(&serde_json::to_vec(&round)?);
    if record_only {
        if !editing.has_receipt(&key, &digest) {
            return Err(invalid(
                "no matching choice for this project and round".into(),
                "check the project, round and selected option before repairing",
            )
            .into());
        }
        write(dir, &round)?;
        if as_json {
            output::print(&output::ChoiceRecorded {
                ok: Yes,
                recorded: Yes,
            });
        } else {
            println!("recorded {option} in {}", dir.display());
        }
        return Ok(());
    }
    let ops = (chosen.ops.iter().enumerate())
        .map(|(index, op)| {
            serde_json::from_value(op.clone()).map_err(|error| {
                Invalid::from(Issue::new(
                    "invalid_ops",
                    format!("/{index}"),
                    format!("{}: operation {index}: {error}", record.display()),
                ))
            })
        })
        .collect::<Result<Vec<Op>, Invalid>>()?;
    editing.set_receipt(&key, &digest);
    editing.apply_and_report(&ops, None, &[], cli_reply(as_json), || {
        write(dir, &round).context("could not finish updating the options record and page; retry with choose --record-only")?;
        Ok(Some(true))
    })
}

/// Writes the record of a round and the page that shows it.
fn write(dir: &Path, round: &Round) -> Result<()> {
    // Every field has string keys and plain values, which cannot fail.
    let record = serde_json::to_string_pretty(round).expect("a round serializes");
    crate::common::write_atomic(dir, RECORD, (record + "\n").as_bytes())?;
    crate::common::write_atomic(dir, PAGE, page(round).as_bytes())
}

/// Width of each option's picture in `sheet.png`.
const SHEET_CELL: u32 = 480;
const GUTTER: u32 = 4;

/// Every option's picture in one, each labelled with its letter and label:
/// what the agent looks at, and what a chat without a browser is sent.
fn sheet(cells: &[(String, Image)]) -> Image {
    let columns = cells.len().clamp(1, 3) as u32;
    let rows = (cells.len() as u32).div_ceil(columns);
    // Options may differ in size (one that sets the output's): the largest.
    let width = cells
        .iter()
        .map(|(_, image)| image.width)
        .max()
        .unwrap_or(2);
    let height = cells
        .iter()
        .map(|(_, image)| image.height)
        .max()
        .unwrap_or(2);
    let mut sheet = Image::new(
        columns * (width + GUTTER) + GUTTER,
        rows * (height + GUTTER) + GUTTER,
        [40, 40, 40],
    );
    for (n, (label, image)) in cells.iter().enumerate() {
        let (column, row) = (n as u32 % columns, n as u32 / columns);
        let (x, y) = (
            GUTTER + column * (width + GUTTER),
            GUTTER + row * (height + GUTTER),
        );
        sheet.paste(image, x, y);
        sheet.label(x, y, label, (width / 240).max(1));
    }
    sheet
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The page of a round: its options side by side, each with its letter,
/// its label and the edits that make it, the chosen one marked. It says
/// nothing in a language of its own, so the title is all the user reads.
fn page(round: &Round) -> String {
    let title = escape(round.title.as_deref().unwrap_or("Options"));
    let mut cards = String::new();
    for option in &round.options {
        let (id, label) = (escape(&option.id.to_uppercase()), escape(&option.label));
        let image = escape(&option.image);
        let media = match &option.video {
            Some(video) => format!(
                "<video src=\"{}\" poster=\"{image}\" autoplay muted loop controls playsinline></video>",
                escape(video)
            ),
            None => format!("<a href=\"{image}\"><img src=\"{image}\" alt=\"{id}: {label}\"></a>"),
        };
        let chosen = round.chosen.as_deref() == Some(option.id.as_str());
        // Every value is a plain one, which cannot fail.
        let ops = serde_json::to_string_pretty(&option.ops).expect("operations serialize");
        let _ = write!(
            cards,
            "<article{class}>\n{media}\n<h2><b>{id}</b> {label}{mark}</h2>\n\
             <details><summary>JSON</summary><pre>{ops}</pre></details>\n</article>\n",
            class = if chosen { " class=\"chosen\"" } else { "" },
            mark = if chosen { " <i>✓</i>" } else { "" },
            ops = escape(&ops),
        );
    }
    format!(
        "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title}</title>\n<style>{STYLE}</style>\n</head>\n<body>\n\
         <h1>{title}</h1>\n<main>\n{cards}</main>\n</body>\n</html>\n"
    )
}

const STYLE: &str = "
:root { color-scheme: light dark; --ground: #f4f4f2; --card: #fff; --ink: #1a1a1a; --soft: #6b6b6b; --line: #dcdcd8; --mark: #1f7a4d; }
@media (prefers-color-scheme: dark) { :root { --ground: #141414; --card: #1e1e1e; --ink: #f0f0f0; --soft: #9a9a9a; --line: #333; --mark: #4cc38a; } }
* { box-sizing: border-box; }
body { margin: 0; padding: 24px 16px 48px; background: var(--ground); color: var(--ink); font: 16px/1.4 system-ui, sans-serif; }
h1 { max-width: 1600px; margin: 0 auto 20px; font-size: 22px; font-weight: 600; }
main { max-width: 1600px; margin: 0 auto; display: grid; gap: 16px; grid-template-columns: repeat(auto-fit, minmax(min(100%, 340px), 1fr)); align-items: start; }
article { background: var(--card); border: 2px solid var(--line); border-radius: 10px; overflow: hidden; }
article.chosen { border-color: var(--mark); }
img, video { display: block; width: 100%; height: auto; background: #000; }
h2 { margin: 0; padding: 12px 14px; font-size: 17px; font-weight: 500; display: flex; gap: 10px; align-items: center; }
h2 b { flex: none; min-width: 30px; padding: 2px 8px; border-radius: 6px; background: var(--ink); color: var(--card); text-align: center; font-weight: 700; }
h2 i { margin-left: auto; color: var(--mark); font-style: normal; font-weight: 700; }
details { padding: 0 14px 12px; color: var(--soft); font-size: 13px; }
summary { cursor: pointer; }
pre { margin: 8px 0 0; overflow-x: auto; font: 12px/1.45 ui-monospace, monospace; }
";
