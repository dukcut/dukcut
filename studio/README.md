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
  fallback. Studio requests the current frame first. For timelines longer
  than five seconds, it also prepares a two-second segment around the playhead.
  Playback may stop at the end of that segment until the full preview is ready.
  Composite playback uses up to 1280 pixels on the long edge. Export keeps
  the project resolution.
- F toggles a video-only view. Esc returns to the editor. Space toggles
  playback. Home and End jump to the first and last frames. Moving over
  the timeline shows the time without moving the playhead.

## Projects and media

Launch without an argument to see the project chooser and up to ten recent
projects, most recently opened first. Click a project to reopen it.
Remove only forgets its entry. Studio records successfully created or opened
project paths in `~/Library/Application Support/DukCut Studio/recent.json`.
The list starts empty. Opening a project by path skips the chooser.
If you move a project, use Open project to locate it again.

- Cmd+N runs `dukcut init` in a new folder. The project screen lists every
  video in `videos/<name>/project.json`. Edit brief saves shared instructions
  in `STUDIO-BRIEF.md` at the project root for the agent to read on each turn.
  New video runs `dukcut init --video <name>` and opens the new timeline.
  Click a video to edit it, then Project to return to the list. Each video
  keeps its own draft, chat, marks and edits. Opening a JSON directly
  skips the list. Refresh picks up videos added outside Studio.
- Project chat has its own agent, model, conversation and draft in
  `.dukcut/studio/STUDIO-BRIEF.md.chat.json` under the project root.
  It uses the shared brief, style and video inventory. Review and edit a
  proposed brief before saving it, or cancel to keep the existing brief.
  Videos receive saved instructions on their next agent turn. Timeline
  edits and actual output changes stay in the individual video editor.
- Open the first video to start setup in chat.
  Choose quick, guided or in-depth setup and send your preferences. Apply
  saves output settings, STYLE.md and videos/<name>/NOTES.md. The first
  import replaces the untouched example clip. Cmd+O opens a folder or JSON. Save an open note before switching projects. Studio saves chat locally in
  `.dukcut/studio/<project filename>.chat.json` alongside the notes. The
  file contains plain text, including the draft and previous messages.
  Pending proposals require a fresh review after restarting. Studio never replaces an existing project via New.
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
2. Press M to write a timed note, or draw freely on the video. Click **Citar**
   beside the stroke or in Notes to attach one region to the next message.
   A new citation replaces the previous one. × detaches without resolving.
   Resolved notes disappear from the video and timeline. Use **Ocultar
   resueltas** to hide them in Notes and **Mostrar resueltas** to find them.
   Click its entry in Notes to add a comment. Enter saves, Esc cancels text entry. Click a time to revisit a
   note. Resolve or reopen it independently of an edit. Outside the composer,
   Backspace deletes the most recent note. Use Eliminar beside a new stroke
   or on an individual Notes entry. Deshacer eliminación in Notes restores
   the last deletion until another deletion or a project switch. Notes are saved atomically in
   .dukcut/studio/<project filename>.notes.json at absolute timeline times.
   They do not follow ripple edits. Avoid concurrent note editors.
3. Switch between Codex and Claude Code above the composer. Enter focuses the composer.
   The macOS text view wraps and scrolls long drafts. Click to place the
   caret, drag to select or use Cmd+A. Cmd+Z and Shift+Cmd+Z edit the
   draft history independently of the timeline. Shift+Enter adds a line,
   Enter sends and Esc returns focus to Studio. Notes have a separate
   editor so the chat draft stays intact while editing a note.
   Drafts are stored separately for each project.
4. Review opens the proposed frame when available. Choose Antes or Después
   to switch versions, or Dividir and drag the divider. The arrows step
   through up to four sampled times. Vídeo or Escape returns to the current
   cut. Expand the details to inspect the operation list and dry-run diff. Apply saves the entire validated batch with a revision guard.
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
use the still comparison. Copiar detalles includes the operations.

For original illustrations, cite a region and describe the subject in chat.
The illustrate operation builds up to 32 filled SVG paths in one transparent
composition. Layers can rotate independently using local keyframes. The
timeline shows one clip for the drawing. Review the still before Apply and
play the result to check motion. No external image generator is required.

