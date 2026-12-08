# Generating projects

Two ways to make projects from data instead of writing each one out.

Use a template when only some words or numbers change from one video to
the next. Use the TypeScript SDK when you need logic: loops, arithmetic,
data from somewhere else.

## Templates

A template is a project file whose strings may hold `{{placeholders}}`:

```json
{
  "$vars": {
    "name": {"description": "Shown in the lower third"},
    "role": {"default": "Guest"},
    "hold": {"default": 3}
  },
  "version": 1,
  "output": {"width": 1280, "height": 720, "fps": 30},
  "assets": {"a": {"path": "a.mp4"}},
  "tracks": [
    {"id": "v", "kind": "video", "clips": [
      {"id": "main", "asset": "a", "start": 0, "duration": "{{hold}}"}]},
    {"id": "words", "kind": "video", "clips": [
      {"id": "name", "text": {"content": "{{name}}\n{{role}}"}, "start": 0.5, "duration": 2}]}
  ]
}
```

```sh
dukcut template card.json --list                             # the variables it takes
dukcut template card.json --set name=Ana -o ana.json         # one project
dukcut template card.json --vars people.json -o '{{index}}-{{name}}.json'   # one per row
```

- A string that is only a placeholder takes the value as it is, so
  `"{{hold}}"` becomes the number `3`. Inside longer text the value is
  written out. `{{person.name}}` and `{{rows.0}}` reach into objects and lists.
- `$vars` is optional. With it, a variable that is not declared is an error,
  and one without a `default` must be given.
- `--vars` takes a JSON object, or a list of objects to make one project from
  each; `--set` values apply to all of them. `--output` may use the variables,
  plus `{{index}}` counting from 1.
- Every project is validated before any is written: all or nothing. Asset
  paths are relative to where each project is saved.

Templates only substitute. For anything that needs arithmetic or a loop (a
clip per row, each starting where the last one ended), use the SDK.

## Template registry (`dukcut templates`)

