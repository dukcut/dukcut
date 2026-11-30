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
| `focus` | With `cover`, the point of the project's picture kept in view, `[x, y]` fractions of it: `[0.5, 0.5]` (default) crops evenly, `[0, 0.5]` keeps the left edge, `[1, 0.5]` the right |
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

Variants are added by editing the project file; there is no edit
operation for them yet.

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
