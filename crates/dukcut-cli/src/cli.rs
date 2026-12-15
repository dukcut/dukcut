//! The command line: commands, their flags and how flag values are read.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use dukcut_core::FrameRate;
use dukcut_core::beats::Pick;
use dukcut_core::project::CheckRule;
use dukcut_engine::preset::{self, Preset};
use dukcut_engine::{EncoderChoice, ProresProfile, VideoCodec};

#[derive(Parser)]
#[command(
    name = "dukcut",
    version,
    about = "AI-native programmatic video engine"
)]
pub struct Cli {
    /// Print machine-readable JSON instead of text.
    #[arg(long, global = true)]
    pub json: bool,
    /// Report progress as it goes. With --json: one JSON object per line on
    /// stdout, each with an `event`, the answer last as `done`. Without: a
    /// line on stderr, even when it is not a terminal.
    #[arg(long, global = true)]
    pub progress: bool,
    #[command(subcommand)]
    pub command: Command,
}

/// What `beats --what` lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum BeatPick {
    Beats,
    Bars,
    Accents,
    Onsets,
}

impl BeatPick {
    pub fn pick(self) -> Pick {
        match self {
            BeatPick::Beats => Pick::Beats,
            BeatPick::Bars => Pick::Bars,
            BeatPick::Accents => Pick::Accents,
            BeatPick::Onsets => Pick::Onsets,
        }
    }
}

/// How `subtitles --words` styles its captions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum CaptionStyle {
    Karaoke,
    Pop,
    Pill,
    Plain,
}

