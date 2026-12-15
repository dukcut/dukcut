// What each command prints with `--json`. `dukcut schema --answers` prints
// the authoritative version, keyed by command as `Answers` is.

import type { BeatPick, Issue, Project, Rhythm, Summary } from "./types.js";

export interface TextSize {
  id: string;
  width: number;
  height: number;
}

export interface MeasureResult {
  ok: true;
  texts: TextSize[];
}

/** Every answer, by the command (and flag) that gives it, as `dukcut schema --answers` lists them. */
export interface Answers {
  init: InitResult;
  probe: ProbeResult;
  analyze: AnalyzeResult;
  sync: SyncResult;
  fetch: FetchResult;
  relink: RelinkResult;
  transcribe: TranscribeResult;
  correct: CorrectResult;
  "correct --unsure": UnsureResult;
  "correct --speaker": SpeakersResult;
  "transcripts merge": MergeResult;
  validate: ValidateResult;
  describe: DescribeResult;
  capabilities: CapabilitiesResult;
  context: ContextResult;
  beats: BeatsResult;
  markers: MarkersResult;
  track: TrackResult;
  reframe: ReframeResult;
  "markers --chapters": ChaptersResult;
  words: WordsResult;
  "words --find": FindResult;
  edit: EditResult;
  subtitles: EditResult;
  "subtitles --export": SubtitlesExportResult;
  "subtitles --check": CueCheckResult;
  undo: HistoryResult;
  redo: HistoryResult;
  diff: DiffResult;
  frame: FrameResult;
  sheet: SheetResult;
  options: OptionsResult;
  choose: EditResult;
  "choose --record-only": { ok: true; recorded: true };
  check: CheckResult;
  render: RenderResult;
  cycles: CyclesResult;
  composite: CompositeResult;
  watch: WatchEvent;
  presets: PresetsResult;
  encoders: EncodersResult;
  measure: MeasureResult;
  fonts: FontsResult;
  bench: BenchResult;
  template: TemplateResult;
  "template --list": TemplateListResult;
  "templates find": TemplatesFindResult;
  "templates show": TemplateShowResult;
  "templates use": TemplatesUseResult;
  "templates add": TemplateAddResult;
  update: UpdateResult;
  "skills install": SkillsResult;
  "skills update": SkillsResult;
  "skills status": SkillsResult;
  /** What any command answers when the project, an argument or the edit is at fault (exit status 2). */
  invalid: InvalidAnswer;
  /** What any command answers when anything else goes wrong (exit status 1). */
  error: ErrorAnswer;
  /** With `--json --progress`: the lines a command prints, by their `event`. */
  events: Events;
}

/** Every line of `--json --progress`, by its `event`. Each has `t`, seconds since the command started. */
export interface Events {
  started: StartedEvent;
  plan: PlanEvent;
  stage: StageEvent;
  progress: ProgressEvent;
  note: NoteEvent;
  done: DoneEvent;
  failed: FailedEvent;
  cancelled: CancelledEvent;
}

/** Any line of `--json --progress`. */
export type Event = Events[keyof Events];

/** The first line: the command has begun. */
export interface StartedEvent {
  event: "started";
  t: number;
  command: string;
}

/** What a render will do, once worked out. */
export interface PlanEvent {
  event: "plan";
  t: number;
  /** Frames of the output, and of them those to encode, taken from the cache and copied from a source. */
  frames: number;
  encode_frames: number;
  cached_frames: number;
  copied_frames: number;
  /** Pieces to encode and pieces already in the cache; both 0 in one pass. */
  pieces: number;
  cached_pieces: number;
  workers: number;
  one_pass: boolean;
  sound: "none" | "cached" | "encode" | string;
}

/** What the command is doing now; for a render `preparing`, `pieces`, `encoding`, `sound` or `assembling`. */
export interface StageEvent {
  event: "stage";
  t: number;
  stage: string;
}

/** How far it is: at most four a second while it moves, at least one a second while it runs. */
export interface ProgressEvent {
  event: "progress";
  t: number;
  stage: string;
  /** Units done of `total` (frames, or seconds of sound); null for work that is not counted. */
  done: number | null;
  total: number | null;
  unit: string | null;
  /** Never goes back; 1 when all is done. */
  fraction: number | null;
  /** Units of work per second, from those that took work, and the seconds the rest should take. */
  rate: number | null;
  eta: number | null;
}

/** Something worth knowing now, such as which encoder was chosen. */
export interface NoteEvent {
  event: "note";
  t: number;
  message: string;
}

/** The last line of a success: the command's usual answer, with `event` and `t`. */
export interface DoneEvent {
  event: "done";
  t: number;
  ok?: true;
}

/** The last line of a failure, with the exit status and, when the input is at fault, the issues. */
export interface FailedEvent {
  event: "failed";
  t: number;
  ok: false;
  exit: number;
  error: string;
  issues: Issue[];
}

