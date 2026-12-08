# Changelog

All notable changes to dukcut are documented in this file.

## [0.5.0] - 2026-12-07

### Added
- **Motion graphics scaling and speed (P1):**
  - Text, shape, and visualizer sprites rasterize at the scale they are displayed at, keeping scaled graphics sharp.
  - Compositions shown larger than the canvas render at their display scale within a bounded pixel budget.
  - `DUKCUT_SHARP_VARIANTS=1` opts in to drawing fitted variants at display scale, with `dukcut check --variant` hinting when sharp rendering or an overlay track is needed.
  - `dukcut bench` reports `background` time separately in text and `--json` output.
- **Directory output paths for `render` and `watch`:** `-o` now accepts a directory path, creates missing parent folders automatically, and derives `<name>[.<variant>][.preview].<ext>` inside it.
- **TypeScript SDK on npm:** `sdk/typescript` builds for Node.js (>= 18) and Bun with full type declarations and publishes to npm via OIDC Trusted Publishing on release tags.
- **Open-source governance and org migration:** dual-licensed under AGPL-3.0-only with commercial licensing, migrated repository references to `dukcut/dukcut`, and added `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, `CLA.md`, and issue/PR templates.

### Changed
- Animated gradient backgrounds are drawn via a lookup table (~4× faster per frame with byte-identical output), and outline dilation runs in linear time.
- Release workflow builds run faster with improved caching and cross-compilation on Apple silicon.

## [0.4.0] - 2026-12-03

### Added
- `dukcut options` and `dukcut choose` to preview and pick between edit alternatives side by side (`sheet.png`, clips, `index.html`, and `options.json`).
- `dukcut init` guides agents to write project notes/style files in English and offer git repository setup.
- Parse errors in project JSON now point to the offending field via JSON pointers with hints for common animation mistakes.
- `dukcut check` `upscaled` rule extended to text and shapes.

### Fixed
- Sub-pixel edge coverage for smooth fractional movement, exact sizing and chroma preservation for thin shapes, zero-size masks, and multi-core encoding for one-pass video (e.g. ProRes).

## [0.3.0] - 2026-12-01

### Added
- `dukcut init`, `dukcut bench`, `dukcut skills install`/`update`, run log in `/tmp/dukcut/runs.jsonl`, preview renders (`--scale`/`--preview`), `dukcut watch`, JSON-lines `--progress`, remote URL assets (`dukcut fetch`) and `dukcut relink`.
- Rich typography and text motion (shaping, emoji, fonts by name, mixed fonts, letter spacing, text shadow, animated counters, per-letter/word/line reveal).
- Visual effects and compositing (censor, film grain, glitch, point tracking `follow`, camera `stabilize`, auto `reframe`, track mattes, sound visualizers, animated gradients).
- Audio processing and voice workflows (denoise, reverb, delay, crossfades, J/L split edits, multi-recording `sync`, speaker labels/merging, subtitle translation checks, channel selection, mono output).
- Media I/O and delivery (source rotation, VFR, alpha sources and transparent output, image sequences, platform export presets, chapters, metadata tags, hardware encoders, HEVC/AV1 cached pieces).

## [0.2.0] - 2026-11-27

### Added
- Color grading, curves, LUTs, visual effects, blend modes, chroma key, masks, lines/arrows/SVG paths, gradients, compositions, speed ramps, reverse playback, frame blending, optical-flow slow motion, motion blur, shake, easings, markers, beats, transcripts, word-timed captions, sound effects, and `dukcut update`.

## [0.1.0] - 2026-11-24

### Added
- Initial release: declarative JSON project format, `probe`, `validate`, `edit`, `undo`/`redo`, `frame`, `sheet`, `check`, parallel cached rendering with H.264 stream copy, text/images/shapes/transitions/audio dynamics, templates, TypeScript SDK, agent skill, and static Linux/macOS release binaries.

[0.5.0]: https://github.com/dukcut/dukcut/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/dukcut/dukcut/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/dukcut/dukcut/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/dukcut/dukcut/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/dukcut/dukcut/releases/tag/v0.1.0