// The commands with many flags keep them in a struct of their own, which
// their function takes whole.
#[derive(Subcommand)]
pub enum Command {
    /// Serve local MCP tools over stdio for one trusted project.
    ///
    /// Read-only by default. This process speaks JSON-RPC until stdin closes.
    Mcp {
        project: PathBuf,
        /// Offer revision-checked, idempotent edits to the connected client.
        #[arg(long)]
        allow_edits: bool,
    },
    /// Lay out a directory to edit videos in with a coding agent.
    ///
    /// Writes AGENTS.md (how the agent works there, and what it asks you
    /// in its first session), STYLE.md (where it keeps how you want your
    /// videos edited), a media directory for what every video shares, and
    /// a first video in videos/main: an empty project.json, its NOTES.md
    /// and its own media and out directories. Files already there are
    /// kept as they are, so it is safe to run again.
    Init {
        /// The directory, made if missing; the current one by default.
        dir: Option<PathBuf>,
        /// Add a video of this name, in videos/NAME. Without it, a video
        /// called main is added when the project has none.
        #[arg(long, value_name = "NAME")]
        video: Option<String>,
    },
    /// Show a media file's duration, stream properties, chapters and tags. A numbered
    /// image sequence is named with a pattern: `frames/shot_%04d.png`.
    Probe {
        file: PathBuf,
        /// Frames per second to play an image sequence at.
        #[arg(long, default_value = "30", value_parser = parse_fps)]
        fps: FrameRate,
    },
    /// Find silences, shot changes, loudness and the rhythm (tempo, beats,
    /// bars, onsets) of a media file.
    Analyze(AnalyzeArgs),
    /// Find how recordings of the same moment line up, by their sound: a
    /// camera and a separate sound recorder, or several cameras.
    ///
    /// Prints when each file after the first starts against the first, in
    /// seconds (negative when it started earlier), with a confidence from 0
    /// to 1 (below 0.4 is no match: they share no sound) and, where they
    /// share at least 20 seconds, the drift between their clocks in
    /// millionths. The `sync` edit writes the answer into a project.
    Sync {
        /// The reference recording, then the others.
        #[arg(required = true, num_args = 2..)]
        files: Vec<PathBuf>,
    },
    /// Download the assets of a project that name a `url`, so it renders
    /// offline.
    ///
    /// Each one without a local copy is downloaded into `media/` beside
    /// the project file (or `.dukcut/downloads/` when there is none),
    /// checked (not empty, as long as the server said, its `sha256` when
    /// the asset pins one, readable as media), and its `path` and
    /// `fingerprint` written into the project as an edit `dukcut undo`
    /// takes back. Only https:// and http:// are fetched, never from a
    /// private, loopback or link-local address unless --allow-private
    /// (or DUKCUT_FETCH_ALLOW_PRIVATE=1) is given. Uses curl.
    Fetch(FetchArgs),
    /// Repair the paths of files a project uses that have moved or been
    /// renamed.
    ///
    /// Looks for each missing asset file and transcript, and each missing
    /// entry of `fonts`, under the search folders (the project's own by
    /// default). A file that matches the asset's `fingerprint` is linked;
    /// one that only has the same name is listed and linked only with
    /// --accept-name. A renamed file is found by its fingerprint. Paths
    /// are written relative to the project file when the file is in its
    /// folder, absolute otherwise, as an edit `dukcut undo` takes back.
    Relink(RelinkArgs),
    /// Write down what is said in a media file, word by word, as a
    /// transcript next to it (`<media>.transcript.json`).
    ///
    /// Recognizes the speech with whisper.cpp in builds with the `whisper`
    /// feature, or converts a transcript made elsewhere with --import.
    Transcribe(TranscribeArgs),
    /// Correct the words of a transcript, or list those recognition was
    /// unsure of.
    ///
    /// TRANSCRIPT is the transcript file, or the media file whose
    /// `<media>.transcript.json` is beside it. Each --replace 'FROM=TO'
    /// writes TO wherever the words FROM are said in a row, matched as
    /// `dukcut words --find` matches them; an empty TO removes them.
    ///
    /// --speaker ID says who speaks (all of it, or the words within
    /// --range or found with --find), --rename OLD=NEW renames a speaker,
    /// --name ID=NAME gives one a display name, and --by-channel A,B tells
    /// two people apart by the channel of the recording each is louder in.
    Correct(CorrectArgs),
    /// Work with several transcripts at once.
    #[command(subcommand)]
    Transcripts(TranscriptsCommand),
    /// Check a project without rendering it.
    Validate {
        project: PathBuf,
        /// Check the project's variant NAME instead.
        #[arg(long, value_name = "NAME")]
        variant: Option<String>,
    },
    /// Show the revision, clips, validation problems and decisions in notes.
    ///
    /// Reports up to 50 top-level clips, 10 problems and 20 notes. A readable
    /// project still gets a summary when media is missing or validation fails.
    Context { project: PathBuf },
    /// Summarize a project's timeline, or one part of it.
    ///
    /// Times and ranges take markers too: --at @hook_end, --range
    /// @intro:@outro, --range @b_roll (a marker that spans a stretch).
    Describe {
        project: PathBuf,
        /// What plays at this time: seconds, or a marker (@id, @id.end, @id+0.5).
        #[arg(long, value_name = "TIME")]
        at: Option<String>,
        /// Everything about one clip.
        #[arg(long)]
        clip: Option<String>,
        /// Only clips and markers touching START:END, in seconds or markers.
        #[arg(long)]
        range: Option<String>,
        /// Show the project's variant NAME (see docs/variants.md).
        #[arg(long, value_name = "NAME")]
        variant: Option<String>,
    },
    /// The beats of a clip's sound where the clip plays them: in seconds
    /// of the timeline it is on, through its start, in, speed and
    /// direction, with the tempo, bars and accents.
    ///
    /// The rhythm of each media file is found once and kept in
    /// `.dukcut/beats` next to the project.
    Beats {
        project: PathBuf,
        /// The clip that plays the music.
        #[arg(long)]
        clip: String,
        /// Only those within START:END, in seconds or markers.
        #[arg(long)]
        range: Option<String>,
        /// What to list: beats, bars (first beats of bars), accents or
        /// onsets.
        #[arg(long, value_enum, default_value_t = BeatPick::Beats)]
        what: BeatPick,
        /// Only every Nth, counted in the file (beats 1, 5, 9 … for 4).
        #[arg(long, default_value_t = 1)]
        every: u32,
    },
    /// Follow a point of a clip's footage through it, frame by frame.
    ///
    /// --point is where the point is on the canvas at --at, as `position`
    /// writes it (`0,0` the centre, `1,1` the bottom-right corner). The
    /// patch of picture around it is followed forward and back through
    /// the clip (or --range), until it leaves the picture or no longer
    /// looks like itself; where that happens is reported. Prints the track
    /// as few keys as come within --tolerance pixels of it, as the
    /// `follow` edit writes them; --all lists every frame.
    Track {
        project: PathBuf,
        /// The clip whose footage is followed: a video.
        #[arg(long)]
        clip: String,
        /// The time the point is given at: seconds, or a marker.
        #[arg(long, value_name = "TIME")]
        at: String,
        /// Where the point is on the canvas at --at: X,Y in position units.
        #[arg(long, value_name = "X,Y", allow_hyphen_values = true, value_parser = parse_point)]
        point: [f64; 2],
        /// Only within START:END, in seconds or markers.
        #[arg(long)]
        range: Option<String>,
        /// The side of the patch followed, as a fraction of the footage's height.
        #[arg(long, default_value_t = dukcut_core::motion::PATCH)]
        size: f64,
        /// The most the keys may stray from the track, in canvas pixels.
        #[arg(long, default_value_t = 0.5)]
        tolerance: f64,
        /// List every frame, not only the keys.
        #[arg(long)]
        all: bool,
    },
    /// Plan where the frame of another aspect sits over the footage, shot
    /// by shot, to keep its subject in view: what the `reframe` edit
    /// writes, shown without writing it.
    ///
    /// With --variant, the frame is the variant's canvas over the
    /// project's picture; without, the project's canvas over each clip's
    /// picture. Prints each shot's time, behaviour (locked, pan, cut,
    /// centred), confidence and the path of the frame's middle as
    /// fractions of the picture. --sheet draws the frame kept (white) and
    /// the subject found (yellow) on the whole picture, a few frames of
    /// each shot.
    Reframe {
        project: PathBuf,
        /// The variant whose frame is placed; the project's own canvas
        /// over its clips when omitted.
        #[arg(long, value_name = "NAME")]
        variant: Option<String>,
        /// Only this footage clip (repeat for more); every video clip by default.
        #[arg(long = "clip", value_name = "ID")]
        clips: Vec<String>,
        /// From 0 (follows closely) to 1 (holds each framing as long as it can).
        #[arg(long, default_value_t = dukcut_core::motion::SMOOTH)]
        smooth: f64,
        /// Write a contact sheet of the plan to this PNG file.
        #[arg(long, value_name = "PNG")]
        sheet: Option<PathBuf>,
    },
    /// List the markers: where each is on the timeline (seconds and
    /// frames), its note and chapter title, what plays there, and for a
    /// clip's marker the clip and whether it is trimmed away. With
    /// --chapters, the chapters a render writes.
    Markers {
        project: PathBuf,
        /// Show the project's variant NAME (see docs/variants.md).
        #[arg(long, value_name = "NAME")]
        variant: Option<String>,
        /// List the chapters a render writes instead, as lines to paste
        /// into a video description (`0:00 Intro`).
        #[arg(long)]
        chapters: bool,
        /// With --chapters: those of a render of START:END, in seconds or
        /// markers, counted from its start.
        #[arg(long, requires = "chapters")]
        range: Option<String>,
    },
    /// What is said on the timeline: the words of the assets' transcripts
    /// where the clips play them, in timeline seconds.
    Words {
        project: PathBuf,
        /// Only words within START:END, in seconds or markers.
        #[arg(long)]
        range: Option<String>,
        /// Only the words of one clip (or of the composition it plays).
        #[arg(long)]
        clip: Option<String>,
        /// Where a word or phrase is said, ignoring case and punctuation.
        /// Repeatable.
        #[arg(long, value_name = "PHRASE")]
        find: Vec<String>,
        /// Also find hesitation sounds (um, uh, eh, mm, ...) by the
        /// language of the transcript, however long they are drawn out.
        #[arg(long)]
        fillers: bool,
        /// Print the edit that removes what was found instead: one
        /// `cut_ranges` operation, each match with the shorter pause
        /// around it, to give to `dukcut edit`.
        #[arg(long)]
        cut: bool,
        /// Keep at least this many seconds between a cut and the words
        /// that stay.
        #[arg(long, value_name = "SECONDS", default_value_t = 0.0)]
        pad: f64,
        /// Only the words of this speaker (an id or a name of the
        /// transcript). Repeatable.
        #[arg(long, value_name = "ID")]
        speaker: Vec<String>,
        /// Print what is said as a dialogue: a paragraph for each turn,
        /// led by the speaker and the time.
        #[arg(long, conflicts_with_all = ["find", "fillers", "cut"])]
        dialogue: bool,
    },
    /// Apply edit operations to a project, all or nothing.
    ///
    /// OPS is one JSON operation or an array of them, e.g.
    /// '{"op":"trim","clip":"c3","tail":0.4,"ripple":true}'. Use - to read
    /// them from standard input. Inspect one with `dukcut schema --op trim`
    /// or list all with `dukcut schema --ops`.
    Edit {
        project: PathBuf,
        ops: String,
        /// Report what would change without saving.
        #[arg(long)]
        dry_run: bool,
        /// Write a before/after picture of what changed to this PNG file.
        #[arg(long)]
        preview: Option<PathBuf>,
        /// Reuse the same key when retrying an edit to avoid applying it twice.
        #[arg(long)]
        idempotency_key: Option<String>,
        /// Require the revision from context or describe --json. Coordinates cooperating dukcut writers only.
        #[arg(long)]
        if_revision: Option<String>,
    },
    /// Add subtitles as text clips on their own track.
    ///
    /// FILE is an .srt or .vtt file, or a transcript, whose times are
    /// placed on the timeline as they are. Without FILE, the subtitles come
    /// from the transcripts the project's assets name, where the clips
    /// play them: right after any cut.
    ///
    /// With --export, nothing is added: the subtitles of the timeline are
    /// written to an .srt or .vtt file instead, broken into cues as the
    /// clips would be, or with --from as the text clips of a track show
    /// them.
    Subtitles(Box<SubtitlesArgs>),
    /// Revert a project to its state before the last change.
    Undo { project: PathBuf },
    /// Reapply the change the last undo reverted.
    Redo { project: PathBuf },
    /// List what changed between two versions of a project.
    Diff {
        old: PathBuf,
        new: PathBuf,
        /// Write a before/after picture of what changed to this PNG file.
        #[arg(long)]
        image: Option<PathBuf>,
    },
    /// Render one frame to a PNG file.
    Frame {
        project: PathBuf,
        /// Time of the frame: seconds, or a marker (@id, @id.end, @id+0.5).
        #[arg(long, value_name = "TIME")]
        at: String,
        #[arg(short, long)]
        output: PathBuf,
        /// Scale the picture down to this width.
        #[arg(long)]
        width: Option<u32>,
        /// Show the project's variant NAME (see docs/variants.md).
        #[arg(long, value_name = "NAME")]
        variant: Option<String>,
    },
    /// Render a contact sheet: many labelled frames in one PNG file.
    Sheet(SheetArgs),
    /// Show the same moment of a project with different edits applied, for
    /// the user to choose between: fonts, colors, a look, a layout.
    ///
    /// Each --try is an option: a label and the edit operations that make
    /// it, applied to a copy in memory (the project is not changed). Into
    /// the directory -o go a picture of each option (a.png, b.png…; with
    /// --range also a clip of that stretch, a.mp4…), sheet.png with all of
    /// them labelled, index.html to look at them side by side in a
    /// browser, and options.json, which keeps what each option is.
    /// `dukcut choose` applies the one the user picks.
    Options(OptionsArgs),
    /// Apply an option of a round `dukcut options` made, and mark it as
    /// the one chosen in the round's options.json and page.
    Choose {
        project: PathBuf,
        /// The directory `dukcut options` wrote.
        dir: PathBuf,
        /// The option: its letter (a, b…) or its label.
        option: String,
        /// Repair the round record and page for a choice already applied. Does not edit the project.
        #[arg(long, conflicts_with = "dry_run")]
        record_only: bool,
        /// Report what would change without saving or marking.
        #[arg(long)]
        dry_run: bool,
    },
    /// Look for likely mistakes: gaps, black pictures, flashes, soft
    /// footage, text that is too small, brief, faint or near the edge,
    /// clipping, silence, clicks, cuts inside words, music over speech.
    Check(CheckArgs),
    /// Render a project to a video, GIF or audio file.
    ///
    /// The extension picks the format: .mp4, .mov, .mkv, .webm, .gif, or
    /// .wav, .flac, .m4a, .mp3, .opus, .ogg for the sound alone.
    Render {
        #[command(flatten)]
        args: RenderArgs,
        /// Write 360p, 540p and 720p drafts below the final short side before encoding the final video.
        #[arg(long,conflicts_with_all=["scale","preview"])]
        progressive: bool,
    },
    /// Composite scene-linear EXR passes using a JSON recipe. Writes float
    /// EXR masters, display PNGs and a new Dukcut project.
    Composite {
        recipe: PathBuf,
        out: PathBuf,
        /// Python with OpenEXR, OpenColorIO, OpenCV and NumPy installed.
        #[arg(long, default_value = "python3")]
        python: PathBuf,
    },
    /// Render a Blender file to a new dukcut image sequence project.
    /// Pass bake options after -- (for example -- --resume --denoise --tiles 256).
    Cycles {
        source: PathBuf,
        out: PathBuf,
        /// Python with bpy installed.
        #[arg(long, default_value = "python3")]
        python: PathBuf,
        #[arg(last = true, allow_hyphen_values = true)]
        options: Vec<String>,
    },
    /// Render a project again each time it or a file it uses changes.
    ///
    /// Takes the flags of `render`, at --scale 0.5 unless --scale is
    /// given, and prints a line for each render (one JSON object per line
    /// with --json) until it is stopped. Only the pieces that changed are
    /// encoded again. An invalid project is reported and the last good
    /// video kept. With --json --progress, each render's progress lines
    /// come between its events. SIGINT or SIGTERM stops it cleanly, even
    /// mid-render, with exit status 130 or 143 (see
    /// docs/rendering.md#watching).
    Watch(WatchArgs),
    /// Measure how fast a project renders on this machine, and where the
    /// time goes.
    ///
    /// Renders it as `render` does, without the cache, to a file that is
    /// thrown away, and reports the time spent decoding sources, drawing,
    /// encoding and mixing the sound, and the clips that take longest to
    /// draw. Without a project, renders a standard one made of generated
    /// footage, 10 seconds of 1080p at 30 fps, to compare machines and
    /// versions.
    Bench(BenchArgs),
    /// Make a project from a template by filling in its `{{placeholders}}`.
    ///
    /// The template is a project file whose strings may hold placeholders;
    /// see docs/templates-and-sdk.md. With a list of value sets, one project is
    /// made per set.
    Template {
        template: PathBuf,
        /// JSON file with the values: an object, or a list of objects to
        /// make one project from each.
        #[arg(long)]
        vars: Option<PathBuf>,
        /// One value as NAME=VALUE; VALUE is JSON, or plain text. Repeatable.
        #[arg(long = "set", value_name = "NAME=VALUE")]
        set: Vec<String>,
        /// Where to save the project. May hold placeholders, and `{{index}}`
        /// (from 1) when making several. Printed when omitted.
        #[arg(short, long)]
        output: Option<String>,
        /// Show the variables the template declares instead.
        #[arg(long)]
        list: bool,
    },
    /// Discover, inspect, combine and apply reusable project templates and
    /// building blocks from a template registry (`dukcut/templates` by default).
    #[command(subcommand)]
    Templates(TemplatesCommand),
    /// List the export presets `render --for` and `check --for` take,
    /// with the settings each chooses and the limits of its platform.
    Presets,
    /// List the video encoders this dukcut has, software and hardware, and
    /// whether each hardware one works on this machine.
    ///
    /// A hardware encoder is tried by encoding one frame at 1920x1080; one
    /// built into FFmpeg still needs its GPU and driver to be there.
    Encoders,
    /// List the fonts a text can name by family (`"font": "Inter Bold"`),
    /// or show which one a name finds.
    ///
    /// With --project, the project's fonts come first: those in the
    /// `fonts` folder beside it and in its `fonts` list. Without QUERY,
    /// every family with its faces (weight and style) and files. With
    /// QUERY, the face it finds, what of it is missing, or the closest
    /// family names when there is none.
    Fonts {
        /// A family with a weight and style, as in "Inter Semi Bold Italic"
        /// or "Inter 600", or a PostScript name like Inter-Bold.
        query: Option<String>,
        /// A project file whose own fonts are searched first.
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Measure top-level text clips in pixels before scale and placement.
    /// Use - to read project JSON from stdin, relative to the working directory.
    Measure { project: PathBuf },
    /// List this build's features, commands, options and edit operations.
    Capabilities,
    /// Print the JSON Schema of the project format.
    Schema(SchemaArgs),
    /// Replace this dukcut with the latest release, or another one.
    ///
    /// Downloads the build for this system, checks it and puts it where
    /// this dukcut is, unless that version is already there.
    Update {
        /// A release tag such as v0.2.0, the latest release by default.
        tag: Option<String>,
    },
    /// Install, inspect or update the agent skill that teaches coding agents to use dukcut.
    ///
    /// The skill is built into dukcut, so what it installs documents this
    /// version's commands. After `dukcut update`, run `dukcut skills
    /// update`.
    #[command(subcommand)]
    Skills(SkillsCommand),
}

/// What `dukcut transcripts` does.
#[derive(Subcommand)]
pub enum TranscriptsCommand {
    /// Merge the transcripts of one recording per person into one
    /// transcript of them all, each word with who says it.
    ///
    /// Words are interleaved by time. A word one microphone picked up from
    /// the other person (the same word at the same time in both) is kept
    /// once, from the transcript recognition was surer of it in.
    Merge(MergeArgs),
}

#[derive(Args)]
pub struct SchemaArgs {
    /// Print the schema of edit operations instead.
    #[arg(long, group = "selector")]
    pub ops: bool,
    /// Print the schema of transcripts instead.
    #[arg(long, group = "selector")]
    pub transcript: bool,
    /// Print the schema of what each command prints with --json instead.
    #[arg(long, group = "selector")]
    pub answers: bool,
    /// Print one edit operation by name, e.g. trim.
    #[arg(long, group = "selector")]
    pub op: Option<String>,
    /// Print one command's JSON answer by key, e.g. render or "words --find".
    #[arg(long, group = "selector")]
    pub command: Option<String>,
    /// Print a project definition or field, e.g. text or tracks.
    #[arg(long, group = "selector")]
    pub section: Option<String>,
    /// Print on one line without indentation.
    #[arg(long)]
    pub compact: bool,
}

#[derive(Args)]
pub struct MergeArgs {
    /// The transcripts, one per person (or the media files they are
    /// beside), at least two.
    #[arg(required = true, num_args = 2..)]
    pub files: Vec<PathBuf>,
    /// Who speaks in each file, in their order: one --speaker per file.
    #[arg(long, value_name = "ID", required = true)]
    pub speaker: Vec<String>,
    /// Seconds to add to the times of ID's transcript to put them on the
    /// clock of the first, as `dukcut sync FIRST OTHER` says it ("starts
    /// 2.21 s after" is `ID=2.21`). Repeatable.
    #[arg(long, value_name = "ID=SECONDS", allow_hyphen_values = true)]
    pub offset: Vec<String>,
    /// Where to write the merged transcript.
    #[arg(short, long)]
    pub output: PathBuf,
    /// Report what the merge would give without writing it.
    #[arg(long)]
    pub dry_run: bool,
}

/// What `dukcut skills` does.
#[derive(Subcommand)]
pub enum SkillsCommand {
    /// Put the skill where coding agents look for skills.
    Install {
        /// Which agents: claude (Claude Code), codex (Codex CLI), opencode
        /// (OpenCode), agents (the shared .agents/skills directory several
        /// agents read). Claude, codex and opencode by default.
        #[arg(value_enum)]
        agents: Vec<Agent>,
        /// Into the project in the current directory instead of for your user.
        #[arg(long)]
        project: bool,
        /// Replace locally modified skill files. Leave links and other files in place.
        #[arg(long)]
        force: bool,
        /// Show what would change without writing files.
        #[arg(long)]
        dry_run: bool,
    },
    /// Update the copies already present for your user or the current project.
    Update {
        /// Replace locally modified skill files. Leave links and other files in place.
        #[arg(long)]
        force: bool,
        /// Show what would change without writing files.
        #[arg(long)]
        dry_run: bool,
    },
    /// Show the skill status for your user and the current project.
    Status,
}

/// A coding agent `dukcut skills install` knows where to install for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Agent {
    Claude,
    Codex,
    Opencode,
    Agents,
}