/** The last line when SIGINT or SIGTERM stopped it (exit status 130 or 143); finished pieces stay in the cache. */
export interface CancelledEvent {
  event: "cancelled";
  t: number;
  ok: false;
  exit: number;
  signal: string;
  stage: string;
  done: number | null;
}

export interface InvalidAnswer {
  ok: false;
  issues: Issue[];
}

export interface ErrorAnswer {
  ok: false;
  error: string;
}

/** `dukcut presets`: where a video can go, what each preset sets and the limits of its platform. */
export interface PresetsResult {
  ok: true;
  presets: Preset[];
}

export interface Preset {
  /** What `--for` takes. */
  name: string;
  description: string;
  /** Video codec. */
  codec: string;
  /** File extensions the platform takes the codec in. */
  extensions: string[];
  /** Constant quality of the encoder, lower is better. */
  crf: number;
  /** Bit rate of the AAC sound, in bits per second. */
  audio_bitrate: number;
  /** Integrated loudness the mix is brought to when the project sets none, in LUFS. */
  loudness: number;
  /** Width and height of the picture the platform shows, as a ratio; null when it shows any. */
  aspect: [number, number] | null;
  /** Longest video it takes, in seconds. */
  max_duration: number | null;
  /** Highest frame rate it plays. */
  max_fps: number | null;
  /** Largest picture it keeps, `[width, height]` in either orientation. */
  max_size: [number, number] | null;
}

/** What `watch` prints, one per line, as each thing happens. With `--progress` (`onProgress`), each render's `plan`, `stage`, `progress` and `note` lines come between them and every line has `t`, seconds since the watch started. */
export type WatchEvent =
  | {
      event: "watching";
      project: string;
      output: string;
      /** The fraction of the project's size it renders at. */
      scale: number;
      /** How many files it watches: the project and those it uses. */
      files: number;
      t?: number;
    }
  | {
      /** A render finished, and its file is in place. */
      event: "rendered";
      output: string;
      width: number;
      height: number;
      frames: number;
      encoded_frames: number;
      cached_frames: number;
      /** Seconds of video made. */
      duration: number;
      /** `[start, end]` in seconds of what looks or sounds different from the render before; null on the first render, or when nothing does. */
      changed: [number, number] | null;
      /** With `changed: true`: the file that holds the changed stretch, with a second around it. */
      changed_output: string | null;
      /** Seconds it took, as `elapsed` of a render's answer. */
      elapsed: number;
      t?: number;
    }
  | {
      /** The project cannot be rendered as it is; the last video is kept. */
      event: "invalid";
      issues: Issue[];
      t?: number;
    }
  | {
      /** A render failed for another reason; the last video is kept and the watch goes on (no `exit`, unlike the `failed` that ends a command). */
      event: "failed";
      error: string;
      t?: number;
    };

export interface CompositeResult {
  ok: true;
  output: string;
  width: number;
  height: number;
  frames: number;
  view: string;
}

export interface CyclesResult {
  ok: true;
  output: string;
  frames: number;
  reused: number;
  devices: string[];
  view: string;
  denoise: boolean;
}

export interface RenderResult {
  ok: true;
  output: string;
  /** Seconds of video made. */
  duration: number;
  frames: number;
  encoded_frames: number;
  copied_frames: number;
  cached_frames: number;
  /** Scene layers restored inside changed pieces. */
  scene_cache_hits: number;
  /** Seconds it took. */
  elapsed: number;
  /** The FFmpeg encoder of the video, e.g. `libx264` or `h264_nvenc`; null for a file of sound alone. */
  encoder: string | null;
  /** With `encoder`: which encoder was used and why, e.g. that no hardware one opened and software was used instead. */
  encoder_note: string | null;
}

/** `dukcut encoders`: every codec's software encoder, then every hardware encoder dukcut knows. */
export interface EncodersResult {
  ok: true;
  encoders: EncoderInfo[];
}

export interface EncoderInfo {
  /** The codec it writes: h264, hevc, prores, vp9, av1 or gif. */
  codec: string;
  /** `software`, or the hardware family `encoder` names: videotoolbox, nvenc or qsv. */
  kind: string;
  /** FFmpeg's name for it, e.g. `libx264` or `h264_nvenc`. */
  encoder: string;
  /** Whether a render can use it here. */
  available: boolean;
  /** Why not, when it is not available. */
  reason: string | null;
}

export interface FontsResult {
  ok: true;
  /** Without a query: every face, the project's first, then the installed ones. With one: empty. */
  fonts: FontFace[];
  /** With a query: how it was found. */
  query?: FontQuery;
}

