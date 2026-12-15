//! What each command prints with `--json`: one type per answer, so the
//! answers have a schema (`dukcut schema --answers`) that the SDK's types
//! are checked against.

use std::path::PathBuf;

use dukcut_core::beats::{self, Beat, Onset, Pick};
use dukcut_core::media::MediaInfo;
use dukcut_core::templates::{
    MergeReport, TemplateEntry, TemplateKind, TemplateProvides, TemplateVar,
};
use dukcut_core::{FrameRate, Issue, Project, Time, Timeline, marker};
use dukcut_engine::check;
use schemars::generate::SchemaSettings;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};

/// Prints an answer as one line of JSON. It goes through a `Value`, whose
/// keys are sorted (serde_json is built without `preserve_order`), so keys
/// come out alphabetically whatever the order of the fields, as they
/// always have. `probe` prints its facts directly, in field order.
pub fn print(answer: &impl Serialize) {
    // Every field has string keys and plain values, which cannot fail.
    let value = serde_json::to_value(answer).expect("answers serialize");
    match crate::progress::json() {
        true => crate::progress::done(value),
        false => println!("{value}"),
    }
}

/// The JSON Schema of every answer, keyed by command (and by the flag
/// that changes the shape of one, as `words --find` does), and of the
/// two failures any command can answer with.
pub fn schema() -> Schema {
    let mut generator = SchemaGenerator::new(SchemaSettings::default().for_serialize());
    let answers = [
        ("init", generator.subschema_for::<Initialized>()),
        ("probe", generator.subschema_for::<Probed>()),
        ("analyze", generator.subschema_for::<Analyzed>()),
        ("sync", generator.subschema_for::<SyncAnswer>()),
        ("fetch", generator.subschema_for::<FetchAnswer>()),
        ("relink", generator.subschema_for::<RelinkAnswer>()),
        ("transcribe", generator.subschema_for::<Transcribed>()),
        ("correct", generator.subschema_for::<CorrectedAnswer>()),
        (
            "correct --unsure",
            generator.subschema_for::<UnsureAnswer>(),
        ),
        (
            "correct --speaker",
            generator.subschema_for::<SpeakersAnswer>(),
        ),
        (
            "transcripts merge",
            generator.subschema_for::<MergedAnswer>(),
        ),
        ("validate", generator.subschema_for::<Validated>()),
        (
            "capabilities",
            generator.subschema_for::<CapabilitiesAnswer>(),
        ),
        ("context", generator.subschema_for::<ContextAnswer>()),
        ("describe", generator.subschema_for::<Described>()),
        ("beats", generator.subschema_for::<BeatsAnswer>()),
        ("markers", generator.subschema_for::<Markers>()),
        ("track", generator.subschema_for::<TrackAnswer>()),
        ("reframe", generator.subschema_for::<ReframeAnswer>()),
        (
            "markers --chapters",
            generator.subschema_for::<ChaptersAnswer>(),
        ),
        ("words", generator.subschema_for::<WordsAnswer>()),
        ("words --find", generator.subschema_for::<Found>()),
        ("edit", generator.subschema_for::<Edited>()),
        ("subtitles", generator.subschema_for::<Edited>()),
        ("subtitles --export", generator.subschema_for::<Exported>()),
        ("subtitles --check", generator.subschema_for::<CueReport>()),
        ("undo", generator.subschema_for::<Stepped>()),
        ("redo", generator.subschema_for::<Stepped>()),
        ("diff", generator.subschema_for::<Compared>()),
        ("frame", generator.subschema_for::<FrameAnswer>()),
        ("sheet", generator.subschema_for::<SheetAnswer>()),
        ("options", generator.subschema_for::<OptionsAnswer>()),
        ("choose", generator.subschema_for::<Edited>()),
        (
            "choose --record-only",
            generator.subschema_for::<ChoiceRecorded>(),
        ),
        ("check", generator.subschema_for::<Checked>()),
        ("render", generator.subschema_for::<Rendered>()),
        ("cycles", generator.subschema_for::<Baked>()),
        ("composite", generator.subschema_for::<Composited>()),
        ("watch", generator.subschema_for::<WatchEvent>()),
        ("presets", generator.subschema_for::<PresetsAnswer>()),
        ("encoders", generator.subschema_for::<EncodersAnswer>()),
        ("measure", generator.subschema_for::<Measured>()),
        ("fonts", generator.subschema_for::<FontsAnswer>()),
        ("bench", generator.subschema_for::<Benched>()),
        ("template", generator.subschema_for::<Made>()),
        ("template --list", generator.subschema_for::<Variables>()),
        (
            "templates find",
            generator.subschema_for::<TemplatesFound>(),
        ),
        ("templates show", generator.subschema_for::<TemplateShown>()),
        ("templates use", generator.subschema_for::<TemplatesUsed>()),
        ("templates add", generator.subschema_for::<TemplateAdded>()),
        ("update", generator.subschema_for::<Updated>()),
        ("skills install", generator.subschema_for::<SkillsAnswer>()),
        ("skills update", generator.subschema_for::<SkillsAnswer>()),
        ("skills status", generator.subschema_for::<SkillsAnswer>()),
        ("invalid", generator.subschema_for::<InvalidAnswer>()),
        ("error", generator.subschema_for::<ErrorAnswer>()),
        ("events", generator.subschema_for::<Events>()),
    ];
    let mut definitions = generator.take_definitions(true);
    // A project in an answer is described as a project file is (see
    // `project_file`): with the default contract, in which a field that has
    // a default may be left out.
    let mut files = SchemaGenerator::default();
    files.subschema_for::<Project>();
    for (name, schema) in files.take_definitions(true) {
        // A type both use (`FrameRate`) must read the same in both.
        let replaced = definitions.insert(name.clone(), schema.clone());
        assert!(
            replaced.is_none_or(|replaced| replaced == schema),
            "{name} differs between the answers and the project format"
        );
    }
    let required: Vec<&str> = answers.iter().map(|(name, _)| *name).collect();
    let properties: Map<String, Value> = answers
        .into_iter()
        .map(|(name, schema)| (name.to_string(), schema.to_value()))
        .collect();
    json_schema!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Answers",
        "description": "What each command prints with --json, by command. Any command can instead answer `invalid` (exit status 2: the project, an argument or the edit is at fault) or `error` (exit status 1: anything else). `probe` and `analyze` answer without `ok`. `events` are the lines printed with --json --progress, by their `event`; the last is `done` (the answer, with `event` and `t`), `failed` or `cancelled`. `watch` prints its own events with them, each render's `plan`, `stage`, `progress` and `note` between its `watching`, `rendered`, `invalid` and `failed` (which, unlike the `failed` that ends a command, has no `exit`).",
        "type": "object",
        "properties": properties,
        "required": required,
        "$defs": definitions,
    })
}

/// `true`, the `ok` of an answer that succeeded.
#[derive(Default)]
pub struct Yes;

