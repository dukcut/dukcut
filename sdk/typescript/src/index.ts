// Builds dukcut projects in code and runs the `dukcut` command on them.
//
// The builder does the arithmetic a template cannot: laying clips end to
// end, looping over data. Everything else is the command itself, asked for
// JSON, so this file stays a thin layer over it.

import { execFile, spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { writeFile } from "node:fs/promises";

import type { Answers, CapabilitiesResult, ContextResult, CompositeResult, CyclesResult, Event, AnalyzeResult, FetchResult, RelinkResult, CueCheckResult, MergeResult, SpeakersResult, SyncResult, BeatsResult, BenchResult, CheckResult, CorrectResult, CutRangesOp, DescribeResult, DiffResult, EditResult, FindResult, Finding, FrameResult, InitResult, OptionsResult, HistoryResult, ChapterInfo, ChaptersResult, MarkerInfo, MarkersResult, Preset, PresetsResult, ProbeResult, RenderResult, EncoderInfo, EncodersResult, FontFace, FontQuery, FontsResult, SheetResult, SkillsResult, SubtitlesExportResult, TemplateAddResult, TemplateKind, TemplateListResult, TemplateResult, TemplateShowResult, TemplatesFindResult, TemplatesUseResult, ReframeResult, TrackResult, TranscribeResult, UnsureResult, UpdateResult, ValidateResult, WatchEvent, WordMatch, WordsResult } from "./results.js";
import type { Asset, At, BeatPick, CheckSettings, Clip, Color, Composition, Duck, Issue, Marker, Metadata, Op, Output, Placement, Project, Scene, Shape, Summary, TextStyle, Visualizer, Text, Track, TrackAudio, TrackKind, Variant } from "./types.js";

export * as web from "./web.js";
export { preview, type PreviewOptions } from "./preview.js";
export * as motion from "./motion.js";
export * as ui from "./ui.js";
export type * from "./results.js";
export type * from "./types.js";

/** When a clip plays. Without `start` it follows the last clip on its track. */
export interface Timing {
  start?: number;
  duration: number;
}

export class TrackBuilder {
  private readonly track: Track;
  /** Makes up an id no clip of the project has yet. */
  private readonly freshId: () => string;
  /** Where the next clip goes when a gap was asked for. */
  private cursor: number | undefined;

  constructor(track: Track, freshId: () => string) {
    this.track = track;
    this.freshId = freshId;
  }

  /** Where the last clip on the track ends, in seconds. */
  get end(): number {
    return this.track.clips.reduce((end, clip) => Math.max(end, clip.start + clip.duration), 0);
  }

  /** Adds a clip as written, except that `start` defaults to the end of the track and `id` to `c1`, `c2`, …. */
  clip(clip: Omit<Clip, "start"> & { start?: number }): this {
    // Sums of decimal durations drift (0.1 + 0.2); the format keeps microseconds.
    const start = Math.round((clip.start ?? this.cursor ?? this.end) * 1e6) / 1e6;
    this.cursor = undefined;
    this.track.clips.push({ ...clip, id: clip.id ?? this.freshId(), start });
    return this;
  }

  /** Plays part of an asset. */
  media(asset: string, options: Timing & Placement & Pick<Clip, "in" | "speed" | "pitch" | "frames" | "crop" | "fit" | "radius" | "gain_db" | "mute" | "loop" | "audio" | "chroma_key" | "luma_key" | "matte">): this {
    return this.clip({ asset, ...options });
  }

  /** Text: `content`, or `""` with `words` to show the words themselves (a caption whose `words` carry times). */
  text(content: string, options: Timing & Placement & Pick<Clip, "matte"> & Omit<Text, "content">): this {
    const { id, start, duration, scale, position, anchor, opacity, rotation, plane, shake, motion_blur, mask, matte, shadow, grade, effects, fade_in, fade_out, transition, blend, note, ...style } = options;
    const text = content === "" && style.words?.length ? style : { content, ...style };
    return this.clip(defined({ id, start, duration, scale, position, anchor, opacity, rotation, plane, shake, motion_blur, mask, matte, shadow, grade, effects, fade_in, fade_out, transition, blend, note, text }));
  }

  scene(scene: Scene, options: Timing & Placement & Pick<Clip, "matte">): this {
    return this.clip({ scene, ...options });
  }

  shape(shape: Shape, options: Timing & Placement & Pick<Clip, "matte">): this {
    return this.clip({ shape, ...options });
  }

  /** Bars, a waveform or a level that follow the sound: the mix, or `source` one track or clip. */
  visualizer(visualizer: Visualizer, options: Timing & Placement & Pick<Clip, "matte">): this {
    return this.clip({ visualizer, ...options });
  }

  /** Plays a composition as one unit; `params` sets the words it shows. */
  composition(composition: string, options: Timing & Placement & Pick<Clip, "params" | "in" | "crop" | "fit" | "radius" | "gain_db" | "mute" | "audio" | "chroma_key" | "luma_key" | "matte">): this {
    return this.clip({ composition, ...options });
  }

  /** An adjustment clip: its `scale`, `position`, `anchor`, `rotation`, `shake`, `grade` and `effects` change what the tracks beneath it show, inside its `mask`, mixed by its `opacity` and fades; `motion_blur` blurs the motion it gives them. */
  adjustment(options: Timing & Pick<Placement, "id" | "scale" | "position" | "anchor" | "rotation" | "shake" | "motion_blur" | "opacity" | "mask" | "grade" | "effects" | "fade_in" | "fade_out" | "transition" | "note">): this {
    return this.clip({ adjustment: {}, ...options });
  }

  /** Leaves `seconds` empty before the next clip added without a `start`. */
  gap(seconds: number): this {
    this.cursor = (this.cursor ?? this.end) + seconds;
    return this;
  }

  /** Writes a note on the track. Changes nothing rendered. */
  note(text: string): this {
    this.track.note = text;
    return this;
  }

  /**
   * Marks a moment of the last clip added, `at` seconds of its source (the
   * seconds of its `in`): the marker follows that moment when the clip is
   * moved, trimmed or split.
   */
  mark(id: string, at: number, options: { duration?: number; note?: string; chapter?: string } = {}): this {
    const clip = this.track.clips[this.track.clips.length - 1];
    if (!clip) throw new Error(`mark ${id}: the track has no clip yet`);
    (clip.markers ??= []).push(marker(id, at, options));
    return this;
  }
}

function marker(id: string, at: number, options: { duration?: number; note?: string; chapter?: string }): Marker {
  return defined({ id, at, duration: options.duration || undefined, note: options.note, chapter: options.chapter });
}

/** Drops keys whose value is `undefined`, which JSON would otherwise carry as noise. */
function defined<T extends object>(value: T): T {
  return Object.fromEntries(Object.entries(value).filter(([, v]) => v !== undefined)) as T;
}

export class CompositionBuilder {
  private readonly composition: Composition;
  private readonly trackIn: (id: string, kind: TrackKind, options?: { audio?: TrackAudio; language?: string }) => TrackBuilder;

  constructor(
    composition: Composition,
    trackIn: (id: string, kind: TrackKind, options?: { audio?: TrackAudio; language?: string }) => TrackBuilder,
  ) {
    this.composition = composition;
    this.trackIn = trackIn;
  }

  /** Adds a track above the composition's existing ones, or returns the one with this id. Ids are unique across the project. `audio` processes its summed sound. */
  track(id: string, kind: TrackKind = "video", options: { audio?: TrackAudio; language?: string } = {}): TrackBuilder {
    return this.trackIn(id, kind, options);
  }

  /** Marks a moment (or with `duration`, a stretch) of the composition's own timeline. */
  marker(id: string, at: number, options: { duration?: number; note?: string; chapter?: string } = {}): this {
    (this.composition.markers ??= []).push(marker(id, at, options));
    return this;
  }

  /** Writes a note on the composition. Changes nothing rendered. */
  note(text: string): this {
    this.composition.note = text;
    return this;
  }
}

export class ProjectBuilder {
  readonly project: Project;

  constructor(output: Output) {
    this.project = { version: 1, output, assets: {}, tracks: [] };
  }

  /** Registers a media file (or URL asset). `path` and `transcript` are relative to where the project is saved. */
  asset(id: string, path: string, options?: Omit<Asset, "path">): this;
  asset(id: string, asset: Asset): this;
  asset(id: string, pathOrAsset: string | Asset, options: Omit<Asset, "path"> = {}): this {
    this.project.assets[id] = typeof pathOrAsset === "string" ? defined({ path: pathOrAsset, ...options }) : defined({ ...pathOrAsset });
    return this;
  }

  /**
   * Adds a track above the existing ones, or returns the one with this id.
   * `duck` lowers it while other tracks play; `audio` processes its summed
   * sound (filters, EQ, gate, compressor).
   */
  track(id: string, kind: TrackKind = "video", options: { duck?: Duck; audio?: TrackAudio; language?: string } = {}): TrackBuilder {
    const builder = this.trackIn(this.project.tracks, id, kind, options);
    const track = this.project.tracks.find((existing) => existing.id === id);
    if (track && options.duck) track.duck = options.duck;
    return builder;
  }

  /**
   * Adds a composition, a reusable block with tracks of its own, or returns
   * the one with this id. `params` declares the words that each clip playing
   * it can set, with their defaults; text inside shows one with `${name}`.
   */
  composition(id: string, params?: Record<string, string>): CompositionBuilder {
    const compositions = (this.project.compositions ??= {});
    const composition = (compositions[id] ??= { tracks: [] });
    if (params) composition.params = { ...composition.params, ...params };
    return new CompositionBuilder(composition, (track, kind, options) => this.trackIn(composition.tracks, track, kind, options));
  }

  /** Defines (or replaces) a reusable text style under `id`, used by text clips with `style: id`. */
  style(id: string, style: TextStyle): this {
    (this.project.styles ??= {})[id] = style;
    return this;
  }

  /** Adds font folders or files (relative to the project file) to search for fonts named by family. */
  fonts(...paths: string[]): this {
    (this.project.fonts ??= []).push(...paths);
    return this;
  }

  /** Sets container metadata tags written into the rendered file. */
  metadata(metadata: Metadata): this {
    this.project.metadata = { ...this.project.metadata, ...metadata };
    return this;
  }

  /** Sets how `dukcut check` treats the project (e.g. findings to ignore). */
  check(settings: CheckSettings): this {
    this.project.check = settings;
    return this;
  }

  /**
   * Marks a moment (or with `duration`, a stretch) of the timeline under
   * `id`, with a note: commands then take `@id` for its time, and it follows
   * cuts and ripple edits.
   */
  marker(id: string, at: number, options: { duration?: number; note?: string; chapter?: string } = {}): this {
    (this.project.markers ??= []).push(marker(id, at, options));
    return this;
  }

  /** Writes a note on the project, for whoever works on it next. Changes nothing rendered. */
  note(text: string): this {
    this.project.note = text;
    return this;
  }

  /** Adds (or replaces) the variant `name`: the project at another size, rendered with `variant: name`. */
  variant(name: string, variant: Variant): this {
    (this.project.variants ??= {})[name] = variant;
    return this;
  }

  private trackIn(tracks: Track[], id: string, kind: TrackKind, options: { audio?: TrackAudio; language?: string } = {}): TrackBuilder {
    let track = tracks.find((existing) => existing.id === id);
    if (!track) {
      track = { id, kind, clips: [] };
      tracks.push(track);
    }
    if (options.audio) track.audio = options.audio;
    if (options.language) track.language = options.language;
    return new TrackBuilder(track, () => {
      const all = [...this.project.tracks, ...Object.values(this.project.compositions ?? {}).flatMap((each) => each.tracks)];
      const taken = new Set(all.flatMap((each) => each.clips.map((clip) => clip.id)));
      for (let n = taken.size + 1; ; n++) {
        if (!taken.has(`c${n}`)) return `c${n}`;
      }
    });
  }

  toJSON(): Project {
    return this.project;
  }

  /** Writes the project file. */
  async save(path: string): Promise<string> {
    await writeFile(path, JSON.stringify(this.project, null, 2) + "\n");
    return path;
  }
}

/** Starts a project. */
export function project(output: Output): ProjectBuilder {
  return new ProjectBuilder(output);
}

/** The command refused the project or the edit, or could not run. */
export class DukcutError extends Error {
  /** What is wrong, when the input is at fault. */
  readonly issues: Issue[];
  /** Stopped by a signal (an `AbortSignal`, SIGINT or SIGTERM) rather than failed. */
  readonly cancelled: boolean;

  constructor(message: string, issues: Issue[] = [], cancelled = false) {
    super(message);
    this.name = "DukcutError";
    this.issues = issues;
    this.cancelled = cancelled;
  }
}

/** A stretch of the timeline for a command: `[start, end]`, each seconds or a marker reference such as `"@intro"`, or `"@id"` for a marker that spans a stretch. */
export type TimeRange = [At, At] | string;

function requireRevision<T extends { revision: string }>(result: T): T {
  if (typeof result.revision !== "string" || !/^[a-f0-9]{64}$/.test(result.revision)) {
    throw new DukcutError("The dukcut CLI returned no valid project revision. Update dukcut before making conditional edits.");
  }
  return result;
}

function variantFlag(variant: string | undefined): string[] {
  return variant === undefined ? [] : ["--variant", variant];
}

function rangeFlag(range: TimeRange | undefined): string[] {
  if (range === undefined) return [];
  return ["--range", Array.isArray(range) ? range.join(":") : range];
}

/** The flags of `render`, which `watch` takes too. */
function renderFlags(output: string | null, options: RenderOptions): (string | number)[] {
  return [
    ...(output !== null ? ["-o", output] : []),
    ...variantFlag(options.variant),
    ...(options.for ? ["--for", options.for] : []),
    ...rangeFlag(options.range),
    ...(options.codec ? ["--codec", options.codec] : []),
    ...(options.preset ? ["--preset", options.preset] : []),
    ...(options.crf !== undefined ? ["--crf", options.crf] : []),
    ...(options.keyint ? ["--keyint", options.keyint] : []),
    ...(options.profile ? ["--profile", options.profile] : []),
    ...(options.width ? ["--width", options.width] : []),
    ...(options.fps ? ["--fps", options.fps] : []),
    ...(options.reencode ? ["--reencode"] : []),
    ...(options.noCache ? ["--no-cache"] : []),
    ...(options.workers ? ["--workers", options.workers] : []),
    ...(options.encoder ? ["--encoder", options.encoder] : []),
    ...(options.scale !== undefined ? ["--scale", options.scale] : []),
    ...(options.preview ? ["--preview"] : []),
  ];
}

export interface FindOptions {
  /** Only words within this stretch. */
  range?: TimeRange;
  /** Only the words of one clip (or of the composition it plays). */
  clip?: string;
  /** Also find hesitation sounds (um, uh, eh, mm, ...) by the language of the transcript, however drawn out. */
  fillers?: boolean;
  /** Seconds of air a cut keeps next to the words that stay (default 0). */
  pad?: number;
  /** Only the words of these speakers (ids or names of the transcripts). */
  speaker?: string | string[];
}

function findFlags(phrases: string | string[], options: FindOptions): (string | number)[] {
  return [
    ...[phrases].flat().flatMap((phrase) => ["--find", phrase]),
    ...(options.fillers ? ["--fillers"] : []),
    ...(options.pad !== undefined ? ["--pad", options.pad] : []),
    ...rangeFlag(options.range),
    ...(options.clip ? ["--clip", options.clip] : []),
    ...speakerFlags(options.speaker),
  ];
}

function speakerFlags(speaker: string | string[] | undefined): string[] {
  return speaker === undefined ? [] : [speaker].flat().flatMap((id) => ["--speaker", id]);
}

export interface SpeakerOptions {
  /** Who says the words: all of them, or those within `range` (seconds of the media file) or found with `find`. */
  speaker?: string;
  range?: [number, number];
  find?: string | string[];
  /** `{ old: new }`: rename speakers. */
  rename?: Record<string, string>;
  /** `{ id: name }`: the names subtitles and dialogues show. */
  name?: Record<string, string>;
  /** `[left, right]`: each word goes to the speaker of the louder channel of the recording. */
  byChannel?: [string, string];
  /** With `byChannel`, the recording when `transcript` is the transcript file. */
  media?: string;
  /** With `byChannel`, dB one channel must be louder by for a sure answer (default 6). */
  margin?: number;
  dryRun?: boolean;
  output?: string;
}

/** One layer in an EXR recipe. Paths are relative to the recipe. */
export interface CompositeLayer {
  source: string;
  layer?: string;
  pass?: string;
  mode?: "over" | "add";
  opacity?: number;
  gain?: number;
  objects?: number[];
  ao?: number;
  light?: [number, number, number];
  focus?: number;
  radius?: number;
  shutter?: number;
}

/** Settings for the JSON file consumed by Dukcut.composite(). */
export interface CompositeRecipe {
  layers: CompositeLayer[];
  first?: number;
  last: number;
  fps: string | number;
  exposure?: number;
  bloom?: number;
  threshold?: number;
  flare?: number;
  aberration?: number;
  grain?: number;
  config?: string;
  view?: string;
  display?: string;
  lut?: string;
  lut_mix?: number;
}

export interface RenderOptions {
  /** The project's variant to render; see docs/variants.md. */
  variant?: string;
  /** Where the video goes: encoder settings, and a loudness target where the project sets none. `presets()` lists them. */
  for?: "youtube" | "shorts" | "tiktok" | "reels" | "x";
  /** `[start, end]` in seconds or marker references, or `"@id"` for a marker that spans a stretch. */
  range?: TimeRange;
  /** Video codec; by default the output's extension decides. */
  codec?: "h264" | "hevc" | "prores" | "vp9" | "av1" | "gif";
  /** `ultrafast` … `veryslow`, mapped onto each encoder's speed setting. */
  preset?: string;
  /** Quality on the codec's own scale, lower is better. */
  crf?: number;
  keyint?: number;
  /** ProRes only. A project with a transparent background is always written as 4444. */
  profile?: "proxy" | "lt" | "standard" | "hq" | "4444";
  /** GIF only: width in pixels. */
  width?: number;
  /** GIF only: frames per second. */
  fps?: number;
  reencode?: boolean;
  noCache?: boolean;
  workers?: number;
  /** Video encoder: `software` (the default), `auto` (the first hardware encoder that works here, else software), or a hardware family. Hardware is faster but not reproducible, and writes in one pass with no cache; `encoders()` lists what this machine has. */
  encoder?: Encoder;
  /** A preview: the same video at this fraction of its size (more than 0, at most 1), faster to make, into `<project>.preview.mp4` when `output` is null. `watch` takes 0.5 when it is left out. */
  scale?: number;
  /** A preview at half size (`--scale 0.5`). Cannot be combined with `scale`. */
  preview?: boolean;
  /** Produce lower-resolution drafts before the final render. */
  progressive?: boolean;
  /** Called with every line of progress (`started`, `plan`, `stage`, `progress`, `note`) as the render goes. */
  onProgress?: (event: Event) => void;
  /** Aborting it stops the render (SIGTERM): pieces already encoded stay in the cache, no output is left, and the promise rejects with a `DukcutError` whose `cancelled` is true. */
  signal?: AbortSignal;
}

export interface WatchOptions extends Omit<RenderOptions, "progressive"> {
  /** Also write each changed stretch, with a second around it, to `<output>.changed.mp4`. */
  changed?: boolean;
}

/** What `encoder` takes. */
export type Encoder = "software" | "auto" | "videotoolbox" | "nvenc" | "qsv";

export interface BenchOptions {
  /** `[start, end]` in seconds or marker references, or `"@id"` for a marker that spans a stretch. */
  range?: TimeRange;
  /** Video codec, `h264` by default; into an `.mp4`, or a `.mov` for ProRes, a `.webm` for VP9, a `.gif` for GIF. */
  codec?: "h264" | "hevc" | "prores" | "vp9" | "av1" | "gif";
  /** `ultrafast` … `veryslow`, mapped onto each encoder's speed setting. */
  preset?: string;
  /** Quality on the codec's own scale, lower is better. */
  crf?: number;
  reencode?: boolean;
  workers?: number;
  /** Video encoder: `software` (the default), `auto` (the first hardware encoder that works here, else software), or a hardware family. Hardware is faster but not reproducible, and writes in one pass with no cache; `encoders()` lists what this machine has. */
  encoder?: Encoder;
}

export interface TranscribeOptions {
  /** Convert this transcript instead of recognizing speech: whisper.cpp or OpenAI Whisper JSON, .srt or .vtt. */
  import?: string;
  /** Where to write it; `<media>.transcript.json` by default. */
  output?: string;
  language?: string;
  /** whisper.cpp model file; `$DUKCUT_WHISPER_MODEL` by default. Only for builds with the `whisper` feature. */
  model?: string;
  threads?: number;
  translate?: boolean;
  /** Words to expect, spelled as they should be written (proper names, brands, jargon): whisper's initial prompt. */
  prompt?: string;
}

export interface SubtitlesOptions {
  track?: string;
  /** The project's text style the captions use (`--use`): they carry only the look options given here. */
  use?: string;
  /** Letter height; 0.05 unless `use` names a style. */
  size?: number;
  y?: number;
  offset?: number;
  noBackground?: boolean;
  /** From a transcript: longest subtitle in characters (default 42), most words in one, and the pause in seconds that starts a new one (default 0.8). */
  maxChars?: number;
  maxWords?: number;
  pause?: number;
  /** From a transcript: give each subtitle its words with when they are said, styled by `style` (default `karaoke`). */
  words?: boolean;
  style?: "karaoke" | "pop" | "pill" | "plain";
  /** With `words`: color of the word being said. */
  activeColor?: Color;
  /** Font file of every caption, relative to the project file. */
  font?: string;
  /** Color of the letters. */
  color?: Color;
  /** Width of a contour around the letters, as a fraction of their height (`0.12` is thick), and its color. */
  outline?: number;
  outlineColor?: Color;
  /** Write the words in capitals. */
  upper?: boolean;
  /** `{ speaker: style }`: captions of a speaker use the project's text style. */
  useSpeaker?: Record<string, string>;
  /** Start each caption with its speaker's name in capitals. */
  names?: boolean;
  /** Language of the captions, kept on their track (a cue file's own by default). */
  language?: string;
  /** With a cue `file`: the cue file it translates; a translation missing or inventing cues is refused. */
  against?: string;
  dryRun?: boolean;
  preview?: string;
}

export interface SubtitlesExportOptions {
  /** Take the subtitles from the text clips of this track instead of the words on the timeline. */
  from?: string;
  /** Take them from this cue file, subtitle file or transcript instead. */
  file?: string;
  /** Only this stretch; the file's times then start at its start, as `render` with `range` does. */
  range?: TimeRange;
  /** From the words: longest subtitle in characters (default 42), most words in one, and the pause in seconds that starts a new one (default 0.8). */
  maxChars?: number;
  maxWords?: number;
  pause?: number;
  /** Write the words in capitals. */
  upper?: boolean;
}

export interface AnalyzeOptions {
  /** Audio below this level, in dB relative to full scale, is silence. */
  silenceDb?: number;
  /** Shortest silence to report, in seconds. */
  minSilence?: number;
  /** How different consecutive frames must be to count as a new shot (0–1). */
  sceneThreshold?: number;
  noSilence?: boolean;
  noScenes?: boolean;
  noLoudness?: boolean;
  /** Skip the tempo, beats and onsets. */
  noBeats?: boolean;
  /** List every beat and accent, not only the first ones. */
  all?: boolean;
}

export interface CheckOptions {
  range?: TimeRange;
  /** Check this variant; without it, every variant's definition is checked (`invalid_variant`). */
  variant?: string;
  /** Also check the limits of where the video goes (the `preset_*` codes). */
  for?: "youtube" | "shorts" | "tiktok" | "reels" | "x";
  /** Only these codes. */
  only?: string[];
  /** Not these codes. */
  skip?: string[];
  /** Skip looking at pictures (`black`, `low_contrast_text`), the slowest part. */
  noPictures?: boolean;
  /** Skip mixing the sound. */
  noAudio?: boolean;
  /** List every finding without summing up repeated ones on a track. */
  all?: boolean;
}

/** A JSON Schema `dukcut schema` can print. */
export type SchemaKind = "project" | "ops" | "transcript" | "answers";

/** Request a whole schema or one independently usable part of it. */
export type SchemaQuery = SchemaKind | { op: Op["op"] } | { command: keyof Answers } | { section: string };

/** A coding agent `dukcut skills install` knows where to install for. */
export type SkillAgent = "claude" | "codex" | "opencode" | "agents";

export interface SkillWriteOptions {
  cwd?: string;
  /** Replace a locally modified skill file. */
  force?: boolean;
  /** Report planned actions without writing. */
  dryRun?: boolean;
}

function skillFlags(options: SkillWriteOptions): string[] {
  return [...(options.force ? ["--force"] : []), ...(options.dryRun ? ["--dry-run"] : [])];
}

export interface DescribeOptions {
  at?: At;
  clip?: string;
  range?: TimeRange;
  variant?: string;
}

/** Options for `Dukcut.run`. */
export interface RunOptions {
  /** Working directory for the `dukcut` process. */
  cwd?: string;
  /** Text to write to the `dukcut` process's standard input before closing it. */
  stdin?: string;
}

type Answer = Record<string, any>;

/** What `watch` prints of its own, between the lines of its renders' progress. */
const WATCH_EVENTS = new Set(["watching", "rendered", "invalid", "failed"]);

/** The line that ends `--json --progress`: `done`, or `failed` or `cancelled` with the exit status (a `failed` of `watch` without one is a render that failed, and the watch goes on). */
function isLast(event: Answer): boolean {
  return event.event === "done" || ((event.event === "failed" || event.event === "cancelled") && "exit" in event);
}

/** The error of a command that did not end in `done`, from its last line. */
function lastError(last: Answer | undefined, stderr: string, code: number | null, signal?: AbortSignal): DukcutError {
  if (last?.event === "cancelled" || signal?.aborted) {
    return new DukcutError(`cancelled by ${last?.signal ?? "SIGTERM"}`, [], true);
  }
  const issues: Issue[] = last?.issues ?? [];
  const said = issues.map((issue) => issue.message).join("; ");
  return new DukcutError(said || last?.error || stderr.trim() || `dukcut exited with ${code}`, issues);
}

/** Runs the `dukcut` command. */
export class Dukcut {
  private readonly bin: string;

  /** `bin` defaults to `$DUKCUT_BIN`, then to `dukcut` on the PATH. */
  constructor(bin: string = process.env.DUKCUT_BIN ?? "dukcut") {
    this.bin = bin;
  }

  /** Runs any subcommand with `--json` and returns its answer. */
  run(args: (string | number)[], options: RunOptions = {}): Promise<Answer> {
    return new Promise((resolve, reject) => {
      const all = ["--json", ...args.map(String)];
      let inputError: Error | undefined;
      const child = execFile(this.bin, all, { maxBuffer: 256 * 1024 * 1024, cwd: options.cwd }, (error, stdout, stderr) => {
        let answer: Answer | undefined;
        try {
          answer = JSON.parse(stdout);
        } catch {
          // Reported below.
        }
        // Not every answer is an object with `ok`: `probe` answers with the bare facts.
        if (!error && !inputError && answer !== undefined && answer.ok !== false) {
          return resolve(answer);
        }
        const issues: Issue[] = answer?.issues ?? [];
        const said = issues.map((issue) => issue.message).join("; ");
        reject(new DukcutError(said || answer?.error || stderr.trim() || error?.message || inputError?.message || "dukcut gave no answer", issues));
      });
      if (options.stdin !== undefined && child.stdin) {
        // An early exit can close the pipe before all input is written. Keep
        // collecting the CLI's response, which may explain why it stopped.
        child.stdin.on("error", (error) => { inputError = error; });
        child.stdin.end(options.stdin);
      }
    });
  }

  /**
   * Runs any subcommand with `--json --progress`, calling `onEvent` with each
   * line before the last, and returns the answer of the last, `done`.
   * Aborting `signal` sends SIGTERM.
   */
  async stream(args: (string | number)[], onEvent: (event: Event) => void = () => {}, signal?: AbortSignal): Promise<Answer> {
    if (signal?.aborted) throw new DukcutError("cancelled before it started", [], true);
    const lines = this.lines(["--json", "--progress", ...args.map(String)], signal);
    let last: Answer | undefined;
    for await (const event of lines.events) {
      if (isLast(event)) last = event;
      else onEvent(event as Event);
    }
    const { code, stderr } = await lines.end;
    if (last?.event === "done") {
      const { event: _event, t: _t, ...answer } = last;
      return answer;
    }
    throw lastError(last, stderr, code, signal);
  }

  /**
   * Runs `dukcut` with `args`, its lines of JSON as they come (a line that is
   * not JSON is skipped) and, once it has ended, its exit code and stderr.
   * Aborting `signal`, or leaving the loop over `events` early, sends SIGTERM,
   * which stops a render or a watch cleanly.
   */
  private lines(args: string[], signal?: AbortSignal): { events: AsyncGenerator<Answer>; end: Promise<{ code: number | null; stderr: string }> } {
    const child = spawn(this.bin, args, { stdio: ["ignore", "pipe", "pipe"] });
    let stderr = "";
    child.stderr.setEncoding("utf8");
    child.stderr.on("data", (chunk: string) => (stderr += chunk));
    const abort = () => child.kill("SIGTERM");
    signal?.addEventListener("abort", abort, { once: true });
    const end = new Promise<{ code: number | null; stderr: string }>((resolve, reject) => {
      child.on("error", (error) => reject(new DukcutError(error.message)));
      child.on("close", (code) => {
        signal?.removeEventListener("abort", abort);
        resolve({ code, stderr });
      });
    });
    // Awaited by whoever reads the lines; never left unhandled meanwhile.
    end.catch(() => {});
    async function* events(): AsyncGenerator<Answer> {
      try {
        for await (const line of createInterface({ input: child.stdout })) {
          let event: Answer;
          try {
            event = JSON.parse(line);
          } catch {
            continue;
          }
          yield event;
        }
      } finally {
        if (child.exitCode === null && child.signalCode === null) child.kill("SIGTERM");
      }
    }
    return { events: events(), end };
  }

  /** `run`, for a command whose answer is `T`. */
  private async ask<T>(args: (string | number)[], options?: RunOptions): Promise<T> {
    return (await this.run(args, options)) as T;
  }

  /** Lays out a directory to edit videos in with a coding agent. */
  init(dir?: string, options: { video?: string } = {}): Promise<InitResult> {
    const flags = [
      ...(dir !== undefined ? [dir] : []),
      ...(options.video ? ["--video", options.video] : []),
    ];
    return this.ask<InitResult>(["init", ...flags]);
  }

  probe(file: string, options: { fps?: number | string } = {}): Promise<ProbeResult> {
    const flags = options.fps === undefined ? [] : ["--fps", options.fps];
    return this.ask<ProbeResult>(["probe", file, ...flags]);
  }

  /** Silences, shot changes, loudness and rhythm (tempo, beats, bars, onsets) of a media file. */
  analyze(file: string, options: AnalyzeOptions = {}): Promise<AnalyzeResult> {
    const flags = [
      ...(options.silenceDb !== undefined ? ["--silence-db", options.silenceDb] : []),
      ...(options.minSilence !== undefined ? ["--min-silence", options.minSilence] : []),
      ...(options.sceneThreshold !== undefined ? ["--scene-threshold", options.sceneThreshold] : []),
      ...(options.noSilence ? ["--no-silence"] : []),
      ...(options.noScenes ? ["--no-scenes"] : []),
      ...(options.noLoudness ? ["--no-loudness"] : []),
      ...(options.noBeats ? ["--no-beats"] : []),
      ...(options.all ? ["--all"] : []),
    ];
    return this.ask<AnalyzeResult>(["analyze", file, ...flags]);
  }

  /** When each recording after the first starts against the first, by their sound, with a confidence and the drift between their clocks. */
  sync(reference: string, ...others: string[]): Promise<SyncResult> {
    return this.ask<SyncResult>(["sync", reference, ...others]);
  }

  /**
   * Downloads the assets of `project` that name a `url` and have no file yet (or, with `update`, those the server
   * says changed) into its media folder, checks them, and writes their `path` and `fingerprint` into the project.
   * A server on this machine or a private network is refused unless `allowPrivate`.
   */
  fetch(
    project: string,
    options: { assets?: string[]; update?: boolean; into?: string; maxSizeMb?: number; timeout?: number; allowPrivate?: boolean; dryRun?: boolean } = {},
  ): Promise<FetchResult> {
    const flags = [
      ...(options.assets ?? []).flatMap((id) => ["--asset", id]),
      ...(options.update ? ["--update"] : []),
      ...(options.into !== undefined ? ["--into", options.into] : []),
      ...(options.maxSizeMb !== undefined ? ["--max-size", options.maxSizeMb] : []),
      ...(options.timeout !== undefined ? ["--timeout", options.timeout] : []),
      ...(options.allowPrivate ? ["--allow-private"] : []),
      ...(options.dryRun ? ["--dry-run"] : []),
    ];
    return this.ask<FetchResult>(["fetch", project, ...flags]);
  }

  /**
   * Finds the files of `project` that are not where it says (under its folder, or `search`) and writes where they
   * are: by fingerprint, by name with `acceptName`, or as `assets` (`{ id: path }`) says. `remember` records the
   * fingerprint of every asset file that is there.
   */
  relink(
    project: string,
    options: { search?: string[]; assets?: Record<string, string>; acceptName?: boolean; remember?: boolean; depth?: number; maxFiles?: number; dryRun?: boolean } = {},
  ): Promise<RelinkResult> {
    const flags = [
      ...(options.search ?? []).flatMap((dir) => ["--search", dir]),
      ...Object.entries(options.assets ?? {}).flatMap(([id, path]) => ["--asset", `${id}=${path}`]),
      ...(options.acceptName ? ["--accept-name"] : []),
      ...(options.remember ? ["--remember"] : []),
      ...(options.depth !== undefined ? ["--depth", options.depth] : []),
      ...(options.maxFiles !== undefined ? ["--max-files", options.maxFiles] : []),
      ...(options.dryRun ? ["--dry-run"] : []),
    ];
    return this.ask<RelinkResult>(["relink", project, ...flags]);
  }

  /** The beats (or bars, accents, onsets) of a clip's sound at the timeline times the clip plays them. */
  beats(project: string, clip: string, options: { range?: TimeRange; what?: BeatPick; every?: number } = {}): Promise<BeatsResult> {
    const flags = [
      ...rangeFlag(options.range),
      ...(options.what ? ["--what", options.what] : []),
      ...(options.every ? ["--every", options.every] : []),
    ];
    return this.ask<BeatsResult>(["beats", project, "--clip", clip, ...flags]);
  }

  /** Follows a point of a video clip's footage: `point` on the canvas (position units) at `at`. */
  track(
    project: string,
    clip: string,
    at: At,
    point: [number, number],
    options: { range?: TimeRange; size?: number; tolerance?: number; all?: boolean } = {},
  ): Promise<TrackResult> {
    const flags = [
      ...rangeFlag(options.range),
      ...(options.size !== undefined ? ["--size", options.size] : []),
      ...(options.tolerance !== undefined ? ["--tolerance", options.tolerance] : []),
      ...(options.all ? ["--all"] : []),
    ];
    return this.ask<TrackResult>(["track", project, "--clip", clip, "--at", String(at), "--point", `${point[0]},${point[1]}`, ...flags]);
  }

  /**
   * Plans where the frame of `variant` (or, without one, the project's own canvas over each clip) sits over the
   * footage to keep its subject in view, shot by shot, as the `reframe` edit would write it, without writing it.
   * `sheet` writes a contact sheet with the frame kept and the subject found drawn on the whole picture.
   */
  reframe(
    project: string,
    options: { variant?: string; clips?: string[]; smooth?: number; sheet?: string } = {},
  ): Promise<ReframeResult> {
    const flags = [
      ...(options.variant !== undefined ? ["--variant", options.variant] : []),
      ...(options.clips ?? []).flatMap((clip) => ["--clip", clip]),
      ...(options.smooth !== undefined ? ["--smooth", options.smooth] : []),
      ...(options.sheet !== undefined ? ["--sheet", options.sheet] : []),
    ];
    return this.ask<ReframeResult>(["reframe", project, ...flags]);
  }

  /** Writes a transcript of what is said in a media file, or converts one made elsewhere with `import`. */
  transcribe(media: string, options: TranscribeOptions = {}): Promise<TranscribeResult> {
    const flags = [
      ...(options.import ? ["--import", options.import] : []),
      ...(options.output ? ["-o", options.output] : []),
      ...(options.language ? ["--language", options.language] : []),
      ...(options.model ? ["--model", options.model] : []),
      ...(options.threads ? ["--threads", options.threads] : []),
      ...(options.translate ? ["--translate"] : []),
      ...(options.prompt ? ["--prompt", options.prompt] : []),
    ];
    return this.ask<TranscribeResult>(["transcribe", media, ...flags]);
  }

  /**
   * Corrects a transcript (or the one beside a media file): each rule `"FROM=TO"` writes TO where the words
   * FROM are said in a row, matched as `find` matches them; `"um="` removes them. Applied in order.
   */
  correct(transcript: string, rules: string | string[], options: { dryRun?: boolean; output?: string } = {}): Promise<CorrectResult> {
    const flags = [
      ...[rules].flat().flatMap((rule) => ["--replace", rule]),
      ...(options.dryRun ? ["--dry-run"] : []),
      ...(options.output ? ["-o", options.output] : []),
    ];
    return this.ask<CorrectResult>(["correct", transcript, ...flags]);
  }

  /** The words of a transcript recognized with a probability under `below` (default 0.5), with the words around them. */
  unsure(transcript: string, below?: number): Promise<UnsureResult> {
    return this.ask<UnsureResult>(["correct", transcript, "--unsure", ...(below === undefined ? [] : [below])]);
  }

  /** What is said on the timeline, from the transcripts the project's assets name; with `dialogue`, by turn too. */
  words(project: string, options: { range?: TimeRange; clip?: string; speaker?: string | string[]; dialogue?: boolean } = {}): Promise<WordsResult> {
    const flags = [
      ...rangeFlag(options.range),
      ...(options.clip ? ["--clip", options.clip] : []),
      ...speakerFlags(options.speaker),
      ...(options.dialogue ? ["--dialogue"] : []),
    ];
    return this.ask<WordsResult>(["words", project, ...flags]);
  }

  /** Says who speaks in a transcript (or the one beside a media file): by hand, by channel, renamed or named. */
  speakers(transcript: string, options: SpeakerOptions): Promise<SpeakersResult> {
    const flags = [
      ...(options.speaker ? ["--speaker", options.speaker] : []),
      ...(options.range ? ["--range", `${options.range[0]}:${options.range[1]}`] : []),
      ...[options.find ?? []].flat().flatMap((phrase) => ["--find", phrase]),
      ...Object.entries(options.rename ?? {}).flatMap(([from, to]) => ["--rename", `${from}=${to}`]),
      ...Object.entries(options.name ?? {}).flatMap(([id, name]) => ["--name", `${id}=${name}`]),
      ...(options.byChannel ? ["--by-channel", options.byChannel.join(",")] : []),
      ...(options.media ? ["--media", options.media] : []),
      ...(options.margin !== undefined ? ["--margin", options.margin] : []),
      ...(options.dryRun ? ["--dry-run"] : []),
      ...(options.output ? ["-o", options.output] : []),
    ];
    return this.ask<SpeakersResult>(["correct", transcript, ...flags]);
  }

  /**
   * Merges the transcripts of one recording per person into `output`: `speakers` names who speaks in each, and
   * `offsets` (`{ id: seconds }`, as `sync` gives them) moves a transcript onto the first one's clock.
   */
  mergeTranscripts(files: string[], speakers: string[], output: string, options: { offsets?: Record<string, number>; dryRun?: boolean } = {}): Promise<MergeResult> {
    const flags = [
      ...speakers.flatMap((id) => ["--speaker", id]),
      ...Object.entries(options.offsets ?? {}).flatMap(([id, seconds]) => ["--offset", `${id}=${seconds}`]),
      "-o",
      output,
      ...(options.dryRun ? ["--dry-run"] : []),
    ];
    return this.ask<MergeResult>(["transcripts", "merge", ...files, ...flags]);
  }

  /** Checks a cue file, as the translation of `against` when given. A file with errors fails with them as issues. */
  checkCues(project: string, file: string, against?: string): Promise<CueCheckResult> {
    return this.ask<CueCheckResult>(["subtitles", project, file, "--check", ...(against ? ["--against", against] : [])]);
  }

  /** Where each phrase is said on the timeline, ignoring case and punctuation; with `fillers`, hesitation sounds too. */
  async find(project: string, phrases: string | string[], options: FindOptions = {}): Promise<WordMatch[]> {
    return (await this.ask<FindResult>(["words", project, ...findFlags(phrases, options)])).matches;
  }

  /**
   * The edit that removes what `find` finds: one `cut_ranges` operation (`op`), each match with the shorter
   * pause around it. It takes the time out of every track. Fails when nothing is found.
   */
  cutWords(project: string, phrases: string | string[], options: FindOptions = {}): Promise<FindResult & { op: CutRangesOp; removed: number }> {
    return this.ask<FindResult & { op: CutRangesOp; removed: number }>(["words", project, ...findFlags(phrases, options), "--cut"]);
  }

  /** Adds subtitles as text clips: from an .srt, .vtt or transcript `file`, or without one from the words on the timeline. */
  subtitles(project: string, file?: string, options: SubtitlesOptions = {}): Promise<EditResult> {
    const flags = [
      ...(options.track ? ["--track", options.track] : []),
      ...(options.use ? ["--use", options.use] : []),
      ...(options.size !== undefined ? ["--size", options.size] : []),
      ...(options.y !== undefined ? ["--y", options.y] : []),
      ...(options.offset !== undefined ? ["--offset", options.offset] : []),
      ...(options.noBackground ? ["--no-background"] : []),
      ...(options.maxChars ? ["--max-chars", options.maxChars] : []),
      ...(options.maxWords ? ["--max-words", options.maxWords] : []),
      ...(options.pause !== undefined ? ["--pause", options.pause] : []),
      ...(options.words ? ["--words"] : []),
      ...(options.words && options.style ? ["--style", options.style] : []),
      ...(options.words && options.activeColor ? ["--active-color", options.activeColor] : []),
      ...(options.font ? ["--font", options.font] : []),
      ...(options.color ? ["--color", options.color] : []),
      ...(options.outline !== undefined ? ["--outline", options.outline] : []),
      ...(options.outlineColor ? ["--outline-color", options.outlineColor] : []),
      ...(options.upper ? ["--upper"] : []),
      ...Object.entries(options.useSpeaker ?? {}).flatMap(([id, style]) => ["--use-speaker", `${id}=${style}`]),
      ...(options.names ? ["--names"] : []),
      ...(options.language ? ["--language", options.language] : []),
      ...(options.against ? ["--against", options.against] : []),
      ...(options.dryRun ? ["--dry-run"] : []),
      ...(options.preview ? ["--preview", options.preview] : []),
    ];
    return this.ask<EditResult>(["subtitles", project, ...(file ? [file] : []), ...flags]);
  }

  /**
   * Writes the subtitles of the timeline to an .srt, .vtt or .json cue file `output` (picked by its extension),
   * leaving the project as it is: from the words on the timeline, broken into cues as `subtitles` would, with
   * `from` the text clips of that track as they are shown, or with `file` the cues of that file.
   */
  exportSubtitles(project: string, output: string, options: SubtitlesExportOptions = {}): Promise<SubtitlesExportResult> {
    const flags = [
      ...(options.from ? ["--from", options.from] : []),
      ...rangeFlag(options.range),
      ...(options.maxChars ? ["--max-chars", options.maxChars] : []),
      ...(options.maxWords ? ["--max-words", options.maxWords] : []),
      ...(options.pause !== undefined ? ["--pause", options.pause] : []),
      ...(options.upper ? ["--upper"] : []),
    ];
    return this.ask<SubtitlesExportResult>(["subtitles", project, ...(options.file ? [options.file] : []), "--export", output, ...flags]);
  }

  async validate(project: string, options: { variant?: string } = {}): Promise<Summary> {
    return (await this.ask<ValidateResult>(["validate", project, ...variantFlag(options.variant)])).summary;
  }

  /** The timeline as compact text, for reading rather than parsing: all of it, one clip, one instant (`at`, seconds or `"@marker"`) or one stretch; of a variant with `variant`. */
  async describe(project: string, options: DescribeOptions = {}): Promise<string> {
    return (await this.description(project, options)).text;
  }

  /** Read the timeline and its revision together for a subsequent conditional edit. */
  async describeWithRevision(project: string, options: DescribeOptions = {}): Promise<DescribeResult> {
    const result = await this.description(project, options);
    return requireRevision(result);
  }

  /** Commands, flags, edit operations and features supported by this CLI build. */
  capabilities(): Promise<CapabilitiesResult> {
    return this.ask(["capabilities"]);
  }

  /** A bounded snapshot of the project. Inspect problems even on a successful read. */
  async context(project: string): Promise<ContextResult> {
    return requireRevision(await this.ask<ContextResult>(["context", project]));
  }

  private description(project: string, options: DescribeOptions): Promise<DescribeResult> {
    const extra = options.clip !== undefined ? ["--clip", options.clip] : options.at !== undefined ? ["--at", options.at] : rangeFlag(options.range);
    return this.ask<DescribeResult>(["describe", project, ...extra, ...variantFlag(options.variant)]);
  }

  /** Every marker: where it is on the timeline, its note, what plays there. */
  async markers(project: string, options: { variant?: string } = {}): Promise<MarkerInfo[]> {
    return (await this.ask<MarkersResult>(["markers", project, ...variantFlag(options.variant)])).markers;
  }

  /** The chapters a render (of `range`, when given) writes into the file, from the markers with a `chapter` title. Each `timestamp` and `title` is a line of a video description. */
  async chapters(project: string, options: { range?: TimeRange; variant?: string } = {}): Promise<ChapterInfo[]> {
    return (await this.ask<ChaptersResult>(["markers", project, "--chapters", ...rangeFlag(options.range), ...variantFlag(options.variant)])).chapters;
  }

  /** The export presets `render` and `check` take with `for`: what each sets and the limits of its platform. */
  async presets(): Promise<Preset[]> {
    return (await this.ask<PresetsResult>(["presets"])).presets;
  }

  /** Top-level text sprite dimensions in pixels before scale and placement. */
  async measure(project: string): Promise<import("./results.js").TextSize[]> {
    return (await this.ask<import("./results.js").MeasureResult>(["measure", project])).texts;
  }

  /** The fonts a text can name by family, the project's first when `project` is given: every face with its weight, style and file. */
  async fonts(options: { project?: string } = {}): Promise<FontFace[]> {
    const project = options.project ? ["--project", options.project] : [];
    return (await this.ask<FontsResult>(["fonts", ...project])).fonts;
  }

  /** The face a font name (`"Inter Semi Bold"`) finds, what of it is missing, or the closest family names when none has it. */
  async findFont(query: string, options: { project?: string } = {}): Promise<FontQuery> {
    const project = options.project ? ["--project", options.project] : [];
    return (await this.ask<FontsResult>(["fonts", query, ...project])).query!;
  }

  /** The video encoders this dukcut has, software and hardware, and whether each hardware one works on this machine (tried with one frame at 1920x1080). */
  async encoders(): Promise<EncoderInfo[]> {
    return (await this.ask<EncodersResult>(["encoders"])).encoders;
  }

  /** Applies all the operations, or none. */
  edit(project: string, ops: Op | Op[], options: {
    dryRun?: boolean;
    preview?: string;
    /** Reuse this key only for retries of this edit. */
    idempotencyKey?: string;
    /** Reject changes since describeWithRevision returned this revision. */
    ifRevision?: string;
  } = {}): Promise<EditResult> {
    const flags = [
      ...(options.dryRun ? ["--dry-run"] : []),
      ...(options.preview ? ["--preview", options.preview] : []),
      ...(options.idempotencyKey !== undefined ? [`--idempotency-key=${options.idempotencyKey}`] : []),
      ...(options.ifRevision !== undefined ? [`--if-revision=${options.ifRevision}`] : []),
    ];
    return this.ask<EditResult>(["edit", project, "-", ...flags], { stdin: JSON.stringify(ops) ?? "" });
  }

  undo(project: string): Promise<HistoryResult> {
    return this.ask<HistoryResult>(["undo", project]);
  }

  redo(project: string): Promise<HistoryResult> {
    return this.ask<HistoryResult>(["redo", project]);
  }

  /** Lists what changed between two versions of a project, optionally writing a before/after PNG. */
  diff(oldProject: string, newProject: string, options: { image?: string } = {}): Promise<DiffResult> {
    return this.ask<DiffResult>(["diff", oldProject, newProject, ...(options.image ? ["--image", options.image] : [])]);
  }

  /** Renders the frame at `at` (seconds, or a marker such as `"@hook_end"`) to a PNG file. */
  frame(project: string, at: At, output: string, options: { width?: number; variant?: string } = {}): Promise<FrameResult> {
    return this.ask<FrameResult>(["frame", project, "--at", at, "-o", output, ...(options.width !== undefined ? ["--width", options.width] : []), ...variantFlag(options.variant)]);
  }

  /** Renders a contact sheet: many labelled frames in one PNG file; with `markers`, one at each marker, labelled with its id. */
  sheet(
    project: string,
    output: string,
    options: { count?: number; cuts?: boolean; markers?: boolean; columns?: number; width?: number; range?: TimeRange; variant?: string } = {},
  ): Promise<SheetResult> {
    const flags = [
      ...variantFlag(options.variant),
      ...(options.count !== undefined ? ["--count", options.count] : []),
      ...(options.cuts ? ["--cuts"] : []),
      ...(options.markers ? ["--markers"] : []),
      ...(options.columns !== undefined ? ["--columns", options.columns] : []),
      ...(options.width !== undefined ? ["--width", options.width] : []),
      ...rangeFlag(options.range),
    ];
    return this.ask<SheetResult>(["sheet", project, "-o", output, ...flags]);
  }

  /**
   * Shows the same moment of a project once per option, for a person to choose between: each of `tries` is a label
   * and the operations that make it, applied in memory. Writes into the directory `output` a picture of each (and,
   * with `range`, a clip of that stretch), `sheet.png` with all of them, `index.html` to look at them side by side
   * and `options.json`, which keeps what each option is. Give `at` or `range`.
   */
  options(
    project: string,
    output: string,
    tries: { label: string; ops: Op | Op[] }[],
    options: { at?: At; range?: TimeRange; title?: string; scale?: number; variant?: string } = {},
  ): Promise<OptionsResult> {
    const flags = [
      ...(options.at !== undefined ? ["--at", options.at] : []),
      ...rangeFlag(options.range),
      ...(options.title !== undefined ? ["--title", options.title] : []),
      ...(options.scale !== undefined ? ["--scale", options.scale] : []),
      ...variantFlag(options.variant),
      ...tries.flatMap((option) => ["--try", `${option.label}=${JSON.stringify([option.ops].flat())}`]),
    ];
    return this.ask<OptionsResult>(["options", project, "-o", output, ...flags]);
  }

  /** Applies an option (its letter or its label) of a round `options` wrote into `dir`, and marks it as the one chosen there. */
  choose(project: string, dir: string, option: string, options: { dryRun?: boolean } = {}): Promise<EditResult> {
    return this.ask<EditResult>(["choose", project, dir, option, ...(options.dryRun ? ["--dry-run"] : [])]);
  }

  /** Repair a choice's record and page without repeating the edit. */
  recordChoice(project: string, dir: string, option: string): Promise<{ ok: true; recorded: true }> {
    return this.ask(["choose", project, dir, option, "--record-only"]);
  }

  /** Looks for likely mistakes: gaps, black pictures, flashes, soft footage, text that is small, brief, faint or near the edge, clipping, clicks, cuts inside words, music over speech. Findings the project's `check.ignore` names are left out. */
  async check(project: string, options: CheckOptions = {}): Promise<Finding[]> {
    const flags = [
      ...rangeFlag(options.range),
      ...(options.only?.length ? ["--only", options.only.join(",")] : []),
      ...(options.skip?.length ? ["--skip", options.skip.join(",")] : []),
      ...(options.noPictures ? ["--no-pictures"] : []),
      ...(options.noAudio ? ["--no-audio"] : []),
      ...(options.all ? ["--all"] : []),
      ...variantFlag(options.variant),
      ...(options.for ? ["--for", options.for] : []),
    ];
    return (await this.ask<CheckResult>(["check", project, ...flags])).findings;
  }

  /** Makes one or more projects from a template file by filling in its `{{placeholders}}`. */
  template(file: string, options: { vars?: string; set?: Record<string, unknown>; output?: string } = {}): Promise<TemplateResult> {
    const flags = [
      ...(options.vars ? ["--vars", options.vars] : []),
      ...Object.entries(options.set ?? {})
        .filter(([, value]) => value !== undefined)
        .flatMap(([name, value]) => ["--set", `${name}=${JSON.stringify(value)}`]),
      ...(options.output ? ["-o", options.output] : []),
    ];
    return this.ask<TemplateResult>(["template", file, ...flags]);
  }

  /** Lists the variables a template file declares in `$vars`. */
  templateVars(file: string): Promise<TemplateListResult> {
    return this.ask<TemplateListResult>(["template", file, "--list"]);
  }

  /** Searches the template registry (`dukcut/templates` by default) by keywords, tags, kind or aspect ratio. */
  templatesFind(
    query?: string,
    options: { kind?: TemplateKind; tags?: string[]; aspect?: string; limit?: number; registry?: string; refresh?: boolean } = {},
  ): Promise<TemplatesFindResult> {
    const flags = [
      ...(options.kind ? ["--kind", options.kind] : []),
      ...(options.tags ?? []).flatMap((tag) => ["--tag", tag]),
      ...(options.aspect ? ["--aspect", options.aspect] : []),
      ...(options.limit !== undefined ? ["--limit", options.limit] : []),
      ...(options.registry ? ["--registry", options.registry] : []),
      ...(options.refresh ? ["--refresh"] : []),
    ];
    return this.ask<TemplatesFindResult>(["templates", "find", ...(query ? [query] : []), ...flags]);
  }

  /** Shows a template's metadata, variables, provided parts, recommended pairings and README. */
  templatesShow(
    template: string,
    options: { raw?: boolean; registry?: string; refresh?: boolean } = {},
  ): Promise<TemplateShowResult> {
    const flags = [
      ...(options.raw ? ["--raw"] : []),
      ...(options.registry ? ["--registry", options.registry] : []),
      ...(options.refresh ? ["--refresh"] : []),
    ];
    return this.ask<TemplateShowResult>(["templates", "show", template, ...flags]);
  }

  /** Creates one or more projects from a registry template, optionally combined with `--with` blocks and `--append` templates. */
  templatesUse(
    template: string,
    options: {
      with?: string[];
      append?: string[];
      vars?: string;
      set?: Record<string, unknown>;
      output?: string;
      registry?: string;
      refresh?: boolean;
    } = {},
  ): Promise<TemplatesUseResult> {
    const flags = [
      ...(options.with ?? []).flatMap((block) => ["--with", block]),
      ...(options.append ?? []).flatMap((tail) => ["--append", tail]),
      ...(options.vars ? ["--vars", options.vars] : []),
      ...Object.entries(options.set ?? {})
        .filter(([, value]) => value !== undefined)
        .flatMap(([name, value]) => ["--set", `${name}=${JSON.stringify(value)}`]),
      ...(options.output ? ["-o", options.output] : []),
      ...(options.registry ? ["--registry", options.registry] : []),
      ...(options.refresh ? ["--refresh"] : []),
    ];
    return this.ask<TemplatesUseResult>(["templates", "use", template, ...flags]);
  }

  /** Merges a template (block or project) into an existing project, recording undo history. */
  templatesAdd(
    template: string,
    project: string,
    options: {
      at?: At | "end";
      ripple?: boolean;
      prefix?: string;
      replace?: boolean;
      only?: ("compositions" | "styles" | "tracks" | "assets" | "variants" | "markers" | "fonts")[];
      vars?: string;
      set?: Record<string, unknown>;
      dryRun?: boolean;
      registry?: string;
      refresh?: boolean;
    } = {},
  ): Promise<TemplateAddResult> {
    const flags = [
      ...(options.at !== undefined ? ["--at", options.at] : []),
      ...(options.ripple ? ["--ripple"] : []),
      ...(options.prefix ? ["--prefix", options.prefix] : []),
      ...(options.replace ? ["--replace"] : []),
      ...(options.only ?? []).flatMap((part) => ["--only", part]),
      ...(options.vars ? ["--vars", options.vars] : []),
      ...Object.entries(options.set ?? {})
        .filter(([, value]) => value !== undefined)
        .flatMap(([name, value]) => ["--set", `${name}=${JSON.stringify(value)}`]),
      ...(options.dryRun ? ["--dry-run"] : []),
      ...(options.registry ? ["--registry", options.registry] : []),
      ...(options.refresh ? ["--refresh"] : []),
    ];
    return this.ask<TemplateAddResult>(["templates", "add", template, project, ...flags]);
  }

  /** Composite EXR passes into a new image sequence project and linear masters. */
  composite(recipe: string, out: string, options: { python?: string } = {}): Promise<CompositeResult> {
    return this.ask<CompositeResult>(["composite", recipe, out, ...(options.python ? ["--python", options.python] : [])]);
  }

  /** Bake a Blender shot into a new image sequence project with an optional Python executable. */
  cycles(source: string, out: string, options: {
    python?: string;
    first?: number;
    last?: number;
    samples?: number;
    tiles?: number;
    region?: [number, number, number, number];
    hdri?: string;
    strength?: number;
    exposure?: number;
    device?: "CPU" | "CUDA" | "OPTIX" | "HIP" | "METAL" | "ONEAPI";
    view?: "Standard" | "Filmic" | "AgX";
    denoise?: boolean;
    resume?: boolean;
    transparent?: boolean;
    exr?: boolean;
    passes?: boolean;
  } = {}): Promise<CyclesResult> {
    const { python, region, ...settings } = options;
    const flags: (string | number)[] = [];
    for (const [key, value] of Object.entries(settings)) {
      if (value === undefined || value === false) continue;
      flags.push("--" + key);
      if (value !== true) flags.push(value);
    }
    if (region) flags.push("--region", ...region);
    return this.ask<CyclesResult>(["cycles", source, out, ...(python ? ["--python", python] : []), "--", ...flags]);
  }

  /** Renders to `output` (a file path or a directory, creating missing folders); `null` writes `<project>.mp4` beside the project file (`<project>.<variant>.mp4` for a variant, `<project>.preview.mp4` with `scale` below 1). */
  render(project: string, output: string | null, options: RenderOptions = {}): Promise<RenderResult> {
    const flags = renderFlags(output, options);
    if (options.progressive) flags.push("--progressive");
    const args = ["render", project, ...flags];
    if (options.onProgress || options.signal) {
      return this.stream(args, options.onProgress, options.signal) as Promise<RenderResult>;
    }
    return this.ask<RenderResult>(args);
  }

  /** Renders the project, at half size unless `scale` says otherwise, and again each time it or a file it uses changes, yielding what happens: `watching`, then `rendered`, `invalid` or `failed` for each change. With `onProgress`, each render's progress (`plan`, `stage`, `progress`, `note`) goes there as it renders. Stops when the loop over it ends, or `signal` (or `options.signal`) aborts; a render it was making is stopped cleanly, its finished pieces kept. */
  async *watch(project: string, output: string | null, options: WatchOptions = {}, signal: AbortSignal | undefined = options.signal): AsyncGenerator<WatchEvent> {
    const flags = [...renderFlags(output, options), ...(options.changed ? ["--changed"] : [])];
    if (signal?.aborted) return;
    const progress = options.onProgress ? ["--progress"] : [];
    const lines = this.lines(["--json", ...progress, "watch", project, ...flags.map(String)], signal);
    let last: Answer | undefined;
    for await (const event of lines.events) {
      if (WATCH_EVENTS.has(event.event) && !("exit" in event)) yield event as WatchEvent;
      else if (isLast(event) || event.ok === false) last = event;
      else options.onProgress?.(event as Event);
    }
    const { code, stderr } = await lines.end;
    // Stopped as asked: the end of the loop, not a failure.
    if (signal?.aborted || last?.event === "cancelled") return;
    throw lastError(last, stderr, code, signal);
  }

  /** Renders a project as `render` does, without the cache, to a file that is thrown away, and measures where the time goes: decoding, drawing, encoding, sound, and each clip. Without a project, renders a standard one of generated footage, 10 seconds of 1080p at 30 fps. */
  bench(project?: string, options: BenchOptions = {}): Promise<BenchResult> {
    const flags = [
      ...rangeFlag(options.range),
      ...(options.codec ? ["--codec", options.codec] : []),
      ...(options.preset ? ["--preset", options.preset] : []),
      ...(options.crf !== undefined ? ["--crf", options.crf] : []),
      ...(options.reencode ? ["--reencode"] : []),
      ...(options.workers ? ["--workers", options.workers] : []),
      ...(options.encoder ? ["--encoder", options.encoder] : []),
    ];
    return this.ask<BenchResult>(["bench", ...(project === undefined ? [] : [project]), ...flags]);
  }

  /**
   * Returns the JSON Schema of the project format (`"project"`, default),
   * edit operations (`"ops"`), transcripts (`"transcript"`), or command
   * `--json` answers (`"answers"`). Select a single operation, command
   * answer or project section with e.g. `{ op: "trim" }`.
   */
  schema(query: SchemaQuery = "project"): Promise<Record<string, unknown>> {
    if (typeof query === "string") {
      return this.ask(["schema", ...(query === "project" ? [] : [`--${query}`])]);
    }
    const selector = "op" in query ? ["--op", query.op]
      : "command" in query ? ["--command", query.command]
      : ["--section", query.section];
    return this.ask(["schema", ...selector, "--compact"]);
  }

  /** Replaces this `dukcut` binary with the latest release, or `tag` (such as `"v0.5.0"`). */
  update(tag?: string): Promise<UpdateResult> {
    return this.ask<UpdateResult>(["update", ...(tag === undefined ? [] : [tag])]);
  }

  /**
   * Installs this `dukcut`'s built-in agent skill for `agents` (claude, codex
   * and opencode by default). With `project: true`, installs into the project
   * in `cwd` (or the current working directory) instead of for the user.
   */
  skillsInstall(options: SkillWriteOptions & { agents?: SkillAgent[]; project?: boolean } = {}): Promise<SkillsResult> {
    const flags = [
      ...skillFlags(options),
      ...(options.agents ?? []),
      ...(options.project ? ["--project"] : []),
    ];
    return this.ask<SkillsResult>(["skills", "install", ...flags], { cwd: options.cwd });
  }

  /** Updates copies of the agent skill already installed for the user or in `cwd` (or the current working directory). */
  skillsUpdate(options: SkillWriteOptions = {}): Promise<SkillsResult> {
    return this.ask<SkillsResult>(["skills", "update", ...skillFlags(options)], { cwd: options.cwd });
  }

  /** Inspect user and project copies without changing them. */
  skillsStatus(options: { cwd?: string } = {}): Promise<SkillsResult> {
    return this.ask<SkillsResult>(["skills", "status"], { cwd: options.cwd });
  }
}