export interface FontQuery {
  query: string;
  /** The face drawn; null when no family has that name and the default font is drawn. */
  found: FontFace | null;
  /** What was asked and the face lacks, such as `weight 600 (Semi Bold)` or `italic`; empty when exact. */
  missing: string[];
  /** When nothing is found: the closest family names. */
  similar: string[];
}

export interface FontFace {
  family: string;
  /** Weight and slope in words, such as `Semi Bold Italic`. */
  style: string;
  /** 100 (thin) to 900 (black); 400 is regular, 700 bold. */
  weight: number;
  italic: boolean;
  /** Condensed, Expanded and so on; null when normal. */
  stretch: string | null;
  post_script_name: string;
  path: string;
  /** Its place in a font collection (`.ttc`); 0 in other files. */
  index: number;
  /** A variable font: only its default instance is drawn. */
  variable: boolean;
  /** One of the project's fonts rather than an installed one. */
  project: boolean;
}

export interface BenchResult {
  ok: true;
  /** The project measured; null for the standard one. */
  project: string | null;
  width: number;
  height: number;
  /** A whole number, or an exact fraction such as `"30000/1001"`. */
  fps: number | string;
  /** The video codec it was encoded with. */
  codec: string;
  /** The FFmpeg encoder that wrote it, e.g. `libx264` or `h264_nvenc`. */
  encoder: string;
  /** With `encoder`: which encoder was used and why. */
  encoder_note: string | null;
  frames: number;
  encoded_frames: number;
  /** Frames copied from their source without encoding them again. */
  copied_frames: number;
  /** Seconds of video made. */
  duration: number;
  /** Seconds the render took. */
  elapsed: number;
  frames_per_second: number;
  /** Seconds of video made per second. */
  realtime: number;
  /** Pieces encoded at once; 0 when the output was written in one pass (anything but H.264, HEVC or SVT-AV1 in MP4 or MOV), or nothing needed encoding. */
  workers: number;
  /** This machine's cores. */
  cores: number;
  /** Seconds it took to make the standard project's footage and sound; null for a project of yours. */
  generated: number | null;
  /** Seconds spent in each stage, added up over the workers. */
  stages: BenchStages;
  /** The clips drawn, the one that took longest first. */
  clips: BenchClip[];
  /** Filling the canvas with the background where no clip covers it first; null when no frame showed it. */
  background: BenchBackground | null;
}

/** Where a render's time went, in seconds added up over its workers. */
export interface BenchStages {
  /** Working out what to copy from the sources and what to encode. */
  prepare: number;
  /** Opening, seeking and decoding sources. */
  decode: number;
  /** Drawing the frames, apart from decoding their sources. */
  compose: number;
  /** Encoding the pictures. */
  encode: number;
  /** Mixing, measuring and encoding the sound. */
  audio: number;
  /** Putting the file together from the pieces and what was copied. */
  assemble: number;
}

/** How long drawing one clip took. */
export interface BenchClip {
  id: string;
  track: string;
  /** Frames it was drawn on; a transition's count for both its clips. */
  frames: number;
  /** Seconds drawing it took, decoding its source included and the background under it not; a transition's are shared between its two clips. */
  seconds: number;
  /** Its part of the time spent decoding and drawing, from 0 to 1. */
  share: number;
}

/** How long filling the canvas with the background took. */
export interface BenchBackground {
  /** Frames it was drawn on. */
  frames: number;
  /** Seconds drawing it took, a gradient's included. */
  seconds: number;
  /** Its part of the time spent decoding and drawing, from 0 to 1. */
  share: number;
}

export interface EditResult {
  /** SHA-256 of the saved project, unchanged for a dry run. */
  revision: string;
  /** This key had already been applied. */
  replayed: boolean;
  ok: true;
  /** Written to the file: not a dry run, and something changed. */
  saved: boolean;
  /** One line per change. */
  changes: string[];
  /** The before/after picture, when one was asked for and a frame changed. */
  preview: string | null;
  /** Omitted if a replay acknowledges an edit but the current project cannot resolve. */
  summary?: Summary;
  issues?: Issue[];
  receipt?: string;
  /** Whether choose finished updating both the record and the page. */
  recorded?: boolean;
  /** Things worth knowing about the result, such as word times that were guessed. */
  notes: string[];
}

export interface SubtitlesExportResult {
  ok: true;
  output: string;
  /** Picked by the file's extension: `json` is a cue file to translate. */
  format: "srt" | "vtt" | "json";
  /** Subtitles written. */
  cues: number;
  /** Where the last one ends, in seconds of the file. */
  end: number;
  /** The language of the cues, when known: the track's `language`, or the transcripts'. */
  language?: string;
  /** Things worth knowing about the result, such as captions cut short at the end of the timeline. */
  notes: string[];
}

