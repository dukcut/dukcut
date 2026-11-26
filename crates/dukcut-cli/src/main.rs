use std::collections::HashMap;
use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use dukcut_core::beats::{self, Pick, Rhythm};
use dukcut_core::edit::Op;
use dukcut_core::transcript::{self, Transcript};
use dukcut_core::words::{self, CueOptions, Spoken};
use dukcut_core::{
    FrameRate, Issue, Project, Time, Timeline, describe, diff, edit, marker, srt, template,
};
use dukcut_engine::check::CheckOptions;
use dukcut_engine::{
    EncodeOptions, ProresProfile, RenderOptions, VideoCodec, analyze, check, history, stills,
    transcribe,
};
use serde_json::{Map, Value, json};

#[derive(Parser)]
#[command(
    name = "dukcut",
    version,
    about = "AI-native programmatic video engine"
)]
struct Cli {
    /// Print machine-readable JSON instead of text.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

/// What `beats --what` lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
enum BeatPick {
    Beats,
    Bars,
    Accents,
    Onsets,
}

impl BeatPick {
    fn pick(self) -> Pick {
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
enum CaptionStyle {
    Karaoke,
    Pop,
    Pill,
    Plain,
}

#[derive(Subcommand)]
enum Command {
    /// Show a media file's duration and stream properties.
    Probe { file: PathBuf },
    /// Find silences, shot changes, loudness and the rhythm (tempo, beats,
    /// bars, onsets) of a media file.
    Analyze {
        file: PathBuf,
        /// Audio below this level, in dB relative to full scale, is silence.
        #[arg(long, default_value_t = -35.0, allow_negative_numbers = true)]
        silence_db: f64,
        /// Shortest silence to report, in seconds.
        #[arg(long, default_value_t = 0.5)]
        min_silence: f64,
        /// How different consecutive frames must be to count as a new shot (0–1).
        #[arg(long, default_value_t = 0.3)]
        scene_threshold: f64,
        /// Skip silence detection.
        #[arg(long)]
        no_silence: bool,
        /// Skip shot detection, which decodes the whole video.
        #[arg(long)]
        no_scenes: bool,
        /// Skip measuring loudness.
        #[arg(long)]
        no_loudness: bool,
        /// Skip finding the tempo, beats and onsets.
        #[arg(long)]
        no_beats: bool,
        /// List every beat and accent, not only the first ones.
        #[arg(long)]
        all: bool,
    },
    /// Write down what is said in a media file, word by word, as a
    /// transcript next to it (`<media>.transcript.json`).
    ///
    /// Recognizes the speech with whisper.cpp in builds with the `whisper`
    /// feature, or converts a transcript made elsewhere with --import.
    Transcribe {
        media: PathBuf,
        /// Convert this transcript instead: whisper.cpp JSON (`-oj`, or
        /// `-ojf` for word times), OpenAI Whisper JSON, .srt or .vtt.
        #[arg(long = "import", value_name = "FILE")]
        import: Option<PathBuf>,
        /// Where to write it; `<media>.transcript.json` by default.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// The language spoken, e.g. `en` or `es`; detected by default.
        #[arg(long)]
        language: Option<String>,
        /// whisper.cpp model file (ggml-*.bin); `$DUKCUT_WHISPER_MODEL` by default.
        #[arg(long)]
        model: Option<PathBuf>,
        /// Threads for speech recognition; up to 8 by default.
        #[arg(long)]
        threads: Option<usize>,
        /// Translate the speech into English instead of writing it down.
        #[arg(long)]
        translate: bool,
    },
    /// Check a project without rendering it.
    Validate { project: PathBuf },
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
    /// List the markers: where each is on the timeline (seconds and
    /// frames), its note, what plays there, and for a clip's marker the
    /// clip and whether it is trimmed away.
    Markers { project: PathBuf },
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
    },
    /// Apply edit operations to a project, all or nothing.
    ///
    /// OPS is one JSON operation or an array of them, e.g.
    /// '{"op":"trim","clip":"c3","tail":0.4,"ripple":true}'. Use - to read
    /// them from standard input, and `dukcut schema --ops` to list them.
    Edit {
        project: PathBuf,
        ops: String,
        /// Report what would change without saving.
        #[arg(long)]
        dry_run: bool,
        /// Write a before/after picture of what changed to this PNG file.
        #[arg(long)]
        preview: Option<PathBuf>,
    },
    /// Add subtitles as text clips on their own track.
    ///
    /// FILE is an .srt or .vtt file, or a transcript, whose times are
    /// placed on the timeline as they are. Without FILE, the subtitles come
    /// from the transcripts the project's assets name, where the clips
    /// play them: right after any cut.
    Subtitles {
        project: PathBuf,
        file: Option<PathBuf>,
        /// Track to put them on; created on top when it does not exist.
        #[arg(long, default_value = "subs")]
        track: String,
        /// Letter height as a fraction of the picture height.
        #[arg(long, default_value_t = 0.05)]
        size: f64,
        /// Vertical position: 0 is the middle, 1 the bottom edge.
        #[arg(long, default_value_t = 0.8, allow_negative_numbers = true)]
        y: f64,
        /// Seconds to shift every subtitle by.
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        offset: f64,
        /// Leave out the dark box behind the words.
        #[arg(long)]
        no_background: bool,
        /// From a transcript: most characters in one subtitle.
        #[arg(long, default_value_t = 42)]
        max_chars: usize,
        /// From a transcript: most words in one subtitle.
        #[arg(long)]
        max_words: Option<usize>,
        /// From a transcript: a pause this long, in seconds, starts a new subtitle.
        #[arg(long, default_value_t = 0.8)]
        pause: f64,
        /// From a transcript: give each subtitle its words with when they
        /// are said, styled by --style, for captions that follow the voice.
        #[arg(long)]
        words: bool,
        /// With --words: `karaoke` draws the word being said in yellow,
        /// `pop` shows words one by one as they are said, popping in,
        /// `pill` puts a box behind the word being said, `plain` keeps the
        /// times without styling.
        #[arg(long, value_enum, default_value_t = CaptionStyle::Karaoke, requires = "words")]
        style: CaptionStyle,
        /// With --words: color of the word being said, `#rrggbb`.
        #[arg(long, requires = "words")]
        active_color: Option<String>,
        /// Report what would change without saving.
        #[arg(long)]
        dry_run: bool,
        /// Write a before/after picture of what changed to this PNG file.
        #[arg(long)]
        preview: Option<PathBuf>,
    },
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
    },
    /// Render a contact sheet: many labelled frames in one PNG file.
    Sheet {
        project: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        /// Only frames within START:END, in seconds or markers.
        #[arg(long)]
        range: Option<String>,
        /// How many frames to show, spread evenly.
        #[arg(long, default_value_t = 12)]
        count: usize,
        /// Show the frame before and after every cut instead.
        #[arg(long)]
        cuts: bool,
        /// Show the frame at every marker instead, labelled with its id (a
        /// marker that spans a stretch: its first and last frames).
        #[arg(long, conflicts_with = "cuts")]
        markers: bool,
        #[arg(long, default_value_t = 4)]
        columns: usize,
        /// Width of each frame in the sheet.
        #[arg(long, default_value_t = 480)]
        width: u32,
    },
    /// Look for likely mistakes: gaps, black pictures, flashes, soft
    /// footage, text that is too small, brief, faint or near the edge,
    /// clipping, silence, clicks, cuts inside words, music over speech.
    Check {
        project: PathBuf,
        /// Only inspect START:END, in seconds or markers.
        #[arg(long)]
        range: Option<String>,
        /// Skip looking at pictures (black, low_contrast_text), the slowest check.
        #[arg(long)]
        no_pictures: bool,
        /// Skip mixing the sound (clipping, silence and the other sound rules).
        #[arg(long)]
        no_audio: bool,
        /// Only these codes, comma-separated.
        #[arg(long, value_delimiter = ',', value_parser = parse_check_code)]
        only: Option<Vec<String>>,
        /// Not these codes, comma-separated.
        #[arg(long, value_delimiter = ',', value_parser = parse_check_code)]
        skip: Vec<String>,
        /// List every finding; by default many of one kind on one track are
        /// summed up after the first two.
        #[arg(long)]
        all: bool,
    },
    /// Render a project to a video, GIF or audio file.
    ///
    /// The extension picks the format: .mp4, .mov, .mkv, .webm, .gif, or
    /// .wav, .flac, .m4a, .mp3, .opus, .ogg for the sound alone.
    Render {
        project: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        /// Render only START:END, in seconds or markers (@intro:@outro,
        /// or @id for a marker that spans a stretch).
        #[arg(long)]
        range: Option<String>,
        /// Video codec: h264, hevc, prores, vp9, av1 or gif; by default
        /// h264, or vp9 for .webm and gif for .gif.
        #[arg(long, value_parser = parse_codec)]
        codec: Option<VideoCodec>,
        /// Speed/size trade-off, ultrafast … veryslow (default veryfast),
        /// mapped onto each encoder's own scale.
        #[arg(long)]
        preset: Option<String>,
        /// Quality on the codec's own scale, lower is better; by default 23
        /// for h264, 28 for hevc, 33 for vp9, 35 for av1.
        #[arg(long)]
        crf: Option<u8>,
        /// Maximum frames between keyframes.
        #[arg(long)]
        keyint: Option<u32>,
        /// ProRes profile: proxy, lt, standard or hq (default).
        #[arg(long, value_parser = parse_profile)]
        profile: Option<ProresProfile>,
        /// GIF width in pixels, the height following; default 480 or the
        /// project's width if smaller.
        #[arg(long)]
        width: Option<u32>,
        /// GIF frames per second; default 15 or the project's rate if lower.
        #[arg(long, value_parser = parse_fps)]
        fps: Option<FrameRate>,
        /// Encode every frame, even those that could be copied from their source.
        #[arg(long)]
        reencode: bool,
        /// Do not reuse or keep encoded pieces in `.dukcut/cache`.
        #[arg(long)]
        no_cache: bool,
        /// Pieces to encode at once; one per core by default.
        #[arg(long)]
        workers: Option<usize>,
    },
    /// Make a project from a template by filling in its `{{placeholders}}`.
    ///
    /// The template is a project file whose strings may hold placeholders;
    /// see the README. With a list of value sets, one project is made per set.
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
    /// Print the JSON Schema of the project format.
    Schema {
        /// Print the schema of edit operations instead.
        #[arg(long, conflicts_with = "transcript")]
        ops: bool,
        /// Print the schema of transcripts instead.
        #[arg(long)]
        transcript: bool,
    },
}

fn parse_check_code(code: &str) -> Result<String, String> {
    match dukcut_core::project::CHECK_CODES.contains(&code) {
        true => Ok(code.to_string()),
        false => Err(format!(
            "not a check code; the codes are {}",
            dukcut_core::project::CHECK_CODES.join(", ")
        )),
    }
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

fn parse_codec(text: &str) -> Result<VideoCodec, String> {
    VideoCodec::parse(text).ok_or_else(|| "expected h264, hevc, prores, vp9, av1 or gif".into())
}

fn parse_profile(text: &str) -> Result<ProresProfile, String> {
    ProresProfile::parse(text).ok_or_else(|| "expected proxy, lt, standard or hq".into())
}

fn parse_fps(text: &str) -> Result<FrameRate, String> {
    FrameRate::parse(text)
        .or_else(|| text.parse().ok().and_then(FrameRate::from_f64))
        .ok_or_else(|| "expected frames per second, e.g. 12 or 25/2".into())
}

/// The seconds a `--at` stands for: a number, or a marker on the timeline.
fn time_arg(timeline: &Timeline, flag: &str, text: &str) -> Result<f64, Issue> {
    marker::seconds(text, &timeline.markers).map_err(|error| argument_issue(flag, text, error))
}

/// The seconds a `--range` stands for: `START:END`, each a number or a
/// marker, or `@id` for a marker that spans a stretch.
fn range_arg(timeline: &Timeline, text: &str) -> Result<(f64, f64), Issue> {
    marker::range(text, &timeline.markers).map_err(|error| argument_issue("--range", text, error))
}

fn argument_issue(flag: &str, text: &str, error: marker::RefError) -> Issue {
    let mut issue = Issue::new(
        "invalid_argument",
        "",
        format!("{flag} {text}: {}", error.message),
    );
    issue.hint = error.hint;
    issue
}

/// `range` read with [`range_arg`], when there is one.
fn optional_range(
    timeline: &Timeline,
    range: &Option<String>,
) -> Result<Option<(f64, f64)>, Issue> {
    range
        .as_deref()
        .map(|text| range_arg(timeline, text))
        .transpose()
}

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
        Ok(code) => code,
        Err(error) => {
            if cli.json {
                println!("{}", json!({"ok": false, "error": format!("{error:#}")}));
            } else {
                eprintln!("error: {error:#}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> Result<ExitCode> {
    let invalid = Ok(ExitCode::from(INVALID));
    match &cli.command {
        Command::Probe { file } => {
            let info = dukcut_media::probe(file)
                .with_context(|| format!("cannot read {}", file.display()))?;
            if cli.json {
                println!("{}", serde_json::to_string(&info)?);
            } else {
                println!("duration  {}", info.duration);
                if let Some(video) = &info.video {
                    println!(
                        "video     {} {}x{} {} fps {}",
                        video.codec, video.width, video.height, video.fps, video.pixel_format
                    );
                    let color = &video.color;
                    let mut line = format!(
                        "color     {} {}, {} primaries, {} transfer, {}-bit",
                        color.matrix, color.range, color.primaries, color.transfer, color.bit_depth
                    );
                    if !color.assumed.is_empty() {
                        line += &format!(" (assumed: {})", color.assumed.join(", "));
                    }
                    if let Some(hdr) = &color.hdr {
                        line += &format!("; HDR ({}), tone mapped to SDR", hdr.to_uppercase());
                    }
                    println!("{line}");
                }
                if let Some(audio) = &info.audio {
                    println!(
                        "audio     {} {} Hz {} ch",
                        audio.codec, audio.sample_rate, audio.channels
                    );
                }
            }
        }
        Command::Analyze {
            file,
            silence_db,
            min_silence,
            scene_threshold,
            no_silence,
            no_scenes,
            no_loudness,
            no_beats,
            all,
        } => {
            let info = dukcut_media::probe(file)
                .with_context(|| format!("cannot read {}", file.display()))?;
            let silences = match info.audio.is_some() && !no_silence {
                true => analyze::silences(file, *silence_db, *min_silence)?,
                false => Vec::new(),
            };
            let scenes = match info.video.is_some() && !no_scenes {
                true => analyze::scenes(file, *scene_threshold)?,
                false => Vec::new(),
            };
            let loudness = match info.audio.is_some() && !no_loudness {
                true => analyze::loudness(file)?,
                false => None,
            };
            let rhythm = match info.audio.is_some() && !no_beats {
                true => Some(analyze::rhythm(file)?),
                false => None,
            };
            if cli.json {
                let silences: Vec<Value> = silences
                    .iter()
                    .map(|(start, end)| json!({"start": round(*start), "end": round(*end)}))
                    .collect();
                let scenes: Vec<f64> = scenes.iter().map(|time| round(*time)).collect();
                println!(
                    "{}",
                    json!({"duration": info.duration, "silences": silences, "scenes": scenes,
                        "loudness": loudness.map(|lufs| (lufs * 10.0).round() / 10.0),
                        "rhythm": rhythm.as_ref().map(rhythm_json)})
                );
            } else {
                println!("duration  {}", info.duration);
                if let Some(lufs) = loudness {
                    println!("loudness  {lufs:.1} LUFS");
                }
                if let Some(rhythm) = &rhythm {
                    print_rhythm(rhythm, *all);
                }
                for (start, end) in &silences {
                    println!("silence   {start:.3}-{end:.3}  {:.3}s", end - start);
                }
                for time in &scenes {
                    println!("scene     {time:.3}");
                }
                let pulse = rhythm.as_ref().is_some_and(|r| !r.onsets.is_empty());
                if silences.is_empty() && scenes.is_empty() && !pulse {
                    println!("nothing found");
                }
            }
        }
        Command::Transcribe {
            media,
            import,
            output,
            language,
            model,
            threads,
            translate,
        } => {
            anyhow::ensure!(
                media.is_file(),
                "cannot read {}: no such file",
                media.display()
            );
            let made = match import {
                Some(file) => {
                    let text = std::fs::read_to_string(file)
                        .with_context(|| format!("cannot read {}", file.display()))?;
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    let format = transcript::Format::detect(&name, &text)
                        .map_err(|error| anyhow::anyhow!("{}: {error}", file.display()))?;
                    let mut made = transcript::import(&text, format).map_err(|error| {
                        anyhow::anyhow!("{} ({}): {error}", file.display(), format.name())
                    })?;
                    if language.is_some() {
                        made.language = language.clone();
                    }
                    made
                }
                None => {
                    let model = model.clone().or_else(|| {
                        std::env::var_os(transcribe::MODEL_VARIABLE).map(PathBuf::from)
                    });
                    let model = match (transcribe::AVAILABLE, model) {
                        (true, None) => anyhow::bail!(
                            "no speech recognition model: pass --model or set {}; download one with `curl -LO https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin` (English) or ggml-base.bin (any language)",
                            transcribe::MODEL_VARIABLE
                        ),
                        (_, model) => model.unwrap_or_default(),
                    };
                    let options = transcribe::Options {
                        model,
                        language: language.clone(),
                        threads: *threads,
                        translate: *translate,
                    };
                    transcribe::transcribe(media, &options)?
                }
            };
            let output = output.clone().unwrap_or_else(|| {
                let mut name = media.as_os_str().to_owned();
                name.push(".transcript.json");
                PathBuf::from(name)
            });
            std::fs::write(&output, made.to_json())
                .with_context(|| format!("cannot write {}", output.display()))?;
            let count = made.words().count();
            let estimated = made.words().filter(|word| word.estimated).count();
            let end = made.words().map(|word| word.end).fold(0.0, f64::max);
            if cli.json {
                println!(
                    "{}",
                    json!({"ok": true, "output": output, "language": made.language, "origin": made.origin,
                        "segments": made.segments.len(), "words": count, "estimated_words": estimated, "end": end})
                );
            } else {
                println!(
                    "transcript  {}  {} segments, {count} words to {end:.3}s{}",
                    output.display(),
                    made.segments.len(),
                    made.language
                        .as_ref()
                        .map_or(String::new(), |language| format!(", language {language}"))
                );
                if let Some(origin) = &made.origin {
                    println!("origin      {origin}");
                }
                if estimated > 0 {
                    println!(
                        "estimated   {estimated} of the words have times guessed from their segment's, not measured"
                    );
                }
                for segment in made.segments.iter().take(3) {
                    println!("{:>10.3}  {}", segment.start, segment.text);
                }
                if made.segments.len() > 3 {
                    println!("       ...  `dukcut words` shows them on a project's timeline");
                }
            }
        }
        Command::Words {
            project,
            range,
            clip,
            find,
        } => {
            let Some(timeline) = load(project, cli.json) else {
                return invalid;
            };
            let range = match optional_range(&timeline, range) {
                Ok(range) => range,
                Err(issue) => {
                    report(&[issue], cli.json);
                    return invalid;
                }
            };
            let linked = dukcut_engine::read(project)
                .map(|project| {
                    project
                        .assets
                        .values()
                        .any(|asset| asset.transcript.is_some())
                })
                .unwrap_or(false);
            if !linked {
                let issue = Issue {
                    hint: Some(r#"make one with `dukcut transcribe <media>`, then link it: {"op": "set_asset", "id": "<asset>", "fields": {"transcript": "<media>.transcript.json"}}"#.into()),
                    ..Issue::new("no_transcript", "/assets", "no asset of the project names a transcript")
                };
                report(&[issue], cli.json);
                return invalid;
            }
            if let Some(id) = clip {
                let known = timeline.all_clips().into_iter().any(|(_, c)| c.id == *id);
                anyhow::ensure!(known, "no clip named {id:?}");
            }
            let (all, unheard) = words::spoken(&timeline);
            let picked: Vec<Spoken> = all
                .into_iter()
                .filter(|word| range.is_none_or(|(a, b)| word.end > a && word.start < b))
                .filter(|word| {
                    clip.as_ref()
                        .is_none_or(|id| word.clip == *id || word.via.contains(id))
                })
                .collect();
            let unheard: Vec<_> = unheard
                .into_iter()
                .filter(|entry| {
                    clip.as_ref()
                        .is_none_or(|id| entry.clip == *id || entry.via.contains(id))
                })
                .collect();
            print_words(cli.json, &picked, &unheard, find);
        }
        Command::Validate { project } => {
            let Some(timeline) = load(project, cli.json) else {
                return invalid;
            };
            if cli.json {
                println!(
                    "{}",
                    json!({"ok": true, "summary": summary_json(&timeline)})
                );
            } else {
                println!("ok  {}", summary(&timeline));
            }
        }
        Command::Describe {
            project,
            at,
            clip,
            range,
        } => {
            let Some(timeline) = load(project, cli.json) else {
                return invalid;
            };
            let (at, range) = match (
                at.as_deref()
                    .map(|at| time_arg(&timeline, "--at", at))
                    .transpose(),
                optional_range(&timeline, range),
            ) {
                (Ok(at), Ok(range)) => (at, range),
                (Err(issue), _) | (_, Err(issue)) => {
                    report(&[issue], cli.json);
                    return invalid;
                }
            };
            let text = if let Some(at) = at {
                describe::at(&timeline, frame_at(&timeline, at))
            } else if let Some(id) = clip {
                let known: Vec<&str> = std::iter::once(&timeline)
                    .chain(timeline.compositions.values())
                    .flat_map(|timeline| &timeline.tracks)
                    .flat_map(|track| &track.clips)
                    .map(|clip| clip.id.as_str())
                    .collect();
                describe::clip(&timeline, id)
                    .with_context(|| format!("no clip named {id:?}; clips: {}", known.join(", ")))?
            } else {
                describe::overview(&timeline, range.map(|range| frames(&timeline, range)))
            };
            if cli.json {
                println!("{}", json!({"ok": true, "text": text}));
            } else {
                print!("{text}");
            }
        }
        Command::Edit {
            project,
            ops,
            dry_run,
            preview,
        } => {
            let ops = match parse_ops(ops) {
                Ok(ops) => ops,
                Err(error) => {
                    let issue = Issue {
                        hint: Some(
                            "run `dukcut schema --ops` for the operations and their fields".into(),
                        ),
                        ..Issue::new("invalid_ops", "", error)
                    };
                    report(&[issue], cli.json);
                    return invalid;
                }
            };
            return apply_ops(cli, project, &ops, *dry_run, preview.as_deref(), &[]);
        }
        Command::Beats {
            project,
            clip,
            range,
            what,
            every,
        } => return beats_command(cli, project, clip, range.as_deref(), what.pick(), *every),
        Command::Markers { project } => {
            let Some(timeline) = load(project, cli.json) else {
                return invalid;
            };
            print_markers(cli.json, &timeline);
        }
        Command::Subtitles {
            project,
            file,
            track,
            size,
            y,
            offset,
            no_background,
            max_chars,
            max_words,
            pause,
            words: with_words,
            style: caption_style,
            active_color,
            dry_run,
            preview,
        } => {
            let options = CueOptions {
                max_chars: *max_chars,
                max_words: *max_words,
                pause: *pause,
                ..CueOptions::default()
            };
            // The timed words the cues are made of, when they come from a
            // transcript: text, start, end and whether the time is a guess.
            let mut timed: Vec<(String, f64, f64, bool)> = Vec::new();
            let mut from_words = |said: Vec<(String, f64, f64, bool)>| {
                let cues =
                    words::cues_with_words(said.iter().map(|w| (w.0.as_str(), w.1, w.2)), &options);
                timed = said;
                cues
            };
            let cues: Vec<(srt::Cue, Vec<usize>)> = match file {
                Some(file) => {
                    let text = std::fs::read_to_string(file)
                        .with_context(|| format!("cannot read {}", file.display()))?;
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    let fail = |error: String| anyhow::anyhow!("{}: {error}", file.display());
                    let plain = |cues: Vec<srt::Cue>| -> Vec<(srt::Cue, Vec<usize>)> {
                        cues.into_iter().map(|cue| (cue, Vec::new())).collect()
                    };
                    match transcript::Format::detect(&name, &text) {
                        Ok(transcript::Format::Vtt) => plain(srt::parse_vtt(&text).map_err(fail)?),
                        Ok(transcript::Format::Dukcut) => {
                            let made = Transcript::parse(&text).map_err(fail)?;
                            from_words(
                                made.words()
                                    .map(|w| (w.text.clone(), w.start, w.end, w.estimated))
                                    .collect(),
                            )
                        }
                        Ok(transcript::Format::WhisperCpp | transcript::Format::OpenAi) => {
                            anyhow::bail!(
                                "{} is another tool's transcript; convert it first with `dukcut transcribe <media> --import {}`",
                                file.display(),
                                file.display()
                            )
                        }
                        // Anything else is read as SubRip, as it always was.
                        Ok(transcript::Format::Srt) | Err(_) => {
                            anyhow::ensure!(
                                !with_words,
                                "{} has no word times; --words needs a transcript or the words on the timeline (`dukcut transcribe <media> --import {}` estimates them)",
                                file.display(),
                                file.display()
                            );
                            plain(srt::parse(&text).map_err(fail)?)
                        }
                    }
                }
                None => {
                    let Some(timeline) = load(project, cli.json) else {
                        return invalid;
                    };
                    let (said, _) = words::spoken(&timeline);
                    anyhow::ensure!(
                        !said.is_empty(),
                        "nothing is said on the timeline: no clip that is heard plays an asset with a transcript; see `dukcut words`"
                    );
                    from_words(
                        said.into_iter()
                            .map(|w| (w.text, w.start, w.end, w.estimated))
                            .collect(),
                    )
                }
            };
            if *with_words && timed.is_empty() {
                anyhow::bail!(
                    "--words needs word times: a transcript, or the words on the timeline (no FILE)"
                );
            }
            let active = match active_color {
                Some(color) => Some(
                    dukcut_core::project::Color::try_from(color.clone())
                        .map_err(|error| anyhow::anyhow!("--active-color: {error}"))?,
                ),
                None => None,
            };
            let name = file
                .as_ref()
                .map_or("the timeline".into(), |f| f.display().to_string());
            anyhow::ensure!(!cues.is_empty(), "{name} has no subtitles");
            let existing = dukcut_engine::read(project)
                .map(|project| project.tracks.iter().any(|existing| existing.id == *track))
                .unwrap_or(true);
            let mut ops = Vec::new();
            if !existing {
                ops.push(json!({"op": "add_track", "id": track, "kind": "video"}));
            }
            let mut estimated = 0;
            for (number, (cue, said)) in cues.iter().enumerate() {
                let mut style = json!({"content": cue.text, "size": size});
                if !no_background {
                    style["background"] = json!("#000000");
                }
                if *with_words {
                    let duration = round(cue.end - cue.start);
                    let local = caption_words(&timed, said, cue.start, duration);
                    estimated += said.iter().filter(|&&index| timed[index].3).count();
                    // The words are the text: written once.
                    style.as_object_mut().unwrap().remove("content");
                    style["words"] = json!(local);
                    if let Some(karaoke) = karaoke(*caption_style, active) {
                        style["karaoke"] = karaoke;
                    }
                }
                let clip = json!({
                    "id": format!("{track}_{}", number + 1),
                    "text": style,
                    "start": round(cue.start + offset),
                    "duration": round(cue.end - cue.start),
                    "position": [0, y],
                });
                ops.push(json!({"op": "add_clip", "track": track, "clip": clip}));
            }
            let ops: Vec<Op> = serde_json::from_value(Value::Array(ops))?;
            let notes: Vec<String> = match estimated {
                0 => Vec::new(),
                count => vec![format!(
                    "{count} of the words have estimated times (from subtitles or segments, not measured): their highlighting is a guess"
                )],
            };
            return apply_ops(cli, project, &ops, *dry_run, preview.as_deref(), &notes);
        }
        Command::Undo { project } | Command::Redo { project } => {
            let (steps, name) = if matches!(cli.command, Command::Undo { .. }) {
                (-1, "undo")
            } else {
                (1, "redo")
            };
            let moved = history::step(project, steps)
                .with_context(|| format!("cannot {name} {}", project.display()))?;
            let changes =
                moved.as_ref().map(
                    |(from, to)| match (Project::parse(from), Project::parse(to)) {
                        (Ok(from), Ok(to)) => diff::diff(&from, &to),
                        _ => vec!["~ project text changed".to_string()],
                    },
                );
            if cli.json {
                println!(
                    "{}",
                    json!({"ok": true, "moved": moved.is_some(), "changes": changes.unwrap_or_default()})
                );
            } else {
                match changes {
                    Some(changes) => {
                        changes.iter().for_each(|line| println!("{line}"));
                        println!("ok  {name} applied");
                    }
                    None => println!("nothing to {name}"),
                }
            }
        }
        Command::Diff { old, new, image } => {
            let read =
                |path: &Path| dukcut_engine::read(path).map_err(|issues| report(&issues, cli.json));
            let (Ok(before), Ok(after)) = (read(old), read(new)) else {
                return invalid;
            };
            let changes = diff::diff(&before, &after);
            let pictured = match image {
                Some(path) => {
                    let Some(timeline) = load(new, cli.json) else {
                        return invalid;
                    };
                    compare_at(&before, old, &timeline, path)?
                }
                None => false,
            };
            if cli.json {
                println!(
                    "{}",
                    json!({"ok": true, "changes": changes, "image": pictured.then_some(image)})
                );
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
        }
        Command::Frame {
            project,
            at,
            output,
            width,
        } => {
            let Some(timeline) = load(project, cli.json) else {
                return invalid;
            };
            let at = match time_arg(&timeline, "--at", at) {
                Ok(at) => at,
                Err(issue) => {
                    report(&[issue], cli.json);
                    return invalid;
                }
            };
            let frame = frame_at(&timeline, at);
            let image = stills::frame(&timeline, frame, *width)?;
            image.save_png(output)?;
            let seconds = timeline.fps.frame_time(frame).as_secs_f64();
            if cli.json {
                println!(
                    "{}",
                    json!({"ok": true, "output": output, "time": seconds, "frame": frame, "width": image.width, "height": image.height})
                );
            } else {
                println!(
                    "frame  {}  {seconds:.3}s (frame {frame}), {}x{}",
                    output.display(),
                    image.width,
                    image.height
                );
            }
        }
        Command::Sheet {
            project,
            output,
            range,
            count,
            cuts,
            markers,
            columns,
            width,
        } => {
            let Some(timeline) = load(project, cli.json) else {
                return invalid;
            };
            let range = match optional_range(&timeline, range) {
                Ok(range) => range,
                Err(issue) => {
                    report(&[issue], cli.json);
                    return invalid;
                }
            };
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
            if cli.json {
                println!(
                    "{}",
                    json!({"ok": true, "output": output, "columns": columns, "cells": labels, "width": image.width, "height": image.height})
                );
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
        }
        Command::Check {
            project,
            range,
            no_pictures,
            no_audio,
            only,
            skip,
            all,
        } => {
            let Some(timeline) = load(project, cli.json) else {
                return invalid;
            };
            let range = match optional_range(&timeline, range) {
                Ok(range) => range,
                Err(issue) => {
                    report(&[issue], cli.json);
                    return invalid;
                }
            };
            let options = CheckOptions {
                frames: range.map(|range| frames(&timeline, range)),
                pictures: !no_pictures,
                audio: !no_audio,
                only: only.clone(),
                skip: skip.clone(),
            };
            let check::Report {
                findings,
                audio,
                ignored,
            } = check::inspect(&timeline, &options)?;
            if cli.json {
                let audio = audio.map(|audio| {
                    let tenth = |value: f64| (value * 10.0).round() / 10.0;
                    json!({"loudness": audio.integrated.map(tenth), "peak_db": tenth(audio.peak_db),
                        "before_normalization": audio.before_normalization.map(tenth)})
                });
                println!(
                    "{}",
                    json!({"ok": true, "findings": findings, "audio": audio, "ignored": ignored})
                );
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
        }
        Command::Render {
            project,
            output,
            range,
            codec,
            preset,
            crf,
            keyint,
            profile,
            width,
            fps,
            reencode,
            no_cache,
            workers,
        } => {
            let encode = EncodeOptions {
                codec: *codec,
                preset: preset.clone(),
                crf: *crf,
                keyframe_interval: *keyint,
                profile: *profile,
                width: *width,
                fps: *fps,
                ..Default::default()
            };
            // A format this build cannot write fails before the project is read.
            dukcut_engine::output_format(output, &encode)?;
            let Some(timeline) = load(project, cli.json) else {
                return invalid;
            };
            let range = match optional_range(&timeline, range) {
                Ok(range) => range,
                Err(issue) => {
                    report(&[issue], cli.json);
                    return invalid;
                }
            };
            let cache = project
                .parent()
                .unwrap_or(Path::new(""))
                .join(".dukcut")
                .join("cache");
            let options = RenderOptions {
                encode,
                frames: range.map(|range| frames(&timeline, range)),
                reencode_all: *reencode,
                cache: (!no_cache).then_some(cache),
                workers: *workers,
                ..Default::default()
            };
            let stats = dukcut_engine::render(&timeline, output, &options)?;
            let seconds = timeline.fps.frame_time(stats.frames).as_secs_f64();
            let elapsed = stats.elapsed.as_secs_f64();
            let encoded = stats.frames - stats.copied - stats.cached;
            if cli.json {
                println!(
                    "{}",
                    json!({"ok": true, "output": output, "frames": stats.frames, "encoded_frames": encoded, "copied_frames": stats.copied,
                        "cached_frames": stats.cached, "duration": seconds, "elapsed": round(elapsed)})
                );
            } else {
                // Say where the frames came from only when it is not the obvious answer.
                let mut origin = vec![format!("{encoded} encoded")];
                if stats.copied > 0 {
                    origin.push(format!("{} copied from source", stats.copied));
                }
                if stats.cached > 0 {
                    origin.push(format!("{} from cache", stats.cached));
                }
                let origin = if origin.len() > 1 {
                    format!(" ({})", origin.join(", "))
                } else {
                    String::new()
                };
                println!(
                    "rendered  {}  {seconds:.3}s, {} frames{origin} in {elapsed:.2}s ({:.1}x realtime)",
                    output.display(),
                    stats.frames,
                    seconds / elapsed
                );
            }
        }
        Command::Template {
            template: path,
            vars,
            set,
            output,
            list,
        } => return fill_template(cli, path, vars.as_deref(), set, output.as_deref(), *list),
        Command::Schema { ops, transcript } => {
            let schema = if *ops {
                schemars::schema_for!(Vec<Op>)
            } else if *transcript {
                schemars::schema_for!(Transcript)
            } else {
                schemars::schema_for!(Project)
            };
            println!("{}", serde_json::to_string_pretty(&schema)?);
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// A rhythm as `analyze --json` gives it: the file's own seconds.
fn rhythm_json(rhythm: &Rhythm) -> Value {
    json!({"tempo": rhythm.tempo, "confidence": rhythm.confidence, "tempo_range": rhythm.tempo_range,
        "meter": rhythm.meter, "beats": rhythm.beats, "onsets": rhythm.onsets})
}

/// How many beats and accents the text answers list before saying how
/// to see the rest.
const LISTED: usize = 16;

/// `times`, at most [`LISTED`] of them unless `all`, as one line of text.
fn time_list(times: &[f64], all: bool) -> String {
    let shown = match all {
        true => times.len(),
        false => times.len().min(LISTED),
    };
    let mut line = times[..shown]
        .iter()
        .map(|t| format!("{t:.3}"))
        .collect::<Vec<_>>()
        .join(" ");
    if shown < times.len() {
        line.push_str(&format!(" ... {} more", times.len() - shown));
    }
    line
}

/// The tempo line of a rhythm: `124.0 BPM, confidence 0.62` and how
/// steady it is.
fn tempo_text(rhythm: &Rhythm) -> String {
    match rhythm.tempo {
        Some(bpm) => {
            let steadiness = match rhythm.tempo_range {
                Some([low, high]) => format!(", varies {low:.1}-{high:.1}"),
                None => String::new(),
            };
            let low = match rhythm.confidence < 0.3 {
                true => " (low: check the beats)",
                false => "",
            };
            format!(
                "{bpm:.1} BPM, confidence {:.2}{low}{steadiness}",
                rhythm.confidence
            )
        }
        None => format!(
            "none: no steady pulse (confidence {:.2})",
            rhythm.confidence
        ),
    }
}

/// The rhythm part of `analyze`'s text answer.
fn print_rhythm(rhythm: &Rhythm, all: bool) {
    println!("tempo     {}", tempo_text(rhythm));
    if let (Some(first), Some(last)) = (rhythm.beats.first(), rhythm.beats.last()) {
        match (rhythm.meter, rhythm.beats.iter().find(|b| b.downbeat())) {
            (Some(meter), Some(down)) => println!(
                "bars      {meter} beats a bar, first downbeat {:.3}",
                down.time
            ),
            _ => println!("bars      not told apart"),
        }
        println!(
            "beats     {} from {:.3} to {:.3}",
            rhythm.beats.len(),
            first.time,
            last.time
        );
        let times: Vec<f64> = rhythm.beats.iter().map(|b| b.time).collect();
        println!("          {}", time_list(&times, all));
    }
    let accents: Vec<f64> = rhythm
        .onsets
        .iter()
        .filter(|o| o.accent)
        .map(|o| o.time)
        .collect();
    if !accents.is_empty() {
        println!("accents   {}  {}", accents.len(), time_list(&accents, all));
    }
    if !rhythm.onsets.is_empty() {
        println!(
            "onsets    {}  (--json lists them with their strength)",
            rhythm.onsets.len()
        );
    }
}

/// Prints `dukcut markers`: every marker, where it is and what plays there.
fn print_markers(as_json: bool, timeline: &Timeline) {
    let end = timeline.duration().as_secs_f64();
    let frame = |seconds: f64| Time::from_secs_f64(seconds).frame_index(timeline.fps);
    // What plays at a frame, top track first, as (track, clip).
    let playing = |at: i64| -> Vec<(String, String)> {
        timeline
            .tracks
            .iter()
            .rev()
            .flat_map(|track| {
                let clips = track.playing(at).map(|now| now.clips()).unwrap_or_default();
                clips
                    .into_iter()
                    .map(|(_, clip)| (track.id.clone(), clip.id.clone()))
            })
            .collect()
    };
    let mut entries = Vec::new();
    let mut lines = Vec::new();
    for placed in &timeline.markers {
        let times = placed.times();
        let past_end = times.is_some_and(|(start, _)| start > end + 1e-9);
        let first = times.map(|(start, _)| frame(start).min(timeline.frames - 1));
        let span = times
            .filter(|_| placed.span)
            .map(|range| frames(timeline, range));
        let here = first
            .filter(|_| !past_end)
            .map(&playing)
            .unwrap_or_default();
        entries.push(json!({
            "id": placed.id,
            "start": times.map(|(start, _)| start),
            "end": times.map(|(_, end)| end),
            "span": placed.span,
            "frame": first,
            "frames": span.as_ref().map(|range| [range.start, range.end]),
            "note": placed.note,
            "clip": placed.clip,
            "source": placed.source,
            "composition": placed.composition,
            "via": placed.via,
            "visible": times.is_some() && !past_end,
            "hidden": placed.hidden,
            "past_end": past_end,
            "playing": here.iter().map(|(track, clip)| json!({"track": track, "clip": clip})).collect::<Vec<_>>(),
        }));
        let place = match (span, first) {
            (Some(range), _) => format!("frames {}-{}", range.start, range.end),
            (None, Some(first)) => format!("frame {first}"),
            (None, None) => String::new(),
        };
        let extra = match (place.is_empty(), past_end, here.is_empty()) {
            (true, ..) => String::new(),
            (false, true, _) => format!("  {place}, past the end ({end:.3})"),
            (false, false, true) => format!("  {place}, nothing plays"),
            (false, false, false) => format!(
                "  {place}, plays {}",
                here.iter()
                    .map(|(_, clip)| clip.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        let line = describe::marker_line_with(placed, &extra);
        lines.push(line);
    }
    if as_json {
        println!("{}", json!({"ok": true, "markers": entries}));
    } else if lines.is_empty() {
        println!("no markers");
    } else {
        lines.iter().for_each(|line| println!("{line}"));
    }
}

/// Prints what `dukcut words` found: lines of words, or where each phrase
/// of `find` is said.
fn print_words(as_json: bool, said: &[Spoken], unheard: &[words::Unheard], find: &[String]) {
    let who = |word: &Spoken| match word.via.is_empty() {
        true => word.clip.clone(),
        false => format!("{}/{}", word.via.join("/"), word.clip),
    };
    let word_json = |word: &Spoken| {
        let mut value = json!({"text": word.text, "start": word.start, "end": word.end, "clip": word.clip,
            "track": word.track, "asset": word.asset, "source_start": word.source_start, "source_end": word.source_end});
        if !word.via.is_empty() {
            value["via"] = json!(word.via);
        }
        if let Some(p) = word.probability {
            value["probability"] = json!(p);
        }
        if word.estimated {
            value["estimated"] = json!(true);
        }
        if word.partial {
            value["partial"] = json!(true);
        }
        value
    };
    let unheard_json: Vec<Value> = unheard
        .iter()
        .map(|entry| json!({"clip": entry.clip, "via": entry.via, "reason": entry.reason, "words": entry.words}))
        .collect();
    if !find.is_empty() {
        let mut matches = Vec::new();
        for phrase in find {
            for found in words::find(said, phrase) {
                let first = &said[found.start];
                let last = &said[found.end - 1];
                let mut clips: Vec<String> = said[found.clone()].iter().map(who).collect();
                clips.dedup();
                // The pauses around it, to cut it with the silence after it.
                let before = found.start.checked_sub(1).map(|i| said[i].end);
                let after = said.get(found.end).map(|word| word.start);
                let text: Vec<&str> = said[found.clone()]
                    .iter()
                    .map(|w| w.text.as_str())
                    .collect();
                matches.push((
                    first.start,
                    last.end,
                    phrase,
                    clips,
                    text.join(" "),
                    before,
                    after,
                    found,
                ));
            }
        }
        matches.sort_by(|a, b| a.0.total_cmp(&b.0));
        if as_json {
            let matches: Vec<Value> = matches
                .iter()
                .map(|(start, end, phrase, clips, text, before, after, found)| {
                    json!({"phrase": phrase, "start": start, "end": end, "clips": clips, "text": text,
                        "previous_end": before, "next_start": after,
                        "words": said[found.clone()].iter().map(word_json).collect::<Vec<_>>()})
                })
                .collect();
            println!("{}", json!({"ok": true, "matches": matches}));
        } else {
            for (start, end, _, clips, text, ..) in &matches {
                println!("{start:>9.3}-{end:.3}  {}  {text}", clips.join(","));
            }
            match matches.len() {
                0 => println!("not found"),
                1 => println!("1 match"),
                count => println!("{count} matches"),
            }
        }
        return;
    }
    let lines = words::lines(said, 1.0);
    if as_json {
        let lines: Vec<Value> = lines
            .iter()
            .map(|line| {
                let text: Vec<&str> = said[line.words.clone()].iter().map(|w| w.text.as_str()).collect();
                json!({"start": line.start, "end": line.end, "clip": who(&said[line.words.start]), "text": text.join(" ")})
            })
            .collect();
        let all: Vec<Value> = said.iter().map(word_json).collect();
        println!(
            "{}",
            json!({"ok": true, "words": all, "lines": lines, "unheard": unheard_json})
        );
        return;
    }
    for line in &lines {
        let words = &said[line.words.clone()];
        let text: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
        let note = match words.iter().any(|w| w.estimated) {
            true => "  (times estimated)",
            false => "",
        };
        println!(
            "{:>9.3}  {}  {}{note}",
            line.start,
            who(&words[0]),
            text.join(" ")
        );
    }
    if said.is_empty() {
        println!("no words");
    }
    for entry in unheard {
        let clip = match entry.via.is_empty() {
            true => entry.clip.clone(),
            false => format!("{}/{}", entry.via.join("/"), entry.clip),
        };
        match entry.reason {
            "frozen" => println!("  unheard  {clip}  a freeze frame says nothing"),
            "reversed" => println!(
                "  unheard  {clip}  played backwards: {} words not heard",
                entry.words
            ),
            reason => println!(
                "  unheard  {clip}  {reason}: {} words not heard",
                entry.words
            ),
        }
    }
}

/// Applies edit operations to the project at `path`: all of them, or none
/// if any fails or leaves the project invalid.
fn apply_ops(
    cli: &Cli,
    path: &Path,
    ops: &[Op],
    dry_run: bool,
    preview: Option<&Path>,
    notes: &[String],
) -> Result<ExitCode> {
    let invalid = Ok(ExitCode::from(INVALID));
    let before_text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let before = match Project::parse(&before_text) {
        Ok(project) => project,
        Err(error) => {
            report(
                &[Issue::new("invalid_json", "", error.to_string())],
                cli.json,
            );
            return invalid;
        }
    };
    let mut after = before.clone();
    let mut notes = notes.to_vec();
    let context = Media::new(path);
    for (index, op) in ops.iter().enumerate() {
        if let Err(error) = edit::apply_in(&mut after, op, &mut notes, &context) {
            let issue = Issue {
                hint: error.hint,
                ..Issue::new("edit_failed", format!("/{index}"), error.message)
            };
            report(&[issue], cli.json);
            return invalid;
        }
    }
    let timeline = match dukcut_engine::resolve(&after, path) {
        Ok(timeline) => timeline,
        Err(issues) => {
            report(&issues, cli.json);
            return invalid;
        }
    };
    let changes = diff::diff(&before, &after);
    let saved = !dry_run && !changes.is_empty();
    if saved {
        let after_text = after.to_json();
        std::fs::write(path, &after_text)
            .with_context(|| format!("cannot write {}", path.display()))?;
        history::record(path, &before_text, &after_text).context("cannot record undo history")?;
    }
    let pictured = match preview {
        Some(output) => compare_at(&before, path, &timeline, output)?,
        None => false,
    };
    if cli.json {
        println!(
            "{}",
            json!({"ok": true, "saved": saved, "changes": changes, "preview": pictured.then_some(preview), "summary": summary_json(&timeline), "notes": notes})
        );
    } else {
        // A long batch (subtitles, for instance) is summarized past its first lines.
        changes.iter().take(20).for_each(|line| println!("{line}"));
        if changes.len() > 20 {
            println!("... and {} more changes", changes.len() - 20);
        }
        if changes.is_empty() {
            println!("no change");
        }
        notes.iter().for_each(|note| println!("note  {note}"));
        if let Some(output) = preview {
            match pictured {
                true => println!(
                    "preview  {}  (top: before, bottom: after)",
                    output.display()
                ),
                false => println!("preview  nothing to show: no frame changed"),
            }
        }
        println!(
            "{}  {}",
            if dry_run { "would be" } else { "ok" },
            summary(&timeline)
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// The media of the project at `path`, for the edits that need it: the
/// rhythm of a file, found once and kept in `.dukcut/beats`, and whether
/// a changed project still holds together.
struct Media {
    project: PathBuf,
    /// Rhythms found during this run, by the asset's path.
    found: std::cell::RefCell<std::collections::HashMap<String, Rhythm>>,
}

impl Media {
    fn new(project: &Path) -> Self {
        Media {
            project: project.to_path_buf(),
            found: Default::default(),
        }
    }

    /// The rhythm of the file at `path` (as an asset writes it), and
    /// whether it was kept from before.
    fn rhythm_of(&self, path: &str) -> Result<(Rhythm, bool)> {
        if let Some(found) = self.found.borrow().get(path) {
            return Ok((found.clone(), true));
        }
        let file = self.project.parent().unwrap_or(Path::new("")).join(path);
        let (found, cached) = analyze::rhythm_cached(&file, &analyze::rhythm_folder(&self.project))
            .with_context(|| format!("cannot find the beats of {}", file.display()))?;
        self.found
            .borrow_mut()
            .insert(path.to_string(), found.clone());
        Ok((found, cached))
    }
}

impl edit::Context for Media {
    fn rhythm(&self, path: &str) -> Result<Rhythm, String> {
        self.rhythm_of(path)
            .map(|(found, _)| found)
            .map_err(|error| format!("{error:#}"))
    }

    fn problems(&self, project: &Project) -> Vec<Issue> {
        dukcut_engine::resolve(project, &self.project)
            .err()
            .unwrap_or_default()
    }
}

/// `dukcut beats`.
fn beats_command(
    cli: &Cli,
    path: &Path,
    id: &str,
    range: Option<&str>,
    what: Pick,
    every: u32,
) -> Result<ExitCode> {
    let invalid = Ok(ExitCode::from(INVALID));
    // Validated first, so the clip's asset is known to be readable.
    if load(path, cli.json).is_none() {
        return invalid;
    }
    let project = dukcut_engine::read(path).map_err(|issues| {
        anyhow::anyhow!(
            "{}",
            issues
                .iter()
                .map(|i| i.message.clone())
                .collect::<Vec<_>>()
                .join("; ")
        )
    })?;
    let Some((scope, clip)) = beats::find_clip(&project, id) else {
        let known: Vec<&str> = project.clips().map(|(_, c)| c.id.as_str()).collect();
        let issue = Issue {
            hint: Some(format!("clips: {}", known.join(", "))),
            ..Issue::new(
                "invalid_argument",
                "",
                format!("--clip {id}: no clip named {id:?}"),
            )
        };
        report(&[issue], cli.json);
        return invalid;
    };
    let Some(asset) = clip
        .asset
        .as_ref()
        .and_then(|a| project.assets.get(a).map(|x| (a, x)))
    else {
        let issue = Issue {
            hint: Some("name the clip that plays the music".into()),
            ..Issue::new(
                "invalid_argument",
                "",
                format!("--clip {id}: the clip plays no media file"),
            )
        };
        report(&[issue], cli.json);
        return invalid;
    };
    let within = match range {
        Some(text) => match marker::range(text, &marker::place(&project, scope)) {
            Ok(range) => Some(range),
            Err(error) => {
                report(&[argument_issue("--range", text, error)], cli.json);
                return invalid;
            }
        },
        None => None,
    };
    anyhow::ensure!(every >= 1, "--every must be 1 or more");
    let media = Media::new(path);
    let (rhythm, cached) = media.rhythm_of(&asset.1.path)?;
    let inside = |placed: &beats::Placed| {
        within.is_none_or(|(from, to)| placed.time >= from - 1e-9 && placed.time < to)
    };
    let picked: Vec<beats::Placed> = beats::place(clip, &rhythm, what, every)
        .into_iter()
        .filter(inside)
        .collect();
    let accents: Vec<beats::Placed> = beats::place(clip, &rhythm, Pick::Accents, 1)
        .into_iter()
        .filter(inside)
        .collect();
    let onsets: Vec<beats::Placed> = beats::place(clip, &rhythm, Pick::Onsets, 1)
        .into_iter()
        .filter(inside)
        .collect();
    // The pace on the timeline, when the clip plays at one fixed speed.
    let speed = clip.speed.fixed().map(f64::abs);
    let timeline_tempo = rhythm
        .tempo
        .zip(speed)
        .map(|(bpm, speed)| (bpm * speed * 100.0).round() / 100.0);
    let missing = beats::missing(&rhythm, what);
    let on = match scope {
        Some(composition) => format!("composition {composition}"),
        None => "project".to_string(),
    };
    if cli.json {
        println!(
            "{}",
            json!({"ok": true, "clip": id, "asset": asset.0, "path": asset.1.path, "timeline": on,
                "cached": cached, "tempo": rhythm.tempo, "timeline_tempo": timeline_tempo,
                "confidence": rhythm.confidence, "tempo_range": rhythm.tempo_range, "meter": rhythm.meter,
                "what": what.name(), "beats": picked, "onsets": onsets, "missing": missing})
        );
        return Ok(ExitCode::SUCCESS);
    }
    let mut head = format!("{id}  {}  tempo {}", asset.1.path, tempo_text(&rhythm));
    if let (Some(at), Some(speed)) = (timeline_tempo, speed)
        && speed != 1.0
    {
        head.push_str(&format!(", {at:.1} BPM on the timeline at speed {speed}"));
    }
    if let Some(meter) = rhythm.meter {
        head.push_str(&format!(", {meter} beats a bar"));
    }
    if scope.is_some() {
        head.push_str(&format!(", in the seconds of {on}"));
    }
    if cached {
        head.push_str(" (kept from before)");
    }
    println!("{head}");
    if let Some(why) = &missing {
        println!("no {}: {why}", what.name());
    } else if picked.is_empty() {
        println!("no {} where the clip plays", what.name());
    } else if what == Pick::Beats && rhythm.meter.is_some() && every == 1 {
        // A line per bar.
        let mut line = String::new();
        let mut bar = None;
        for placed in &picked {
            if placed.bar != bar {
                if !line.is_empty() {
                    println!("{line}");
                }
                line = format!("bar {:<4}", placed.bar.unwrap_or(0));
                // A bar cut into: its first beats are not played.
                for _ in 1..placed.position.unwrap_or(1) {
                    line.push_str("        -");
                }
                bar = placed.bar;
            }
            line.push_str(&format!(" {:>8.3}", placed.time));
        }
        println!("{line}");
    } else {
        for row in picked.chunks(8) {
            let label = format!("{} {}", what.prefix(), row[0].number);
            let times: Vec<String> = row.iter().map(|p| format!("{:>8.3}", p.time)).collect();
            println!("{label:<10}{}", times.join(" "));
        }
    }
    if what != Pick::Accents && !accents.is_empty() {
        let times: Vec<f64> = accents.iter().map(|p| p.time).collect();
        println!("accents   {}", time_list(&times, true));
    }
    let count = match what {
        Pick::Onsets => String::new(),
        _ => format!(", {} onsets (--what onsets)", onsets.len()),
    };
    println!("{} {}{count}", picked.len(), what.name());
    Ok(ExitCode::SUCCESS)
}

fn read_json(path: &Path) -> Result<Value> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("{} is not valid JSON", path.display()))
}

/// Makes one project per set of values from the template at `path`: all of
/// them, or none if any is invalid.
fn fill_template(
    cli: &Cli,
    path: &Path,
    vars: Option<&Path>,
    set: &[String],
    output: Option<&str>,
    list: bool,
) -> Result<ExitCode> {
    let invalid = Ok(ExitCode::from(INVALID));
    let fail = |code: &'static str, problems: Vec<String>| {
        let issues: Vec<Issue> = problems
            .into_iter()
            .map(|problem| Issue::new(code, "", problem))
            .collect();
        report(&issues, cli.json);
    };
    let source = read_json(path)?;
    if list {
        let variables = match template::variables(&source) {
            Ok(variables) => variables,
            Err(problem) => {
                fail("invalid_template", vec![problem]);
                return invalid;
            }
        };
        if cli.json {
            let variables: Vec<Value> = variables
                .iter()
                .map(|v| json!({"name": v.name, "description": v.description, "default": v.default, "required": v.default.is_none()}))
                .collect();
            println!("{}", json!({"ok": true, "variables": variables}));
        } else if variables.is_empty() {
            println!("the template declares no variables");
        } else {
            for variable in variables {
                let default = match &variable.default {
                    Some(default) => format!("default {default}"),
                    None => "required".into(),
                };
                let description = variable.description.unwrap_or_default();
                println!("{:<16}{default:<20}{description}", variable.name);
            }
        }
        return Ok(ExitCode::SUCCESS);
    }

    let mut sets: Vec<Map<String, Value>> = match vars.map(read_json).transpose()? {
        None => vec![Map::new()],
        Some(Value::Object(values)) => vec![values],
        Some(Value::Array(rows)) if rows.iter().all(Value::is_object) && !rows.is_empty() => rows
            .into_iter()
            .filter_map(|row| row.as_object().cloned())
            .collect(),
        Some(_) => anyhow::bail!("--vars must hold a JSON object, or a list of objects"),
    };
    for pair in set {
        let (name, value) = pair
            .split_once('=')
            .with_context(|| format!("--set expects NAME=VALUE, got {pair:?}"))?;
        let value = serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.into()));
        for values in &mut sets {
            values.insert(name.to_owned(), value.clone());
        }
    }
    anyhow::ensure!(
        sets.len() == 1 || output.is_some(),
        "making several projects needs --output with a placeholder, e.g. -o 'out-{{{{index}}}}.json'"
    );

    // Everything is checked before anything is written.
    let mut made: Vec<(Option<PathBuf>, String, Timeline)> = Vec::new();
    for (index, values) in sets.iter().enumerate() {
        let which = match sets.len() {
            1 => String::new(),
            _ => format!("set {}: ", index + 1),
        };
        let filled = match template::expand(&source, values) {
            Ok(filled) => filled,
            Err(problems) => {
                fail(
                    "template_failed",
                    problems
                        .into_iter()
                        .map(|p| format!("{which}{p}"))
                        .collect(),
                );
                return invalid;
            }
        };
        let target = match output {
            Some(pattern) => {
                let mut scope = values.clone();
                scope.insert("index".into(), json!(index + 1));
                match template::expand_text(pattern, &scope) {
                    Ok(target) => Some(PathBuf::from(target)),
                    Err(problems) => {
                        fail(
                            "template_failed",
                            problems
                                .into_iter()
                                .map(|p| format!("{which}--output{p}"))
                                .collect(),
                        );
                        return invalid;
                    }
                }
            }
            None => None,
        };
        if let Some(repeated) = target
            .as_ref()
            .filter(|t| made.iter().any(|(m, ..)| m.as_ref() == Some(*t)))
        {
            anyhow::bail!(
                "two sets of values would be saved to {}; put a placeholder such as {{{{index}}}} in --output",
                repeated.display()
            );
        }
        let project = match Project::parse(&filled.to_string()) {
            Ok(project) => project,
            Err(error) => {
                fail("invalid_project", vec![format!("{which}{error}")]);
                return invalid;
            }
        };
        // Asset paths are relative to where the project will live.
        let home = target.as_deref().unwrap_or(path);
        match dukcut_engine::resolve(&project, home) {
            Ok(timeline) => made.push((target, project.to_json(), timeline)),
            Err(mut issues) => {
                issues
                    .iter_mut()
                    .for_each(|issue| issue.message = format!("{which}{}", issue.message));
                report(&issues, cli.json);
                return invalid;
            }
        }
    }

    let mut projects = Vec::new();
    for (target, text, timeline) in &made {
        match target {
            Some(target) => {
                if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent)
                        .with_context(|| format!("cannot create {}", parent.display()))?;
                }
                std::fs::write(target, text)
                    .with_context(|| format!("cannot write {}", target.display()))?;
                if !cli.json {
                    println!("ok  {}  {}", target.display(), summary(timeline));
                }
                projects.push(json!({"path": target, "summary": summary_json(timeline)}));
            }
            None if cli.json => {
                projects.push(json!({"project": serde_json::from_str::<Value>(text)?, "summary": summary_json(timeline)}))
            }
            None => println!("{text}"),
        }
    }
    if cli.json {
        println!("{}", json!({"ok": true, "projects": projects}));
    }
    Ok(ExitCode::SUCCESS)
}

fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// The words `said` of a subtitle that starts at `start` (timeline
/// seconds) and lasts `duration`, as a text clip's `words`: in seconds
/// from the clip's start, each ending by the time the next starts.
fn caption_words(
    timed: &[(String, f64, f64, bool)],
    said: &[usize],
    start: f64,
    duration: f64,
) -> Vec<Value> {
    let mut words: Vec<(String, f64, f64)> = Vec::new();
    for &index in said {
        let (text, from, to, _) = &timed[index];
        let from = round((from - start).max(0.0));
        let to = round(to - start).max(from);
        if from >= duration {
            continue;
        }
        if let Some(last) = words.last_mut() {
            // Overlapping times (as recognizers sometimes give) are cut
            // where the next word starts.
            last.2 = last.2.min(from).max(last.1);
            if from < last.2 {
                continue;
            }
        }
        words.push((text.trim().to_string(), from, to));
    }
    words
        .into_iter()
        .map(|(text, start, end)| json!({"text": text, "start": start, "end": end}))
        .collect()
}

/// The `karaoke` of a caption in `style`, `None` for plain.
fn karaoke(style: CaptionStyle, active: Option<dukcut_core::project::Color>) -> Option<Value> {
    let mut karaoke = match style {
        CaptionStyle::Plain => return None,
        CaptionStyle::Karaoke => json!({}),
        CaptionStyle::Pop => json!({"entrance": "pop", "active_scale": 1.1}),
        CaptionStyle::Pill => json!({"active_color": "#ffffff", "active_background": "#7c3aed"}),
    };
    if let Some(color) = active {
        karaoke["active_color"] = json!(String::from(color));
    }
    Some(karaoke)
}

/// The output frame on screen at `seconds`, kept inside the timeline.
fn frame_at(timeline: &Timeline, seconds: f64) -> i64 {
    Time::from_secs_f64(seconds)
        .frame_index(timeline.fps)
        .clamp(0, timeline.frames - 1)
}

fn frames(timeline: &Timeline, (start, end): (f64, f64)) -> Range<i64> {
    let frame = |seconds| {
        Time::from_secs_f64(seconds)
            .round_to_frame(timeline.fps)
            .min(timeline.frames)
    };
    frame(start)..frame(end)
}

/// Reads edit operations: one JSON object or an array of them, or `-` for stdin.
fn parse_ops(text: &str) -> Result<Vec<Op>, String> {
    let mut input = String::new();
    let text = match text {
        "-" => {
            std::io::stdin()
                .read_to_string(&mut input)
                .map_err(|error| error.to_string())?;
            input.as_str()
        }
        text => text,
    };
    let value: Value = serde_json::from_str(text)
        .map_err(|error| format!("operations are not valid JSON: {error}"))?;
    let list = match value {
        Value::Array(list) => list,
        single => vec![single],
    };
    list.into_iter()
        .enumerate()
        .map(|(index, op)| {
            serde_json::from_value(op).map_err(|error| format!("operation {index}: {error}"))
        })
        .collect()
}

/// Writes a before/after picture of what differs between a project and its
/// edited timeline. Returns whether there was anything to show.
fn compare_at(
    before: &Project,
    before_path: &Path,
    after: &Timeline,
    output: &Path,
) -> Result<bool> {
    // A project that was invalid before the edit has no "before" to show.
    let Ok(before) = dukcut_engine::resolve(before, before_path) else {
        return Ok(false);
    };
    match stills::compare(&before, after, 4, 480)? {
        Some(image) => image.save_png(output).map(|()| true),
        None => Ok(false),
    }
}

/// Prints a project's problems.
fn report(issues: &[Issue], as_json: bool) {
    if as_json {
        println!("{}", json!({"ok": false, "issues": issues}));
    } else {
        for Issue {
            code,
            path,
            message,
            hint,
        } in issues
        {
            let location = if path.is_empty() {
                String::new()
            } else {
                format!("{path}  ")
            };
            println!("error  {code}  {location}{message}");
            if let Some(hint) = hint {
                println!("       fix: {hint}");
            }
        }
    }
}

/// Loads a project, printing its problems when it has any.
fn load(project: &Path, as_json: bool) -> Option<Timeline> {
    dukcut_engine::load(project)
        .map_err(|issues| report(&issues, as_json))
        .ok()
}

fn summary(timeline: &Timeline) -> String {
    format!(
        "{} tracks, {} clips, {}, {} frames, {}x{} @ {} fps",
        timeline.tracks.len(),
        timeline.clip_count(),
        timeline.duration(),
        timeline.frames,
        timeline.width,
        timeline.height,
        timeline.fps
    )
}

fn summary_json(timeline: &Timeline) -> Value {
    json!({
        "tracks": timeline.tracks.len(),
        "clips": timeline.clip_count(),
        "duration": timeline.duration(),
        "frames": timeline.frames,
        "width": timeline.width,
        "height": timeline.height,
        "fps": timeline.fps,
    })
}