impl Serialize for Yes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(true)
    }
}

impl JsonSchema for Yes {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Yes".into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "boolean", "const": true})
    }
}

/// `false`, the `ok` of a failure.
pub struct No;

impl Serialize for No {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(false)
    }
}

impl JsonSchema for No {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "No".into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "boolean", "const": false})
    }
}

/// A type that is one string, the `event` of a line of progress.
macro_rules! event_name {
    ($name:ident, $text:literal) => {
        pub struct $name;

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str($text)
            }
        }

        impl JsonSchema for $name {
            fn schema_name() -> std::borrow::Cow<'static, str> {
                stringify!($name).into()
            }

            fn inline_schema() -> bool {
                true
            }

            fn json_schema(_: &mut SchemaGenerator) -> Schema {
                json_schema!({"type": "string", "const": $text})
            }
        }
    };
}

event_name!(StartedName, "started");
event_name!(PlanName, "plan");
event_name!(StageName, "stage");
event_name!(ProgressName, "progress");
event_name!(NoteName, "note");
event_name!(DoneName, "done");
event_name!(FailedName, "failed");
event_name!(CancelledName, "cancelled");

/// With `--json --progress`: the lines a command prints, by their `event`.
/// Every line has `event` and `t`, the seconds since the command started.
#[derive(JsonSchema)]
#[allow(
    dead_code,
    reason = "only its schema is used: each line is written on its own"
)]
pub struct Events {
    pub started: StartedEvent,
    pub plan: PlanEvent,
    pub stage: StageEvent,
    pub progress: ProgressEvent,
    pub note: NoteEvent,
    pub done: DoneEvent,
    pub failed: FailedEvent,
    pub cancelled: CancelledEvent,
}

/// The first line: the command has begun.
#[derive(Serialize, JsonSchema)]
pub struct StartedEvent {
    pub event: StartedName,
    pub t: f64,
    pub command: String,
}

/// What a render will do, once it is worked out.
#[derive(Serialize, JsonSchema)]
pub struct PlanEvent {
    pub event: PlanName,
    pub t: f64,
    /// Frames of the output, and of them those to encode, taken from the
    /// cache and copied from a source.
    pub frames: i64,
    pub encode_frames: i64,
    pub cached_frames: i64,
    pub copied_frames: i64,
    /// Pieces to encode and pieces already in the cache; both 0 in one pass.
    pub pieces: usize,
    pub cached_pieces: usize,
    pub workers: usize,
    /// Written in one pass, not assembled from cached pieces.
    pub one_pass: bool,
    /// `none`, `cached`, or `encode`.
    pub sound: String,
}

/// What the command is doing now.
#[derive(Serialize, JsonSchema)]
pub struct StageEvent {
    pub event: StageName,
    pub t: f64,
    /// For a render: preparing, pieces, encoding, sound or assembling.
    pub stage: String,
}

/// How far it is: at most four a second while it moves, and one a second
/// at least while the command runs.
#[derive(Serialize, JsonSchema)]
pub struct ProgressEvent {
    pub event: ProgressName,
    pub t: f64,
    pub stage: String,
    /// Units done of `total`, and their name (frames, seconds of sound);
    /// null for work that is not counted.
    pub done: Option<f64>,
    pub total: Option<f64>,
    pub unit: Option<String>,
    /// `done` over `total`, never going back; 1 when all is done.
    pub fraction: Option<f64>,
    /// Units of work per second, from those that took work (not the
    /// cached or copied ones), and the seconds the rest should take.
    pub rate: Option<f64>,
    pub eta: Option<f64>,
}

/// Something worth knowing now, such as which encoder was chosen.
#[derive(Serialize, JsonSchema)]
pub struct NoteEvent {
    pub event: NoteName,
    pub t: f64,
    pub message: String,
}

/// The last line when the command succeeded: its usual answer, with
/// `event` and `t` added.
#[derive(Serialize, JsonSchema)]
pub struct DoneEvent {
    pub event: DoneName,
    pub t: f64,
    /// Absent for bare answers such as a schema.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ok: Option<Yes>,
}

/// The last line when the command failed: `exit` is its exit status, and
/// `issues` what is wrong when the input is at fault (exit status 2).
#[derive(Serialize, JsonSchema)]
pub struct FailedEvent {
    pub event: FailedName,
    pub t: f64,
    pub ok: No,
    pub exit: u8,
    pub error: String,
    pub issues: Vec<Issue>,
}

/// The last line when SIGINT or SIGTERM stopped the command (exit status
/// 130 or 143). Pieces it finished stay in the cache; nothing is left
/// under the output's name.
#[derive(Serialize, JsonSchema)]
pub struct CancelledEvent {
    pub event: CancelledName,
    pub t: f64,
    pub ok: No,
    pub exit: u8,
    /// SIGINT or SIGTERM.
    pub signal: String,
    pub stage: String,
    /// Units done when it stopped, when they are counted.
    pub done: Option<f64>,
}

/// The project, an argument or the edit is at fault (exit status 2).
#[derive(Serialize, JsonSchema)]
pub struct InvalidAnswer<'a> {
    pub ok: No,
    pub issues: &'a [Issue],
}

/// Anything else went wrong (exit status 1).
#[derive(Serialize, JsonSchema)]
pub struct ErrorAnswer {
    pub ok: No,
    pub error: String,
}

/// A timeline in numbers.
#[derive(Serialize, JsonSchema)]
pub struct Summary {
    pub tracks: usize,
    pub clips: usize,
    pub duration: Time,
    pub frames: i64,
    pub width: u32,
    pub height: u32,
    pub fps: FrameRate,
}

impl Summary {
    pub fn of(timeline: &Timeline) -> Self {
        Summary {
            tracks: timeline.tracks.len(),
            clips: timeline.clip_count(),
            duration: timeline.duration(),
            frames: timeline.frames,
            width: timeline.width,
            height: timeline.height,
            fps: timeline.fps,
        }
    }
}

/// `dukcut analyze`.
#[derive(Serialize, JsonSchema)]
pub struct Analyzed<'a> {
    pub duration: Time,
    pub silences: Vec<Stretch>,
    /// Times of shot changes: the first frame of the new shot after a cut,
    /// the middle of a gradual change.
    pub scenes: Vec<f64>,
    /// Those of `scenes` that are gradual changes (dissolves, fades)
    /// rather than cuts.
    pub gradual_scenes: Vec<f64>,
    /// Integrated loudness in LUFS, to a tenth.
    pub loudness: Option<f64>,
    /// Null without sound, or with `--no-beats`.
    pub rhythm: Option<AnalyzedRhythm<'a>>,
}

/// `dukcut fetch`.
#[derive(Serialize, JsonSchema)]
pub struct FetchAnswer {
    pub ok: Yes,
    /// The project file was changed (not with --dry-run, nor when nothing
    /// was downloaded).
    pub saved: bool,
    /// Where downloads go.
    pub folder: String,
    /// Every asset with a `url` that was asked for, by id.
    pub assets: Vec<FetchedAsset>,
    /// The changes to the project, as `dukcut diff` lists them.
    pub changes: Vec<String>,
}