Title edits use the text, clip ID, position and time on each top-level track,
including the initial placeholder. Studio checks named removals against the
resulting layers and lists remaining text in the affected ranges. Moving a
title updates its position in place. New labels share a Studio label track
when their times do not overlap. Inspector → Remove empty tracks previews
cleanup before Apply. Tracks with notes, language, audio processing, ducking
or matte dependencies are protected. Text embedded in footage is outside
this layer-based check.

Studio starts Codex with --ignore-user-config to skip unrelated MCP startup.
This retains the local login but skips custom config.toml settings, including
model and provider overrides. Use a Codex CLI supporting that option.

Open the model button above the composer to query both installed CLIs.
Choose a provider, type to filter models and mark favorites with the star.
Select a reasoning level supported by the highlighted model. Auto delegates
reasoning to the CLI. Confirm with Usar modelo or press Esc to cancel.
Favorites, model and reasoning choices are saved per project.
Studio gets Codex models from app-server model/list and Claude Code models
from its stream-json initialization response. Duplicate aliases are collapsed.
Default leaves the choice to the CLI. A specific choice passes --model on
every following turn. Each project remembers both model selections.
Changing agents keeps the draft, citation and conversation. The next send
shares the existing conversation with the newly selected provider. The
change separators are display-only. No T3 Code settings are read or changed.

Sign in to the selected CLI before use. Codex is the default. Claude Code
streams partial text and Codex streams events and completed messages.
Clicking an emoji sends feedback immediately to the selected agent,
including the referenced message and conversation. It preserves the draft
and citation. Use Responder to quote a specific turn with a typed reply.
Sending shares the question, saved conversation, clip and track IDs,
title text and positions, times, unresolved comments, cited coordinates, STYLE.md and the current
video’s NOTES.md with the selected CLI. A citation sends the corresponding
frame with the selected stroke in red and a clean crop for an area selection.
Studio renders the saved composition at up to 1024 pixels on the long edge.
Frame citations are temporary and never baked into exports.
Chat runs oldest to newest and displays Markdown locally.

A public HTTPS link typed in chat starts research on the first eligible
URL. Studio uses Node.js and Google Chrome in a fresh profile to capture
the page and up to one related page on the same origin. It drops query
strings and fragments for capture. External assets may be missing.
The selected provider receives screenshots, visible text, public code
examples, metadata and computed styles alongside the original prompt.
Avoid pasting private links or credentials. The original prompt is sent
unchanged. Include “no navegues” to skip the research step.
Screenshots stay under `.dukcut/studio/<filename>.references/`.
Research enables Codex web search or Claude WebSearch. Explicit requests
such as “busca en la web” also enable search without a link.

Agent replies can include captured pages, vector sketches, color swatches
and local type specimens. Select one choice in each group and send them
together, or type a custom response to supplement the selected choices.
Visual examples in chat do not alter the video.
Both agents run in a temporary directory with the
user's CLI configuration. Codex uses read-only mode and Claude has built-in
tools disabled except for search during research. Studio accepts trim, cut, split, remove_clip, punch_in, text overlays and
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
# Isolate native drag, overlay alignment, saved stroke and citation.
DUKCUT_LASER_TEST=1 cargo run --locked --features review-smoke -- --review-smoke
# Paused video, 250 keystrokes, wheel scrolling and a long insertion.
# Set DUKCUT_TYPING_BURST=1 for 12 ms intervals instead of 60 ms.
DUKCUT_COMPOSER_TEST=1 cargo run --locked --features review-smoke -- --review-smoke
DUKCUT_SMOKE=1 sh demo.sh
# Create and then reopen a recent project with isolated history.
d=$(mktemp -d)
DUKCUT_RECENT_TEST="$d" cargo run --locked --features review-smoke
DUKCUT_RECENT_TEST="$d" cargo run --locked --features review-smoke
```

The review diagnostic opens a synthetic project, saves a note, selects a range,
drags a trim handle, reviews the change, applies, undoes and redoes it,
then moves a clip to another track and adjusts its opacity. It exports the cut,
creates a project, imports the movie, loads a thumbnail and reopens the original.
It also switches agents and clicks a model from the other CLI's catalog.
That CLI must be available. The diagnostic sends no chat prompts.
The diagnostic supplies paths directly without interacting with native dialogs.
The playback diagnostic prints requested and decoded timestamps, frame
count, thumbnails and peaks. Seek latency measures time to receive a matching
buffer before presentation. CPU and resident memory cover Studio only.
GPU utilization is system-wide.

The opt-in command cargo test --locked live_ -- --ignored uses signed-in
provider accounts and sends synthetic requests to both CLIs.