#[derive(Args)]
pub struct AnalyzeArgs {
    pub file: PathBuf,
    /// Audio below this level, in dB relative to full scale, is silence.
    #[arg(long, default_value_t = dukcut_core::edit::SILENCE_DB, allow_negative_numbers = true)]
    pub silence_db: f64,
    /// Shortest silence to report, in seconds.
    #[arg(long, default_value_t = 0.5)]
    pub min_silence: f64,
    /// How different consecutive frames must be to count as a new shot (0–1).
    #[arg(long, default_value_t = 0.3)]
    pub scene_threshold: f64,
    /// Skip silence detection.
    #[arg(long)]
    pub no_silence: bool,
    /// Skip shot detection, which decodes the whole video.
    #[arg(long)]
    pub no_scenes: bool,
    /// Skip measuring loudness.
    #[arg(long)]
    pub no_loudness: bool,
    /// Skip finding the tempo, beats and onsets.
    #[arg(long)]
    pub no_beats: bool,
    /// List every beat and accent, not only the first ones.
    #[arg(long)]
    pub all: bool,
}

#[derive(Args)]
pub struct FetchArgs {
    pub project: PathBuf,
    /// Only this asset; may be repeated. Every asset with a `url` by
    /// default.
    #[arg(long = "asset", value_name = "ID")]
    pub assets: Vec<String>,
    /// Ask the server again for assets already downloaded, and download
    /// those it says changed (by their ETag or Last-Modified).
    #[arg(long)]
    pub update: bool,
    /// Where to put the files, in place of `media/` beside the project
    /// file or `.dukcut/downloads/`.
    #[arg(long, value_name = "DIR")]
    pub into: Option<PathBuf>,
    /// The largest file to download, in megabytes.
    #[arg(long, default_value_t = 4096, value_name = "MB")]
    pub max_size: u64,
    /// Give up on a download that takes longer than this many seconds; no
    /// limit by default, though one that stalls for a minute is stopped.
    #[arg(long, value_name = "SECONDS")]
    pub timeout: Option<u64>,
    /// Allow addresses on this machine or its private network
    /// (localhost, 10.x, 192.168.x, 169.254.x...), refused by default.
    #[arg(long)]
    pub allow_private: bool,
    /// Say what would be downloaded, and download nothing.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Args)]
pub struct RelinkArgs {
    pub project: PathBuf,
    /// A folder to look in; may be repeated. The project's own folder by
    /// default.
    #[arg(long = "search", value_name = "DIR")]
    pub search: Vec<PathBuf>,
    /// Link this asset to this file, whatever it holds; may be repeated.
    #[arg(long = "asset", value_name = "ID=PATH")]
    pub assets: Vec<String>,
    /// Also link a file found only by its name, when exactly one has it,
    /// though its content is unknown or differs from the fingerprint.
    #[arg(long)]
    pub accept_name: bool,
    /// Record the fingerprint of every asset file that is there, so it can
    /// be found by its content after it moves.
    #[arg(long)]
    pub remember: bool,
    /// How many folders deep to look.
    #[arg(long, default_value_t = 8)]
    pub depth: usize,
    /// Stop looking after this many files.
    #[arg(long, default_value_t = 100_000)]
    pub max_files: usize,
    /// Say what would be linked, and change nothing.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Args)]
pub struct TranscribeArgs {
    pub media: PathBuf,
    /// Convert this transcript instead: whisper.cpp JSON (`-oj`, or
    /// `-ojf` for word times), OpenAI Whisper JSON, .srt or .vtt.
    #[arg(long = "import", value_name = "FILE")]
    pub import: Option<PathBuf>,
    /// Where to write it; `<media>.transcript.json` by default.
    #[arg(short, long)]
    pub output: Option<PathBuf>,
    /// The language spoken, e.g. `en` or `es`; detected by default.
    #[arg(long)]
    pub language: Option<String>,
    /// whisper.cpp model file (ggml-*.bin); `$DUKCUT_WHISPER_MODEL` by default.
    #[arg(long)]
    pub model: Option<PathBuf>,
    /// Threads for speech recognition; up to 8 by default.
    #[arg(long)]
    pub threads: Option<usize>,
    /// Translate the speech into English instead of writing it down.
    #[arg(long)]
    pub translate: bool,
    /// Words to expect, spelled as they should be written: proper names,
    /// brands, jargon (whisper's initial prompt), e.g. "TheGrefg, Chile".
    #[arg(long, value_name = "TEXT")]
    pub prompt: Option<String>,
}

#[derive(Args)]
pub struct CorrectArgs {
    pub transcript: PathBuf,
    /// Write TO where the words FROM are said, e.g. 'de grefg=TheGrefg'
    /// or 'um=' to remove them. Repeatable, applied in order.
    #[arg(long, value_name = "FROM=TO",
        required_unless_present_any = ["unsure", "speaker", "rename", "name", "by_channel"])]
    pub replace: Vec<String>,
    /// List the words recognized with a probability under P (0.5 by
    /// default) instead, with the words around them; changes nothing.
    #[arg(long, value_name = "P", num_args = 0..=1, default_missing_value = "0.5",
        conflicts_with_all = ["replace", "dry_run", "output", "speaker", "rename", "name", "by_channel"])]
    pub unsure: Option<f64>,
    /// Who says the words: all of them, or those within --range or
    /// found with --find.
    #[arg(long, value_name = "ID", conflicts_with_all = ["replace", "by_channel"])]
    pub speaker: Option<String>,
    /// With --speaker: only the words said within START:END, seconds of
    /// the media file.
    #[arg(long, value_name = "START:END", requires = "speaker")]
    pub range: Option<String>,
    /// With --speaker: only the words of this phrase, wherever it is
    /// said. Repeatable.
    #[arg(long, value_name = "PHRASE", requires = "speaker")]
    pub find: Vec<String>,
    /// Rename the speaker OLD to NEW everywhere. Repeatable.
    #[arg(long, value_name = "OLD=NEW", conflicts_with = "replace")]
    pub rename: Vec<String>,
    /// Give the speaker ID the name subtitles and dialogues show, e.g.
    /// 'ana=Ana Ruiz'. Repeatable.
    #[arg(long, value_name = "ID=NAME", conflicts_with = "replace")]
    pub name: Vec<String>,
    /// Tell two speakers apart by channel: each word goes to the one of
    /// the recording's left and right channels that is louder while it
    /// is said, e.g. `--by-channel ana,ben` (ana on the left).
    #[arg(long, value_name = "LEFT,RIGHT", conflicts_with = "replace")]
    pub by_channel: Option<String>,
    /// With --by-channel: the recording, when TRANSCRIPT is the
    /// transcript file rather than the media beside it.
    #[arg(long, requires = "by_channel")]
    pub media: Option<PathBuf>,
    /// With --by-channel: how many dB louder one channel must be for the
    /// word to be its speaker's for sure; closer, it is marked unsure.
    #[arg(
        long,
        value_name = "DB",
        default_value_t = 6.0,
        requires = "by_channel"
    )]
    pub margin: f64,
    /// Report what would change without writing it.
    #[arg(long)]
    pub dry_run: bool,
    /// Write the corrected transcript here instead of over TRANSCRIPT.
    #[arg(short, long)]
    pub output: Option<PathBuf>,
}

