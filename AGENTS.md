# AGENTS.md

This file provides guidance to coding agents when working with code in this repository.

## What this is

dukcut is a programmatic video renderer driven by a JSON project file, built to be operated by coding agents. A Rust workspace (`crates/*`) produces one binary, `dukcut`; `sdk/typescript` wraps it; `skills/dukcut` is the agent skill that documents it for users. `docs/` is the user-facing reference for the project format and every command, one page per topic (index in `docs/README.md`); `README.md` is a short overview with an index of those pages.

## Commands

System libraries are needed to build (FFmpeg dev headers, clang, nasm, a Vulkan driver, a font for the text tests) — the `apt-get` line is in `docs/building.md` and `.github/workflows/ci.yml`.

```bash
cargo build --release
cargo test --workspace --locked                                   # everything
cargo test -p dukcut-engine --test integration transitions::      # one integration test file
cargo test -p dukcut-engine --test integration transitions::NAME  # one test in it
cargo test -p dukcut-core timeline::                              # unit tests of one module

# What CI runs (all must pass), as jobs side by side: lint, then the tests of
# the engine, of the CLI with the smoke test and the SDK, and of the rest:
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
scripts/smoke-test.sh target/debug/dukcut
shellcheck install.sh skills/install.sh scripts/*.sh

# TypeScript SDK (needs a built binary; defaults to target/release/dukcut)
cd sdk/typescript && bun install --frozen-lockfile
bun run build && bun run typecheck
DUKCUT_BIN=$PWD/../../target/debug/dukcut bun test
DUKCUT_BIN=$PWD/../../target/debug/dukcut node --test test/node.mjs

cargo run --release -p dukcut-render --example bench  # compositor benchmark
```

`[profile.dev.package."*"]` builds dependencies at `opt-level = 3`, and `dukcut-media`, `dukcut-render` and `dukcut-engine` build at `opt-level = 1` so their pixel loops are usable in tests; `dukcut-core` and `dukcut-cli` stay unoptimized because core's serde and schemars code builds four times slower optimized. `lto = "off"` drops the ThinLTO rustc otherwise runs between a crate's codegen units above opt-level 0, which was a third of render's build time. CI also turns debug info off (`CARGO_PROFILE_DEV_DEBUG=0`), which makes the test binaries link several times faster.

## Architecture

Crates, from the bottom up. Each depends only on those above it in this list:

- **`dukcut-core`** — pure data, no I/O on media and no FFmpeg. `project/` is the serde model of the project file, one file per part of it (`deny_unknown_fields`; its `schemars` derive is what `dukcut schema` prints). `timeline/` `resolve()` (`resolve.rs`, with each kind of check in `validate/`) turns a `Project` into a validated, frame-aligned `Timeline`, or a list of `Issue`s (stable `code`, JSON pointer, `hint`). It takes media probing as a callback so the crate stays FFmpeg-free. `edit/` holds the edit operations (`Op` and the dispatch in `mod.rs`, one function per operation in the files beside it), `describe.rs`/`diff.rs` the compact text views, `template.rs` placeholder substitution. `marker.rs` places markers on a timeline (a clip's markers are in its source seconds), reads `@id` references and moves markers through cuts and ripple edits; markers and notes must never reach the render (piece keys, stream copy, `changed_frames`). `time.rs`: all time is an integer count of flicks (1/705 600 000 s), which divides evenly by common frame and sample rates — don't do timeline arithmetic in `f64`.
- **`dukcut-media`** — the only crate that touches FFmpeg (`ffmpeg-next`): probing, `VideoReader`/`AudioReader`, `Writer`, GIF, H.264 packet copying (`copy.rs`), output format selection from extension and `--codec` (`format.rs`). `color.rs` converts every source into the single working space — BT.709, limited range, 8-bit SDR, planar YUV 4:2:0 — including HDR tone mapping. `testing.rs` writes synthetic sources for tests.
- **`dukcut-render`** — compositing primitives. `cpu.rs` blends directly on planar YUV (no RGB round trip) and is what the engine uses. `look.rs` applies a clip's `grade` (color correction) and `effects` (sharpen, vignette, blur) to its picture before it is drawn, also on planar YUV. `text.rs` and `shape.rs` rasterize into sprites with alpha. The wgpu `Compositor` in `lib.rs` is an early GPU path that the engine does not use; the engine's own `Compositor` is in `dukcut-engine/src/compose/`.
- **`dukcut-engine`** — ties them together. `lib.rs` `read`/`resolve`/`load` go from a path to a `Timeline`. `compose/` draws one frame (`mod.rs` walks the tracks; `clip.rs` places one clip; `mask.rs`, `sprite.rs`, `transition.rs`) and mixes one frame's audio (`mixer.rs`); `mix.rs` + `dynamics.rs` do ducking, loudness and limiting; `listen.rs` measures the sound a `visualizer` clip shows (on a fixed 100 Hz grid with a fixed look-back, so a frame looks the same however it is rendered; a render measures it once before its workers draw) and its piece key carries the sound key of that sound; `stills.rs`/`image.rs` make frames and contact sheets; `motion/` follows a point through a clip's footage and finds its camera's shake, for `dukcut track` and the `follow`/`stabilize` edits, which write what it finds as ordinary keyframes (nothing of it runs at render time); `check/` is the linter (a file per family of rules; the rules are `CheckRule` in `core/project/check.rs`); `history.rs` is undo/redo (whole numbered copies under `.dukcut/history/`).
- **`dukcut-cli`** — `cli.rs` has the clap commands, `commands/` one function per command, `output.rs` the type of every `--json` answer (`dukcut schema --answers`), `common.rs` what commands share. `templates/init/` holds the files `dukcut init` writes into a user's directory (built in with `include_str!`); its `AGENTS.md` is what tells the user's agent to interview them and keep their decisions, and `docs/working-with-an-agent.md` describes it. Exit codes: `0` ok, `2` invalid project or edit (`common::Invalid`), `1` anything else, `130`/`143` a render (or `watch`) stopped by SIGINT/SIGTERM. `progress.rs` is `--progress`: the JSON-lines event stream (types in `output.rs`, `events` in `dukcut schema --answers`) and the terminal line; the engine reports to it through `dukcut_engine::progress::Watch`. `watch` renders through the same `render_with` (so the same hidden-file-and-rename and the same progress, reset per render with `progress::resume`/`pause`) and the same `render::settings`/`load` as `render`.

### The render path (`dukcut-engine/src/render.rs`)

Two paths, chosen by output format:

- **H.264 into `.mp4`/`.mov`/`.m4v`, HEVC (libx265) into `.mp4`/`.mov`, AV1 (libsvtav1 only, `pieceable` in `render.rs`) into `.mp4`**: for H.264 output only, `plan.rs` finds stretches that can be stream-copied from a source (whole GOPs only; partial GOPs at the edges are re-encoded). The rest is split by `pieces.rs` into pieces of at most two seconds, encoded in parallel (one worker thread per core, or `--workers`) and stored in `.dukcut/cache` next to the project. A piece's cache key describes *what it shows* (sources, clip settings, encoder options), not where it sits on the timeline, so ripple edits leave later pieces valid. Anything that changes pixels or encoded bytes must be reflected in that key, or stale pieces will be reused. Each piece uses a fixed thread count (`PIECE_THREADS`; x265 and SVT-AV1 take it as `pools`/`lp` in `writer.rs`) so its bytes are reproducible across machines. Pieces are joined by copying packets, so every piece must start on a keyframe and carry the same header as the output's own encoder: `Writer::check_piece` compares them (`copy::header_units`) and fails rather than join a mismatch; x265 states no reorder delay (and leaves the decode times of a stream shorter than two frames unset), so the writer counts its decode times itself, two frames back, and the joined output's delay comes from the pieces' presentation order (`CopySource::lead`), never from their decode times. SVT-AV1 1.7 frees a process-wide table whenever an encoder closes, so its encoders are opened and closed one at a time (`SVT_AV1` in `writer.rs`). The sound is encoded once into an `.m4a` in the same cache, keyed by `mix::sound_key` (the timeline with what cannot be heard taken out), and its packets are copied into the output: a new setting is heard until `audible()` there takes it out, and a change to how the mix sounds bumps `SOUND_VERSION`.
- **Everything else** (`.mkv`/`.webm`, ProRes, VP9, libaom AV1, transparent output, hardware encoders, GIF, audio-only): one sequential pass, no cache, no copy.

### Compositions

A project's `compositions` are timelines of their own that clips play with `composition`. `resolve()` validates each one once where it is defined, then resolves it again for every clip that plays it (with that clip's `params` filled into its text) into a `Source::Composition` holding a nested `Timeline`. Anything that walks clips to decide what a frame shows or sounds like has to follow them down: `Timeline::edges()` and `all_clips()` do, as do the piece keys (`pieces.rs`), `diff::changed_frames`, and the nested `Compositor`/`Mixer` in `compose/`. A clip that shows its composition untouched draws its clips straight onto the canvas; otherwise they are drawn apart on a canvas that also records coverage (`Surface.cover`), which becomes the alpha of one layer.

