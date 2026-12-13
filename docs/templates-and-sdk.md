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

## Progressive rendering and Blender

Use [progressive drafts](rendering.md#previews) to inspect a smaller copy
while the final render runs. To render a Blender file first, install
[the optional Cycles environment](scenes.md#cycles-shots). The output is a
standalone project. Its numbered PNG sequence can also be used in other edits.

```ts
const dukcut = new Dukcut();
const shot = await dukcut.cycles("target/cinema/city.blend", "target/shot", {
  python: "target/blender/bin/python",
  hdri: "target/cinema/sunset.hdr",
  tiles: 128, denoise: true, resume: true,
});
console.log(shot.frames, shot.reused);
const film = await dukcut.render(shot.output, "target/shot.mp4", { progressive: true });
console.log(film.cached_frames, film.scene_cache_hits);
```

The first count on `film` refers to complete video frames. The second
counts restored native 3D layers during composition. Cycles frames are
ordinary image assets by this stage.

To export multilayer EXRs, set `passes: true` on the Cycles call.
Use the SDK's `CompositeRecipe` type when building a JSON recipe.
The [finishing example](color-and-effects.md#linear-exr-finishing)
can be run after the Cycles step with

```ts
const graded = await dukcut.composite("target/finish/harbour.json", "target/finish/harbour", {
  python: "target/blender/bin/python",
});
await dukcut.render(graded.output, "target/finish/graded.mp4");
```

## Interface videos

The SDK's `ui` module lays out a tree of components at each state, then
writes an ordinary version 1 project. Layout measures the actual fonts
with `dukcut measure`. Use a matching CLI build and the same fonts when
generating and rendering. The resulting JSON can be edited or rendered
without running TypeScript again.

From the repository root with Bun and the built binary on PATH, try the
[30-second product walkthrough](../sdk/typescript/examples/product.ts).

```sh
bun sdk/typescript/examples/product.ts es wide > demo.json
dukcut check demo.json
dukcut render demo.json -o demo.mp4
bun sdk/typescript/examples/product.ts en tall > vertical.json
bun sdk/typescript/examples/product.ts es square payments.json > square.json
```

The optional third argument is a JSON array such as
`[{"name":"Studio","category":1,"amount":320}]`. Use category 0 for
office, 1 for equipment or 2 for travel and amounts in whole US dollars.
The example uses DejaVu Sans and DejaVu Sans Bold. Supply the same
faces on other machines to reproduce line breaks.

A component can be a function of any typed data. This one changes a
button after a click. The cursor targets the button's final center.

```ts
import { ui } from "dukcut";
import { writeFileSync } from "node:fs";

const { card, button, prompt } = ui.kit(30, { accent: "#583cc9" });
const screen = (saved: boolean) => card("panel", [
  prompt("message", "Group the payments by category."),
  button("save", saved ? "Saved" : "Save", saved ? { background: "#17603e" } : {}),
], { width: 840 });

const project = ui.compile({
  output: { width: 1280, height: 720, fps: 24, background: "#edeaf7" },
  duration: 6,
  states: [{ at: 0, root: screen(false) }, { at: 4, root: screen(true) }],
  cursor: { stops: [{ at: 2, target: [1100, 600] }, { at: 3.7, target: "save", click: true }] },
});
writeFileSync("demo.json", JSON.stringify(project));
```

### Layout

- `ui.layout(output, root, options)` returns a map from unique ids to
  rectangles in pixels from the top left. The root is centered. Boxes
  fill the available width and take their content's height by default.
  Use `width`, `height`, `padding` (one number or a vertical/horizontal
  pair), `gap`, `radius` and `border.width` in pixels. A box's `shadow`
  uses the project's usual canvas fractions.
- `ui.column(box, children)` stacks children. `ui.row(box, children)`
  divides space left after fixed widths and gaps by each child's
  `grow` weight (default 1). `ui.grid(box, columns, children)` uses
  equal columns and the tallest cell in each row. Use `align` across
  the main axis and `justify` along it, with `start`, `center`, `end`
  or, for justification, `between`.
- `ui.label(id, content, size, options)` takes a font size in pixels.
  Set `minSize` to fit a line before wrapping. `style` accepts native
  text settings including font, spacing, line height, styled words,
  tabular digits and entrance animation. The measured sprite includes
  the text's outline, padding and shadow. An overflow raises an error
  naming the component so you can adjust its constraints.
- `ui.scroll(box, offset, children)` is a fixed-height vertical viewport.
  Offset is clamped to the available content. Use `"end"` for the bottom.
  Change it between states
  to scroll. A shared track matte clips the contents. Nested viewports
  are unsupported.
- `ui.kit(bodySize, theme)` returns factories for cards, buttons, typed
  prompts, chats and tables. `table(id, rows, weights)` takes rows of
  `{ id, cells: string[] }` with one weight per column. Keep row ids
  stable across data changes. For conversations, `chat({ id, width, height }, messages)`
  takes `{ id, content, side: "left" | "right" }` entries. Append messages in
  each successive state to keep the latest bubble in view.

### Timing and measurement

The first state starts at zero. Give subsequent states increasing
`at` times in seconds. Reusing an id animates position, box dimensions,
corner radius and fill over `transition` seconds (default up to 0.4).
Set `ease` to a project easing curve. Replaced text enters at the
new size. Identical text keeps its place in the animation without
retyping. Use `delay` in seconds on new nodes or
`ui.stagger(children, 0.1)` for successive entrances. The delay of a
new child includes its ancestors' delays. Leave enough time for the
transition and any text animations before the next state.

Cursor stops use absolute seconds, with a component id or pixel pair
as the target. A click needs 0.24 seconds before the following stop
or `until`. To hold the pointer in place, repeat a target at a later time.

Layout runs the CLI synchronously in batches. Pass `bin`, `cwd` and
`fonts` to `ui.compile` or as the third argument to `ui.layout` for
an explicit executable, project directory and font list. By default
the CLI comes from `DUKCUT_BIN` or PATH. Generate again for each
aspect ratio or locale so text wraps at the final resolution.

For independent measurement use `dukcut measure project.json --json`
or `await new Dukcut().measure("project.json")`. Each top-level text
clip contributes its id, width and height in output pixels before
placement or scale. Counters reserve their widest value. With
`dukcut measure -`, stdin supplies the project and paths are relative
to the working directory.

## Motion graphics and review

The [Trama launch example](../sdk/typescript/examples/launch.ts) builds a
one-minute, 3840 × 2160 project at 24 fps. It combines a Bézier path, seven
orbiting prints, a captured HTML gallery, three independently animated
layers of one SVG, an eighteen-print wall and a synthesized score. Six
chapter markers identify the shots. Generating the example uses Bun,
Playwright Core, Chromium, DejaVu Sans and DejaVu Serif. Use a fresh output
directory. Rendering the generated JSON needs only Dukcut, the assets and
the fonts.

From the repository root with a matching Dukcut binary on PATH, install
the optional browser tools outside the SDK package.

```sh
npm install --prefix target/browser playwright-core
target/browser/node_modules/.bin/playwright-core install chromium
mkdir -p target
NODE_PATH="$PWD/target/browser/node_modules" bun sdk/typescript/examples/launch.ts target/trama
dukcut check target/trama/project.json
dukcut render target/trama/project.json --workers 3 -o target/trama/launch.mp4
```

Set `DUKCUT_CHROMIUM` to use an existing Chromium executable. The example
writes all outputs inside the new directory. It uses seven CSS and SVG
posters and captures the gallery at twice its CSS resolution for the zoom.

### Cameras, paths and carousels

```ts
import { motion, type Project } from "dukcut";

const tracks = motion.carousel({
  id: "ring", start: 0, duration: 6, turns: 1, radius: 0.95,
  camera: { depth: [{ t: 0, v: 0 }, { t: 6, v: 0.12 }] },
}, ["#2241dd", "#f04a30", "#208860", "#f6ce33"].map(color => ({
  shape: { size: [0.24, 0.52], radius: 0.025, color },
})));
const path = motion.follow([
  [[-0.8, 0], [-0.4, -0.9], [0.4, 0.9], [0.8, 0]],
], 6, { aspect: 16 / 9, smooth: true });
tracks.push({ id: "front", kind: "video", clips: [{
  id: "star", start: 0, duration: 6, ...path,
  shape: { kind: "star", size: [0.05, 0.089], color: "#ffffff" },
}] });
const project: Project = {
  version: 1, assets: {}, output: { width: 1280, height: 720, fps: 24 }, tracks,
};
```

- `motion.shot({ id, start, duration, camera }, layers)` creates a track per
  layer, all synchronized to a shared camera. A layer takes clip properties
  plus `depth` and `tilt`. Use a text, shape, asset or composition as its
  picture. Tracks behind or in front of the shot can stay in screen space.
- `motion.carousel(shot, cards)` generates a horizontal ring. Its `radius`
  is in half-widths, `depth` in canvas heights and `tilt` in degrees. A
  negative `turns` reverses it. The default sampling rate is 24 per second.
- `motion.follow(curves, duration, options)` returns position and rotation
  keyframes. Each connected cubic has start, two control points and end.
  Set `aspect` to width divided by height for clip positions, or leave it at
  1 for camera positions. Sampling follows approximate arc length, with
  optional smooth acceleration and deceleration. `rate` defaults to 30.
  Use just `path.position` to keep the layer upright.
- `motion.travel(segments, seconds, { rate: 24, smooth: true })` returns a
  [camera path](scenes.md#lens-travel-and-focus) with XYZ control points.
  The default rate is 30 and speed is approximately constant. Smooth mode
  eases into and out of the move. For custom timing, supply your own
  `progress` keys with cubic or spring easing.
- Spread `motion.pin([x, y, z], width / height, camera)` onto a clip to
  place it at a world coordinate. Give the overlay and scene the same
  start, camera and canvas. A pin is a projected plane, so track order
  determines occlusion. Scene-only tracking and lens blur do not affect it.
- Spread `motion.sharedElement({position: [0.5, 0]}, {world: [0, 0, 0.2],
  scale: 1.5}, {camera, aspect: 16/9, start: 1, end: 2})` onto one clip
  spanning the transition. Begin with the default camera to match screen
  coordinates. Times are local seconds. The optional `ease` defaults to
  `in_out`.
- `motion.sequence(start, clips, step)` assigns successive start times,
  separated by `step` seconds or by each clip's duration when omitted.
  Use separate tracks for overlapping clips. Combine with `text.animate`
  to stagger words, letters or lines inside each clip.
- All helpers return regular project data. See [Perspective planes](animation.md#perspective-planes)
  for sorting and shutter behavior.

### Motion timed to audio

[Pulso](../sdk/typescript/examples/pulso.ts) analyzes a six-second music
clip, then uses the placed beats for SVG size and ribbon displacement.
The generated project is ordinary editable JSON. Rendering it needs the
PNG and WAV next to the project and the DejaVu Sans and Mono fonts.

```sh
export DUKCUT_BIN="$PWD/target/release/dukcut"
bun sdk/typescript/examples/pulso.ts target/phase14
"$DUKCUT_BIN" render target/phase14/project.json --crf 15 -o target/phase14/pulso-hd.mp4
```

- `motion.beatPulse(events, { start, duration, base, peak, attack, release })`
  accepts the `beats` or `onsets` from `await cli.beats(path, clipId)`.
  Pass the receiving clip's timeline start and duration. Keys are local
  seconds. Strength interpolates between base (default 1) and peak (1.15).
  Attack and release default to 0.05 and 0.24 seconds. Neighbouring
  events split the gap at its midpoint. Coincident hits use the strongest.
- `motion.morph(from, to, { id, start, duration, view, holdIn, holdOut, ease })`
  returns one clip. Each pose supplies SVG `path`, hex `color`, `position`,
  `size` and optional `rotation`. Both poses share the same `view`.
  Holds in seconds default to zero. The remaining interval interpolates
  all channels together with `in_out_cubic` by default. See
  [automatic contour matching](images-and-shapes.md#morphing-an-svg-path).

### Capturing an interface

Pass a loaded Playwright page to `web.capture`. The application owns the
browser, navigation, authentication and cleanup. Capture only pages you
intend to include in the project. Choose a fresh name for each take.

```ts
import { web } from "dukcut";

const still = await web.capture(page, { directory: "demo", name: "dashboard" });
const animation = await web.capture(page, {
  directory: "demo", name: "chart", frames: 48, fps: 24,
  seek: seconds => page.evaluate(t => window.drawChart(t), seconds),
});
```

Use these returned assets in a project saved in `demo`. The first points
to a PNG, the second to a numbered PNG sequence. The viewport and device
scale determine resolution. Set `transparent: false` for the browser's
default background. Frame zero is time zero. Each frame awaits the optional
`seek` callback, fonts and images, then pauses active Web Animations
(including CSS animations) at the requested time. For canvas, WebGL,
timers and other script-driven state, implement the page's own time setter
such as `drawChart`. Captures leave animations paused. Browser audio is
separate from the image sequence.

### Interactive review

From the repository root, for the example above, run

```sh
bun -e 'import { Dukcut, preview } from "./sdk/typescript/src/index.ts"; await preview(new Dukcut(), "target/trama/project.json", "target/trama/review.html", { scale: 0.25 })'
```

Open the HTML file locally in a browser with H.264 and AAC playback.
It embeds the scaled movie, markers and top-level clip timing and
transform data. The default scale is 0.5. The file is a snapshot, so
regenerate it after edits. Use the slider or arrow keys to step through
frames, Space for playback, marker buttons to jump and the active layer
list to inspect a clip. The list uses clip start and duration, without
expanding nested compositions or transition handles. Safe area shows a
5% inset. This exports a review copy including sound and layer names.

<!-- nav -->

---

[← Variants and presets](variants.md) · [Contents](README.md) · [Commands →](commands.md)