/** What a video stream's numbers mean, as dukcut reads them. Names are FFmpeg's. */
export interface VideoColor {
  /** Y'CbCr matrix (`bt709`, `smpte170m`, `bt2020nc`, ...), or `gbr` for RGB pictures. */
  matrix: string;
  range: "limited" | "full";
  primaries: string;
  /** `bt709`, `smpte170m`, `smpte2084` (PQ), `arib-std-b67` (HLG), ... */
  transfer: string;
  bit_depth: number;
  /** HDR, which is tone mapped to SDR when rendered. */
  hdr: "pq" | "hlg" | null;
  /** Which of `matrix`, `range`, `primaries` and `transfer` the file does not say and dukcut assumed. */
  assumed: ("matrix" | "range" | "primaries" | "transfer")[];
}

export interface ProbeResult {
  duration: number;
  /** A single image rather than moving video. */
  still: boolean;
  video: {
    codec: string;
    width: number;
    height: number;
    /** A whole number, or an exact fraction such as `"30000/1001"`. */
    fps: number | string;
    pixel_format: string;
    color: VideoColor;
    /** Degrees clockwise the stored pictures are turned to be shown upright, as the file's display matrix asks; `width` and `height` are those shown. */
    rotation: 0 | 90 | 180 | 270;
    /** Whether the pictures are also mirrored left to right, before the rotation. */
    mirrored: boolean;
    /** The file asks for a turn other than quarter turns and mirrors, which is not applied: drawn as stored. */
    rotation_ignored: boolean;
    /** Frames come at irregular times (screen recordings, phones); `fps` is their average. Each frame is shown from its own time, repeated or dropped to fit the output's rate. Animated GIF, PNG and WebP are timed frame by frame by design and are not reported. */
    variable_frame_rate: boolean;
    /** The pictures have transparency (an alpha channel), which is kept: clear parts show the tracks beneath. */
    alpha: boolean;
    /** The file has transparency this build cannot decode (VP8/VP9 alpha without libvpx): drawn opaque. */
    alpha_undecodable: boolean;
  } | null;
  /** The main audio stream: the one a clip plays unless its `audio.stream` names another. */
  audio: AudioStreamInfo | null;
  /** Every audio stream, in the file's order, when it has more than one. */
  audio_streams?: AudioStreamInfo[];
  /** A numbered image sequence (a path with `%04d`): its first file's number and how many files. `duration` is `frames` at `video.fps`. */
  sequence?: { first: number; frames: number };
  /** In the file's order; empty when it has none. */
  chapters: { start: number; end: number; title: string }[];
  /** The container's tags by name, those FFmpeg writes of its own (`encoder`, an MP4's brands) included. */
  tags: Record<string, string>;
}

export interface TranscribeResult {
  ok: true;
  output: string;
  language: string | null;
  origin: string | null;
  segments: number;
  words: number;
  /** Words whose times were guessed from their segment's (from subtitles, for one). */
  estimated_words: number;
  /** Where the last word ends, in seconds of the media file. */
  end: number;
}

export interface CorrectResult {
  ok: true;
  /** The transcript read. */
  file: string;
  /** Where the corrected transcript is written, or would be. */
  output: string;
  /** Written: not a dry run, and something was replaced (or `output` given). */
  saved: boolean;
  /** Replacements made, by every rule. */
  replacements: number;
  /** Each rule, in order, with how many times it replaced; 0 when FROM is not said. */
  rules: { from: string; to: string; count: number }[];
  /** Every replacement, in the order made. */
  changes: Correction[];
  notes: string[];
}

/** One replacement made in a transcript. */
export interface Correction {
  /** The rule that made it: its index in `rules`. */
  rule: number;
  /** Seconds in the media file, from the first old word's start to the last one's end. */
  start: number;
  end: number;
  /** The old words, and the new ones as written (empty when removed). */
  from: string;
  to: string;
}

export interface UnsureResult {
  ok: true;
  file: string;
  /** The probability the words listed are under. */
  below: number;
  /** Words the transcript gives a probability for; 0 when it gives none. */
  rated: number;
  words: UnsureWord[];
}

/** A word recognition was unsure of, with up to three words said before and after it. */
export interface UnsureWord {
  text: string;
  /** Seconds in the media file. */
  start: number;
  end: number;
  probability: number;
  before: string;
  after: string;
}

/** `correct` with `speaker`, `rename`, `name` or `byChannel`. */
export interface SpeakersResult {
  ok: true;
  file: string;
  output: string;
  /** Written: not a dry run, and something changed (or `output` given). */
  saved: boolean;
  /** Words given a speaker, and of those, words that had another before. */
  labelled: number;
  relabelled: number;
  /** Segments renamed. */
  renamed: number;
  /** Segments afterwards: a segment never holds two speakers. */
  segments: number;
  /** Every speaker afterwards, by id: their name, words, and words whose speaker is a guess. */
  speakers: Record<string, { name?: string; words: number; unsure: number }>;
  /** Stretches whose speaker is a guess. */
  unsure: { start: number; end: number; speaker: string; text: string }[];
  notes: string[];
}