#[derive(Args)]
pub struct SubtitlesArgs {
    pub project: PathBuf,
    pub file: Option<PathBuf>,
    /// Track to put them on; created on top when it does not exist.
    #[arg(long, default_value = "subs")]
    pub track: String,
    /// The look of the captions is the project's text style STYLE: they
    /// use it with `text.style` and carry only the look flags given here
    /// (--size, --font, --color, --outline, --outline-color, and with
    /// --words a karaoke of their own only for --style or --active-color).
    #[arg(long = "use", value_name = "STYLE")]
    pub use_style: Option<String>,
    /// Letter height as a fraction of the picture height; 0.05 unless
    /// --use names a style.
    #[arg(long)]
    pub size: Option<f64>,
    /// Vertical position: 0 is the middle, 1 the bottom edge.
    #[arg(long, default_value_t = 0.8, allow_negative_numbers = true)]
    pub y: f64,
    /// Seconds to shift every subtitle by.
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    pub offset: f64,
    /// Leave out the dark box behind the words (with --use, the style
    /// says whether there is one).
    #[arg(long, conflicts_with = "use_style")]
    pub no_background: bool,
    /// From a transcript: most characters in one subtitle.
    #[arg(long, default_value_t = 42)]
    pub max_chars: usize,
    /// From a transcript: most words in one subtitle.
    #[arg(long)]
    pub max_words: Option<usize>,
    /// From a transcript: a pause this long, in seconds, starts a new subtitle.
    #[arg(long, default_value_t = 0.8)]
    pub pause: f64,
    /// From a transcript: give each subtitle its words with when they
    /// are said, styled by --style, for captions that follow the voice.
    #[arg(long)]
    pub words: bool,
    /// With --words: `karaoke` draws the word being said in yellow,
    /// `pop` shows words one by one as they are said, popping in,
    /// `pill` puts a box behind the word being said, `plain` keeps the
    /// times without styling. `karaoke` by default; with --use, the
    /// style's karaoke unless this is given.
    #[arg(long, value_enum, requires = "words")]
    pub style: Option<CaptionStyle>,
    /// With --words: color of the word being said, `#rrggbb`.
    #[arg(long, requires = "words")]
    pub active_color: Option<String>,
    /// Font of every caption: a family name like "Inter Bold" (see
    /// `dukcut fonts`), or a .ttf/.otf file relative to the project file.
    #[arg(long)]
    pub font: Option<String>,
    /// Color of the letters, `#rrggbb`.
    #[arg(long)]
    pub color: Option<String>,
    /// Width of a contour around the letters, as a fraction of their
    /// height: `0.12` is a thick one.
    #[arg(long)]
    pub outline: Option<f64>,
    /// Color of that contour, `#rrggbb` (black by default).
    #[arg(long)]
    pub outline_color: Option<String>,
    /// Write the words in capitals.
    #[arg(long)]
    pub upper: bool,
    /// Captions of the speaker ID use the project's text style STYLE,
    /// e.g. `ana=host`. Repeatable. Otherwise a speaker's `style` and
    /// `color` in the transcript apply.
    #[arg(long, value_name = "ID=STYLE", conflicts_with = "export")]
    pub use_speaker: Vec<String>,
    /// Start each caption with its speaker's name in capitals (`ANA:
    /// ...`), as captions for the deaf and hard of hearing do.
    #[arg(long, conflicts_with_all = ["words", "export"])]
    pub names: bool,
    /// The language of the captions, e.g. `es`, kept on their track: a
    /// cue file exported from the track says it.
    #[arg(long, value_name = "LANG", conflicts_with = "export")]
    pub language: Option<String>,
    /// With FILE, a cue file: the cue file it translates. Its cues must
    /// all be there with their ids, none added, and the times kept; what
    /// else is wrong is noted.
    #[arg(long, value_name = "SOURCE", requires = "file")]
    pub against: Option<PathBuf>,
    /// With FILE, a cue file: check it (against --against) and say what
    /// is wrong, adding nothing.
    #[arg(long, requires = "file", conflicts_with = "export")]
    pub check: bool,
    /// Report what would change without saving.
    #[arg(long)]
    pub dry_run: bool,
    /// Write a before/after picture of what changed to this PNG file.
    #[arg(long)]
    pub preview: Option<PathBuf>,
    /// Write the subtitles of the timeline (or of FILE) to this .srt,
    /// .vtt or .json (cue file) instead, to upload beside the video or to
    /// translate; the project is left as it is.
    #[arg(long, value_name = "OUT", conflicts_with_all = [
        "track", "use_style", "size", "y", "offset", "no_background", "words", "style",
        "active_color", "font", "color", "outline", "outline_color", "dry_run", "preview",
    ])]
    pub export: Option<PathBuf>,
    /// With --export: the subtitles are the text clips of this track, as
    /// they are shown, rather than the words on the timeline.
    #[arg(long, value_name = "TRACK", requires = "export",
        conflicts_with_all = ["max_chars", "max_words", "pause", "file"])]
    pub from: Option<String>,
    /// With --export: only START:END, in seconds or markers. The file's
    /// times start at START, as in a video made with `render --range`.
    #[arg(long, requires = "export")]
    pub range: Option<String>,
}

