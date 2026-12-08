# Variants and export presets

One project, several places to post it. A **variant** is the same project
at another size (a 9:16 copy of a 16:9 video, a square one), defined in the
project file itself. An **export preset** (`--for tiktok`) picks the
encoder settings for a platform and checks its limits.

```bash
dukcut render project.json --for youtube                       # project.mp4
dukcut render project.json --variant vertical --for tiktok     # project.vertical.mp4
dukcut check project.json --variant vertical --for shorts      # what the platform will not take
dukcut presets                                                 # every preset and its settings
```

## Variants

Add them under `variants`, by name:

```json
"variants": {
  "vertical": {
    "width": 1080, "height": 1920,
    "focus": [0.4, 0.5],
    "overlay": ["subs"],
    "ops": [
      {"op": "remove_track", "id": "lower_third"},
      {"op": "set", "track": "subs", "fields": {"position": [0, 0.55], "text.size": 0.035}}
    ]
  },
  "square": {"width": 1080, "height": 1080, "fit": "contain", "background": "#101010"}
}
```

| Field | Meaning |
|---|---|
| `width`, `height` | The variant's canvas, even numbers of pixels |
| `fps` | Another frame rate; the project's when omitted |
| `fit` | `cover` (default) fills the canvas and crops what is left over; `contain` shows the whole picture with `background` around it |
| `focus` | With `cover`, the point of the project's picture kept in view, `[x, y]` fractions of it: `[0.5, 0.5]` (default) crops evenly, `[0, 0.5]` keeps the left edge, `[1, 0.5]` the right. It can be keyframes, `t` in timeline seconds, which is what [`reframe`](#reframing-automatically) writes |
| `background` | `"#rrggbb"` or a gradient, shown around the picture with `contain`; the project's background when omitted |
| `overlay` | Ids of tracks drawn straight onto the variant's canvas instead of being fitted with the rest |
| `ops` | [Edit operations](editing.md#edit-operations), applied in order to a copy of the project before it is fitted |
| `note` | Free text. Changes nothing rendered |

The project file is never changed by a variant: its `ops` run in memory each
time the variant is shown, so later edits of the project reach every
variant.

### How a variant is made

1. The variant's `ops` change a copy of the project, in order. An operation
   that fails makes the variant invalid, with the error at
   `/variants/NAME/ops/N`.
2. That copy is resolved as usual, at the project's own size.
3. Its whole picture is drawn into the variant's canvas as one picture,
   fitted as `fit` and `focus` say, the way a clip draws a
   [composition](compositions.md).
4. The tracks named in `overlay` are not part of that picture: they are
   drawn over it, on the variant's canvas, in the variant's coordinates.
   Their `position` and text `size` are fractions of the variant's canvas,
   so set them with `ops` for that canvas.

A variant that enlarges the project, as a 9:16 `cover` of a 16:9 project
does (1.78 times), draws it at the project's own size and enlarges that
picture, so its text and shapes come out a little soft (`dukcut check
--variant` reports them as `upscaled`). Set `DUKCUT_SHARP_VARIANTS=1` for
the final render to draw it for the size it is shown at instead, as other
compositions are: sharp, drawing only the visible window of the enlarged
canvas so the cropped-away sides are not painted. Footage gains nothing
from it; titles, captions and graphics in the fitted picture do. Overlaid
tracks are drawn on the variant's canvas either way.

```bash
DUKCUT_SHARP_VARIANTS=1 dukcut render project.json --variant vertical --for tiktok
```

So the rule for `ops` is: they always edit the project; whether what they
set is measured on the project's canvas or the variant's depends only on
whether the track is in `overlay`. The usual vertical cut is the example
above: the footage is cropped with `cover`, and the captions (`subs`) are
overlaid and moved inside the vertical frame, whole and readable, instead
of being cropped with the picture.

The sound is the project's (after `ops`), mixed the same way. Overlaid
tracks keep their order among themselves, over the fitted picture.

### Using a variant

`render`, `frame`, `sheet`, `check`, `describe`, `markers` and `validate`
take `--variant NAME`. A name the project does not have is an
`unknown_variant` error that lists the names there are.

Without `-o`, `render` writes `<project>.mp4` beside the project file, and
`<project>.<variant>.mp4` for a variant, so a variant never writes over the
main render.

`dukcut check` without `--variant` also makes every variant, cheaply, to
see that its operations apply and its sizes are valid: each problem is an
`invalid_variant` finding. `describe --variant` shows the fitted picture
as one clip, `variant`, on a track of that name at the bottom, with the
project's tracks above it.

Variants are added by editing the project file; the `reframe` edit
writes a variant's `focus`, below.

## Reframing automatically

A fixed `focus` is wrong as soon as the person moves or the shot changes.
The `reframe` edit moves it for you: it finds the subject of the footage,
shot by shot, and writes the variant's `focus` as keyframes that keep it
in the vertical (or square) frame.

```bash
dukcut reframe project.json --variant vertical --sheet plan.png   # look first
dukcut edit project.json '{"op": "reframe", "variant": "vertical"}'
dukcut sheet project.json --variant vertical -o vertical.png      # check the result
```

`dukcut reframe` prints the plan without writing it: each shot's time,
what the frame does, how confident it is and the path of the frame's
middle. `--sheet` draws it on the whole picture, the frame kept in white
and the subject found in yellow, a few frames a shot. That picture is the
quickest way to judge it.

| Field | Meaning |
|---|---|
| `variant` | A variant with `fit: cover`. Without it, the project's own canvas is the frame: each clip's `position` moves its picture instead (a vertical project playing wide footage), and a clip shown whole (`fit: contain`, the default) is made `cover` first |
| `clips`, `track` | The footage to follow; every video clip of the project's own timeline by default. Where several show at once, the one on the highest track is followed |
| `smooth` | 0 (follows closely) to 1 (holds each framing as long as it can); 0.5 by default |

### What it looks at

There is no face detector and no model: the subject is estimated from
the picture, about eight times a second, from three signals.

- **Motion**: what moves once the camera's own motion is taken out (found
  as [`stabilize`](animation.md#stabilizing) finds it). Someone talking
  moves; the wall behind them does not. The strongest signal.
- **Skin colour**: cheap and often right, but biased: it misses skin under
  coloured light and finds wood, sand and beige walls. One vote of three.
- **Contrast**: what differs from its surroundings; finds a lone object on
  a plain background.

The signals are averaged over about a second (a subject stays; noise
does not), with a light preference for the middle and the top of the
picture, where faces are. The subject is the place around the strongest
point; the confidence says how much of what stands out is there, and how
strongly. Shots are cut where the picture cuts (as `dukcut analyze` finds
them, dissolves included) and where clips change.

### What the frame does

Per shot, never across a cut:

| Behaviour | When |
|---|---|
| `locked` | The subject stays inside the dead zone: one framing for the whole shot |
| `pan` | It walks out of it: the frame holds, then pans with limited speed and acceleration, and holds again. A walk is one long pan |
| `cut` | It jumps further than a third of the frame in a moment (or another subject takes over): the frame cuts to the new framing instead of whipping across |
| `centred` | Nothing clear stands out: the frame stays in the middle |

A framing is held for at least half a second to two seconds (with
`smooth`), and the frame does not go somewhere and come back within
twice that. A tall subject, someone from the chest up, sits a little
above the middle, its top kept in. Captions and graphics on tracks the
variant lists in `overlay` are not moved: they are drawn at the
variant's size, over the reframed picture.

### Checking and correcting

The edit's notes give, per shot, what the frame does, its confidence and
how often the subject was inside it, and list the shots to look at:
those under 0.35 confidence or with the subject outside the frame on more
than a tenth of its frames. Look at them with `dukcut frame --variant
vertical --at T` or `dukcut reframe --sheet`. Where it is wrong, set the
focus by hand: edit its keys in the variant (`"focus": [{"t": 12.9, "v":
[0.3, 0.5]}, …]`), or write a fixed `focus` and drop the edit. Applying
`reframe` again replaces the variant's focus.

What it does not know, and where it goes wrong:

- **Faces and who speaks.** Two people far apart: it follows the one that
  moves more, and cuts between them when that changes, which is not
  always who is speaking. The notes say `two subjects`; place those shots
  by hand, using the [transcript](transcripts.md) to see who talks when.
- **Gestures.** A hand brought to the lens outvotes a face; a short one is
  ignored, a long one is followed.
- **Screen recordings.** The subject is what changes on the screen: a
  cursor, a page scrolling, a webcam inset. Often right, sometimes not.
- **Low light and coloured light** weaken the skin vote; a still subject
  on a busy background has only contrast to go on, and low confidence.

The analysis works on the footage at most 128 pixels wide and is kept in
`.dukcut/analysis` beside it, so planning again, or with another `smooth`,
is instant. It decodes every frame of the footage once: a minute of
1080p takes well under a minute, about three times as long as decoding
it alone.

### Recipe: a 16:9 interview into a 9:16 short

```json
"variants": {
  "vertical": {
    "width": 1080, "height": 1920,
    "overlay": ["subs"],
    "ops": [{"op": "set", "track": "subs", "fields": {"position": [0, 0.55], "text.size": 0.04}}]
  }
}
```

```bash
dukcut subtitles project.json                       # captions on the track subs
dukcut edit project.json '{"op": "reframe", "variant": "vertical"}'
dukcut reframe project.json --variant vertical --sheet plan.png   # check the shots it lists
dukcut render project.json --variant vertical --for shorts
```

The footage follows the speaker; the captions, overlaid, stay whole and
readable at the variant's size.

## Export presets

`--for PRESET` on `render` chooses encoder settings for where the video
goes; on `check` it checks that platform's limits. `dukcut presets` lists
them (`--json` for every value):

| Preset | Aspect | Longest | Most fps | Largest | Quality | Sound |
|---|---|---|---|---|---|---|
| `youtube` | 16:9 | 12 h | 60 | 7680x4320 | H.264 crf 18 | AAC 384 kb/s |
| `shorts` | 9:16 | 3 min | 60 | | H.264 crf 20 | AAC 192 kb/s |
| `tiktok` | 9:16 | 10 min | 60 | | H.264 crf 20 | AAC 192 kb/s |
| `reels` | 9:16 | 3 min | 60 | 1080x1920 | H.264 crf 20 | AAC 192 kb/s |
| `x` | any | 2 min 20 s | 60 | 1920x1200 | H.264 crf 20 | AAC 192 kb/s |

Every preset brings the mix to -14 LUFS when the project sets no
`output.loudness` (see [Sound](sound.md)). The limits are those the
platforms published; check their help pages when one matters.

What wins, from strongest:

1. Flags given to `render`: `--codec`, `--crf` (and every other flag).
2. The project's own settings: `output.loudness` and `output.limiter`.
3. The preset.
4. dukcut's defaults.

A preset renders H.264 into `.mp4` (or `.mov`, `.m4v`); another extension is
an error unless `--codec` is given. Its quality applies only when the
codec is the preset's, since every codec has a scale of its own. A preset
never changes the picture's size or frame rate: that is what variants are
for, and `check --for` tells you when one is needed.

Everything a preset changes is part of what the render cache keys hold, so
switching presets encodes again only what differs.

### What `check --for` reports

| Code | Level | Finds |
|---|---|---|
| `preset_aspect` | warning | The picture's aspect is not the platform's: it will be shown with bars or cropped. The hint gives a variant to add |
| `preset_duration` | warning | The video is longer than the platform takes |
| `preset_fps` | warning | A frame rate above what it plays |
| `preset_size` | info | A picture larger than it keeps: it scales it down on upload |
| `preset_chapters` | warning | For `youtube`: fewer than 3 [chapters](markers-and-notes.md#chapters), or one shorter than 10 s, so YouTube shows none |

<!-- nav -->

---

[← Rendering](rendering.md) · [Contents](README.md) · [Generating projects →](templates-and-sdk.md)
