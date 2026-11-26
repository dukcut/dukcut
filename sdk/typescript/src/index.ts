// Builds dukcut projects in code and runs the `dukcut` command on them.
//
// The builder does the arithmetic a template cannot: laying clips end to
// end, looping over data. Everything else is the command itself, asked for
// JSON, so this file stays a thin layer over it.

import { execFile } from "node:child_process";
import { writeFile } from "node:fs/promises";

import type { Clip, Color, Duck, Issue, Op, Output, Placement, Project, Shape, Summary, Text, Track, TrackAudio, TrackKind } from "./types.ts";

export type * from "./types.ts";

/** When a clip plays. Without `start` it follows the last clip on its track. */
export interface Timing {
  start?: number;
  duration: number;
}

export class TrackBuilder {
  /** Where the next clip goes when a gap was asked for. */
  private cursor: number | undefined;

  constructor(
    private readonly track: Track,
    /** Makes up an id no clip of the project has yet. */
    private readonly freshId: () => string,
  ) {}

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
  media(asset: string, options: Timing & Placement & Pick<Clip, "in" | "speed" | "pitch" | "crop" | "fit" | "radius" | "gain_db" | "mute" | "audio" | "chroma_key">): this {
    return this.clip({ asset, ...options });
  }

  /** Text: `content`, or `""` with `words` to show the words themselves (a caption whose `words` carry times). */
  text(content: string, options: Timing & Placement & Omit<Text, "content">): this {
    const { id, start, duration, scale, position, opacity, rotation, mask, shadow, grade, effects, fade_in, fade_out, transition, blend, ...style } = options;
    const text = content === "" && style.words?.length ? style : { content, ...style };
    return this.clip(defined({ id, start, duration, scale, position, opacity, rotation, mask, shadow, grade, effects, fade_in, fade_out, transition, blend, text }));
  }

  shape(shape: Shape, options: Timing & Placement): this {
    return this.clip({ shape, ...options });
  }

  /** Plays a composition as one unit; `params` sets the words it shows. */
  composition(composition: string, options: Timing & Placement & Pick<Clip, "params" | "in" | "crop" | "fit" | "radius" | "gain_db" | "mute" | "audio" | "chroma_key">): this {
    return this.clip({ composition, ...options });
  }

  /** An adjustment clip: its `grade` and `effects` change what the tracks beneath it show, inside its `mask`, mixed by its `opacity` and fades. */
  adjustment(options: Timing & Pick<Placement, "id" | "opacity" | "mask" | "grade" | "effects" | "fade_in" | "fade_out" | "transition">): this {
    return this.clip({ adjustment: {}, ...options });
  }

  /** Leaves `seconds` empty before the next clip added without a `start`. */
  gap(seconds: number): this {
    this.cursor = (this.cursor ?? this.end) + seconds;
    return this;
  }
}

/** Drops keys whose value is `undefined`, which JSON would otherwise carry as noise. */
function defined<T extends object>(value: T): T {
  return Object.fromEntries(Object.entries(value).filter(([, v]) => v !== undefined)) as T;
}

export class CompositionBuilder {
  constructor(private readonly trackIn: (id: string, kind: TrackKind, audio?: TrackAudio) => TrackBuilder) {}

  /** Adds a track above the composition's existing ones, or returns the one with this id. Ids are unique across the project. `audio` processes its summed sound. */
  track(id: string, kind: TrackKind = "video", options: { audio?: TrackAudio } = {}): TrackBuilder {
    return this.trackIn(id, kind, options.audio);
  }
}

export class ProjectBuilder {
  readonly project: Project;

  constructor(output: Output) {
    this.project = { version: 1, output, assets: {}, tracks: [] };
  }

  /** Registers a media file. `path`, and `transcript` (what `dukcut transcribe` wrote for it), are relative to where the project is saved. */
  asset(id: string, path: string, options: { transcript?: string } = {}): this {
    this.project.assets[id] = options.transcript ? { path, transcript: options.transcript } : { path };
    return this;
  }