#[derive(Args)]
pub struct SheetArgs {
    pub project: PathBuf,
    #[arg(short, long)]
    pub output: PathBuf,
    /// Only frames within START:END, in seconds or markers.
    #[arg(long)]
    pub range: Option<String>,
    /// How many frames to show, spread evenly.
    #[arg(long, default_value_t = 12)]
    pub count: usize,
    /// Show the frame before and after every cut instead.
    #[arg(long)]
    pub cuts: bool,
    /// Show the frame at every marker instead, labelled with its id (a
    /// marker that spans a stretch: its first and last frames).
    #[arg(long, conflicts_with = "cuts")]
    pub markers: bool,
    #[arg(long, default_value_t = 4)]
    pub columns: usize,
    /// Width of each frame in the sheet.
    #[arg(long, default_value_t = 480)]
    pub width: u32,
    /// Show the project's variant NAME (see docs/variants.md).
    #[arg(long, value_name = "NAME")]
    pub variant: Option<String>,
}

#[derive(Args)]
pub struct OptionsArgs {
    pub project: PathBuf,
    /// The directory to write the round into; made when it is not there.
    #[arg(short, long, value_name = "DIR")]
    pub output: PathBuf,
    /// Show this frame of each option: seconds, or a marker (@id).
    #[arg(
        long,
        value_name = "TIME",
        required_unless_present = "range",
        conflicts_with = "range"
    )]
    pub at: Option<String>,
    /// Show this stretch of each option as a clip, for what moves or is
    /// heard: START:END, in seconds or markers.
    #[arg(long, value_name = "START:END")]
    pub range: Option<String>,
    /// An option: its label, and one JSON edit operation, an array of
    /// them, or a file that holds them. `Label=[]` is the project as it
    /// is. Repeatable.
    #[arg(long = "try", value_name = "LABEL=OPS", required = true)]
    pub tries: Vec<String>,
    /// What is being chosen, as the heading of the page, in the user's
    /// language.
    #[arg(long)]
    pub title: Option<String>,
    /// The size of the pictures and clips, as a fraction of the video's
    /// (more than 0, at most 1).
    #[arg(long, value_name = "S", default_value_t = 0.5, value_parser = parse_scale)]
    pub scale: f64,
    /// Show the project's variant NAME (see docs/variants.md).
    #[arg(long, value_name = "NAME")]
    pub variant: Option<String>,
}