/// What `dukcut fetch` did with one asset.
#[derive(Serialize, JsonSchema)]
pub struct FetchedAsset {
    pub id: String,
    /// Its address, without the credentials it may hold.
    pub url: String,
    /// `downloaded`, `present` (its file is there and was not asked
    /// again), `unchanged` (asked again with --update, the server said it
    /// had not changed), `updated` (downloaded again) or `would_download`
    /// (--dry-run).
    pub status: String,
    /// Its file, as the asset's `path` writes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Bytes downloaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// The SHA-256 of what was downloaded, to pin as the asset's `sha256`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// `dukcut relink`.
#[derive(Serialize, JsonSchema)]
pub struct RelinkAnswer {
    pub ok: Yes,
    /// The project file was changed (not with --dry-run).
    pub saved: bool,
    /// Every file the project uses that was missing (and, with
    /// --remember, every asset whose fingerprint was recorded).
    pub files: Vec<RelinkedFile>,
    /// Files the project names by an absolute path outside its folder,
    /// which another machine will not have there.
    pub outside: Vec<String>,
    /// How many files were looked at.
    pub searched: usize,
    /// The search stopped at --max-files or --depth before seeing
    /// everything.
    pub truncated: bool,
    /// The changes to the project, as `dukcut diff` lists them.
    pub changes: Vec<String>,
}

/// One file `dukcut relink` looked for.
#[derive(Serialize, JsonSchema)]
pub struct RelinkedFile {
    /// `asset`, `transcript` or `font`.
    pub kind: String,
    /// The asset's id; for a font, its place in `fonts`.
    pub id: String,
    /// Where the project names it (a JSON pointer).
    pub pointer: String,
    /// The path the project had.
    pub was: String,
    /// `linked` (or `would_link` with --dry-run), `remembered`,
    /// `name_only` (a file of that name whose content is unknown or
    /// different: linked only with --accept-name or --asset), `ambiguous`
    /// (several such files), `not_found`.
    pub status: String,
    /// How it was found: `fingerprint`, `name` or `given` (--asset).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// The new path, as the project writes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The files of the same name found, for `name_only` and `ambiguous`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
}

/// `dukcut sync`.
#[derive(Serialize, JsonSchema)]
pub struct SyncAnswer {
    pub ok: Yes,
    /// The first file: the others are measured against it.
    pub reference: String,
    /// Every other file, in the order given.
    pub files: Vec<SyncedFile>,
    /// Seconds it took.
    pub seconds: f64,
}

/// How one file lines up with the reference.
#[derive(Serialize, JsonSchema)]
pub struct SyncedFile {
    pub path: String,
    /// Seconds into the reference at which this file begins; negative when
    /// it began earlier. The best guess even without a match.
    pub offset: f64,
    /// From 0 to 1: how far the best match stands above the next best.
    pub confidence: f64,
    /// `confidence` is 0.4 or more: the two share their sound.
    pub matched: bool,
    /// How much faster this file's clock runs, in millionths; null where
    /// the two share less than 20 seconds.
    pub drift_ppm: Option<f64>,
    /// Seconds of sound the two share.
    pub overlap: f64,
    /// Seconds of this file's sound.
    pub duration: f64,
}

/// Seconds where something begins and ends.
#[derive(Serialize, JsonSchema)]
pub struct Stretch {
    pub start: f64,
    pub end: f64,
}

/// A [`beats::Rhythm`] without its `duration`, in seconds of the file.
#[derive(Serialize, JsonSchema)]
pub struct AnalyzedRhythm<'a> {
    pub tempo: Option<f64>,
    pub confidence: f64,
    pub tempo_range: Option<[f64; 2]>,
    pub meter: Option<u32>,
    pub beats: &'a [Beat],
    pub onsets: &'a [Onset],
}

impl<'a> AnalyzedRhythm<'a> {
    pub fn of(rhythm: &'a beats::Rhythm) -> Self {
        AnalyzedRhythm {
            tempo: rhythm.tempo,
            confidence: rhythm.confidence,
            tempo_range: rhythm.tempo_range,
            meter: rhythm.meter,
            beats: &rhythm.beats,
            onsets: &rhythm.onsets,
        }
    }
}

/// `dukcut transcribe`.
#[derive(Serialize, JsonSchema)]
pub struct Transcribed {
    pub ok: Yes,
    pub output: PathBuf,
    pub language: Option<String>,
    pub origin: Option<String>,
    pub segments: usize,
    pub words: usize,
    /// Words whose times were guessed from their segment's.
    pub estimated_words: usize,
    /// Where the last word ends, in seconds of the media file.
    pub end: f64,
}

/// `dukcut correct`.
#[derive(Serialize, JsonSchema)]
pub struct CorrectedAnswer {
    pub ok: Yes,
    /// The transcript read.
    pub file: PathBuf,
    /// Where the corrected transcript is written, or would be.
    pub output: PathBuf,
    /// Written: not a dry run, and something was replaced (or `-o` given).
    pub saved: bool,
    /// Replacements made, by every rule.
    pub replacements: usize,
    /// Each `--replace`, in order, with how many times it replaced.
    pub rules: Vec<CorrectionRule>,
    /// Every replacement, in the order made.
    pub changes: Vec<Correction>,
    /// Things worth knowing about the result.
    pub notes: Vec<String>,
}

/// One `--replace FROM=TO`.
#[derive(Serialize, JsonSchema)]
pub struct CorrectionRule {
    pub from: String,
    /// Empty when the words are removed.
    pub to: String,
    /// How many times it replaced; 0 when FROM is not said.
    pub count: usize,
}

/// One replacement made in a transcript.
#[derive(Serialize, JsonSchema)]
pub struct Correction {
    /// The rule that made it: its index in `rules`.
    pub rule: usize,
    /// Seconds in the media file, from the first old word's start to the
    /// last one's end.
    pub start: f64,
    pub end: f64,
    /// The old words, as the transcript had them.
    pub from: String,
    /// The new words, as written; empty when removed.
    pub to: String,
}

/// `dukcut correct --unsure`.
#[derive(Serialize, JsonSchema)]
pub struct UnsureAnswer {
    pub ok: Yes,
    pub file: PathBuf,
    /// The probability the words listed are under.
    pub below: f64,
    /// Words the transcript gives a probability for; 0 when it gives none
    /// (subtitles imported, say), so none can be listed.
    pub rated: usize,
    pub words: Vec<UnsureWord>,
}

/// A word recognition was unsure of.
#[derive(Serialize, JsonSchema)]
pub struct UnsureWord {
    pub text: String,
    /// Seconds in the media file.
    pub start: f64,
    pub end: f64,
    pub probability: f64,
    /// Up to three words said before it, and after it.
    pub before: String,
    pub after: String,
}