A clip's `matte` names a track of the same timeline (`Track.matte` marks it, `Clip.matte` holds its index). That track is drawn only through `compose/matte.rs`, apart on a canvas with coverage, into a plane that cuts the matted clip's picture once it is placed on the canvas (`Brush::paint`). Whatever decides what a frame shows skips matte tracks on their own and counts them with the clips they matte: `on_screen` in `pieces.rs` describes the matte inside the matted clip's key, `plan.rs` lets them cover nothing, and `check` leaves them out of its gap, `nothing_beneath` and text rules.

With ducking or the limiter on, audio is always mixed from the start of the timeline so a `--range` render sounds identical to the same stretch of a full render.

## Things that must stay in sync

- **Project format or edit ops** (`core/project/`, `core/edit/`): `sdk/typescript/src/types.ts` is hand-written, and `sdk/typescript/test/schema.test.ts` compares it structurally with the binary's `dukcut schema` output, so it fails until the types match. Also update the tables in `docs/` (the page for that part of the format, and `docs/editing.md` for edit ops) and `skills/dukcut/references/`.
- **`--json` answers** (`cli/output.rs`): `sdk/typescript/src/results.ts` is hand-written too, and the same test compares it with `dukcut schema --answers`.
- **CLI commands or flags**: the SDK wrapper in `sdk/typescript/src/index.ts`, `docs/` (`commands.md` and the page for the feature), and `skills/dukcut/` (`SKILL.md`, `references/commands.md`).
- **Files of the skill** (`skills/dukcut/`): `dukcut skills install` carries them built into the binary (`FILES` in `cli/commands/skills.rs`), and a test fails until a file added or removed there is listed.
- **CPU compositor output**: `crates/dukcut-render/tests/golden.rs` hashes every output buffer of every public function in `cpu` and `look` against `tests/golden.txt`. Optimizations must leave the hashes unchanged; only an intended change of output is re-recorded with `DUKCUT_BLESS=1 cargo test -p dukcut-render --test golden`.

## Tests

Engine integration tests (`crates/dukcut-engine/tests/integration/`, one test binary with a module per file — add a new file to its `main.rs` rather than as a new `tests/*.rs`, since each binary links the whole engine again) are end to end: they build source media with exactly known content via `integration/common/` (and `dukcut_media::testing`), render a project, decode the result and assert on pixel and sample values. No media files are checked in. Text tests need a system font (`fonts-dejavu-core` in CI).

## Releases

The version lives in `[workspace.package]` in the root `Cargo.toml`; pushing a `v*` tag runs `.github/workflows/release.yml`, which builds with `--features static-ffmpeg` and the `dist` profile against static FFmpeg and its codec libraries from `scripts/build-ffmpeg.sh` for Linux, macOS and Windows (`x86_64-pc-windows-gnu`). Released binaries ship every codec dukcut writes (H.264/x264, HEVC/x265, VP9/libvpx with alpha decode & encode, AV1/SVT-AV1, ProRes, GIF, AAC, Opus, Vorbis, MP3/LAME, FLAC, PCM), plus the hardware encoders that need no linked library: VideoToolbox on macOS, NVENC on Linux and Windows (opt-in with `render --encoder`, one pass, never cached; `media/src/hardware.rs`). Tests in `formats.rs` skip codecs the linked FFmpeg cannot encode, so a pass does not prove every codec was exercised.
