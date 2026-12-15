# dukcut

TypeScript SDK for [dukcut](https://github.com/dukcut/dukcut): build video
projects in code with full types for the project format, edit operations and
JSON answers, and drive the `dukcut` CLI from Node.js (>= 18) or Bun with zero
runtime dependencies.

## Prerequisites

The SDK runs the `dukcut` binary under the hood. Install it first:

```bash
# Linux / macOS
curl -fsSL https://raw.githubusercontent.com/dukcut/dukcut/main/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/dukcut/dukcut/main/install.ps1 | iex
```

By default, `new Dukcut()` looks for `$DUKCUT_BIN` and then `dukcut` on your
`PATH`, or you can pass a path explicitly: `new Dukcut("/path/to/dukcut")`.

## Install

```bash
npm install dukcut
# or
bun add dukcut
```

## Reading a project

Use `await dukcut.capabilities()` to check the installed CLI's version,
enabled features, command names, flags and edit operation names without
opening a project.

`await dukcut.context(path)` returns a bounded snapshot with a revision,
clips, validation problems and decisions from notes. Check `problems` even
when the call succeeds. If `truncated` is true, inspect the project for
omitted entries or shortened IDs before editing.

Fetch just the relevant schema with `dukcut.schema({ op: "trim" })`,
`dukcut.schema({ section: "text" })` or `dukcut.schema({ command: "render" })`.
The existing whole-schema calls still work.

## Editing a shared project

`edit` sends operations through standard input, so even large batches fit
in a single edit. If you override `Dukcut.run`, forward its options argument
to preserve the edit payload in `options.stdin`.

Use the revision you inspected to avoid applying decisions to a changed
timeline. Save the request key with your job so a retry can reuse it.

```ts
const { text, revision } = await dukcut.describeWithRevision(path);
// After reviewing text, shorten the intro once.
const options = { ifRevision: revision, idempotencyKey: job.id };
const result = await dukcut.edit(path, { op: "trim", clip: "intro", tail: 0.5 }, options);
```

If a response is lost, repeat the same request with the original options.
`replayed: true` means the edit already ran. If media has since gone
missing, check `issues` instead of expecting a current `summary`.
`describeWithRevision` rejects a CLI response without a valid revision.
Plain `describe` remains available with older binaries. For a `revision_conflict`
issue, read the project again before deciding what to change. The local
undo history holds the request keys, so keep it across retries.

## Motion graphics

Import `motion`, `web` and `preview` from `dukcut` to build synchronized
camera shots, orbiting galleries, Bézier trajectories, browser captures
and self-contained HTML previews. See the [guide](../../docs/templates-and-sdk.md#motion-graphics-and-review)
and [4K example](examples/launch.ts). The browser integration accepts
a Playwright page supplied by the caller.

Use `motion.formation(from, to, { stagger: 0.05 })` for spring-driven
instances. The [Viento example](examples/viento.ts) combines them with
textured cloth, force fields and particle collisions. See the
[scene guide](../../docs/scenes.md#cloth-collisions-and-spring-formations)
for simulation limits and export commands.

## Interface videos

Use `import { ui } from "dukcut"` or `import * as ui from "dukcut/ui"`
for measured text, responsive rows,
columns and grids, scrollable tables, coordinated state changes and a
cursor with clicks. See the [guide](../../docs/templates-and-sdk.md#interface-videos)
and [product walkthrough](examples/product.ts). This requires a CLI build
that supports `dukcut measure`.

## Quick start

```ts
import { Dukcut, project } from "dukcut";

const build = project({ width: 1280, height: 720, fps: 30, background: "#101018" })
  .asset("talk", "media/talk.mp4")
  .style("caption", { size: 0.08, outline: 0.08 });

const video = build.track("v");
const titles = build.track("titles");

for (const [index, line] of ["First", "Second", "Third"].entries()) {
  video.media("talk", { in: index * 5, duration: 2 }); // follows the previous clip
  titles.text(line, {
    style: "caption",
    start: index * 2 + 0.2,
    duration: 1.6,
    position: [0, 0.7],
    fade_in: 0.2,
  });
}

const dukcut = new Dukcut();
const path = await build.save("project.json");

await dukcut.validate(path); // throws DukcutError with .issues
await dukcut.edit(path, { op: "trim", clip: "c1", tail: 0.5, ripple: true });

const stop = new AbortController();
await dukcut.render(path, "out.mp4", {
  onProgress: (event) => {
    if (event.event === "progress") {
      console.log(event.stage, event.fraction, event.eta);
    }
  },
  signal: stop.signal,
});
```

## Documentation

- [TypeScript SDK & Templates](https://github.com/dukcut/dukcut/blob/main/docs/templates-and-sdk.md)
- [Project format](https://github.com/dukcut/dukcut/blob/main/docs/project-format.md)
- [Commands & JSON answers](https://github.com/dukcut/dukcut/blob/main/docs/commands.md)

## License

AGPL-3.0-only — see [LICENSE](https://github.com/dukcut/dukcut/blob/main/LICENSE).