/// `dukcut validate`.
#[derive(Serialize, JsonSchema)]
pub struct Validated {
    pub ok: Yes,
    pub summary: Summary,
}

/// `dukcut capabilities`. Describes the binary without probing the host.
#[derive(Serialize, JsonSchema)]
pub struct CapabilitiesAnswer {
    pub ok: Yes,
    pub version: &'static str,
    /// Enabled optional Cargo features.
    pub features: Vec<&'static str>,
    /// Runnable command names, including paths such as `templates find`.
    pub commands: Vec<String>,
    /// Long flags by command, with shared flags under `global`.
    pub options: std::collections::BTreeMap<String, Vec<String>>,
    /// Edit operation names accepted by `schema --op`.
    pub ops: Vec<String>,
}

/// `dukcut context`. Success means the project could be read. Check
/// `problems` before rendering it.
#[derive(Serialize, JsonSchema)]
pub struct ContextAnswer {
    pub ok: Yes,
    /// SHA-256 of the project file, for `edit --if-revision`.
    pub revision: String,
    pub width: u32,
    pub height: u32,
    pub fps: FrameRate,
    /// Resolved duration in seconds, null when validation failed.
    pub duration: Option<Time>,
    pub tracks: usize,
    pub clip_count: usize,
    /// Up to 50 top-level clips in project order.
    pub clips: Vec<ContextClip>,
    /// Up to 10 validation issues.
    pub problems: Vec<Issue>,
    /// Up to 20 notes from the project, markers, tracks and clips.
    pub decisions: Vec<String>,
    /// Some entries were omitted or strings shortened with an ellipsis.
    pub truncated: bool,
}

/// A top-level clip as written in the project. Times are seconds.
#[derive(Serialize, JsonSchema)]
pub struct ContextClip {
    pub track: String,
    pub id: String,
    pub kind: &'static str,
    /// Asset or composition id, text excerpt, or null for other kinds.
    pub source: Option<String>,
    pub start: f64,
    #[serde(rename = "in")]
    pub source_in: f64,
    pub duration: f64,
}

/// `dukcut describe`.
#[derive(Serialize, JsonSchema)]
pub struct Described {
    pub ok: Yes,
    /// SHA-256 of the project file used to produce this description.
    pub revision: String,
    pub text: String,
}

/// `dukcut beats`.
#[derive(Serialize, JsonSchema)]
pub struct BeatsAnswer {
    pub ok: Yes,
    pub clip: String,
    pub asset: String,
    pub path: String,
    /// `project`, or `composition ID`: whose seconds `time` is in.
    pub timeline: String,
    /// The analysis was kept in `.dukcut/beats` from before.
    pub cached: bool,
    pub tempo: Option<f64>,
    /// The tempo as heard on the timeline, at the clip's fixed speed.
    pub timeline_tempo: Option<f64>,
    pub confidence: f64,
    pub tempo_range: Option<[f64; 2]>,
    pub meter: Option<u32>,
    pub what: Pick,
    pub beats: Vec<beats::Placed>,
    pub onsets: Vec<beats::Placed>,
    /// Why the file has nothing of `what` at all.
    pub missing: Option<String>,
}

/// `dukcut reframe`.
#[derive(Serialize, JsonSchema)]
pub struct ReframeAnswer {
    pub ok: Yes,
    /// The variant whose frame is placed; absent for the project's canvas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    /// Each shot: its time, what the frame does, how sure the subject is,
    /// and the path of the frame's middle.
    pub shots: Vec<dukcut_core::motion::ReframeShot>,
    /// The `reframe` edit's notes for this plan.
    pub notes: Vec<String>,
    /// Clips the edit makes `fit: cover` so that they fill the canvas.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub covered: Vec<String>,
    /// The contact sheet written, with `--sheet`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// The analysis was kept in `.dukcut/analysis` from before.
    pub cached: bool,
    /// Seconds the plan took.
    pub seconds: f64,
}

/// `dukcut track`.
#[derive(Serialize, JsonSchema)]
pub struct TrackAnswer {
    pub ok: Yes,
    pub clip: String,
    /// The timeline second the point was given at, and where it was.
    pub at: f64,
    pub point: [f64; 2],
    /// How many frames it was followed on.
    pub frames: usize,
    /// The track as few keys as come within the tolerance of it: what the
    /// `follow` edit writes, in timeline seconds.
    pub keys: Vec<TrackKey>,
    /// Every frame, with `--all`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub samples: Vec<dukcut_core::motion::TrackSample>,
    /// Where it was lost, forward and backward of `at`.
    pub lost: Vec<dukcut_core::motion::Lost>,
    /// The analysis was kept in `.dukcut/analysis` from before.
    pub cached: bool,
}

/// One key of a track.
#[derive(Serialize, JsonSchema)]
pub struct TrackKey {
    /// Timeline seconds.
    pub time: f64,
    pub position: [f64; 2],
}

/// `dukcut probe`: the file's streams, chapters and tags.
#[derive(Serialize, JsonSchema)]
pub struct Probed {
    #[serde(flatten)]
    pub info: MediaInfo,
    /// In the file's order; empty when it has none.
    pub chapters: Vec<FileChapter>,
    /// The container's tags by name, those FFmpeg writes of its own
    /// (`encoder`, an MP4's brands) included.
    pub tags: std::collections::BTreeMap<String, String>,
}

/// A chapter of a media file.
#[derive(Serialize, JsonSchema)]
pub struct FileChapter {
    /// Seconds from the start of the file.
    pub start: f64,
    pub end: f64,
    pub title: String,
}

/// `dukcut markers --chapters`: the chapters a render (of `--range`, when
/// given) writes into the file.
#[derive(Serialize, JsonSchema)]
pub struct ChaptersAnswer {
    pub ok: Yes,
    pub chapters: Vec<ChapterEntry>,
}

#[derive(Serialize, JsonSchema)]
pub struct ChapterEntry {
    /// Seconds from the start of the render.
    pub start: f64,
    pub end: f64,
    /// Its frames in the render, end excluded.
    pub frames: [i64; 2],
    pub title: String,
    /// The marker it starts at; `null` for the opening chapter added at 0.
    pub marker: Option<String>,
    /// `start` as a video description writes it: `M:SS`, or `H:MM:SS`
    /// from an hour on.
    pub timestamp: String,
}

/// `dukcut markers`.
#[derive(Serialize, JsonSchema)]
pub struct Markers {
    pub ok: Yes,
    pub markers: Vec<MarkerEntry>,
}

/// A marker, where it is on the timeline and what plays there.
#[derive(Serialize, JsonSchema)]
pub struct MarkerEntry {
    #[serde(flatten)]
    pub marker: marker::Placed,
    /// The frame on screen at `start`.
    pub frame: Option<i64>,
    /// For a stretch, the frames `--range @id` covers, end excluded.
    pub frames: Option<[i64; 2]>,
    /// On the timeline and not past its end.
    pub visible: bool,
    pub past_end: bool,
    /// The clips playing at `frame`, top track first.
    pub playing: Vec<Playing>,
}