/** `transcripts merge`. */
export interface MergeResult {
  ok: true;
  output: string;
  saved: boolean;
  segments: number;
  /** Words of each speaker, by id. */
  words: Record<string, number>;
  /** Words dropped because the other microphone heard them too: `kept` says whose they are. */
  bleed: { start: number; end: number; text: string; kept: string; dropped: string }[];
  /** Words that would start before 0 with their offset, left out. */
  before_start: number;
  notes: string[];
}

/** Something wrong with a cue file, or with it as a translation of another. */
export interface CueFinding {
  /** Errors: `cue_missing`, `cue_unknown`, `cue_duplicate`, `cue_empty`, `cue_times`. Warnings: `cue_retimed`, `cue_speaker`, `cue_too_fast`, `cue_too_long`, `cue_digits`. */
  code: string;
  severity: "error" | "warning";
  id?: number;
  message: string;
  hint: string;
}

/** `subtitles` with `check`: a cue file without errors, and its warnings. */
export interface CueCheckResult {
  ok: true;
  file: string;
  against?: string;
  cues: number;
  errors: number;
  warnings: number;
  findings: CueFinding[];
}

/** A cue file, as `exportSubtitles` writes one to `.json`, to translate: keep every `id`, `start`, `end` and `speaker`, rewrite `text`. */
export interface CueFile {
  language?: string;
  cues: { id: number; start: number; end: number; speaker?: string; text: string }[];
}

export interface ValidateResult {
  ok: true;
  summary: Summary;
}

export interface CapabilitiesResult {
  ok: true;
  version: string;
  features: string[];
  commands: string[];
  options: Record<string, string[]>;
  ops: string[];
}

export interface ContextClip {
  track: string;
  id: string;
  kind: string;
  source: string | null;
  start: number;
  in: number;
  duration: number;
}

export interface ContextResult {
  ok: true;
  revision: string;
  width: number;
  height: number;
  fps: number | string;
  /** Timeline seconds, or null when the project cannot resolve. */
  duration: number | null;
  tracks: number;
  clip_count: number;
  clips: ContextClip[];
  problems: Issue[];
  decisions: string[];
  truncated: boolean;
}

export interface DescribeResult {
  /** SHA-256 of the project file used for the description. */
  revision: string;
  ok: true;
  text: string;
}

/** A word said on the timeline. */
export interface SpokenWord {
  text: string;
  /** Timeline seconds. */
  start: number;
  end: number;
  /** The clip that plays the asset, and the track it is on. */
  clip: string;
  track: string;
  /** The clips playing the compositions it is inside, outermost first. */
  via?: string[];
  asset: string;
  /** Seconds in the asset. */
  source_start: number;
  source_end: number;
  probability?: number;
  estimated?: true;
  /** An edit cut into the word. */
  partial?: true;
  /** Who says it, by the id the transcript gives them. */
  speaker?: string;
}

export interface WordsResult {
  ok: true;
  words: SpokenWord[];
  /** The words grouped for reading, each line led by its clip (`outer/inner` inside a composition). */
  lines: { start: number; end: number; clip: string; text: string; speaker?: string }[];
  /** Clips with a transcript that are not heard: muted, frozen, played backwards, or of an asset without sound. */
  unheard: { clip: string; via: string[]; reason: "muted" | "frozen" | "reversed" | "no sound"; words: number }[];
  /** With `dialogue`: the words by turn, each with its speaker's id and name when the transcript says who speaks. */
  turns?: { speaker?: string; name?: string; start: number; end: number; text: string }[];
}

export interface WordMatch {
  phrase: string;
  start: number;
  end: number;
  clips: string[];
  text: string;
  /** Where the word before it ends and the one after it starts, to cut the pause along with it. */
  previous_end: number | null;
  next_start: number | null;
  /** What `--cut` takes out for it, `[start, end]`: the words and the shorter pause around them, less `--pad`; null when the pad leaves nothing. */
  cut: [number, number] | null;
  words: SpokenWord[];
}

/** A `cut_ranges` edit operation, ready for `dukcut edit`. */
export interface CutRangesOp {
  op: "cut_ranges";
  /** `[start, end]` in timeline seconds from before the edit, in order, none overlapping. */
  ranges: [number, number][];
}

/** What `dukcut words --find` (or `--fillers`) answers. */
export interface FindResult {
  ok: true;
  matches: WordMatch[];
  /** With `--cut`: the edit that removes the matches. */
  op: CutRangesOp | null;
  /** With `--cut`: seconds the edit takes out of the timeline. */
  removed: number | null;
  /** Words with guessed times, cuts `--pad` left nothing of, transcripts without a list of fillers. */
  notes: string[];
}

