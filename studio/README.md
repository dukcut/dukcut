# DukCut Studio

Native macOS editor using Rust, GPUI, AVFoundation and Metal. The nested
Cargo workspace keeps graphical dependencies out of the CLI build. Install
Rust, Command Line Tools, ffmpeg and ffprobe. Follow [the build guide](../docs/building.md)
for FFmpeg headers. From the repository root run

```sh
cargo build --bin dukcut
cargo run --locked --manifest-path studio/Cargo.toml
sh studio/demo.sh
DUKCUT_AGENT=claude sh studio/demo.sh
cargo run --locked --manifest-path studio/Cargo.toml -- /path/to/project.json
```

Studio uses DUKCUT_BIN if set, then the local target/debug/dukcut binary,
then dukcut on PATH. The CLI must support edit --if-revision. The demo
creates six seconds of 1080p footage with a tone and deletes the temporary
project, including notes, on exit. Use your own project to keep work.

## Appearance

The toolbar cycles through Auto, Dark and Light. Auto follows macOS and
is the default at launch. The selection lasts for the session. The viewer
keeps a dark surround in both modes. Theme colors and controls live in
`src/theme.rs`. The logo and compact mark are embedded at build time.

The artwork in `brand/` comes from the private dukcut/assets repository,
revision `5baf45c5dd94d5ae97dc2720abac5f07c236741d`. The macOS icon uses
the official 512 px PNG. Check redistribution rights before publishing the
artwork or app. The source repository did not specify a separate asset license.

## macOS app

Run `python3 studio/macos/bundle.py` from the repository root with Swift,
Python 3, the macOS developer tools and Homebrew FFmpeg installed. Open
`studio/target/DukCut Studio.app` in Finder. The script rebuilds the two
debug binaries, generates the icon, copies FFmpeg and ffprobe, rewrites
library paths, signs the bundle locally and verifies the embedded tools.
It replaces the previous generated bundle in target. Move the app out of
target to keep it across cargo clean. This is a host-architecture development
build for local use, without Developer ID signing or notarization.
Agent CLIs are external. Studio checks PATH, ~/.local/bin, /opt/homebrew/bin
and /usr/local/bin for them.

## Playback

- LIVE uses AVFoundation directly with the original files and their audio.
  The fast path covers contiguous cuts and trims on one populated video
  track with matching dimensions, H.264, HEVC or ProRes, no rotation, and
  no extra processing. It probes each distinct source before playback.
  The display uses source timing and color handling. Use the DukCut export
  to check final output. Seeking depends on source keyframe spacing.
- COMPOSITE uses the DukCut renderer for other projects and as a decoder
  fallback. For timelines longer than five seconds Studio first requests a
  two-second preview. Playback may stop at its end while the full movie is
  rendering. Shorter composites wait for the complete render.
- F toggles a video-only view. Esc returns to the editor. Space toggles
  playback. Home and End jump to the first and last frames. Moving over
  the timeline shows the time without moving the playhead.

## Projects and media

Launch without an argument to start in the project chooser.

- Cmd+N creates a 1920 × 1080, 30 fps JSON project with V1 and A1. Cmd+O opens
  an existing project. Save an open note before switching projects. Chat is
  session-only. Studio never replaces an existing project via New.
- Cmd+I selects one or more local files. Review the batch and click Apply.
  Video and four-second stills append to the first video track. Audio-only
  files append independently to the first audio track. Missing lanes are
  created. Files inside the project folder get relative paths. Other files
  use absolute paths. Keep the originals in place.
- Media opens the library. Inspect thumbnails, duration and usage, reveal
  sources in Finder or append another instance. Esc returns to the viewer.
  Local files support these actions. Remote and sequence assets may be unavailable.
- Cmd+E exports the saved timeline as H.264 MP4 at project resolution. Use
  a new filename. Reveal opens the result in Finder. Rendering runs in the
  background and publishes the file only after a successful revision check.
  Finish the current proposal before starting a file action.

## Manual editing

Click a clip in a track row to open Inspector. The ruler, thumbnails and
waveform still seek without changing the selected clip. Use the arrow keys
to step the playhead inside a selected clip.