#[derive(Serialize, JsonSchema)]
pub struct Playing {
    pub track: String,
    pub clip: String,
}

/// `dukcut words`.
#[derive(Serialize, JsonSchema)]
pub struct WordsAnswer {
    pub ok: Yes,
    pub words: Vec<SpokenWord>,
    pub lines: Vec<Line>,
    pub unheard: Vec<Unheard>,
    /// With `--dialogue`: the words by turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turns: Option<Vec<Turn>>,
}

/// A word said on the timeline.
#[derive(Serialize, JsonSchema)]
pub struct SpokenWord {
    pub text: String,
    pub start: f64,
    pub end: f64,
    pub clip: String,
    pub track: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub via: Vec<String>,
    pub asset: String,
    pub source_start: f64,
    pub source_end: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probability: Option<f64>,
    /// Only there, as `true`, when the times are a guess.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub estimated: bool,
    /// Only there, as `true`, when an edit cut into the word.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
    /// Who says it, by the id the transcript gives them, when it says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
}

impl From<&dukcut_core::words::Spoken> for SpokenWord {
    fn from(word: &dukcut_core::words::Spoken) -> Self {
        SpokenWord {
            text: word.text.clone(),
            start: word.start,
            end: word.end,
            clip: word.clip.clone(),
            track: word.track.clone(),
            via: word.via.clone(),
            asset: word.asset.clone(),
            source_start: word.source_start,
            source_end: word.source_end,
            probability: word.probability,
            estimated: word.estimated,
            partial: word.partial,
            speaker: word.speaker.clone(),
        }
    }
}

/// Words grouped for reading.
#[derive(Serialize, JsonSchema)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    /// The clip of its first word, `outer/inner` inside a composition.
    pub clip: String,
    pub text: String,
    /// Who says it, when the transcript says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
}

/// A turn of a dialogue: what one speaker says before another speaks.
#[derive(Serialize, JsonSchema)]
pub struct Turn {
    /// The id of the speaker, and the name the transcript gives them; both
    /// left out when the transcript does not say who speaks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// A clip with a transcript that is not heard.
#[derive(Serialize, JsonSchema)]
pub struct Unheard {
    pub clip: String,
    pub via: Vec<String>,
    #[schemars(extend("enum" = ["muted", "frozen", "reversed", "no sound"]))]
    pub reason: &'static str,
    pub words: usize,
}

/// `dukcut words --find`.
#[derive(Serialize, JsonSchema)]
pub struct Found {
    pub ok: Yes,
    pub matches: Vec<Match>,
    /// With `--cut`: the edit that removes the matches, for `dukcut edit`.
    pub op: Option<CutRanges>,
    /// With `--cut`: seconds the edit takes out of the timeline.
    pub removed: Option<f64>,
    /// Things worth knowing: words with guessed times, cuts `--pad` left
    /// nothing of, transcripts without a list of fillers.
    pub notes: Vec<String>,
}

/// A `cut_ranges` edit operation.
#[derive(Serialize, JsonSchema)]
pub struct CutRanges {
    pub op: CutRangesOp,
    /// `[start, end]` in timeline seconds from before the edit, in order,
    /// none overlapping.
    pub ranges: Vec<[f64; 2]>,
}

/// The name of the `cut_ranges` operation.
#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CutRangesOp {
    CutRanges,
}

/// Where a phrase is said.
#[derive(Serialize, JsonSchema)]
pub struct Match {
    pub phrase: String,
    pub start: f64,
    pub end: f64,
    pub clips: Vec<String>,
    pub text: String,
    /// Where the word before it ends, to cut the pause along with it.
    pub previous_end: Option<f64>,
    /// Where the word after it starts.
    pub next_start: Option<f64>,
    /// What `--cut` takes out for it: the words and the shorter pause
    /// around them, less `--pad`; null when the pad leaves nothing.
    pub cut: Option<[f64; 2]>,
    pub words: Vec<SpokenWord>,
}

/// `dukcut edit` and `dukcut subtitles`.
#[derive(Serialize, JsonSchema)]
pub struct Edited {
    pub ok: Yes,
    /// SHA-256 of the saved project, unchanged for a dry run.
    pub revision: String,
    /// This request was already applied under the same idempotency key.
    pub replayed: bool,
    /// Written to the file: not a dry run, and something changed.
    pub saved: bool,
    /// One line per change.
    pub changes: Vec<String>,
    /// The before/after picture, when one was asked for and a frame changed.
    pub preview: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<Summary>,
    /// Digest of the keyed request, including on replay.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt: Option<String>,
    /// Current validation problems on an acknowledged replay.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<Issue>,
    /// Whether choose updated both the round record and the page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recorded: Option<bool>,
    /// Things worth knowing about the result.
    pub notes: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
pub struct ChoiceRecorded {
    pub ok: Yes,
    pub recorded: Yes,
}

/// `dukcut subtitles --export`.
#[derive(Serialize, JsonSchema)]
pub struct Exported {
    pub ok: Yes,
    pub output: PathBuf,
    pub format: SubtitleFormat,
    /// Subtitles written.
    pub cues: usize,
    /// Where the last one ends, in seconds of the file.
    pub end: f64,
    /// The language of the cues, when known: the track's `language`, or
    /// the transcripts'.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Things worth knowing about the result.
    pub notes: Vec<String>,
}

/// The kind of subtitle file, picked by its extension.
#[derive(Clone, Copy, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SubtitleFormat {
    Srt,
    Vtt,
    /// A cue file, `.json`, to translate.
    Json,
}

/// `dukcut subtitles PROJECT CUES --check`: what is wrong with a cue file,
/// as a translation of `against` when given.
#[derive(Serialize, JsonSchema)]
pub struct CueReport {
    pub ok: Yes,
    pub file: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub against: Option<PathBuf>,
    pub cues: usize,
    pub errors: usize,
    pub warnings: usize,
    /// Errors first, then warnings, each in the order of the cues.
    pub findings: Vec<dukcut_core::cues::Finding>,
}

/// `dukcut correct` with `--speaker`, `--rename`, `--name` or
/// `--by-channel`.
#[derive(Serialize, JsonSchema)]
pub struct SpeakersAnswer {
    pub ok: Yes,
    /// The transcript read.
    pub file: PathBuf,
    /// Where the transcript is written, or would be.
    pub output: PathBuf,
    /// Written: not a dry run, and something changed (or `-o` given).
    pub saved: bool,
    /// Words given a speaker by `--speaker` or `--by-channel`.
    pub labelled: usize,
    /// Of those, words that had another speaker before.
    pub relabelled: usize,
    /// Segments renamed by `--rename`.
    pub renamed: usize,
    /// Segments after the change: a segment never holds two speakers.
    pub segments: usize,
    /// Every speaker of the transcript afterwards, by id.
    pub speakers: std::collections::BTreeMap<String, SpeakerWords>,
    /// Stretches whose speaker is a guess (`speaker_unsure`), in order.
    pub unsure: Vec<UnsureTurn>,
    /// Things worth knowing about the result.
    pub notes: Vec<String>,
}