#[derive(Args)]
pub struct CheckArgs {
    pub project: PathBuf,
    /// Only inspect START:END, in seconds or markers.
    #[arg(long)]
    pub range: Option<String>,
    /// Skip looking at pictures (black, low_contrast_text), the slowest check.
    #[arg(long)]
    pub no_pictures: bool,
    /// Skip mixing the sound (clipping, silence and the other sound rules).
    #[arg(long)]
    pub no_audio: bool,
    /// Only these codes, comma-separated.
    #[arg(long, value_delimiter = ',', value_parser = parse_check_code)]
    pub only: Option<Vec<CheckRule>>,
    /// Not these codes, comma-separated.
    #[arg(long, value_delimiter = ',', value_parser = parse_check_code)]
    pub skip: Vec<CheckRule>,
    /// List every finding; by default many of one kind on one track are
    /// summed up after the first two.
    #[arg(long)]
    pub all: bool,
    /// Check the project's variant NAME; without it, the definition of
    /// every variant is checked (invalid_variant).
    #[arg(long, value_name = "NAME")]
    pub variant: Option<String>,
    /// Also check the limits of where the video goes: aspect, length,
    /// frame rate and size (the preset_* codes), with its loudness target
    /// where the project sets none.
    #[arg(long = "for", value_name = "PRESET", value_parser = parse_preset)]
    pub preset_for: Option<&'static Preset>,
}

