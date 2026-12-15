// Needs the dukcut binary: `cargo build --release`, or point DUKCUT_BIN at one.

// @ts-ignore: provided by bun, which runs these tests.
import { beforeAll, expect, test } from "bun:test";
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync } from "node:fs";
import { mkdir, mkdtemp, readFile, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { Dukcut, DukcutError, project } from "../src/index.js";

const bin = process.env.DUKCUT_BIN ?? join(import.meta.dirname, "../../../target/release/dukcut");
const dukcut = new Dukcut(bin);
let dir: string;

beforeAll(async () => {
  dir = await mkdtemp(join(tmpdir(), "dukcut-sdk-"));
});

/** Three colored cards, one second each, with a caption over all of them. */
function cards() {
  const build = project({ width: 320, height: 180, fps: 30 });
  const back = build.track("back");
  for (const color of ["#ff0000", "#00ff00", "#0000ff"]) {
    back.shape({ size: [1, 1], color }, { id: `card-${color.slice(1)}`, duration: 1 });
  }
  build.track("front").shape({ kind: "ellipse", size: [0.2, 0.3556], color: "#ffffff" }, { id: "dot", start: 0, duration: back.end, fade_in: 0.2 });
  return build;
}

test("the builder lays clips end to end", () => {
  const build = cards();
  const [back, front] = build.project.tracks;
  expect(back!.clips.map((clip) => clip.start)).toEqual([0, 1, 2]);
  expect(front!.clips[0]).toEqual({ shape: { kind: "ellipse", size: [0.2, 0.3556], color: "#ffffff" }, id: "dot", start: 0, duration: 3, fade_in: 0.2 });

  const track = project({ width: 320, height: 180, fps: 30 }).track("t");
  track.text("one", { duration: 0.1, size: 0.1 }).gap(0.2).text("two", { duration: 0.5, color: "#ff0000" });
  expect(track.end).toBe(0.8);
  // Turn and shadow belong to the clip, not to the text's style.
  const tilted = project({ width: 320, height: 180, fps: 30 });
  tilted.track("t").text("tilted", { duration: 1, rotation: -8, shadow: { blur: 0.02 }, size: 0.1 });
  expect(tilted.project.tracks[0]!.clips[0]).toEqual({ id: "c1", start: 0, duration: 1, rotation: -8, shadow: { blur: 0.02 }, text: { content: "tilted", size: 0.1 } });
  build.track("back").shape({ size: [1, 1] }, { duration: 1 });
  const made = build.project.tracks.flatMap((each) => each.clips.map((clip) => clip.id));
  expect(made).toEqual(["card-ff0000", "card-00ff00", "card-0000ff", "c5", "dot"]);
  // Asking for the same track twice reaches the same one.
  expect(build.track("back").end).toBe(4);
});

test("a composition is built once and played by clips", async () => {
  const build = project({ width: 320, height: 180, fps: 30 });
  const badge = build.composition("badge", { label: "?" });
  badge.track("badge_card").shape({ size: [0.5, 0.5], color: "#ff0000" }, { duration: 2 });
  badge.track("badge_mark").shape({ kind: "ellipse", size: [0.1, 0.1778] }, { id: "mark", duration: 2 });
  build.track("back").shape({ size: [1, 1], color: "#202020" }, { duration: 4 });
  build.track("front").composition("badge", { duration: 2, opacity: 0.5 }).composition("badge", { id: "again", duration: 2, scale: 0.5, params: { label: "!" } });
  expect(build.project.compositions!.badge!.params).toEqual({ label: "?" });
  expect(build.project.tracks[1]!.clips.map((clip) => [clip.id, clip.start])).toEqual([["c4", 0], ["again", 2]]);
  const path = await build.save(join(dir, "compositions.json"));
  expect(await dukcut.validate(path)).toMatchObject({ clips: 3, frames: 120 });
  expect(await dukcut.describe(path)).toContain("composition badge  2.000s");
  // Clips inside it are edited by id like any other, and clips can be grouped.
  const edited = await dukcut.edit(path, [
    { op: "set", clip: "mark", fields: { opacity: 0.8 } },
    { op: "group", clips: ["c4", "again"], composition: "both" },
  ]);
  expect(edited.changes).toContain("+ composition both");
});

test("adjustment clips, blend modes and chroma keys build and validate", async () => {
  const build = cards();
  build.track("glow").shape({ size: [1, 1], color: "#ff8040" }, { duration: 1, blend: "screen", opacity: 0.4 });
  build.track("look").adjustment({ duration: 3, grade: { saturation: 0.5 }, mask: { kind: "ellipse" }, fade_in: 0.5 });
  build.track("words").text("hi", { duration: 1, blend: "multiply", mask: { size: [1, 0.5] } });
  const look = build.project.tracks[3]!.clips[0]!;
  expect(look).toEqual({ id: "c6", start: 0, duration: 3, adjustment: {}, grade: { saturation: 0.5 }, mask: { kind: "ellipse" }, fade_in: 0.5 });
  expect(build.project.tracks[4]!.clips[0]).toMatchObject({ blend: "multiply", mask: { size: [1, 0.5] }, text: { content: "hi" } });
  const path = await build.save(join(dir, "adjustments.json"));
  expect(await dukcut.validate(path)).toMatchObject({ clips: 7 });
  expect(await dukcut.describe(path)).toContain("c6  0.000-3.000  adjustment");
});

test("gradients, polygons and stars build and validate", async () => {
  const build = project({ width: 320, height: 180, fps: 30, background: { angle: 135, stops: ["#1e3c72", "#b06ab3"] } });
  const v = build.track("v");
  v.shape({ kind: "star", size: [0.3, 0.5], outline: 0.01, outline_color: "#ffffff", gradient: { kind: "radial", stops: ["#fff3b0", "#ff512f"] } }, { id: "star", duration: 2 });
  build.track("scrim").shape({ size: [1, 0.4], gradient: { stops: [{ color: "#000000", opacity: 0 }, { color: "#000000", opacity: 0.8 }] } }, { id: "scrim", duration: 2, position: [0, 0.6] });
  build.track("hex").shape({ kind: "polygon", sides: 6, size: [0.2, 0.3], radius: 0.01, color: "#ffd400" }, { id: "hex", duration: 2 });
  const path = await build.save(join(dir, "gradients.json"));
  expect(await dukcut.validate(path)).toMatchObject({ clips: 3, frames: 60 });
  const described = await dukcut.describe(path);
  expect(described).toContain("star 0.3x0.5 5 points inner 0.4 radial gradient #fff3b0..#ff512f");
  expect(described).toContain("hex  0.000-2.000  polygon 0.2x0.3 6 sides #ffd400");
});

test("clips laid end to end can come in with a transition", async () => {
  const build = project({ width: 320, height: 180, fps: 30 });
  const track = build.track("v");
  track.shape({ size: [1, 1], color: "#ff0000" }, { duration: 1 });
  track.shape({ size: [1, 1], color: "#0000ff" }, { duration: 1, transition: { kind: "wipe", duration: 0.4, direction: "up" } });
  track.text("end", { duration: 1, size: 0.1, transition: { kind: "dip", duration: 0.5 } });
  expect(build.project.tracks[0]!.clips[2]).toEqual({ id: "c3", start: 2, duration: 1, transition: { kind: "dip", duration: 0.5 }, text: { content: "end", size: 0.1 } });
  const path = await build.save(join(dir, "transitions.json"));
  expect(await dukcut.validate(path)).toMatchObject({ clips: 3, frames: 90 });
  expect(await dukcut.describe(path, { at: 1 })).toContain("v  c1 -> c2  wipe");
});

test("a built project validates, renders and can be edited", async () => {
  const path = await cards().save(join(dir, "cards.json"));
  const summary = await dukcut.validate(path);
  expect(summary).toMatchObject({ tracks: 2, clips: 4, frames: 90, width: 320 });
  expect(await dukcut.describe(path)).toContain("card-00ff00  1.000-2.000  rect 1x1 #00ff00");

  const frame = await dukcut.frame(path, 1.5, join(dir, "frame.png"));
  expect(frame.frame).toBe(45);
  expect(existsSync(join(dir, "frame.png"))).toBe(true);

  const round = await dukcut.options(path, join(dir, "round"), [{ label: "As it is", ops: [] }, { label: "Small", ops: { op: "set_output", fields: { width: 160, height: 90 } } }], { at: 1.5 });
  expect(round.options.map((option) => option.id)).toEqual(["a", "b"]);
  expect(existsSync(round.page)).toBe(true);
  expect((await dukcut.choose(path, round.output, "small", { dryRun: true })).summary?.width).toBe(160);

  const first = await dukcut.render(path, join(dir, "cards.mp4"));
  expect(first.frames).toBe(90);
  const probe = await dukcut.probe(join(dir, "cards.mp4"));
  expect(probe.video).toMatchObject({ codec: "h264", width: 320, height: 180 });
  expect(probe.video?.color).toEqual({
    matrix: "bt709",
    range: "limited",
    primaries: "bt709",
    transfer: "bt709",
    bit_depth: 8,
    hdr: null,
    assumed: [],
  });
  // Rendering again takes every piece from the cache.
  const second = await dukcut.render(path, join(dir, "again.mp4"));
  expect(second.cached_frames).toBe(90);
  // With onProgress, the same answer, after the lines that led to it.
  const events: string[] = [];
  const third = await dukcut.render(path, join(dir, "third.mp4"), { onProgress: (event) => events.push(event.event === "plan" ? `plan ${event.cached_frames}` : event.event) });
  expect(third).toMatchObject({ ok: true, frames: 90, cached_frames: 90 });
  expect(third).not.toHaveProperty("event");
  expect(events[0]).toBe("started");
  expect(events).toContain("plan 90");
  expect(events.at(-1)).toBe("progress");
  // A benchmark renders it all again, the cache left alone.
  const bench = await dukcut.bench(path, { range: [0, 2] });
  expect(bench).toMatchObject({ project: path, frames: 60, copied_frames: 0, generated: null });
  expect(bench.clips.map((clip) => clip.id)).toContain("dot");
  // A preview at half size, then watched: rendered at the start, from the cache.
  const preview = await dukcut.render(path, null, { scale: 0.5 });
  expect(preview.output).toEndWith("cards.preview.mp4");
  expect((await dukcut.probe(preview.output)).video).toMatchObject({ width: 160, height: 90 });
  const watched: string[] = [];
  for await (const event of dukcut.watch(path, null)) {
    watched.push(event.event);
    if (event.event === "rendered") {
      expect(event.cached_frames).toBe(90);
      break;
    }
  }
  expect(watched).toEqual(["watching", "rendered"]);
  // With onProgress, each render's progress goes there, before its event.
  const told: string[] = [];
  for await (const event of dukcut.watch(path, null, { onProgress: (event) => told.push(event.event) })) {
    told.push(event.event);
    expect(event.t).toBeNumber();
    if (event.event === "rendered") break;
  }
  expect(told.slice(0, 2)).toEqual(["started", "watching"]);
  expect(told).toContain("plan");
  expect(told.indexOf("progress")).toBeLessThan(told.indexOf("rendered"));
  await dukcut.render(path, join(dir, "cards.gif"), { width: 160, fps: 10 });
  const gif = await dukcut.probe(join(dir, "cards.gif"));
  expect(gif.video).toMatchObject({ codec: "gif", width: 160, height: 90 });

  const edit = await dukcut.edit(path, [
    { op: "remove_clip", clip: "card-00ff00", ripple: true },
    { op: "trim", clip: "dot", tail: 1 },
  ]);
  expect(edit.saved).toBe(true);
  expect(edit.summary?.frames).toBe(60);
  await dukcut.undo(path);
  expect(JSON.parse(await readFile(path, "utf8"))).toEqual(JSON.parse(JSON.stringify(cards())));
  expect(await dukcut.check(path)).toEqual([]);
  // Rendering takes a few seconds, more on a busy machine.
}, 60_000);

test("tracks duck and the output sets a loudness target", async () => {
  const build = cards();
  build.project.output.loudness = -14;
  build.track("music", "audio", { duck: { under: ["back"], amount_db: -9 } });
  const path = await build.save(join(dir, "mix.json"));
  await dukcut.validate(path);
  const text = await dukcut.describe(path);
  expect(text).toContain("mix loudness -14 LUFS, limiter -1dB");
  expect(text).toContain("music audio duck under back -9dB");
  const edit = await dukcut.edit(path, [
    { op: "set_track", track: "music", fields: { duck: null } },
    { op: "set_output", fields: { loudness: null, limiter: { ceiling_db: -2 } } },
  ]);
  expect(edit.changes).toEqual([
    '~ output limiter default -> {"ceiling_db":-2.0}',
    "~ output loudness -14.0 -> default",
    '~ track music duck {"amount_db":-9.0,"under":["back"]} -> default',
  ]);
  const error = await dukcut.edit(path, { op: "set_track", track: "music", fields: { duck: { under: ["music"] } } }).catch((e) => e);
  expect(error).toBeInstanceOf(DukcutError);
  expect(error.issues[0]).toMatchObject({ code: "duck_under_itself", path: "/tracks/2/duck/under/0" });
});

test("clips and tracks process their sound", async () => {
  const build = cards();
  build.track("voice", "audio", { audio: { highpass: 80, compressor: {} } });
  const voice = build.project.tracks[2]!;
  expect(voice).toEqual({ id: "voice", kind: "audio", clips: [], audio: { highpass: 80, compressor: {} } });
  const path = await build.save(join(dir, "sound.json"));
  expect(await dukcut.describe(path)).toContain("voice audio highpass 80Hz compressor -20dB 3:1");
  const edit = await dukcut.edit(path, { op: "set_track", track: "voice", fields: { audio: { gate: { threshold_db: -45 } } } });
  expect(edit.changes).toEqual(['~ track voice audio {"compressor":{},"highpass":80.0} -> {"gate":{"threshold_db":-45.0}}']);
  const error = await dukcut.edit(path, { op: "set_track", track: "voice", fields: { audio: { lowpass: 40000 } } }).catch((e) => e);
  expect(error).toBeInstanceOf(DukcutError);
  expect(error.issues[0]).toMatchObject({ code: "invalid_value", path: "/tracks/2/audio/lowpass" });
});

test("transcripts give the words on the timeline, to cut by and to subtitle", async () => {
  // A silent sound file to hang a transcript on (3 s, 16 kHz mono), and subtitles of it.
  const wav = Buffer.alloc(44 + 96_000);
  wav.write("RIFF", 0);
  wav.writeUInt32LE(36 + 96_000, 4);
  wav.write("WAVEfmt ", 8);
  [16, 0x10001, 16_000, 32_000, 0x100002].forEach((value, i) => wav.writeUInt32LE(value, 16 + 4 * i));
  wav.write("data", 36);
  wav.writeUInt32LE(96_000, 40);
  await writeFile(join(dir, "talk.wav"), wav);
  await writeFile(join(dir, "talk.srt"), "1\n00:00:00,500 --> 00:00:01,500\nHello um world\n");
  const made = await dukcut.transcribe(join(dir, "talk.wav"), { import: join(dir, "talk.srt") });
  expect(made).toMatchObject({ output: join(dir, "talk.wav.transcript.json"), words: 3, estimated_words: 3 });
  // Corrections, tried without writing; subtitles give no probabilities to be unsure of.
  const fixed = await dukcut.correct(join(dir, "talk.wav"), ["HELLO um=Hullo", "nobody=x"], { dryRun: true });
  expect(fixed).toMatchObject({ saved: false, replacements: 1, rules: [{ count: 1 }, { count: 0 }] });
  expect(fixed.changes).toEqual([{ rule: 0, start: 0.5, end: 1.1, from: "Hello um", to: "Hullo" }]);
  expect(await dukcut.unsure(join(dir, "talk.wav"))).toMatchObject({ below: 0.5, rated: 0, words: [] });

  const build = project({ width: 320, height: 180, fps: 30 }).asset("talk", "talk.wav", { transcript: "talk.wav.transcript.json" });
  build.track("voice", "audio").media("talk", { id: "v1", duration: 3 });
  const path = await build.save(join(dir, "talk.json"));
  const said = await dukcut.words(path);
  expect(said.words.map((word) => word.text)).toEqual(["Hello", "um", "world"]);
  expect(said.words.every((word) => word.estimated && word.clip === "v1")).toBe(true);
  expect(said.lines).toEqual([{ start: 0.5, end: 1.5, clip: "v1", text: "Hello um world" }]);

  const [um] = await dukcut.find(path, "UM");
  expect(um).toMatchObject({ clips: ["v1"], text: "um", previous_end: 0.9 });
  expect(await dukcut.find(path, [], { fillers: true })).toEqual([{ ...um!, phrase: "um" }]);
  // The edit that removes it: the words only, since both pauses around them are none.
  const cut = await dukcut.cutWords(path, [], { fillers: true, pad: 0 });
  expect(cut.op).toEqual({ op: "cut_ranges", ranges: [um!.cut!] });
  expect(cut.removed).toBeCloseTo(um!.cut![1] - um!.cut![0], 3);
  expect(cut.notes.some((note) => note.includes("guessed times"))).toBe(true);
  await expect(dukcut.cutWords(path, "nobody says this")).rejects.toThrow("nothing to cut");
  await dukcut.edit(path, cut.op);
  expect((await dukcut.words(path)).words.map((word) => word.text)).toEqual(["Hello", "world"]);

  const subtitles = await dukcut.subtitles(path, undefined, { dryRun: true });
  expect(subtitles.saved).toBe(false);
  expect(subtitles.changes.join("\n")).toContain("Hello world");
  expect(subtitles.notes).toEqual([]);

  // A subtitle file of the cut timeline, the project left as it is.
  const before = await readFile(path, "utf8");
  const exported = await dukcut.exportSubtitles(path, join(dir, "talk.out.vtt"));
  expect(exported).toMatchObject({ format: "vtt", cues: 1 });
  expect(await readFile(join(dir, "talk.out.vtt"), "utf8")).toContain("Hello world");
  expect(await readFile(path, "utf8")).toBe(before);

  // Captions that follow the voice word by word; these times were guessed.
  const captions = await dukcut.subtitles(path, undefined, { words: true, style: "pill", activeColor: "#00ff00" });
  expect(captions.notes[0]).toContain("estimated");
  const saved = JSON.parse(await readFile(path, "utf8"));
  const caption = saved.tracks[1].clips[0].text;
  expect(caption.content).toBeUndefined();
  expect(caption.words.map((word: { text: string }) => word.text)).toEqual(["Hello", "world"]);
  expect(caption.karaoke).toEqual({ active_color: "#00ff00", active_background: "#7c3aed" });
});

test("a caption is text with timed words", async () => {
  const build = project({ width: 320, height: 180, fps: 30 });
  build.track("subs").text("", {
    duration: 2,
    words: [
      { text: "Hello", start: 0, end: 0.5 },
      { text: "world", start: 0.5, end: 1, color: "#ff0000" },
    ],
    karaoke: { entrance: "pop", unspoken_opacity: 0 },
  });
  const path = await build.save(join(dir, "caption.json"));
  const saved = JSON.parse(await readFile(path, "utf8"));
  expect(saved.tracks[0].clips[0].text.content).toBeUndefined();
  expect((await dukcut.validate(path)).clips).toBe(1);
});

test("problems come back as issues", async () => {
  const build = cards();
  build.track("back").clip({ asset: "missing", start: 0.5, duration: 1 });
  const path = await build.save(join(dir, "broken.json"));
  const error = await dukcut.validate(path).catch((caught) => caught);
  expect(error).toBeInstanceOf(DukcutError);
  expect(error.issues.length).toBeGreaterThan(0);
  expect(error.issues[0].path).toStartWith("/tracks/0/clips/3");

  const refused = await dukcut.edit(await cards().save(join(dir, "ok.json")), { op: "trim", clip: "nobody", tail: 1 }).catch((caught) => caught);
  expect(refused.issues[0].code).toBe("edit_failed");
});

test("markers and notes are built, listed and used as times", async () => {
  const build = cards();
  build.note("first cut").marker("hook_end", 1.2, { note: "hook ends" }).marker("middle", 0.5, { duration: 1 });
  build.track("back").note("cards").shape({ size: [1, 1] }, { duration: 1, note: "spare" }).mark("spare_mid", 0.5);
  build.track("front").text("hi", { duration: 1, note: "say hi" });
  expect(build.project).toMatchObject({ note: "first cut", markers: [{ id: "hook_end", at: 1.2, note: "hook ends" }, { id: "middle", at: 0.5, duration: 1 }] });
  expect(build.project.tracks[1]!.clips[1]).toMatchObject({ note: "say hi", text: { content: "hi" } });
  const path = await build.save(join(dir, "markers.json"));
  const listed = await dukcut.markers(path);
  expect(listed.map((marker) => [marker.id, marker.start, marker.frame])).toEqual([
    ["middle", 0.5, 15],
    ["hook_end", 1.2, 36],
    ["spare_mid", 3.5, 105],
  ]);
  expect(listed[2]).toMatchObject({ clip: "c5", source: 0.5, visible: true });
  expect(await dukcut.describe(path, { at: "@hook_end" })).toContain("marker  hook_end  1.200");
  const frame = await dukcut.frame(path, "@middle.end", join(dir, "middle.png"));
  expect(frame.frame).toBe(45);
  const sheet = await dukcut.sheet(path, join(dir, "markers.png"), { markers: true, range: ["@middle", "@hook_end+0.1"] });
  expect(sheet.cells).toEqual(["middle 0.500s dot", "middle.end 1.467s dot", "hook_end 1.200s dot"]);
  const cut = await dukcut.edit(path, [{ op: "cut", start: "@middle", end: "@middle.end" }, { op: "set_marker", id: "hook_end", note: "" }]);
  expect(cut.notes.join("\n")).toContain("marker middle lay inside the removed 0.500-1.500");
  expect((await dukcut.markers(path)).find((marker) => marker.id === "hook_end")).toMatchObject({ start: 0.5, note: null });
  await expect(dukcut.frame(path, "@nope", join(dir, "nope.png"))).rejects.toThrow('no marker named "nope"');
});

test("beats are found, placed on the timeline, marked and cut to", async () => {
  // 6 s of clicks at 120 BPM from 0.5 s, as a 22.05 kHz mono WAV.
  const rate = 22_050;
  const frames = rate * 6;
  const wav = Buffer.alloc(44 + frames * 2);
  wav.write("RIFF", 0);
  wav.writeUInt32LE(36 + frames * 2, 4);
  wav.write("WAVEfmt ", 8);
  [16, 0x10001, rate, rate * 2, 0x100002].forEach((value, i) => wav.writeUInt32LE(value, 16 + 4 * i));
  wav.write("data", 36);
  wav.writeUInt32LE(frames * 2, 40);
  let seed = 1;
  for (let beat = 0.5; beat < 5.9; beat += 0.5) {
    for (let i = 0; i < rate * 0.03; i++) {
      seed = (seed * 1_664_525 + 1_013_904_223) % 4_294_967_296;
      const value = (seed / 4_294_967_296) * 2 - 1;
      wav.writeInt16LE(Math.round(value * Math.exp(-i / (rate * 0.005)) * 20_000), 44 + (Math.round(beat * rate) + i) * 2);
    }
  }
  await writeFile(join(dir, "clicks.wav"), wav);
  const found = await dukcut.analyze(join(dir, "clicks.wav"), { noScenes: true, noSilence: true });
  expect(Math.round(found.rhythm!.tempo!)).toBe(120);

  const build = cards().asset("music", "clicks.wav");
  build.track("m", "audio").media("music", { id: "song", start: 0, in: 0.25, duration: 3 });
  const path = await build.save(join(dir, "beats.json"));
  const placed = await dukcut.beats(path, "song");
  expect(placed.beats.map((beat) => Math.round(beat.time * 100) / 100)).toEqual([0.25, 0.75, 1.25, 1.75, 2.25, 2.75]);
  expect((await dukcut.beats(path, "song", { range: [1, 2] })).cached).toBe(true);
  const marked = await dukcut.edit(path, { op: "mark_beats", clip: "song", what: "beats", every: 2 });
  expect(marked.notes[0]).toContain("marked 3 beats of clip song");
  const snapped = await dukcut.edit(path, { op: "snap", track: "back", of: "song", within: 0.3 });
  expect(snapped.notes.at(-1)).toBe("snap: 2 cuts moved, 0 stayed");
});

test("aborting a render stops it and leaves no output", async () => {
  const build = project({ width: 64, height: 36, fps: 30 });
  build.track("v").shape({ size: [0.5, 0.5], color: "#ff0000" }, { duration: 600, position: [{ t: 0, v: [-1, 0] }, { t: 600, v: [1, 0] }] });
  const path = await build.save(join(dir, "long.json"));
  const output = join(dir, "long.mp4");
  const controller = new AbortController();
  const stopped = dukcut.render(path, output, {
    workers: 1,
    signal: controller.signal,
    // Once it has begun encoding.
    onProgress: (event) => event.event === "progress" && controller.abort(),
  });
  const error = await stopped.then(() => undefined, (error) => error);
  expect(error).toBeInstanceOf(DukcutError);
  expect(error.cancelled).toBe(true);
  expect(existsSync(output)).toBe(false);
  // A watch aborted while it renders a preview ends its loop quietly.
  const watching = new AbortController();
  const seen: string[] = [];
  for await (const event of dukcut.watch(path, null, { workers: 1, signal: watching.signal, onProgress: (event) => event.event === "progress" && watching.abort() })) {
    seen.push(event.event);
  }
  expect(seen).toEqual(["watching"]);
  expect(existsSync(join(dir, "long.preview.mp4"))).toBe(false);
  // Neither left a hidden file behind.
  expect(readdirSync(dir).filter((name) => name.includes(".part"))).toEqual([]);
});

test("builder helpers cover styles, metadata, check, mattes, url assets, diff and templates", async () => {
  const build = project({ width: 320, height: 180, fps: 30 })
    .asset("remote", { url: "https://example.com/clip.mp4", sha256: "0".repeat(64) })
    .style("headline", { size: 0.1, color: "#ffffff" })
    .fonts("fonts")
    .metadata({ title: "Demo", artist: "dukcut" })
    .check({ ignore: ["jump_cut"] });
  build.track("mask_track").shape({ kind: "ellipse", size: [0.5, 0.5], color: "#ffffff" }, { id: "m1", duration: 1 });
  build.track("v", "video", { language: "en" }).shape({ size: [1, 1], color: "#ff0000" }, { id: "card", duration: 1, matte: { track: "mask_track" } });
  build.track("t").text("Hi", { id: "txt", style: "headline", duration: 1, matte: { track: "mask_track", invert: true } });

  expect(build.project.assets.remote).toEqual({ url: "https://example.com/clip.mp4", sha256: "0".repeat(64) });
  expect(build.project.styles).toEqual({ headline: { size: 0.1, color: "#ffffff" } });
  expect(build.project.fonts).toEqual(["fonts"]);
  expect(build.project.metadata).toEqual({ title: "Demo", artist: "dukcut" });
  expect(build.project.check).toEqual({ ignore: ["jump_cut"] });
  expect(build.project.tracks[1]!.language).toBe("en");
  expect(build.project.tracks[1]!.clips[0]!.matte).toEqual({ track: "mask_track" });
  expect(build.project.tracks[2]!.clips[0]!.matte).toEqual({ track: "mask_track", invert: true });

  // Diff and template wrappers.
  const a = await cards().save(join(dir, "diff-a.json"));
  const bBuild = cards();
  bBuild.project.output.width = 160;
  const b = await bBuild.save(join(dir, "diff-b.json"));
  const diff = await dukcut.diff(a, b);
  expect(diff.changes.some((line) => line.includes("160"))).toBe(true);

  const tpl = join(dir, "tpl.json");
  await writeFile(
    tpl,
    JSON.stringify({
      $vars: { label: { description: "Text" }, seconds: { default: 1 } },
      version: 1,
      output: { width: 320, height: 180, fps: 30 },
      tracks: [{ id: "v", kind: "video", clips: [{ id: "c1", start: 0, duration: "{{seconds}}", text: { content: "{{label}}" } }] }],
    }),
  );
  const vars = await dukcut.templateVars(tpl);
  expect(vars.variables.map((v) => v.name)).toEqual(["label", "seconds"]);
  const made = await dukcut.template(tpl, { set: { label: "42", seconds: 2 } });
  expect(made.projects[0]!.summary.frames).toBe(60);
  expect(made.projects[0]!.project!.tracks[0]!.clips[0]!.text!.content).toBe("42");

  const initDir = join(dir, "init-test");
  const inited = await dukcut.init(initDir, { video: "intro" });
  expect(inited.ok).toBe(true);
  expect(inited.video).toBe("intro");
  expect(existsSync(join(initDir, "videos/intro/project.json"))).toBe(true);

  // Template registry wrappers against a local registry directory.
  const regDir = join(dir, "tpl-registry");
  await mkdir(join(regDir, "templates/starter"), { recursive: true });
  await mkdir(join(regDir, "templates/badge"), { recursive: true });
  await writeFile(
    join(regDir, "templates/starter/template.json"),
    JSON.stringify({
      $vars: { title: { default: "Hello" } },
      version: 1,
      output: { width: 320, height: 180, fps: 30 },
      assets: {},
      tracks: [{ id: "v", kind: "video", clips: [{ id: "c1", start: 0, duration: 2, text: { content: "{{title}}" } }] }],
    }),
  );
  await writeFile(
    join(regDir, "templates/badge/template.json"),
    JSON.stringify({
      styles: { badge: { size: 0.05, color: "#ffd400" } },
    }),
  );
  await writeFile(
    join(regDir, "index.json"),
    JSON.stringify({
      version: 1,
      templates: [
        { id: "starter", name: "Starter", kind: "project", summary: "Base starter", tags: ["youtube"], aspect: ["16:9"], path: "templates/starter/template.json" },
        { id: "badge", name: "Badge Style", kind: "block", summary: "Yellow badge style", tags: ["style"], path: "templates/badge/template.json" },
      ],
    }),
  );
  const found = await dukcut.templatesFind("youtube", { registry: regDir });
  expect(found.templates.map((t) => t.id)).toEqual(["starter"]);
  const shown = await dukcut.templatesShow("starter", { registry: regDir });
  expect(shown.template.id).toBe("starter");
  const combinedPath = join(dir, "from-registry.json");
  const used = await dukcut.templatesUse("starter", { with: ["badge"], set: { title: "Combined" }, output: combinedPath, registry: regDir });
  expect(used.templates).toEqual(["starter", "badge"]);
  const added = await dukcut.templatesAdd("badge", combinedPath, { prefix: "alt", registry: regDir });
  expect(added.saved).toBe(true);
  expect(added.added.styles).toEqual(["alt_badge"]);
});

test("edits can require a revision and safely retry a lost response", async () => {
  const path = await cards().save(join(dir, "retries.json"));
  const before = await dukcut.describeWithRevision(path);
  expect(before.text).toEqual(await dukcut.describe(path));
  const options = { ifRevision: before.revision, idempotencyKey: "shorten-dot" };
  const op = { op: "trim", clip: "dot", tail: 0.5 } as const;
  const first = await dukcut.edit(path, op, options);
  expect(first.saved).toBe(true);
  expect(first.revision).not.toBe(before.revision);
  const retry = await dukcut.edit(path, op, options);
  expect(retry.saved).toBe(false);
  expect(retry.replayed).toBe(true);
  expect(retry.revision).toBe(first.revision);
  const error = await dukcut.edit(path, op, { ifRevision: before.revision }).catch((e) => e);
  expect(error.issues[0].code).toBe("revision_conflict");
  expect((await dukcut.describeWithRevision(path)).revision).toBe(first.revision);
});

test("large edit batches are sent through stdin", async () => {
  const build = cards().marker("batch", 0);
  const path = await build.save(join(dir, "large-edit.json"));
  const ops = Array.from({ length: 4000 }, (_, i) => ({
    op: "set_marker" as const,
    id: "batch",
    note: `Operación ${i}`,
  }));
  expect(Buffer.byteLength(JSON.stringify(ops))).toBeGreaterThan(128 * 1024);

  const rejected = await dukcut.edit(path, ops, { idempotencyKey: "" }).catch((error) => error);
  expect(rejected).toBeInstanceOf(DukcutError);
  expect(rejected.issues[0].code).toBe("invalid_argument");

  const result = await dukcut.edit(path, ops);
  expect(result.saved).toBe(true);
  expect(JSON.parse(await readFile(path, "utf8")).markers).toContainEqual({
    id: "batch",
    at: 0,
    note: "Operación 3999",
  });
});

test("context and focused schemas support an edit without fetching the whole project", async () => {
  const path = await cards().save(join(dir, "context.json"));
  const capabilities = await dukcut.capabilities();
  expect(capabilities.ops).toContain("trim");
  expect(capabilities.commands).toContain("context");
  expect(capabilities.options.edit).toContain("--if-revision");
  const snapshot = await dukcut.context(path);
  expect(snapshot.problems).toEqual([]);
  expect(snapshot.truncated).toBe(false);
  expect(snapshot.duration).toBe(3);
  expect(snapshot.clips.map(c => c.id)).toContain("dot");
  const trim = await dukcut.schema({ op: "trim" });
  expect(trim.properties).toHaveProperty("tail");
  expect((await dukcut.schema({ command: "context" })).properties).toHaveProperty("revision");
  expect((await dukcut.schema({ section: "text" })).properties).toHaveProperty("font");
  const result = await dukcut.edit(path, { op: "trim", clip: "dot", tail: 0.5 }, { ifRevision: snapshot.revision });
  expect(result.saved).toBe(true);
});

test("schema and skills wrappers return typed JSON answers", async () => {
  const projectSchema = await dukcut.schema();
  expect(projectSchema.title).toBe("Project");
  const opsSchema = await dukcut.schema("ops");
  expect(opsSchema.title).toBe("Array_of_Op");
  const transcriptSchema = await dukcut.schema("transcript");
  expect(transcriptSchema.title).toBe("Transcript");
  const answersSchema = await dukcut.schema("answers");
  expect(answersSchema.title).toBe("Answers");

  const skillDir = join(dir, "skills-project");
  await mkdir(skillDir, { recursive: true });
  const installed = await dukcut.skillsInstall({ agents: ["claude", "agents"], project: true, cwd: skillDir });
  expect(installed.ok).toBe(true);
  expect(installed.skills.length).toBe(2);
  expect(installed.skills.every((s) => s.status === "installed")).toBe(true);
  expect(existsSync(join(skillDir, ".claude/skills/dukcut/SKILL.md"))).toBe(true);
  expect(existsSync(join(skillDir, ".agents/skills/dukcut/SKILL.md"))).toBe(true);

  const local = join(skillDir, ".agents/skills/dukcut/SKILL.md");
  await writeFile(local, "local edits");
  const status = await dukcut.skillsStatus({ cwd: skillDir });
  expect(status.skills.some((s) => s.path.includes("skills-project") && s.status === "modified")).toBe(true);
  const updated = await dukcut.skillsUpdate({ cwd: skillDir, dryRun: true });
  expect(updated.ok).toBe(true);
  expect(updated.skills.some((s) => s.path.includes("skills-project") && s.status === "current")).toBe(true);
  await dukcut.skillsInstall({ agents: ["codex"], project: true, cwd: skillDir, force: true, dryRun: true });
  expect(await readFile(local, "utf8")).toBe("local edits");
  await dukcut.skillsInstall({ agents: ["codex"], project: true, cwd: skillDir, force: true });
  expect(await readFile(local, "utf8")).not.toBe("local edits");
});

test("the showcase generator reproduces the published project and its local assets", async () => {
  const folder = join(dir, "showcase");
  await mkdir(folder);
  execFileSync(process.execPath, [join(import.meta.dirname, "../examples/showcase.ts"), "."], { cwd: folder });
  const project = join(folder, "project.json");
  const published = join(import.meta.dirname, "../../../examples/showcase/project.json");
  expect(JSON.parse(await readFile(project, "utf8"))).toEqual(JSON.parse(await readFile(published, "utf8")));
  expect(await dukcut.validate(project)).toMatchObject({ frames: 720, duration: 30 });
  expect(await dukcut.validate(join(folder, "stress.json"))).toMatchObject({ frames: 2880, duration: 120 });
}, 30000);

test("an older CLI can describe but cannot authorize conditional edits", async () => {
  const old = new Dukcut();
  old.run = async () => ({ ok: true, text: "legacy" });
  expect(await old.describe("p")).toBe("legacy");
  await expect(old.describeWithRevision("p")).rejects.toThrow("revision");
  old.run = async () => ({ ok: true, text: "legacy", revision: "" });
  await expect(old.describeWithRevision("p")).rejects.toThrow("revision");
});