/// A speaker and how much they say.
#[derive(Serialize, JsonSchema)]
pub struct SpeakerWords {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub words: usize,
    /// Of those, words whose speaker is a guess.
    pub unsure: usize,
}

/// A segment whose speaker is a guess.
#[derive(Serialize, JsonSchema)]
pub struct UnsureTurn {
    pub start: f64,
    pub end: f64,
    pub speaker: String,
    pub text: String,
}

/// `dukcut transcripts merge`.
#[derive(Serialize, JsonSchema)]
pub struct MergedAnswer {
    pub ok: Yes,
    pub output: PathBuf,
    /// Written: not a dry run.
    pub saved: bool,
    pub segments: usize,
    /// Words of each speaker in the merged transcript, by id.
    pub words: std::collections::BTreeMap<String, usize>,
    /// Words dropped because the other microphone heard them too, in order.
    pub bleed: Vec<BleedWord>,
    /// Words that would start before 0 with their offset, left out.
    pub before_start: usize,
    /// Things worth knowing about the result.
    pub notes: Vec<String>,
}

/// A word one microphone picked up from the other person, dropped.
#[derive(Serialize, JsonSchema)]
pub struct BleedWord {
    /// Seconds in the merged transcript.
    pub start: f64,
    pub end: f64,
    pub text: String,
    /// The speaker whose word it is, and the one whose microphone also
    /// picked it up.
    pub kept: String,
    pub dropped: String,
}

/// `dukcut undo` and `dukcut redo`.
#[derive(Serialize, JsonSchema)]
pub struct Stepped {
    pub ok: Yes,
    /// There was a step to undo or redo.
    pub moved: bool,
    pub changes: Vec<String>,
}

/// `dukcut diff`.
#[derive(Serialize, JsonSchema)]
pub struct Compared {
    pub ok: Yes,
    pub changes: Vec<String>,
    /// The before/after picture, when one was asked for and a frame changed.
    pub image: Option<PathBuf>,
}

/// `dukcut frame`.
#[derive(Serialize, JsonSchema)]
pub struct FrameAnswer {
    pub ok: Yes,
    pub output: PathBuf,
    /// Seconds of the frame's start.
    pub time: f64,
    pub frame: i64,
    pub width: u32,
    pub height: u32,
}

/// `dukcut sheet`.
#[derive(Serialize, JsonSchema)]
pub struct SheetAnswer {
    pub ok: Yes,
    pub output: PathBuf,
    pub columns: usize,
    /// The label of each frame, in order.
    pub cells: Vec<String>,
    pub width: u32,
    pub height: u32,
}

/// `dukcut options`.
#[derive(Serialize, JsonSchema)]
pub struct OptionsAnswer {
    pub ok: Yes,
    /// The directory of the round.
    pub output: PathBuf,
    /// The page that shows the options side by side.
    pub page: PathBuf,
    /// One picture with every option, labelled.
    pub sheet: PathBuf,
    /// `options.json`: what each option is, and later which was chosen.
    pub record: PathBuf,
    pub options: Vec<OptionAnswer>,
}

/// One option of `dukcut options`.
#[derive(Serialize, JsonSchema)]
pub struct OptionAnswer {
    /// Its letter: `a`, `b`, `c`…
    pub id: String,
    pub label: String,
    /// Its picture: the frame asked for, or the middle of the stretch.
    pub image: PathBuf,
    /// Its clip, with `--range`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<PathBuf>,
}

/// `dukcut check`.
#[derive(Serialize, JsonSchema)]
pub struct Checked {
    pub ok: Yes,
    pub findings: Vec<check::Finding>,
    /// Null when the sound was not checked, or there is none.
    pub audio: Option<CheckedAudio>,
    /// Findings left out because `check.ignore` names them.
    pub ignored: usize,
}

/// How loud the render is, to a tenth.
#[derive(Serialize, JsonSchema)]
pub struct CheckedAudio {
    /// Integrated LUFS; null when too short or quiet to measure.
    pub loudness: Option<f64>,
    pub peak_db: f64,
    /// Integrated LUFS before normalization, when there is a target.
    pub before_normalization: Option<f64>,
}

/// `dukcut composite`.
#[derive(serde::Deserialize, Serialize, JsonSchema)]
pub struct Composited {
    #[serde(skip_deserializing)]
    pub ok: Yes,
    pub output: PathBuf,
    pub width: u32,
    pub height: u32,
    pub frames: u64,
    pub view: String,
}

/// `dukcut cycles`.
#[derive(serde::Deserialize, Serialize, JsonSchema)]
pub struct Baked {
    #[serde(skip_deserializing)]
    pub ok: Yes,
    pub output: PathBuf,
    pub frames: u64,
    pub reused: u64,
    pub devices: Vec<String>,
    pub view: String,
    pub denoise: bool,
}

/// `dukcut render`.
#[derive(Serialize, JsonSchema)]
pub struct Rendered {
    pub ok: Yes,
    pub output: PathBuf,
    pub frames: i64,
    pub encoded_frames: i64,
    pub copied_frames: i64,
    pub cached_frames: i64,
    pub scene_cache_hits: u64,
    /// Seconds of video made.
    pub duration: f64,
    /// Seconds it took, to the millisecond.
    pub elapsed: f64,
    /// The FFmpeg encoder of the video, e.g. libx264 or h264_nvenc; null
    /// for a file of sound alone.
    pub encoder: Option<String>,
    /// With --encoder: which encoder was used and why, e.g. that no
    /// hardware one opened and software was used instead.
    pub encoder_note: Option<String>,
}