/** A marker as `dukcut markers` lists it. */
export interface MarkerInfo {
  id: string;
  /** Timeline seconds where it begins and ends (the same for a moment); null when it is not on the timeline. */
  start: number | null;
  end: number | null;
  /** Whether it marks a stretch rather than a moment. */
  span: boolean;
  /** The frame on screen at `start`. */
  frame: number | null;
  /** For a stretch, the frames `--range @id` covers, end excluded. */
  frames: [number, number] | null;
  note: string | null;
  /** The title of the chapter it starts in the rendered file. */
  chapter: string | null;
  /** The clip it is attached to, and its `at` in seconds of that clip's source. */
  clip: string | null;
  source: number | null;
  /** The composition it belongs to, when it is not the project's own, and the clips it is seen through. */
  composition: string | null;
  via: string[];
  /** On the timeline and not past its end. */
  visible: boolean;
  /** Why it is not on the timeline, such as `trimmed away from clip c2`. */
  hidden: string | null;
  past_end: boolean;
  /** The clips playing at `frame`, top track first. */
  playing: { track: string; clip: string }[];
}

export interface MarkersResult {
  ok: true;
  markers: MarkerInfo[];
}

/** A chapter a render writes into the file. */
export interface ChapterInfo {
  /** Seconds from the start of the render. */
  start: number;
  end: number;
  /** Its frames in the render, end excluded. */
  frames: [number, number];
  title: string;
  /** The marker it starts at; null for the opening chapter added at 0. */
  marker: string | null;
  /** `start` as a video description writes it: `M:SS`, or `H:MM:SS` from an hour on. */
  timestamp: string;
}

export interface ChaptersResult {
  ok: true;
  chapters: ChapterInfo[];
}

export interface AnalyzeResult {
  duration: number;
  silences: { start: number; end: number }[];
  /** Times of shot changes: the first frame after a cut, the middle of a gradual change. */
  scenes: number[];
  /** Those of `scenes` that are gradual changes (dissolves, fades). */
  gradual_scenes: number[];
  loudness: number | null;
  /** Null without sound, or with `noBeats`. */
  rhythm: Rhythm | null;
}

/** `dukcut fetch`: the assets with a `url` downloaded into the project's media folder. */
export interface FetchResult {
  ok: true;
  /** The project file was changed. */
  saved: boolean;
  /** Where downloads go. */
  folder: string;
  assets: FetchedAsset[];
  /** The changes to the project, as `dukcut diff` lists them. */
  changes: string[];
}

/** What `dukcut fetch` did with one asset. */
export interface FetchedAsset {
  id: string;
  /** Its address, without the credentials it may hold. */
  url: string;
  /** `downloaded`, `present`, `unchanged`, `updated` or `would_download`. */
  status: string;
  /** Its file, as the asset's `path` writes it. */
  path?: string;
  /** Bytes downloaded. */
  bytes?: number;
  /** The SHA-256 of what was downloaded, to pin as the asset's `sha256`. */
  sha256?: string;
}

/** `dukcut relink`: the files of a project that moved, found and linked again. */
export interface RelinkResult {
  ok: true;
  /** The project file was changed. */
  saved: boolean;
  files: RelinkedFile[];
  /** Files named by an absolute path outside the project's folder. */
  outside: string[];
  /** How many files were looked at. */
  searched: number;
  /** The search stopped at `maxFiles` or `depth` before seeing everything. */
  truncated: boolean;
  /** The changes to the project, as `dukcut diff` lists them. */
  changes: string[];
}

/** One file `dukcut relink` looked for. */
export interface RelinkedFile {
  /** `asset`, `transcript` or `font`. */
  kind: string;
  /** The asset's id; for a font, its place in `fonts`. */
  id: string;
  /** Where the project names it (a JSON pointer). */
  pointer: string;
  /** The path the project had. */
  was: string;
  /** `linked`, `would_link`, `remembered`, `name_only`, `ambiguous` or `not_found`. */
  status: string;
  /** `fingerprint`, `name` or `given`. */
  by?: string;
  /** The new path, as the project writes it. */
  path?: string;
  /** The files of the same name found, for `name_only` and `ambiguous`. */
  candidates?: string[];
}

/** `dukcut sync`: when each file after the first starts against the first, by their sound. */
export interface SyncResult {
  ok: true;
  /** The first file: the others are measured against it. */
  reference: string;
  /** Every other file, in the order given. */
  files: SyncedFile[];
  /** Seconds it took. */
  seconds: number;
}

/** How one file lines up with the reference. */
export interface SyncedFile {
  path: string;
  /** Seconds into the reference at which this file begins; negative when it began earlier. The best guess even without a match. */
  offset: number;
  /** 0 to 1: how far the best match stands above the next best. */
  confidence: number;
  /** `confidence` is 0.4 or more: the two share their sound. */
  matched: boolean;
  /** How much faster this file's clock runs, in millionths; null where the two share less than 20 seconds. */
  drift_ppm: number | null;
  /** Seconds of sound the two share. */
  overlap: number;
  /** Seconds of this file's sound. */
  duration: number;
}