- Drag the clip body horizontally to move it or vertically to change tracks.
  Drag either edge to trim or extend it. The outlined block shows the proposed
  position. Durations and movement snap to frames. Zoom in for short clips.
- Use Split here at an interior frame or Remove to leave a gap. Adjust fixed
  gain by 1 dB and opacity by 0.05. Animated properties are read-only.
- Shift-drag anywhere on the timeline in either direction to select a range.
  Range plays the interval. Cut all tracks removes it across the entire project
  and closes the gap. Clear removes the selection.
- Manual edits are local and enter Review on release or button press. Apply
  saves the edit. Discard leaves the original intact. Overlaps and invalid
  extensions are subject to DukCut validation. Reload clears selections.
- The next agent request includes the selected clip ID and range in seconds.

## Review a cut

1. Play or pause with Space, drag the timeline to seek and step with arrows.
   Use + and - to zoom. Drag the dividers to adjust the layout.
2. Press M to write a timed note, or draw a rectangle and click its entry in
   Notes. Enter saves, Esc cancels text entry. Click a time to revisit a
   note. Resolve or reopen it independently of an edit. Outside the composer,
   Backspace deletes the most recent note. Notes are saved atomically in
   .dukcut/studio/<project filename>.notes.json at absolute timeline times.
   They do not follow ripple edits. Avoid concurrent note editors.
3. Select Codex or Claude Code's conversation tab. Enter focuses the composer.
   Type or paste with Cmd+V. Enter sends and Esc leaves the composer.
   Try “Trim one second from the end of clip end” in the demo. The basic
   composer does not support IME or cursor editing.
4. Review shows the CLI dry-run diff, resulting duration, operations and
   a before/after still when available. Video switches back to the current
   cut. Apply saves the entire validated batch with a revision guard.
   Discard leaves the project unchanged. Undo and Redo use DukCut history.
   Reload reads an externally edited project. Request a fresh proposal after
   a revision conflict. Only cooperating CLI writers use the project lock.
5. Composite renders reuse unchanged H.264 pieces from DukCut's cache.
   Direct previews generate thumbnails and waveforms from source ranges.
   The timeline displays top-level clips. Long timelines and complex projects
   have not been benchmarked.

## Agent access

For a single numeric punch-in proposal, Studio renders a temporary video
of the affected range and plays it automatically. Replay repeats the proposed
zoom. Apply commits it and Discard leaves the original unchanged. Other edits
use the still comparison. Copy technical details includes the operations.

Studio starts Codex with --ignore-user-config to skip unrelated MCP startup.
This retains the local login but skips custom config.toml settings, including
model and provider overrides. Use a Codex CLI supporting that option.

Sign in to the selected CLI before use. Codex is the default. Claude Code
streams partial text and Codex streams events and completed messages.
Sending shares the question, session conversation, clip and track IDs,
times and notes including normalized rectangles with the selected CLI.
No video frames are attached. Both run in a temporary directory with the
user's CLI configuration. Codex uses read-only mode and Claude has built-in
tools disabled. Studio accepts trim, cut, split, remove_clip, punch_in and
numeric clip gain_db, opacity or grade.temperature changes. Other requests
can receive advice. No agent output is automatically applied.

## Verification

From studio/ run the following local checks.

```sh
cargo test --locked
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked trimmed_sources -- --ignored
cargo test --locked media_roundtrip -- --ignored
cargo test --locked review_commit -- --ignored --nocapture
cargo run --locked --features review-smoke -- --review-smoke
DUKCUT_SMOKE=1 sh demo.sh
```

The review diagnostic opens a synthetic project, saves a note, selects a range,
drags a trim handle, reviews the change, applies, undoes and redoes it,
then moves a clip to another track and adjusts its opacity. It exports the cut,
creates a project, imports the movie, loads a thumbnail and reopens the original.
The diagnostic supplies paths directly without interacting with native dialogs.
The playback diagnostic prints requested and decoded timestamps, frame
count, thumbnails and peaks. Seek latency measures time to receive a matching
buffer before presentation. CPU and resident memory cover Studio only.
GPU utilization is system-wide.

The opt-in command cargo test --locked live_ -- --ignored uses signed-in
provider accounts and sends synthetic requests to both CLIs.