/// `dukcut watch`: one of these per line, as each thing happens. With
/// --progress, each render's `plan`, `stage`, `progress` and `note` lines
/// (see `events`) come between them, every line has `t`, and the last line
/// is `cancelled` when a signal stops the watch (exit status 130 or 143).
#[derive(Serialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum WatchEvent {
    /// Started: what it watches and where it renders to.
    Watching {
        project: PathBuf,
        output: PathBuf,
        /// The fraction of the project's size it renders at.
        scale: f64,
        /// How many files it watches: the project and those it uses.
        files: usize,
        /// With --progress: seconds since `watch` started, as on every
        /// line of the progress it reports.
        #[serde(skip_serializing_if = "Option::is_none")]
        t: Option<f64>,
    },
    /// A render finished, and its file is in place.
    Rendered {
        output: PathBuf,
        width: u32,
        height: u32,
        frames: i64,
        encoded_frames: i64,
        cached_frames: i64,
        /// Seconds of video made.
        duration: f64,
        /// `[start, end]` in seconds of what looks or sounds different
        /// from the render before; null on the first render, or when
        /// nothing does.
        changed: Option<[f64; 2]>,
        /// With --changed: the file that holds the changed stretch, with
        /// a second around it.
        changed_output: Option<PathBuf>,
        /// Seconds it took, to the millisecond (`elapsed`, as `render`
        /// answers).
        elapsed: f64,
        /// With --progress: seconds since `watch` started, as on every
        /// line of the progress it reports.
        #[serde(skip_serializing_if = "Option::is_none")]
        t: Option<f64>,
    },
    /// The project cannot be rendered as it is; the last video is kept.
    /// Unlike the `failed` line that ends a command, it has no `exit`:
    /// the watch goes on.
    Invalid {
        issues: Vec<Issue>,
        /// With --progress: seconds since `watch` started, as on every
        /// line of the progress it reports.
        #[serde(skip_serializing_if = "Option::is_none")]
        t: Option<f64>,
    },
    /// A render failed for another reason; the last video is kept and the
    /// watch goes on (no `exit`, unlike the `failed` that ends a command).
    Failed {
        error: String,
        /// With --progress: seconds since `watch` started, as on every
        /// line of the progress it reports.
        #[serde(skip_serializing_if = "Option::is_none")]
        t: Option<f64>,
    },
}

/// `dukcut encoders`.
#[derive(Serialize, JsonSchema)]
pub struct EncodersAnswer {
    pub ok: Yes,
    /// Every codec's software encoder, then every hardware encoder dukcut
    /// knows, by codec.
    pub encoders: Vec<EncoderEntry>,
}

/// One encoder `dukcut encoders` lists.
#[derive(Serialize, JsonSchema)]
pub struct EncoderEntry {
    /// The `--codec` it writes: h264, hevc, prores, vp9, av1 or gif.
    pub codec: String,
    /// software, or the hardware family `--encoder` names: videotoolbox,
    /// nvenc or qsv.
    pub kind: String,
    /// FFmpeg's name for it, e.g. libx264 or h264_nvenc; for software, the
    /// one this build uses or, if it has none, the ones it looked for.
    pub encoder: String,
    /// Whether a render can use it here.
    pub available: bool,
    /// Why not, when it is not available.
    pub reason: Option<String>,
}

#[derive(Serialize, JsonSchema)]
pub struct Measured {
    pub ok: Yes,
    pub texts: Vec<TextSize>,
}

#[derive(Serialize, JsonSchema)]
pub struct TextSize {
    pub id: String,
    pub width: u32,
    pub height: u32,
}

/// `dukcut fonts`.
#[derive(Serialize, JsonSchema)]
pub struct FontsAnswer {
    pub ok: Yes,
    /// Without a query: every face, the project's first, then the
    /// installed ones, each by family, stretch, weight and slope. With
    /// one: empty.
    pub fonts: Vec<FontFace>,
    /// With a query: how it was found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<FontQuery>,
}

/// What `dukcut fonts QUERY` found for QUERY.
#[derive(Serialize, JsonSchema)]
pub struct FontQuery {
    pub query: String,
    /// The face drawn; `null` when no family has that name, and the
    /// default font is drawn instead.
    pub found: Option<FontFace>,
    /// What was asked and the face does not have, such as `weight 600
    /// (Semi Bold)` or `italic`; empty when it is exact.
    pub missing: Vec<String>,
    /// When nothing is found: the closest family names.
    pub similar: Vec<String>,
}

/// One face of a font file.
#[derive(Serialize, JsonSchema)]
pub struct FontFace {
    pub family: String,
    /// Weight and slope in words, such as `Semi Bold Italic`.
    pub style: String,
    /// 100 (thin) to 900 (black); 400 is regular, 700 bold.
    pub weight: u16,
    pub italic: bool,
    /// Condensed, Expanded and so on; `null` when normal.
    pub stretch: Option<String>,
    pub post_script_name: String,
    pub path: String,
    /// Its place in a font collection (`.ttc`); 0 in other files.
    pub index: u32,
    /// A variable font: only its default instance is drawn.
    pub variable: bool,
    /// One of the project's fonts rather than an installed one.
    pub project: bool,
}

impl From<dukcut_engine::fonts::Face> for FontFace {
    fn from(face: dukcut_engine::fonts::Face) -> Self {
        FontFace {
            family: face.family,
            style: face.style,
            weight: face.weight,
            italic: face.italic,
            stretch: face.stretch,
            post_script_name: face.post_script_name,
            path: face.path.display().to_string(),
            index: face.index,
            variable: face.variable,
            project: face.project,
        }
    }
}

/// `dukcut presets`.
#[derive(Serialize, JsonSchema)]
pub struct PresetsAnswer {
    pub ok: Yes,
    pub presets: &'static [dukcut_engine::preset::Preset],
}

/// `dukcut bench`.
#[derive(Serialize, JsonSchema)]
pub struct Benched {
    pub ok: Yes,
    /// The project measured; null for the standard one.
    pub project: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub fps: FrameRate,
    /// The video codec it was encoded with.
    pub codec: String,
    /// The FFmpeg encoder that wrote it, e.g. libx264 or h264_nvenc.
    pub encoder: String,
    /// With --encoder: which encoder was used and why.
    pub encoder_note: Option<String>,
    pub frames: i64,
    pub encoded_frames: i64,
    /// Frames copied from their source without encoding them again.
    pub copied_frames: i64,
    /// Seconds of video made.
    pub duration: f64,
    /// Seconds the render took, to the millisecond.
    pub elapsed: f64,
    /// Frames made per second.
    pub frames_per_second: f64,
    /// Seconds of video made per second.
    pub realtime: f64,
    /// Pieces encoded at once; 0 when the output was written in one pass
    /// (anything but H.264, HEVC or SVT-AV1 in MP4 or MOV), or nothing
    /// needed encoding.
    pub workers: usize,
    /// This machine's cores.
    pub cores: usize,
    /// Seconds it took to make the standard project's footage and sound;
    /// null for a project of yours.
    pub generated: Option<f64>,
    /// Seconds spent in each stage, added up over the workers.
    pub stages: Stages,
    /// The clips drawn, the one that took longest first.
    pub clips: Vec<BenchedClip>,
    /// Filling the canvas with the background where no clip covers it
    /// first; null when no frame showed it.
    pub background: Option<BenchedBackground>,
}

/// Where a render's time went, in seconds added up over its workers.
#[derive(Serialize, JsonSchema)]
pub struct Stages {
    /// Working out what to copy from the sources and what to encode.
    pub prepare: f64,
    /// Opening, seeking and decoding sources.
    pub decode: f64,
    /// Drawing the frames, apart from decoding their sources.
    pub compose: f64,
    /// Encoding the pictures.
    pub encode: f64,
    /// Mixing, measuring and encoding the sound.
    pub audio: f64,
    /// Putting the file together from the pieces and what was copied.
    pub assemble: f64,
}

