# Compositions

A composition is a reusable block of clips, like a lower third defined once
and shown for every speaker with their own name: the project file's version
of a nested sequence or a precomp.

A composition is a block of clips with a timeline of its own: a lower
third, an intro, a few clips that should move together. It is defined once
under `compositions` and played by any number of clips with `composition`:

```json
"compositions": {
  "lower_third": {
    "params": {"name": "Name", "role": ""},
    "tracks": [
      {"id": "lt_band", "kind": "video", "clips": [
        {"id": "lt_box", "shape": {"size": [0.5, 0.16], "color": "#101418", "radius": 0.03},
         "start": 0, "duration": 4, "position": [-0.42, 0.7], "opacity": 0.85}]},
      {"id": "lt_words", "kind": "video", "clips": [
        {"id": "lt_name", "text": {"content": "${name}\n${role}", "size": 0.05, "align": "left"},
         "start": 0.3, "duration": 3.7, "position": [-0.42, 0.7], "fade_in": 0.2}]}
    ]
  }
},
"tracks": [
  {"id": "v1", "kind": "video", "clips": [{"id": "talk", "asset": "talk", "start": 0, "duration": 30}]},
  {"id": "titles", "kind": "video", "clips": [
    {"id": "ana", "composition": "lower_third", "params": {"name": "Ana Ruiz", "role": "Product lead"},
     "start": 2, "duration": 4, "fade_out": 0.3,
     "position": [{"t": 0, "v": [-1.2, 0], "ease": "out"}, {"t": 0.4, "v": [0, 0]}]},
    {"id": "luis", "composition": "lower_third", "params": {"name": "Luis Vega"}, "start": 14, "duration": 4}
  ]}
]
```

## Fields

| Field | Meaning |
|---|---|
| `compositions.<id>.tracks` | Its tracks, bottom to top, written like the project's. Times start at `0`; it lasts until its last clip ends |
| `compositions.<id>.params` | Words that change from one use to the next, each with its default. `text.content` and `text.highlight` inside show one with `${name}` |
| `clip.composition` | Id of the composition the clip plays |
| `clip.params` | Values for its params; the rest keep their defaults |
| `clip.in` | Offset into the composition where playback begins, default `0` |

## How it is drawn and heard

A composition is as large as the output and transparent wherever its clips
draw nothing. The clip that plays it treats all of it as one picture and one
sound: `scale`, `position`, `rotation`, `opacity`, `crop`, `radius`, `shadow`,
`grade`, `effects`, fades and its `transition` apply to the whole, and
`gain_db`, `mute` and `audio` to everything it plays. A group at half opacity is half
of the finished picture: clips inside that cover each other do not show
through. Clips inside with a `blend` mode and adjustment clips inside see
only the composition's own clips, never what is under it. On an `audio`
track the clip only contributes the composition's sound.

Shown larger than the output, by its `scale` or a `crop` (or a variant's
fit, with `DUKCUT_SHARP_VARIANTS=1`: see [Variants](variants.md)), a
composition is drawn on a canvas as much larger, in steps of √2 and at
most twice the output's size each way, so the text and shapes inside are
drawn, and its media read, for the size they are shown at: a push on a
composition stays sharp up to a `scale` of about 3, past which what it
holds is enlarged with it (`dukcut check` reports that as `upscaled`). A
composition inside it shares that canvas, and is enlarged with it once the
outer one has used it up. Only the visible window of a zoomed or cropped
composition is allocated and painted when no outer spatial effect or inner
adjustment/transition needs the full frame, keeping pushes and sharp
variants near the cost of one canvas.

## Rules

Rules: clip and track ids are unique across the project and all its
compositions, so edits reach a clip inside a composition by its id.
A composition can play other compositions, and pass a param on
(`"params": {"name": "${name}"}`), but not itself. A clip can play at most as much as the
composition holds (`in` + `duration`), and a transition needs the composition
to go on past the clip's edge like any source. `speed` does not apply to a
clip that plays a composition, and tracks inside one cannot `duck` (they can
have `audio`). `${`
followed by a name that is not a param is an error.

## Turning clips into a composition

The `group` edit turns existing clips into a composition
(`{"op": "group", "clips": ["band", "name"], "composition": "title"}`) and
leaves one clip playing it in their place, on the topmost of their tracks.
It refuses adjustment clips and clips with a `blend` mode: inside the
composition they would see only its clips, and the picture would change.
Templates fill a whole project file before it exists; compositions are part
of the project, so both can be used together.

<!-- nav -->

---

[← Speed](speed.md) · [Contents](README.md) · [Sound →](sound.md)
