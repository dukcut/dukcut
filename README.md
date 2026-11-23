# dukcut
Blazing-fast, AI-native programmatic video rendering engine.

## Build

Requires Rust (stable) and, on Debian/Ubuntu:

```bash
apt-get install -y pkg-config clang libclang-dev nasm mesa-vulkan-drivers \
  libavcodec-dev libavformat-dev libavutil-dev libavfilter-dev libavdevice-dev \
  libswscale-dev libswresample-dev
```

```bash
cargo build --release
cargo test
```

## Usage

```bash
dukcut probe clip.mp4                       # duration and stream properties
dukcut analyze clip.mp4                     # silences and shot changes
dukcut validate project.json                # check a project without rendering
dukcut render project.json -o out.mp4       # render it
dukcut render project.json -o part.mp4 --range 2.5:10
dukcut render project.json -o out.mp4 --reencode   # never copy source video
```

Add `--json` to any command for machine-readable output. Exit status is `0` on
success, `2` when the project or an edit is invalid (each problem is printed
with a stable code, a JSON pointer to the offending value and a suggested fix)
and `1` for any other failure.

## Iterating on a project

These commands let an agent edit, look and correct without re-reading the
project or rendering it.

```bash
# Edit: one operation or an array, applied all or nothing
dukcut edit project.json '{"op":"trim","clip":"c3","tail":0.4,"ripple":true}'
dukcut edit project.json '[{"op":"cut","start":12,"end":14.5}]' --preview cut.png
dukcut undo project.json
dukcut redo project.json

# Read only the part that matters
dukcut describe project.json                # whole timeline, compact
dukcut describe project.json --at 12.5      # what plays at an instant
dukcut describe project.json --clip c3      # one clip, with its spare source
dukcut describe project.json --range 10:20
dukcut diff old.json new.json --image cmp.png

# Look
dukcut frame project.json --at 12.5 -o f.png --width 640
dukcut sheet project.json -o sheet.png --count 12       # frames spread evenly
dukcut sheet project.json -o cuts.png --cuts            # before/after each cut

# Lint: gaps, black pictures, audio clipping, long silences, text off the picture
dukcut check project.json
```

`edit` validates the result before saving; if anything is wrong, nothing is
written. Its reply lists only what changed:

```
~ c1 duration 4.0 -> 3.0
~ c2..c3 (2 clips) moved -1.000s
ok  3 tracks, 5 clips, 9.000s, 270 frames, 1920x1080 @ 30 fps
```

| Operation | Effect |
|---|---|
| `add_asset`, `remove_asset` | Register or drop a media file |
| `add_track`, `remove_track` | Add a track (on top, or at `index`) or remove one with its clips |
| `add_clip` | Add a clip to a track; an id is assigned when omitted |
| `remove_clip` | Remove a clip; `ripple` closes the gap |
| `move_clip` | Change a clip's `start` and/or `track` |
| `trim` | Remove `head`/`tail` seconds from a clip (negative extends); `ripple` keeps what follows adjacent |
| `split` | Split a clip in two at a timeline time |
| `set` | Set any clip fields; `null` resets one to its default |
| `set_output` | Set output fields |
| `cut` | Delete a time range from every track and close the gap |

`dukcut schema` prints the JSON Schema of the project format and
`dukcut schema --ops` that of the operations. Undo history lives in `.dukcut/`
next to the project and also captures changes made to the file by hand.

Pictures carry their own labels (time and topmost clip), and `--preview` /
`--image` put the state before an edit on the top row and after it below.

## Project format

A project is a JSON file. Times are decimal seconds; asset paths are relative
to the project file. Unknown fields are rejected.

```json
{
  "version": 1,
  "output": {"width": 1920, "height": 1080, "fps": 30, "background": "#101018"},
  "assets": {
    "interview": {"path": "media/interview.mp4"},
    "music": {"path": "media/music.mp3"}
  },
  "tracks": [
    {"id": "v1", "kind": "video", "clips": [
      {"id": "c1", "asset": "interview", "start": 0, "in": 5, "duration": 4},
      {"id": "c2", "asset": "interview", "start": 4, "in": 15, "duration": 3}
    ]},
    {"id": "m", "kind": "audio", "clips": [
      {"id": "song", "asset": "music", "start": 0, "duration": 7, "gain_db": -12}
    ]}
  ]
}
```