#[derive(Args)]
pub struct RenderArgs {
    pub project: PathBuf,
    /// The file or directory to write; by default `<project>.mp4` beside
    /// the project file, or `<project>.<variant>.mp4` with --variant. A
    /// directory receives `<name>[.<variant>][.preview].<ext>` (using the
    /// video's folder name for `project.json`), and missing directories are
    /// created.
    #[arg(short, long)]
    pub output: Option<PathBuf>,
    /// Render the project's variant NAME (see docs/variants.md).
    #[arg(long, value_name = "NAME")]
    pub variant: Option<String>,
    /// Encoder settings for where the video goes: youtube, shorts,
    /// tiktok, reels or x (see `dukcut presets`). Flags given here and the
    /// project's own output.loudness win over the preset's.
    #[arg(long = "for", value_name = "PRESET", value_parser = parse_preset)]
    pub preset_for: Option<&'static Preset>,
    /// Render only START:END, in seconds or markers (@intro:@outro,
    /// or @id for a marker that spans a stretch).
    #[arg(long)]
    pub range: Option<String>,
    /// Video codec: h264, hevc, prores, vp9, av1 or gif; by default
    /// h264, or vp9 for .webm and gif for .gif. A project with a
    /// transparent background takes prores (4444) for .mov and .mkv.
    #[arg(long, value_parser = parse_codec)]
    pub codec: Option<VideoCodec>,
    /// Speed/size trade-off, ultrafast … veryslow (default veryfast),
    /// mapped onto each encoder's own scale.
    #[arg(long)]
    pub preset: Option<String>,
    /// Quality on the codec's own scale, lower is better; by default 23
    /// for h264, 28 for hevc, 33 for vp9, 35 for av1.
    #[arg(long)]
    pub crf: Option<u8>,
    /// Maximum frames between keyframes.
    #[arg(long)]
    pub keyint: Option<u32>,
    /// ProRes profile: proxy, lt, standard, hq (default) or 4444; a
    /// project with a transparent background is always written as 4444.
    #[arg(long, value_parser = parse_profile)]
    pub profile: Option<ProresProfile>,
    /// GIF width in pixels, the height following; default 480 or the
    /// project's width if smaller.
    #[arg(long)]
    pub width: Option<u32>,
    /// GIF frames per second; default 15 or the project's rate if lower.
    #[arg(long, value_parser = parse_fps)]
    pub fps: Option<FrameRate>,
    /// Encode every frame, even those that could be copied from their source.
    #[arg(long)]
    pub reencode: bool,
    /// Do not reuse or keep encoded pieces in `.dukcut/cache`.
    #[arg(long)]
    pub no_cache: bool,
    /// Pieces to encode at once; one per core by default.
    #[arg(long)]
    pub workers: Option<usize>,
    /// Video encoder: software (the default), auto (the first hardware
    /// encoder that works here, else software), videotoolbox, nvenc or
    /// qsv. Hardware is faster but not reproducible, and is never cached
    /// (see `dukcut encoders`).
    #[arg(long, value_parser = parse_encoder, value_name = "ENCODER")]
    pub encoder: Option<EncoderChoice>,
    /// A preview: the same video at S of its size (more than 0, at most
    /// 1), faster to make, into `<project>.preview.mp4` by default (see
    /// docs/rendering.md#previews).
    #[arg(long, value_name = "S", value_parser = parse_scale)]
    pub scale: Option<f64>,
    /// A preview at half size: --scale 0.5.
    #[arg(long, conflicts_with = "scale")]
    pub preview: bool,
}

#[derive(Args)]
pub struct WatchArgs {
    #[command(flatten)]
    pub render: RenderArgs,
    /// Also write each changed stretch, with a second around it, to
    /// `<output>.changed.mp4`, before the whole video.
    #[arg(long)]
    pub changed: bool,
}

fn parse_scale(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(scale) if scale > 0.0 && scale <= 1.0 => Ok(scale),
        _ => Err("expected a number more than 0 and at most 1, e.g. 0.5".into()),
    }
}

#[derive(Args)]
pub struct BenchArgs {
    /// The project to render; the standard one when left out.
    pub project: Option<PathBuf>,
    /// Render only START:END, in seconds or markers.
    #[arg(long)]
    pub range: Option<String>,
    /// Video codec: h264 (the default), hevc, prores, vp9, av1 or gif,
    /// into an .mp4, or a .mov for prores, a .webm for vp9, a .gif for gif.
    #[arg(long, value_parser = parse_codec)]
    pub codec: Option<VideoCodec>,
    /// Speed/size trade-off, ultrafast … veryslow (default veryfast).
    #[arg(long)]
    pub preset: Option<String>,
    /// Quality on the codec's own scale, lower is better.
    #[arg(long)]
    pub crf: Option<u8>,
    /// Encode every frame, even those that could be copied from their source.
    #[arg(long)]
    pub reencode: bool,
    /// Pieces to encode at once; one per core by default.
    #[arg(long)]
    pub workers: Option<usize>,
    /// Video encoder: software (the default), auto, videotoolbox, nvenc or
    /// qsv, as `render --encoder` takes.
    #[arg(long, value_parser = parse_encoder, value_name = "ENCODER")]
    pub encoder: Option<EncoderChoice>,
}

