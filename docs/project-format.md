# Project format

Everything dukcut renders comes from one JSON file. This page shows its
shape and lists every field, with a link to the page that explains each one
in depth. New to it? [Getting started](getting-started.md) builds one step
by step.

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

## What a clip can play

Every clip plays exactly one thing:

| A clip with | Plays | Read more |
|---|---|---|
| `asset` | A video, a sound file or an image | [Images](images-and-shapes.md#images), [Speed](speed.md) |
| `text` | Titles, labels and captions, with a look of their own or a shared `style` (outline, box, `letter_spacing`, `shadow`, tabular `digits`), parts in their own font, color and size (`text.words`), animated numbers (`text.number`), and letters, words or lines that come in and go out one after another (`text.animate`) | [Text and captions](text-and-captions.md) |
| `shape` | Rectangles, ellipses, polygons, stars, lines, arrows, SVG paths | [Shapes](images-and-shapes.md#shapes) |
| `scene` | Objects sharing a camera and depth buffer | [3D scenes](scenes.md) |
| `visualizer` | Bars, a waveform or a level that follow the sound | [Sound visualizers](images-and-shapes.md#sound-visualizers) |
| `composition` | A reusable block of clips | [Compositions](compositions.md) |
| `adjustment` | Nothing of its own: it changes what the tracks beneath it show | [Adjustment clips](compositing.md#adjustment-clips) |

## Field reference

| Field | Meaning |
|---|---|
| `output.fps` | A number (`30`, `29.97`) or an exact fraction (`"30000/1001"`) |
| `output.sample_rate` | Audio sample rate, default `48000` |
| `output.background` | `"#rrggbb"` or a [gradient](images-and-shapes.md#gradients) shown where no clip covers the canvas, default black. A gradient can be [animated](images-and-shapes.md#moving-gradients), its keys in seconds from the start. `"transparent"` makes an overlay, rendered into ProRes 4444 `.mov`, VP9 `.webm` or PNG frames (see [Transparent output](rendering.md#transparent-output)) |
| `output.loudness` | Integrated loudness to bring the mix to, in LUFS (see [Sound](sound.md)) |
| `output.limiter` | A peak limiter on the mix, off by default (see [Sound](sound.md)) |
| `output.channels` | `stereo` (default) or `mono`: the mix summed into one channel, before loudness and the limiter (see [Mono output](sound.md#mono-output)) |
| `output.motion_blur` | Motion blur for every clip on a video track without a `motion_blur` of its own: `{}` blurs what moves at a half-frame shutter, in footage too. Off when omitted (see [Motion blur](animation.md#motion-blur)) |
| `tracks` | Bottom to top: later video tracks draw over earlier ones. Clips on one track cannot overlap |
| `track.kind` | `video` clips show their picture and play their own audio; `audio` clips only contribute sound |
| `track.duck` | Lowers the track while other tracks have sound (see [Sound](sound.md)) |
| `track.audio` | Filters, EQ, noise gate, compressor, delay and reverb on the track's summed sound (see [Sound effects](sound.md#sound-effects)), and `crossfade`, seconds the sound crosses over at every hard cut between its clips (see [Fades and crossfades](sound.md#fades-and-crossfades)) |
| `track.language` | The language of the captions on it, e.g. `es`, which cue files exported from it say. Changes nothing rendered (see [Translating subtitles](transcripts.md#translating-subtitles)) |
| `assets` | Media files by id: `{"talk": {"path": "media/talk.mp4"}}`. `transcript` names a transcript of what is said in it (see [Transcripts](transcripts.md)). A path with `%04d` in its file name is a numbered image sequence, played at the asset's `fps` (the project's when omitted; see [Image sequences](images-and-shapes.md#image-sequences)). `url` is an `https://` address `dukcut fetch` downloads the file from, writing its `path`; `sha256` pins what it must be; `fingerprint` (written by `fetch` and `dukcut relink --remember`) is how `dukcut relink` recognizes the file after it moved (see [Media files](media-files.md)) |
| `compositions` | Reusable blocks of clips by id, played with `clip.composition` (see [Compositions](compositions.md)) |
| `styles` | Looks for text clips by id, used with `text.style`; a clip's own fields win (see [Styles](text-and-captions.md#styles)) |
| `fonts` | Font folders and files, relative to the project file, searched for a font named by family (`"font": "Inter Bold"`) after the `fonts` folder beside the project and before the installed fonts (see [Fonts](text-and-captions.md#fonts)) |
| `markers` | Named moments and stretches of the timeline, with notes, that edits keep in place (see [Markers and notes](markers-and-notes.md)). Also on compositions and clips. Those with a `chapter` title are the chapters of the rendered file (see [Chapters](markers-and-notes.md#chapters)) |
| `metadata` | Tags written into the rendered file: `title`, `artist`, `comment`, `date`, `copyright`, each optional; nothing else is written (see [Metadata](rendering.md#metadata)) |
| `note` | Free text on the project, a track, a clip or a composition: intent, a to-do. Changes nothing rendered |
| `variants` | The project at other sizes, by name: `{"vertical": {"width": 1080, "height": 1920}}`, with how it is fitted and edit `ops` of its own, rendered with `--variant` (see [Variants](variants.md)) |
| `check` | What `dukcut check` leaves out: `{"ignore": ["jump_cut", "upscaled:logo"]}` (see [Checking](checking.md)). Changes nothing rendered |
| `clip.asset` / `clip.text` / `clip.shape` / `clip.scene` / `clip.visualizer` / `clip.composition` / `clip.adjustment` | What the clip plays: an asset id, text, a shape, a [scene](scenes.md), a [visualizer](images-and-shapes.md#sound-visualizers) of the sound, a composition id, or `{}` for an [adjustment clip](compositing.md#adjustment-clips) that changes what is beneath it. Exactly one of the seven |
| `clip.start` | Where the clip begins on the timeline |
| `clip.in` | Offset into the asset or composition where playback begins, default `0`. A clip played backwards ends on it |
| `clip.duration` | How long the clip plays |
| `clip.speed` | `2` plays the asset twice as fast, `0.5` at half speed, `0` freezes the frame at `in`, `-1` plays it backwards (see [Speed](speed.md)). Can be animated for a speed ramp |
| `clip.loop` | `true` plays the asset over and over for the clip's whole `duration`, silently (see [Looping](speed.md#looping)) |
| `clip.pitch` | Whether sped-up sound keeps its pitch (`keep`, default) or follows the speed (`shift`) |
| `clip.frames` | How pictures are made where source and output frames do not line up: `nearest` (default) repeats or skips source frames, `blend` mixes them, `flow` follows the motion between them (see [Speed](speed.md)) |
| `clip.crop` | Part of the asset's picture to show, `[x, y, width, height]` as fractions of it: `[0.5, 0, 0.5, 1]` is its right half. Can be animated |
| `clip.fit` | `contain` (default), `cover` or `stretch` |
| `clip.mask` | Shows only the part of the clip inside a shape (see [Masks](compositing.md#masks)) |
| `clip.radius` | Rounds the picture's corners, as a fraction of the canvas height at scale `1`; a large value makes a square picture round. Can be animated |
| `clip.scale` | Size multiplier applied after `fit`, default `1`. A single number scales both axes, or `[x, y]` scales each axis independently; negative values mirror that axis (`[-1, 1]` flips horizontally, `[1, -1]` flips vertically). Can be animated. On an [adjustment clip](compositing.md#adjustment-clips) it scales or flips everything beneath it |
| `clip.position` | Center offset from the canvas center; `[1, 1]` is the bottom-right corner. Can be animated. On an adjustment clip it moves everything beneath it |
| `clip.anchor` | Pivot for `scale` and `rotation`, relative to the picture's center: `[-1, -1]` is top-left, `[0, 0]` center (default), `[1, 1]` bottom-right. Can be animated. On an adjustment clip it sets the pivot on the canvas |
| `clip.opacity` | `0` to `1`, default `1`. Can be animated |
| `clip.plane` | Project a picture or composition through a [perspective camera](animation.md#perspective-planes). Omit for a fixed screen overlay |
| `clip.rotation` | Turns the picture about its `anchor` (its center by default), in degrees clockwise, default `0`. Can be animated. On an adjustment clip it turns everything beneath it about its `anchor` |
| `clip.shake` | Jitters the picture like a shaken camera: `{"amount": 0.02, "frequency": 12, "rotation": 0, "scale": 0, "seed": 0}`, `{}` being those defaults; `amount`, `rotation` and `scale` can be animated. On an adjustment clip it shakes everything beneath it (see [Shake](animation.md#shake)) |
| `clip.motion_blur` | Blurs what moves during each frame along its way, as a camera's open shutter would: what the clip moves (`scale`, `position`, `rotation`, `shake`; on an adjustment clip, everything beneath it) and, with `footage`, what moves inside a video. `{"shutter": 0.5, "footage": true}`, `{}` being those defaults; `shutter` from `0` to `2`, can be animated. Takes the place of `output.motion_blur`; `{"shutter": 0}` turns that off (see [Motion blur](animation.md#motion-blur)) |
| `clip.shadow` | A soft shadow under the clip (see [Shadows](compositing.md#shadows)) |
| `clip.grade` | Color correction: brightness, contrast, gamma, saturation, hue, white balance, curves and a `.cube` LUT (see [Color and effects](color-and-effects.md)) |
| `clip.effects` | Lens distortion, RGB split, sharpen, glow, vignette, blurs (out of focus, directional, zoom and spin), a mosaic, glitches, scan lines and film grain (see [Color and effects](color-and-effects.md#effects)) |
| `clip.chroma_key` | Makes a color of the picture transparent: a green or blue screen (see [Chroma key](compositing.md#chroma-key)) |
| `clip.luma_key` | Makes the dark (or bright) parts of the picture transparent: smoke or sparks shot on black, a white background (see [Luma key](compositing.md#luma-key)) |
| `clip.matte` | Shows the picture only where another video track draws, which is then not drawn itself: `{"track": "title", "from": "alpha", "invert": false}` (see [Track mattes](compositing.md#track-mattes)) |
| `clip.blend` | How the picture combines with what is beneath it: `normal` (default), `multiply`, `screen`, `overlay`, `soft_light`, `darken`, `lighten`, `add`, `difference` (see [Blend modes](compositing.md#blend-modes)) |
| `clip.fade_in`, `clip.fade_out` | Seconds over which picture and sound fade at the clip's edges; `audio.curve` shapes the sound's |
| `clip.transition` | How the clip comes in from the one that ends where it starts (see [Transitions](transitions.md)) |
| `clip.gain_db` | Volume change in decibels, default `0`. Can be animated |
| `clip.mute` | Silence the clip's own audio |
| `clip.audio` | Noise reduction, which channels of the source play, filters, EQ, noise gate, compressor and pan of the clip's sound (see [Sound effects](sound.md#sound-effects)). `audio.pan` can be animated. `audio.crossfade` and `audio.split` cross the sound over, or move where it cuts, at the cut from the clip before (a J-cut or an L-cut), apart from the picture; `audio.curve` is the shape of its fades (see [Fades and crossfades](sound.md#fades-and-crossfades)) `audio.channels` also picks channels of a source with more (`1`, `"center"`, `[1, 2]`) and `audio.stream` one of several audio streams (see [Channels and streams](sound.md#channels-and-streams)) |

Clip edges snap to the nearest output frame. The output's format is chosen
when rendering, not in the project (see [Output formats](rendering.md#output-formats)).

<!-- nav -->

---

[← Working with an agent](working-with-an-agent.md) · [Contents](README.md) · [Text and captions →](text-and-captions.md)