| Field | Meaning |
|---|---|
| `output.fps` | A number (`30`, `29.97`) or an exact fraction (`"30000/1001"`) |
| `output.sample_rate` | Audio sample rate, default `48000` |
| `output.background` | `"#rrggbb"` shown where no clip covers the canvas, default black |
| `tracks` | Bottom to top: later video tracks draw over earlier ones. Clips on one track cannot overlap |
| `track.kind` | `video` clips show their picture and play their own audio; `audio` clips only contribute sound |
| `clip.asset` / `clip.text` | What the clip plays: an asset id, or text (see below). Exactly one of the two |
| `clip.start` | Where the clip begins on the timeline |
| `clip.in` | Offset into the asset where playback begins, default `0` |
| `clip.duration` | How long the clip plays |
| `clip.fit` | `contain` (default), `cover` or `stretch` |
| `clip.scale` | Size multiplier applied after `fit`, default `1`. Can be animated |
| `clip.position` | Center offset from the canvas center; `[1, 1]` is the bottom-right corner. Can be animated |
| `clip.opacity` | `0` to `1`, default `1`. Can be animated |
| `clip.fade_in`, `clip.fade_out` | Seconds over which picture and sound fade at the clip's edges |
| `clip.gain_db` | Volume change in decibels, default `0`. Can be animated |
| `clip.mute` | Silence the clip's own audio |

Clip edges snap to the nearest output frame. Output is H.264 video with stereo
AAC audio.

### Images

An asset can be an image (PNG, JPEG, …). It shows for as long as the clip
lasts, and transparency in the image is kept, so a PNG logo can sit over
footage.

### Text

```json
{"id": "title", "start": 1, "duration": 3, "position": [0, -0.1], "fade_in": 0.5,
 "text": {"content": "Hello", "size": 0.12, "color": "#ffe066"}}
```

| Field | Meaning |
|---|---|
| `text.content` | The words. Line breaks are kept; long lines wrap |
| `text.size` | Letter height as a fraction of the canvas height, default `0.06` |
| `text.color` | `"#rrggbb"`, default white |
| `text.font` | A `.ttf`/`.otf` file relative to the project; a system sans-serif font when omitted |
| `text.align` | `left`, `center` (default) or `right` |
| `text.max_width` | Widest a line may be, as a fraction of the canvas width, default `0.9` |
| `text.background` | Color of a box behind the text |
| `text.background_opacity` | How opaque that box is, default `0.6` |

Text is centered on the clip's `position` and takes `scale`, `opacity`, fades
and animation like any other clip. `dukcut subtitles project.json subs.srt`
turns an `.srt` file into one text clip per subtitle on its own track.

### Animation

`scale`, `position`, `opacity` and `gain_db` accept keyframes instead of a
single value. `t` is in seconds from the start of the clip; `ease` shapes the
move to the next key (`linear`, `in`, `out`, `in_out`, or `hold` to jump).

```json
"position": [{"t": 0, "v": [-1.3, 0]}, {"t": 0.8, "v": [0, 0], "ease": "out"}],
"opacity": [{"t": 0, "v": 0}, {"t": 0.5, "v": 1}]
```

A dissolve between two clips is two clips on different tracks that overlap,
the upper one with a `fade_in`. Edits keep animations in place on the
timeline: trimming or splitting a clip shifts its keyframes to match.

## Stream copy

When rendering to `.mp4`, `.mov` or `.m4v`, stretches of the timeline that
would show a source's frames unchanged are copied instead of re-encoded. A
stretch qualifies when a single clip fills the canvas at full opacity with
nothing drawn over it, and its source is 8-bit 4:2:0 H.264 in an MP4/MOV file
with the same size and constant frame rate as the output.

Cuts stay frame-accurate: only whole groups of pictures are copied, and the
frames between a cut and the nearest keyframe are re-encoded, as are fades. Audio is always
mixed and encoded. Copied video keeps the source's quality, so `--crf` and
`--preset` only affect the re-encoded parts. `render` reports how many frames
were copied; `--reencode` turns copying off.

## Fast re-renders

Rendering to `.mp4`, `.mov` or `.m4v` works in pieces of at most two seconds,
each starting at a keyframe. Pieces are encoded in parallel, one per core, and
kept in `.dukcut/cache` next to the project.

A piece is identified by what it shows (sources, settings, encoder options),
not by where it sits on the timeline. After an edit, the next render encodes
only the pieces whose content changed; an edit that just shifts later clips
leaves their pieces valid. `render` reports where the frames came from:

```
rendered  out.mp4  10.000s, 300 frames (30 encoded, 270 from cache) in 2.78s
```

The cache is trimmed to 2 GB after each render, least recently used first.
`--no-cache` renders without reading or keeping it, and `--workers N` limits
how many pieces are encoded at once.

## Compositor benchmark

```bash
cargo run --release -p dukcut-render --example bench
```