  /**
   * Adds a track above the existing ones, or returns the one with this id.
   * `duck` lowers it while other tracks play; `audio` processes its summed
   * sound (filters, EQ, gate, compressor).
   */
  track(id: string, kind: TrackKind = "video", options: { duck?: Duck; audio?: TrackAudio } = {}): TrackBuilder {
    const builder = this.trackIn(this.project.tracks, id, kind, options.audio);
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
    return new CompositionBuilder((track, kind, audio) => this.trackIn(composition.tracks, track, kind, audio));
  }

  private trackIn(tracks: Track[], id: string, kind: TrackKind, audio?: TrackAudio): TrackBuilder {
    let track = tracks.find((existing) => existing.id === id);
    if (!track) {
      track = { id, kind, clips: [] };
      tracks.push(track);
    }
    if (audio) track.audio = audio;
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
  constructor(
    message: string,
    /** What is wrong, when the input is at fault. */
    readonly issues: Issue[] = [],
  ) {
    super(message);
    this.name = "DukcutError";
  }
}

export interface RenderOptions {
  /** `[start, end]` in seconds. */
  range?: [number, number];
  /** Video codec; by default the output's extension decides. */
  codec?: "h264" | "hevc" | "prores" | "vp9" | "av1" | "gif";
  /** `ultrafast` … `veryslow`, mapped onto each encoder's speed setting. */
  preset?: string;
  /** Quality on the codec's own scale, lower is better. */
  crf?: number;
  keyint?: number;
  /** ProRes only. */
  profile?: "proxy" | "lt" | "standard" | "hq";
  /** GIF only: width in pixels. */
  width?: number;
  /** GIF only: frames per second. */
  fps?: number;
  reencode?: boolean;
  noCache?: boolean;
  workers?: number;
}

export interface RenderResult {
  output: string;
  duration: number;
  frames: number;
  encoded_frames: number;
  copied_frames: number;
  cached_frames: number;
  elapsed: number;
}

export interface EditResult {
  saved: boolean;
  /** One line per change. */
  changes: string[];
  preview: string | null;
  summary: Summary;
  /** Things worth knowing about the result, such as word times that were guessed. */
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
  } | null;
  audio: { codec: string; sample_rate: number; channels: number } | null;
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
}

export interface TranscribeResult {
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
}

export interface WordsResult {
  words: SpokenWord[];
  /** The words grouped for reading, each line led by its clip (`outer/inner` inside a composition). */
  lines: { start: number; end: number; clip: string; text: string }[];
  /** Clips with a transcript that are not heard: muted, frozen, played backwards, or of an asset without sound. */
  unheard: { clip: string; via: string[]; reason: "muted" | "frozen" | "reversed" | "no sound"; words: number }[];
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
  words: SpokenWord[];
}

export interface SubtitlesOptions {
  track?: string;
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
  dryRun?: boolean;
  preview?: string;
}

export interface Finding {
  code: string;
  start: number;
  end: number;
  message: string;
  hint: string;
}

type Answer = Record<string, any>;

/** Runs the `dukcut` command. */
export class Dukcut {
  /** `bin` defaults to `$DUKCUT_BIN`, then to `dukcut` on the PATH. */
  constructor(private readonly bin: string = process.env.DUKCUT_BIN ?? "dukcut") {}

  /** Runs any subcommand with `--json` and returns its answer. */
  run(args: (string | number)[]): Promise<Answer> {
    return new Promise((resolve, reject) => {
      const all = ["--json", ...args.map(String)];
      execFile(this.bin, all, { maxBuffer: 256 * 1024 * 1024 }, (error, stdout, stderr) => {
        let answer: Answer | undefined;
        try {
          answer = JSON.parse(stdout);
        } catch {
          // Reported below.
        }
        // Not every answer is an object with `ok`: `probe` answers with the bare facts.
        if (!error && answer !== undefined && answer.ok !== false) {
          return resolve(answer);
        }
        const issues: Issue[] = answer?.issues ?? [];
        const said = issues.map((issue) => issue.message).join("; ");
        reject(new DukcutError(said || answer?.error || stderr.trim() || error?.message || "dukcut gave no answer", issues));
      });
    });
  }

