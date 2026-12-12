# Project format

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

```sh
dukcut schema > project.schema.json
dukcut validate project.json
```