/// How long drawing one clip took.
#[derive(Serialize, JsonSchema)]
pub struct BenchedClip {
    pub id: String,
    pub track: String,
    /// Frames it was drawn on; a transition's count for both its clips.
    pub frames: i64,
    /// Seconds drawing it took, decoding its source included and the
    /// background under it not; a transition's are shared between its
    /// two clips.
    pub seconds: f64,
    /// Its part of the time spent decoding and drawing, from 0 to 1.
    pub share: f64,
}

/// How long filling the canvas with the background took.
#[derive(Serialize, JsonSchema)]
pub struct BenchedBackground {
    /// Frames it was drawn on.
    pub frames: i64,
    /// Seconds drawing it took, a gradient's included.
    pub seconds: f64,
    /// Its part of the time spent decoding and drawing, from 0 to 1.
    pub share: f64,
}

/// `dukcut template`.
#[derive(Serialize, JsonSchema)]
pub struct Made {
    pub ok: Yes,
    pub projects: Vec<MadeProject>,
}

/// One project made from a template: saved to `path` with `--output`,
/// otherwise given whole as `project`.
#[derive(Serialize, JsonSchema)]
pub struct MadeProject {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "project_file")]
    pub project: Option<Value>,
    pub summary: Summary,
}

/// `dukcut template --list`.
#[derive(Serialize, JsonSchema)]
pub struct Variables {
    pub ok: Yes,
    pub variables: Vec<Variable>,
}

/// A variable a template declares.
#[derive(Serialize, JsonSchema)]
pub struct Variable {
    pub name: String,
    pub description: Option<String>,
    /// Any JSON value; null when the variable must be given.
    pub default: Option<Value>,
    pub required: bool,
}

/// `dukcut templates find`.
#[derive(Serialize, JsonSchema)]
pub struct TemplatesFound {
    pub ok: Yes,
    /// Registry that was searched.
    pub registry: String,
    /// The search query, when one was given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// Total number of templates in the registry.
    pub total: usize,
    /// Matching templates, ordered by relevance.
    pub templates: Vec<TemplateMatch>,
}

/// One matching template from `dukcut templates find`.
#[derive(Serialize, JsonSchema)]
pub struct TemplateMatch {
    pub id: String,
    pub name: String,
    pub kind: TemplateKind,
    pub summary: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aspect: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(skip_serializing_if = "TemplateProvides::is_empty")]
    pub provides: TemplateProvides,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pairs_with: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<TemplateVar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    pub score: u32,
}

impl TemplateMatch {
    pub fn from_entry(entry: &TemplateEntry, score: u32) -> Self {
        Self {
            id: entry.id.clone(),
            name: entry.name.clone(),
            kind: entry.kind,
            summary: entry.summary.clone(),
            tags: entry.tags.clone(),
            aspect: entry.aspect.clone(),
            duration: entry.duration,
            provides: entry.provides.clone(),
            pairs_with: entry.pairs_with.clone(),
            variables: entry.variables.clone(),
            author: entry.author.clone(),
            score,
        }
    }
}

/// `dukcut templates show`.
#[derive(Serialize, JsonSchema)]
pub struct TemplateShown {
    pub ok: Yes,
    pub registry: String,
    pub template: TemplateDetail,
    /// Raw template JSON when `--raw` is given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<Value>,
}

/// Full details of one template.
#[derive(Serialize, JsonSchema)]
pub struct TemplateDetail {
    pub id: String,
    pub name: String,
    pub kind: TemplateKind,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aspect: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(skip_serializing_if = "TemplateProvides::is_empty")]
    pub provides: TemplateProvides,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pairs_with: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<TemplateVar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readme: Option<String>,
}

/// `dukcut templates use`.
#[derive(Serialize, JsonSchema)]
pub struct TemplatesUsed {
    pub ok: Yes,
    pub registry: String,
    /// The template IDs combined, in order.
    pub templates: Vec<String>,
    pub projects: Vec<MadeProject>,
}

/// `dukcut templates add`.
#[derive(Serialize, JsonSchema)]
pub struct TemplateAdded {
    pub ok: Yes,
    pub registry: String,
    pub template: String,
    pub saved: bool,
    pub added: MergeReport,
    pub changes: Vec<String>,
    pub summary: Summary,
}

/// `dukcut update`.
#[derive(Serialize, JsonSchema)]
pub struct Updated {
    pub ok: Yes,
    /// The dukcut that was replaced, or left as it was.
    pub path: PathBuf,
    /// The version before the update.
    pub previous: String,
    /// The version now there; the same as `previous` when it already was.
    pub version: String,
}

/// `dukcut init`.
#[derive(Serialize, JsonSchema)]
pub struct Initialized {
    pub ok: Yes,
    /// The project's directory.
    pub path: PathBuf,
    /// The video added, in `videos/` under `path`, when one was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<String>,
    /// Each file of the layout.
    pub files: Vec<InitFile>,
    /// What to tell the coding agent next.
    pub prompt: String,
}

/// One file `dukcut init` lays out.
#[derive(Serialize, JsonSchema)]
pub struct InitFile {
    pub path: PathBuf,
    /// `created` when it was written, `kept` when something was already
    /// there, left as it is.
    #[schemars(extend("enum" = ["created", "kept"]))]
    pub status: &'static str,
}

/// `dukcut skills install`, `update` and `status`.
#[derive(Serialize, JsonSchema)]
pub struct SkillsAnswer {
    pub ok: Yes,
    /// The dukcut whose skill this is.
    pub version: String,
    /// Each copy of the skill installed, updated or found.
    pub skills: Vec<SkillCopy>,
}

/// One copy of the skill.
#[derive(Serialize, JsonSchema)]
pub struct SkillCopy {
    /// The skill's directory.
    pub path: PathBuf,
    /// State of this copy or the action taken (planned for a dry run).
    #[schemars(extend("enum" = ["installed", "current", "linked", "missing", "outdated", "modified", "blocked", "would_install", "would_update"]))]
    pub status: &'static str,
}

/// The project format of `dukcut schema`, whose definitions [`schema`] adds.
fn project_file(_: &mut SchemaGenerator) -> Schema {
    json_schema!({"$ref": "#/$defs/Project"})
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use crate::cli::Cli;

    #[test]
    fn every_command_has_an_answer() {
        let schema = super::schema();
        let answers = schema
            .get("properties")
            .and_then(|p| p.as_object())
            .unwrap();
        for command in Cli::command().get_subcommands() {
            let name = command.get_name();
            // These commands emit JSON Schema or a JSON-RPC stream.
            if matches!(name, "schema" | "mcp") {
                continue;
            }
            let mut names: Vec<String> = command
                .get_subcommands()
                .map(|sub| format!("{name} {}", sub.get_name()))
                .collect();
            if names.is_empty() {
                names.push(name.to_string());
            }
            for name in names {
                assert!(answers.contains_key(&name), "no answer for {name}");
            }
        }
    }
}