/** A beat or onset where a clip plays it. */
export interface PlacedBeat {
  /** Seconds on the clip's timeline. */
  time: number;
  /** Seconds of the media file. */
  source: number;
  /** Its number in the file, from 1 (the bar's number for bars). */
  number: number;
  strength: number;
  bar?: number;
  position?: number;
  accent?: boolean;
}

/** What `dukcut beats` answers. */
export interface BeatsResult {
  ok: true;
  clip: string;
  asset: string;
  path: string;
  /** `project`, or `composition ID` when the clip is inside one: whose seconds `time` is in. */
  timeline: string;
  /** Whether the analysis was kept in `.dukcut/beats` from before. */
  cached: boolean;
  tempo: number | null;
  /** The tempo as heard on the timeline, at the clip's fixed speed. */
  timeline_tempo: number | null;
  confidence: number;
  tempo_range: [number, number] | null;
  meter: number | null;
  what: BeatPick;
  beats: PlacedBeat[];
  onsets: PlacedBeat[];
  /** Why there is nothing of `what` in the file at all, such as no bars told apart. */
  missing: string | null;
}

/** Where a followed point is on one frame. */
export interface TrackSample {
  frame: number;
  /** Timeline seconds. */
  time: number;
  /** On the canvas, in `position` units. */
  position: [number, number];
  /** In the footage's pixels from its top left. */
  source: [number, number];
  /** How alike the patch is to the one at `at`: 1 the same, 0 nothing alike. */
  confidence: number;
}

/** Where a track stopped before the end of its stretch. */
export interface TrackLost {
  frame: number;
  time: number;
  /** `forward` (after `at`) or `backward` (before it). */
  direction: string;
  reason: string;
}

/** What `dukcut track` answers. */
export interface TrackResult {
  ok: true;
  clip: string;
  at: number;
  point: [number, number];
  /** How many frames it was followed on. */
  frames: number;
  /** The track as the `follow` edit writes it: few keys, in timeline seconds. */
  keys: { time: number; position: [number, number] }[];
  /** Every frame, with `all`. */
  samples?: TrackSample[];
  lost: TrackLost[];
  /** Whether the analysis was kept in `.dukcut/analysis` from before. */
  cached: boolean;
}

/** One shot of a reframe: what the frame does over it. */
export interface ReframeShot {
  clip: string;
  /** Timeline seconds. */
  start: number;
  end: number;
  behaviour: "locked" | "pan" | "cut" | "centred";
  /** How sure the estimate of the subject is, 0 to 1. */
  confidence: number;
  /** Look at this shot: confidence under 0.35, or the subject outside the frame on more than a tenth of its frames. */
  low: boolean;
  /** The share of its frames whose subject is inside the frame kept. */
  inside: number;
  /** The middle of the frame kept, as fractions of the picture it is cut from. */
  path: { time: number; at: [number, number] }[];
  pans: number;
  cuts: number;
  /** Two subjects far apart were seen. */
  two: boolean;
}

/** What `dukcut reframe` answers. */
export interface ReframeResult {
  ok: true;
  variant?: string;
  shots: ReframeShot[];
  /** The notes the `reframe` edit gives for this plan. */
  notes: string[];
  /** Clips the edit makes `fit: cover`. */
  covered?: string[];
  /** The contact sheet written, with `sheet`. */
  sheet?: string;
  cached: boolean;
  /** Seconds the plan took. */
  seconds: number;
}

export interface HistoryResult {
  ok: true;
  /** Whether there was a step to undo or redo. */
  moved: boolean;
  changes: string[];
}

export interface DiffResult {
  ok: true;
  changes: string[];
  /** The before/after picture, when one was asked for and a frame changed. */
  image: string | null;
}

export interface FrameResult {
  ok: true;
  output: string;
  /** Seconds where the frame starts. */
  time: number;
  frame: number;
  width: number;
  height: number;
}

export interface SheetResult {
  ok: true;
  output: string;
  columns: number;
  /** The label of each frame, in order. */
  cells: string[];
  width: number;
  height: number;
}

export interface OptionsResult {
  ok: true;
  /** The directory of the round. */
  output: string;
  /** The page that shows the options side by side. */
  page: string;
  /** One picture with every option, labelled. */
  sheet: string;
  /** `options.json`: what each option is, and later which was chosen. */
  record: string;
  options: OptionResult[];
}

/** One option of `options`. */
export interface OptionResult {
  /** Its letter: `a`, `b`, `c`… */
  id: string;
  label: string;
  /** Its picture: the frame asked for, or the middle of the stretch. */
  image: string;
  /** Its clip, with `range`. */
  video?: string;
}