/// What `dukcut templates` does.
#[derive(Subcommand)]
pub enum TemplatesCommand {
    /// Search templates by keywords, tags, kind or aspect ratio. Lists all
    /// templates when no query is given.
    Find(TemplatesFindArgs),
    /// Show a template's metadata, variables, provided compositions/styles,
    /// recommended pairings and usage notes.
    Show(TemplatesShowArgs),
    /// Make a new project from a template, optionally combining it with
    /// building blocks (`--with`) or appending other templates (`--append`).
    Use(TemplatesUseArgs),
    /// Merge a template (building block or project) into an existing project,
    /// recording undo history so `dukcut undo` can revert it.
    Add(TemplatesAddArgs),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum TemplateKindArg {
    Project,
    Block,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum MergePartArg {
    Compositions,
    Styles,
    Tracks,
    Assets,
    Variants,
    Markers,
    Fonts,
}

#[derive(Args)]
pub struct TemplatesFindArgs {
    /// Keywords to match against template IDs, names, tags and descriptions.
    pub query: Vec<String>,
    /// Only `project` templates or reusable `block` templates.
    #[arg(long, value_enum)]
    pub kind: Option<TemplateKindArg>,
    /// Require this tag (repeatable).
    #[arg(long = "tag", value_name = "TAG")]
    pub tags: Vec<String>,
    /// Filter by aspect ratio, e.g. `16:9`, `9:16`, `1:1`.
    #[arg(long, value_name = "ASPECT")]
    pub aspect: Option<String>,
    /// Maximum number of matches to return (0 for all).
    #[arg(long, default_value_t = 20)]
    pub limit: usize,
    /// Template registry: `owner/repo`, `owner/repo@ref`, an `https://` URL,
    /// or a local directory. Defaults to `$DUKCUT_TEMPLATES` or `dukcut/templates`.
    #[arg(long, value_name = "SPEC")]
    pub registry: Option<String>,
    /// Bypass the local cache and fetch the latest index.
    #[arg(long)]
    pub refresh: bool,
}

#[derive(Args)]
pub struct TemplatesShowArgs {
    /// Template ID (e.g. `lower-third-clean`), `owner/repo:id`, or a local `.json` file.
    pub template: String,
    /// Also include the raw template JSON.
    #[arg(long)]
    pub raw: bool,
    /// Template registry: `owner/repo`, `owner/repo@ref`, an `https://` URL,
    /// or a local directory. Defaults to `$DUKCUT_TEMPLATES` or `dukcut/templates`.
    #[arg(long, value_name = "SPEC")]
    pub registry: Option<String>,
    /// Bypass the local cache and re-fetch from the registry.
    #[arg(long)]
    pub refresh: bool,
}

#[derive(Args)]
pub struct TemplatesUseArgs {
    /// Base template ID, `owner/repo:id`, or a local `.json` file.
    pub template: String,
    /// Merge this template (e.g. a lower third, caption style or look block)
    /// into the generated project. Repeatable.
    #[arg(long = "with", value_name = "TEMPLATE")]
    pub with: Vec<String>,
    /// Append another template's timeline sequentially after the current end.
    /// Repeatable.
    #[arg(long = "append", value_name = "TEMPLATE")]
    pub append: Vec<String>,
    /// JSON file with variable values: an object, or a list of objects to
    /// make one project from each.
    #[arg(long)]
    pub vars: Option<PathBuf>,
    /// One variable value as NAME=VALUE; VALUE is JSON, or plain text. Repeatable.
    #[arg(long = "set", value_name = "NAME=VALUE")]
    pub set: Vec<String>,
    /// Where to save the project. May hold placeholders and `{{index}}` when
    /// making several. Printed when omitted.
    #[arg(short, long)]
    pub output: Option<String>,
    /// Template registry: `owner/repo`, `owner/repo@ref`, an `https://` URL,
    /// or a local directory. Defaults to `$DUKCUT_TEMPLATES` or `dukcut/templates`.
    #[arg(long, value_name = "SPEC")]
    pub registry: Option<String>,
    /// Bypass the local cache and re-fetch from the registry.
    #[arg(long)]
    pub refresh: bool,
}

#[derive(Args)]
pub struct TemplatesAddArgs {
    /// Template ID, `owner/repo:id`, or a local `.json` file.
    pub template: String,
    /// Existing project file to merge the template into.
    pub project: PathBuf,
    /// Where imported tracks and markers start: seconds, a marker (`@id`), or
    /// `end` to place after the timeline's end. `0` by default.
    #[arg(long, value_name = "TIME")]
    pub at: Option<String>,
    /// Shift existing clips and markers at or after `--at` forward by the
    /// imported template's duration (e.g. to prepend an intro at `--at 0`).
    #[arg(long)]
    pub ripple: bool,
    /// Prefix prepended to imported IDs (compositions, styles, tracks, clips,
    /// assets, variants, markers).
    #[arg(long, value_name = "STR")]
    pub prefix: Option<String>,
    /// Overwrite existing styles, compositions, assets or variants of the
    /// same ID instead of creating suffixed copies.
    #[arg(long)]
    pub replace: bool,
    /// Only import these parts (repeatable: compositions, styles, tracks,
    /// assets, variants, markers, fonts). Everything by default.
    #[arg(long = "only", value_enum, value_name = "PART")]
    pub only: Vec<MergePartArg>,
    /// JSON file with variable values (an object).
    #[arg(long)]
    pub vars: Option<PathBuf>,
    /// One variable value as NAME=VALUE; VALUE is JSON, or plain text. Repeatable.
    #[arg(long = "set", value_name = "NAME=VALUE")]
    pub set: Vec<String>,
    /// Report what would change without saving.
    #[arg(long)]
    pub dry_run: bool,
    /// Template registry: `owner/repo`, `owner/repo@ref`, an `https://` URL,
    /// or a local directory. Defaults to `$DUKCUT_TEMPLATES` or `dukcut/templates`.
    #[arg(long, value_name = "SPEC")]
    pub registry: Option<String>,
    /// Bypass the local cache and re-fetch from the registry.
    #[arg(long)]
    pub refresh: bool,
}

fn parse_check_code(code: &str) -> Result<CheckRule, String> {
    CheckRule::parse(code)
        .ok_or_else(|| format!("not a check code; the codes are {}", CheckRule::codes()))
}

fn parse_preset(name: &str) -> Result<&'static Preset, String> {
    preset::find(name).ok_or_else(|| format!("not a preset; the presets are {}", preset::names()))
}

fn parse_codec(text: &str) -> Result<VideoCodec, String> {
    VideoCodec::parse(text).ok_or_else(|| "expected h264, hevc, prores, vp9, av1 or gif".into())
}

fn parse_encoder(text: &str) -> Result<EncoderChoice, String> {
    EncoderChoice::parse(text)
        .ok_or_else(|| "expected software, auto, videotoolbox, nvenc or qsv".into())
}

fn parse_profile(text: &str) -> Result<ProresProfile, String> {
    ProresProfile::parse(text).ok_or_else(|| "expected proxy, lt, standard, hq or 4444".into())
}

fn parse_fps(text: &str) -> Result<FrameRate, String> {
    FrameRate::parse(text)
        .or_else(|| text.parse().ok().and_then(FrameRate::from_f64))
        .ok_or_else(|| "expected frames per second, e.g. 12 or 25/2".into())
}

/// `X,Y`: two numbers.
fn parse_point(text: &str) -> Result<[f64; 2], String> {
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    match parts[..] {
        [x, y] => match (x.parse::<f64>(), y.parse::<f64>()) {
            (Ok(x), Ok(y)) if x.is_finite() && y.is_finite() => Ok([x, y]),
            _ => Err(format!("{text:?} is not two numbers X,Y")),
        },
        _ => Err(format!("{text:?} is not two numbers X,Y, such as 0.2,-0.1")),
    }
}