`dukcut templates` searches, inspects, combines and applies reusable project
templates (`kind: "project"`) and composable building blocks (`kind: "block"`,
such as intros, lower thirds, caption styles, looks and outros) from a
registry — [`dukcut/templates`](https://github.com/dukcut/templates) by default.

```sh
dukcut templates find "youtube lower third"                    # search by keywords
dukcut templates find --kind block --aspect 9:16               # filter blocks for vertical video
dukcut templates show lower-third-clean                        # variables, provides, pairs_with, README
dukcut templates use youtube-talking-head \
  --with lower-third-clean --with look-cinematic-warm \
  --append outro-cta --set title="My Episode" -o project.json  # combine templates into one project
dukcut templates add lower-third-clean project.json            # merge a block into an existing project
dukcut templates add intro-minimal project.json --at 0 --ripple # prepend an intro and shift clips
dukcut templates add outro-cta project.json --at end           # append an outro at the timeline end
```

- **Registries:** defaults to `$DUKCUT_TEMPLATES` or `dukcut/templates`. Pass
  `--registry owner/repo`, `--registry owner/repo@branch`, an `https://` URL,
  or a local directory path. Individual template arguments also accept
  `owner/repo:id` or a local `.json` file.
- **Combining templates:** `use` accepts repeatable `--with` (overlay blocks:
  compositions, styles, looks, tracks) and `--append` (placed end-to-end after
  the current timeline). Shared `$vars` flow into every combined template that
  declares them, while unknown variables are still rejected.
- **Merging cleanly:** `add` deduplicates IDs automatically, updates all
  internal references (`style`, `composition`, `asset`, `matte`, `duck`,
  `visualizer`), supports `--prefix`, `--replace`, `--only PART`, `--at`
  (seconds, `@marker`, or `end`), `--ripple`, and `--dry-run`, and records undo
  history so `dukcut undo` reverts it.
- **Caching:** remote indexes are cached under `$XDG_CACHE_HOME/dukcut/templates`
  (or `~/.cache/dukcut/templates`) for 15 minutes and verified against `sha256`
  digests when present; pass `--refresh` to force a fresh fetch.

## TypeScript SDK

[`sdk/typescript`](../sdk/typescript) has the types of the project format and
of the answers, a builder, and a wrapper that runs `dukcut --json` and
returns its answers.
It has no runtime dependencies and runs under Node.js (>= 18) or Bun.

```sh
npm install dukcut   # or: bun add dukcut
```

```ts
import { Dukcut, project } from "dukcut";

const build = project({ width: 1280, height: 720, fps: 30 });
build.asset("a", "a.mp4");
const video = build.track("v");
const words = build.track("words");
for (const [index, line] of ["First", "Second", "Third"].entries()) {
  video.media("a", { in: index * 5, duration: 2 });        // follows the previous clip
  words.text(line, { start: index * 2 + 0.2, duration: 1.6, position: [0, 0.7], fade_in: 0.2 });
}

// A block made once and played wherever it is needed.
const third = build.composition("lower_third", { name: "Name" });
third.track("lt_band").shape({ size: [0.5, 0.16], color: "#101418" }, { duration: 4, position: [-0.42, 0.7] });
third.track("lt_words").text("${name}", { duration: 4, position: [-0.42, 0.7], size: 0.05 });
build.track("titles").composition("lower_third", { start: 1, duration: 4, params: { name: "Ana Ruiz" }, fade_out: 0.3 });
// A look over everything below it.
build.track("look").adjustment({ start: 0, duration: 6, grade: { saturation: 0.8 }, effects: { vignette: 0.2 } });
// Markers and notes: names for moments, intent for later.
build.note("draft for review").marker("hook_end", 1.8, { note: "hook ends" });
video.note("camera A").mark("smile", 11);                  // on the last clip added, in its source seconds

const dukcut = new Dukcut();                                // $DUKCUT_BIN, or dukcut on the PATH
const path = await build.save("project.json");
await dukcut.validate(path);                                // throws DukcutError with .issues
await dukcut.edit(path, { op: "trim", clip: "c1", tail: 0.5, ripple: true });
await dukcut.render(path, "out.mp4");
await dukcut.render(path, "hook.mp4", { range: [0, "@hook_end"] });   // seconds or markers
// How far it is as it goes, and stopping it: rejects with DukcutError, .cancelled true.
const stop = new AbortController();
await dukcut.render(path, "out.mp4", {
  onProgress: (event) => event.event === "progress" && console.log(event.stage, event.fraction, event.eta),
  signal: stop.signal,
});
// A preview again after every change; with onProgress, each render's progress too.
for await (const event of dukcut.watch(path, null, { onProgress: (event) => event.event === "progress" && console.log(event.fraction), signal: stop.signal })) {
  if (event.event === "rendered") console.log(event.output, event.changed);   // or invalid / failed: it goes on
}
const marks = await dukcut.markers(path);                   // where each marker is now
const chapters = await dukcut.chapters(path);               // timestamp and title, for a description
await dukcut.sheet(path, "marks.png", { markers: true });   // one frame per marker

// Transcripts: what is said on the timeline, cutting by it, subtitles.
await dukcut.transcribe("media/talk.mp4", { import: "talk.srt" });
const fillers = await dukcut.find(path, ["um", "uh"]);     // timeline times and clips
await dukcut.edit(path, { op: "cut_ranges", ranges: fillers.map((m) => [m.start, m.next_start ?? m.end] as [number, number]) });
await dukcut.subtitles(path);                               // from the words on the timeline
await dukcut.exportSubtitles(path, "out/talk.srt", { from: "subs" }); // a subtitle file of those clips

// Beats of a music clip "song": at timeline times, as markers, and cuts moved onto them.
const beats = await dukcut.beats(path, "song", { what: "bars" });
await dukcut.edit(path, [{ op: "mark_beats", clip: "song" }, { op: "snap", track: "v", of: "song" }]);
```

`cd sdk/typescript && bun install && bun run build && bun test && npm run test:node`
builds the package and runs its Bun and Node.js tests against `target/release/dukcut`.

<!-- nav -->

---

[← Variants and presets](variants.md) · [Contents](README.md) · [Commands →](commands.md)