export interface Finding {
  code: string;
  start: number;
  end: number;
  message: string;
  hint: string;
  /** `warning`: probably a mistake. `info`: often intended, worth knowing. */
  level: "warning" | "info";
  /** The clip it is about: its id, or `outer/inner` inside a composition. */
  clip?: string;
  /** The track of that clip, or the track it is about. */
  track?: string;
}

export interface CheckResult {
  ok: true;
  findings: Finding[];
  /** How loud the render is, to a tenth; null with `noAudio` or without sound. */
  audio: {
    /** Integrated LUFS; null when too short or quiet to measure. */
    loudness: number | null;
    peak_db: number;
    /** Integrated LUFS before normalization, when there is a target. */
    before_normalization: number | null;
  } | null;
  /** Findings left out because the project's `check.ignore` names them. */
  ignored: number;
}

export interface TemplateResult {
  ok: true;
  /** Each project made: saved to `path` with an output, otherwise given whole as `project`. */
  projects: { path?: string; project?: Project; summary: Summary }[];
}

export interface TemplateListResult {
  ok: true;
  variables: {
    name: string;
    description: string | null;
    /** Any JSON value; null when the variable must be given. */
    default: unknown;
    required: boolean;
  }[];
}

export type TemplateKind = "project" | "block";

export interface TemplateProvides {
  compositions?: string[];
  styles?: string[];
  tracks?: string[];
  variants?: string[];
}

export interface TemplateVar {
  name: string;
  description?: string;
  /** Any JSON value; null when the variable must be given. */
  default: unknown;
  required: boolean;
}

export interface TemplateMatch {
  id: string;
  name: string;
  kind: TemplateKind;
  summary: string;
  tags?: string[];
  aspect?: string[];
  duration?: number;
  provides?: TemplateProvides;
  pairs_with?: string[];
  variables?: TemplateVar[];
  author?: string;
  score: number;
}

export interface TemplateDetail {
  id: string;
  name: string;
  kind: TemplateKind;
  summary: string;
  description?: string;
  tags?: string[];
  aspect?: string[];
  duration?: number;
  provides?: TemplateProvides;
  pairs_with?: string[];
  variables?: TemplateVar[];
  author?: string;
  path: string;
  readme?: string;
}

export interface MergeReport {
  compositions?: string[];
  styles?: string[];
  tracks?: string[];
  clips?: string[];
  assets?: string[];
  variants?: string[];
  markers?: string[];
  fonts?: string[];
}

export interface TemplatesFindResult {
  ok: true;
  registry: string;
  query?: string;
  total: number;
  templates: TemplateMatch[];
}

export interface TemplateShowResult {
  ok: true;
  registry: string;
  template: TemplateDetail;
  raw?: unknown;
}

export interface TemplatesUseResult {
  ok: true;
  registry: string;
  templates: string[];
  projects: { path?: string; project?: Project; summary: Summary }[];
}

export interface TemplateAddResult {
  ok: true;
  registry: string;
  template: string;
  saved: boolean;
  added: MergeReport;
  changes: string[];
  summary: Summary;
}

export interface UpdateResult {
  ok: true;
  /** The dukcut that was replaced, or left as it was. */
  path: string;
  /** The version before the update. */
  previous: string;
  /** The version now there; the same as `previous` when it already was. */
  version: string;
}

export interface InitResult {
  ok: true;
  /** The project's directory. */
  path: string;
  /** The video added, in `videos/` under `path`, when one was. */
  video?: string;
  /** Each file of the layout. */
  files: {
    path: string;
    /** `created` when it was written, `kept` when something was already there, left as it is. */
    status: "created" | "kept";
  }[];
  /** What to tell the coding agent next. */
  prompt: string;
}

export interface SkillsResult {
  ok: true;
  /** The dukcut whose skill this is. */
  version: string;
  /** Each copy of the skill installed, updated or found. */
  skills: {
    /** The skill's directory. */
    path: string;
    /** Current state, action taken or proposed change for a dry run. */
    status: "installed" | "current" | "linked" | "missing" | "outdated" | "modified" | "blocked" | "would_install" | "would_update";
  }[];
}

/** An audio stream of a probed file. */
export interface AudioStreamInfo {
  codec: string;
  sample_rate: number;
  channels: number;
  /** Its number among the file's audio streams, from 1: what `audio.stream` names it by. */
  stream: number;
  /** The channel layout the file names, as FFmpeg names it (`stereo`, `5.1`, `5.1(side)`, `7.1`); `null` when it names none, as field recorders write a microphone on each channel. */
  layout: string | null;
  /** What each channel is, in order, as FFmpeg names them (`FL`, `FR`, `FC`, `LFE`, `BL`, `BR`, `SL`, `SR`); absent when the file names no layout. */
  channel_names?: string[];
}