  async probe(file: string): Promise<ProbeResult> {
    return (await this.run(["probe", file])) as ProbeResult;
  }

  /** Silences and shot changes in a media file. */
  analyze(file: string): Promise<Answer> {
    return this.run(["analyze", file]);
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
    ];
    return this.run(["transcribe", media, ...flags]) as Promise<TranscribeResult>;
  }

  /** What is said on the timeline, from the transcripts the project's assets name. */
  words(project: string, options: { range?: [number, number]; clip?: string } = {}): Promise<WordsResult> {
    const flags = [...(options.range ? ["--range", options.range.join(":")] : []), ...(options.clip ? ["--clip", options.clip] : [])];
    return this.run(["words", project, ...flags]) as Promise<WordsResult>;
  }

  /** Where each phrase is said on the timeline, ignoring case and punctuation. */
  async find(project: string, phrases: string | string[], options: { range?: [number, number]; clip?: string } = {}): Promise<WordMatch[]> {
    const flags = [...(options.range ? ["--range", options.range.join(":")] : []), ...(options.clip ? ["--clip", options.clip] : [])];
    const finds = [phrases].flat().flatMap((phrase) => ["--find", phrase]);
    return (await this.run(["words", project, ...finds, ...flags])).matches;
  }

  /** Adds subtitles as text clips: from an .srt, .vtt or transcript `file`, or without one from the words on the timeline. */
  subtitles(project: string, file?: string, options: SubtitlesOptions = {}): Promise<EditResult> {
    const flags = [
      ...(options.track ? ["--track", options.track] : []),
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
      ...(options.dryRun ? ["--dry-run"] : []),
      ...(options.preview ? ["--preview", options.preview] : []),
    ];
    return this.run(["subtitles", project, ...(file ? [file] : []), ...flags]) as Promise<EditResult>;
  }

  async validate(project: string): Promise<Summary> {
    return (await this.run(["validate", project])).summary;
  }

  /** The timeline as compact text, for reading rather than parsing. */
  async describe(project: string, options: { at?: number; clip?: string } = {}): Promise<string> {
    const extra = options.clip !== undefined ? ["--clip", options.clip] : options.at !== undefined ? ["--at", options.at] : [];
    return (await this.run(["describe", project, ...extra])).text;
  }

  /** Applies all the operations, or none. */
  edit(project: string, ops: Op | Op[], options: { dryRun?: boolean; preview?: string } = {}): Promise<EditResult> {
    const flags = [...(options.dryRun ? ["--dry-run"] : []), ...(options.preview ? ["--preview", options.preview] : [])];
    return this.run(["edit", project, JSON.stringify(ops), ...flags]) as Promise<EditResult>;
  }

  undo(project: string): Promise<Answer> {
    return this.run(["undo", project]);
  }

  redo(project: string): Promise<Answer> {
    return this.run(["redo", project]);
  }

  /** Renders the frame at `at` seconds to a PNG file. */
  frame(project: string, at: number, output: string, options: { width?: number } = {}): Promise<Answer> {
    return this.run(["frame", project, "--at", at, "-o", output, ...(options.width ? ["--width", options.width] : [])]);
  }

  /** Renders a contact sheet: many labelled frames in one PNG file. */
  sheet(project: string, output: string, options: { count?: number; cuts?: boolean; range?: [number, number] } = {}): Promise<Answer> {
    const flags = [
      ...(options.count ? ["--count", options.count] : []),
      ...(options.cuts ? ["--cuts"] : []),
      ...(options.range ? ["--range", options.range.join(":")] : []),
    ];
    return this.run(["sheet", project, "-o", output, ...flags]);
  }

  /** Looks for likely mistakes: gaps, black pictures, clipping, text off the edge. */
  async check(project: string): Promise<Finding[]> {
    return (await this.run(["check", project])).findings;
  }

  render(project: string, output: string, options: RenderOptions = {}): Promise<RenderResult> {
    const flags = [
      ...(options.range ? ["--range", options.range.join(":")] : []),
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
    ];
    return this.run(["render", project, "-o", output, ...flags]) as Promise<RenderResult>;
  }
}
