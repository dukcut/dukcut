# Images and shapes

Besides video, a clip can show a still image (PNG, JPEG, SVG…) or a shape
that dukcut draws itself: a band behind a caption, a badge, an arrow, an icon
pasted in as SVG path data, filled with a color or a gradient.

## Images

An asset can be an image (PNG, JPEG, …). It shows for as long as the clip
lasts, and transparency in the image is kept, so a PNG logo can sit over
footage.

An `.svg` file is an image too, with everything it holds: strokes,
gradients, groups, text (in fonts this machine has). It is drawn into
`.dukcut/svg` next to the project at the size it is shown at (including
when scaled up or inside an enlarged composition, capped at 8192 pixels
on the longest side), so it stays sharp at any `fit` and zoom. Its size
is the `width` and `height` of the SVG (or its `viewBox`).

### SVG layers

Give an asset `svg_layer` to draw a single element or group by its unique
XML id, with its original document coordinates and ancestor transforms.
Multiple assets can use the same file. Place them on different tracks to
keyframe their position, opacity, rotation and effects independently.

```json
"assets": {
  "art": {"path": "poster.svg", "svg_layer": "drawing"},
  "title": {"path": "poster.svg", "svg_layer": "type"}
}
```

Use an uncompressed UTF-8 SVG. Keep shared paint, masks and references
in `defs`. Selection removes drawing siblings before rendering, so
selectors depending on sibling order and references to discarded
elements can change appearance. Select a visible instance of a symbol
by its `use` element. A missing or duplicate id is an error.

## Animated images

An animated GIF, PNG (APNG) or WebP is a video source: it lasts as long as
its frames add up to, each frame is shown for its own delay, and its
transparency is kept, so a sticker or a reaction can sit over footage. A
file with a single frame is a still image. These files are timed frame by
frame by design, so `probe` and `check` do not call them variable frame
rate. Animated WebP is decoded by dukcut itself (FFmpeg reads only single
WebP pictures); a file it cannot decode is reported as
`animation_undecodable`.

They are short and meant to repeat: set `"loop": true` on the clip and
it plays the animation over and over for its whole `duration` (see
[Looping](speed.md#looping)).

```json
"assets": {"party": {"path": "stickers/party.gif"}},
...
{"id": "sticker", "asset": "party", "start": 2, "duration": 6, "loop": true,
 "scale": 0.3, "position": [0.6, -0.6]}
```

## Image sequences

A numbered image sequence, as motion graphics tools export it, is an
asset whose file name holds `%d`, or `%04d` for numbers padded to four
digits: `frames/shot_%04d.png` plays `shot_0001.png`, `shot_0002.png`, ...
as video. It starts at the lowest number present, and plays at the asset's
`fps`, the project's `fps` when it has none:

```json
"assets": {"title": {"path": "ae/title_%04d.png", "fps": 24}}
```

It lasts as many frames as there are files, at that rate. The frames can be
any picture dukcut reads (PNG, JPEG, WebP, TIFF, EXR, ...), with their
transparency kept, so a PNG sequence rendered with alpha is an overlay.
Every file must have the size of the first, and the numbers must follow
on without a gap: a missing file is reported as `sequence_gap`, naming it,
and a frame of another size or one that cannot be read as
`sequence_unreadable`. Replacing any file of the sequence renders the
frames that show it again (the cache looks at how many files there are,
their total size and the newest modification time). `fps` on an asset that
is one file is an error.

## Shapes

```json
{"id": "band", "start": 1, "duration": 3, "position": [0, 0.7], "opacity": 0.85,
 "shape": {"size": [0.5, 0.16], "color": "#101418", "radius": 0.03}}
```

| Field | Meaning |
|---|---|
| `shape.kind` | `rect` (default), `ellipse`, `polygon`, `star`, `line`, `arrow` or `path` |
| `shape.size` | Width and height as fractions of the canvas width and height. For `rect`, `ellipse`, `polygon`, `star` and `path`. Can be animated |
| `shape.color` | `"#rrggbb"`, default white. Can be animated |
| `shape.fill_opacity` | Opacity of the interior fill, `0` (clear, outline only) to `1` (default). Can be animated |
| `shape.gradient` | Fills the shape with a [gradient](#gradients) instead of `color` (not both) |
| `shape.radius` | Corner rounding of a rectangle, a polygon or a star, as a fraction of the canvas height. Can be animated |
| `shape.outline` | Width of a border, as a fraction of the canvas height. Can be animated |
| `shape.outline_color` | Color of the border, default black |
| `shape.points` | The points a `line` or an `arrow` goes through, two or more, in the coordinates of `position`: `[-1, -1]` is the top-left corner of the canvas, `[1, 1]` the bottom-right one |
| `shape.width` | Thickness of a `line` or an `arrow`, as a fraction of the canvas height, default `0.01`. Can be animated |
| `shape.trim_start`, `shape.trim_end` | Where along a `line`, `arrow`, or closed shape's `outline` the stroke begins (`0`, default) and ends (`1`, default). Can be animated for progressive stroke reveals and progress rings |
| `shape.marker_radius` | Dot at the visible end of a `line`, in canvas heights, 0 to 0.25. Uses the stroke's color and follows its trim |
| `shape.morph_to`, `shape.morph` | Target SVG path and animated fraction from 0 (original) to 1 (target). Match commands, contours and arc subdivisions. Both use the original view box |
| `shape.trim_offset` | Shifts the trimmed stroke window along the path (wraps seamlessly around closed outlines for spinning rings). Default `0`. Can be animated |
| `shape.path` | What a `path` draws: SVG path data, the `d` of a `<path>` |
| `shape.view` | The part of the path's own coordinates that `size` holds, `[x, y, width, height]`, like an SVG `viewBox`. The box around the path when omitted |
| `shape.fill_rule` | `nonzero` (default) or `evenodd`, as in SVG |
| `shape.sides` | Sides of a `polygon` (default `6`) or points of a `star` (default `5`), `3` to `100` |
| `shape.inner` | How far a `star`'s inner corners are from its middle, as a fraction of its points' distance, above `0` and below `1`, default `0.4`: smaller is spikier |

A shape is one color or a gradient: a band behind a caption, a full-canvas
card, a dot, a badge. Like text it is centered on `position` and takes `scale`, `opacity`,
fades and animation, and is drawn for the size it is shown at, so it stays
sharp scaled up. A clip has exactly one of `asset`, `text`, `shape`,
`visualizer`, `composition` and `adjustment`.
The border is drawn inside the shape's edge, so it does not change the
shape's size, and follows rounded corners and ellipses.

```json
{"id": "pointer", "start": 2, "duration": 3,
 "shape": {"kind": "arrow", "points": [[-0.5, 0.4], [0.2, -0.1]], "width": 0.012, "color": "#ffd400"}}
{"id": "star", "start": 2, "duration": 3, "position": [0.7, -0.6],
 "shape": {"kind": "path", "size": [0.2, 0.2], "color": "#ffd400",
           "path": "M12 2l3.1 6.3 6.9 1-5 4.9 1.2 6.8L12 17.8 5.8 21l1.2-6.8-5-4.9 6.9-1z"}}
```

A `line` is a stroke through its `points`, with round ends and corners; an
`arrow` is a line with a head at its last point. They are placed by their
points rather than by `size`: `position` moves them from there, and `scale`
and `rotation` work about their middle. A `path` fills SVG path data (every
command, curves and arcs included), so the `d` of an icon or a logo can be
pasted in. It keeps its proportions and is as large as fits in `size`. To
build a drawing from several paths of one SVG, give each its own clip with
the same `size`, `position` and `view` (the SVG's `viewBox`), so they line
up. `outline` works on all of them. Only fills are drawn: for strokes or a
whole drawing, use the `.svg` file as an asset.

```json
{"id": "badge", "start": 0, "duration": 3, "position": [0.6, 0],
 "shape": {"kind": "star", "size": [0.25, 0.4], "sides": 5, "inner": 0.45, "radius": 0.005,
           "outline": 0.006, "outline_color": "#ffffff", "gradient": {"stops": ["#ffe066", "#ff8a00"]}}}
```

A `polygon` is regular, with a corner at the top: `"sides": 3` is a
triangle pointing up, `6` a hexagon with flat sides left and right. A
`star` has `sides` points, one at the top. Both keep their proportions and
are as large as fits in `size` (centered in it), so they stay regular on any
canvas; `radius` rounds every corner, the inner ones of a star included, and
`outline`, masks, shadows and the rest work as on any shape.

### Gradients

```json
"gradient": {"stops": ["#ff512f", "#dd2476"]}
"gradient": {"angle": 90, "stops": ["#ff512f", {"at": 0.3, "color": "#f09819"}, "#dd2476"]}
"gradient": {"kind": "radial", "center": [0.5, 0.4], "stops": ["#ffffff", "#1e1e2e"]}
"gradient": {"stops": [{"color": "#000000", "opacity": 0}, {"color": "#000000", "opacity": 0.8}]}
"gradient": {"angle": [{"t": 0, "v": 120}, {"t": 30, "v": 240}], "stops": ["#1e1e2e", "#3a1c71", "#d76d77"]}
```

| Field | Meaning |
|---|---|
| `gradient.kind` | `linear` (default) or `radial` |
| `gradient.stops` | Two or more colors from the start of the gradient to its end: `"#rrggbb"`, or `{"at": 0.3, "color": "#rrggbb", "opacity": 0.5}`. Stops without `at` are spread evenly between their neighbours (the first at `0`, the last at `1`), as in CSS; two at one place make a hard edge |
| `stop.at` | Where the stop lies, `0` to `1`, in order. Can be animated |
| `stop.color` | `"#rrggbb"`. Can be animated |
| `stop.opacity` | `0` (clear) to `1` (default). Can be animated |
| `gradient.angle` | Direction of a `linear` gradient in degrees, as CSS `linear-gradient` reads it: the way the gradient goes, clockwise from up. `180` (default) runs from the top (first stop) to the bottom (last), `90` from left to right, `0` from bottom to top, `135` from the top-left corner to the bottom-right one. Can be animated |
| `gradient.center` | Center of a `radial` gradient as fractions of the box, `[0, 0]` its top-left corner, default `[0.5, 0.5]`. Can be animated |
| `gradient.radius` | How far from `center` a `radial` gradient reaches its last stop, as a fraction of the box (`0.5` reaches the middle of the sides from the middle); the farthest corner when omitted. The circle is stretched with the box: an ellipse in a box that is not square. Can be animated |

A gradient is laid over the box of what it fills: the shape's (the box
`size` gives, or the one a polygon, a star or a path fits in; the box
around a line's points), or the whole canvas for `output.background`. As in
CSS, a linear gradient is as long as it takes for the box's corners to
reach the first and last stops, and colors are mixed in R'G'B' as written
(`#rrggbb`, gamma-encoded) with opacity premultiplied, so a color fading to
clear keeps its hue rather than passing through grey. The gradient turns,
scales and moves with its shape; the `outline` keeps its own solid color.
A shape fades where its stops are not opaque, and so does its shadow: over
footage, a black stop at opacity `0` going to one at `0.8` is the scrim
that keeps captions legible.

Gradients are dithered (an 8×8 ordered pattern, the same on every render)
when drawn, so slow ones show no bands in 8-bit video. `color` and
`gradient` together are `color_and_gradient`; fewer than two stops, stops
out of order or outside `0`–`1` are `invalid_gradient`. A background
gradient's stops that are not opaque show black through them.

### Moving gradients

Every number and color of a gradient takes [keyframes](animation.md), on
a shape, a visualizer and `output.background` alike; only the number of
stops is fixed. A background's keys are in seconds from the start of the
output, a clip's from the start of the clip. A stop whose `at` moves behind
the one ahead of it is held at that one's place, as in CSS; stops whose
`at` is fixed must still be in order. A background that turns
slowly behind a title or an audiogram:

```json
"output": {"width": 1080, "height": 1920, "fps": 30,
           "background": {"angle": [{"t": 0, "v": 160}, {"t": 30, "v": 250}],
                          "stops": [{"color": [{"t": 0, "v": "#1e1e2e"}, {"t": 30, "v": "#2b1640"}]}, "#3a1c71", "#d76d77"]}}
```

A shine that sweeps across a shape moves a narrow light band through its
stops' `at`, from its left edge to its right one in a second:

```json
"gradient": {"angle": 110, "stops": [
  "#1f6feb",
  {"at": [{"t": 0, "v": 0}, {"t": 1, "v": 1}], "color": "#1f6feb"},
  {"at": [{"t": 0, "v": 0.05}, {"t": 1, "v": 1}], "color": "#9cc8ff"},
  {"at": [{"t": 0, "v": 0.1}, {"t": 1, "v": 1}], "color": "#1f6feb"},
  "#1f6feb"]}
```

A gradient is drawn again only on the frames where it changes, and a
stretch where it holds still renders and caches as a fixed one does.
A background that moves is a full-frame gradient worked out again on every
frame where it changes, pixel by pixel, so keep it to the stretches that
need it on long or 4K renders. Its dither stays put on the screen while the
colors move, so it shows no crawling bands.

## Sound visualizers

A `visualizer` clip draws the sound as it plays: spectrum bars, a waveform,
or one level that grows and shrinks, for a podcast clip, a voice note or a
song snippet. It sits on a video track and is drawn like a shape, centered
on `position` in a box of `size`, so `scale`, `rotation`, `opacity`, fades,
keyframes, `mask`, `shadow`, `grade`, `effects`, `blend` and track mattes
all work on it. It never changes the sound.

```json
{"id": "bars", "start": 0, "duration": 30, "position": [0, 0.6],
 "visualizer": {"kind": "bars", "source": {"track": "voice"}}}
{"id": "wave", "start": 0, "duration": 30, "position": [0, 0.5],
 "visualizer": {"kind": "waveform", "size": [0.9, 0.15], "played_color": "#ffd400"}}
{"id": "ring", "start": 0, "duration": 30, "position": [0, -0.2],
 "visualizer": {"kind": "level", "size": [0.4, 0.4], "inner": 0.7, "color": "#ff5a5f"}}
```

| Field | Meaning |
|---|---|
| `visualizer.kind` | `bars` (default): the spectrum, one bar per band of frequencies. `waveform`: how loud the sound is along a stretch of time. `level`: how loud it is now, one value |
| `visualizer.source` | Whose sound: `{"track": "voice"}`, one track of the same timeline, or `{"clip": "interview"}`, one clip as it plays on its track. The whole mix when omitted |
| `visualizer.size` | Width and height of its box as fractions of the canvas width and height, default `[0.8, 0.25]` |
| `visualizer.layout` | `bottom`: bars up from the bottom edge (default for `bars`). `center`: up and down from the middle line (default for `waveform`). `radial`: bars outward around a circle; a `level` is a disc (its default) |
| `visualizer.count` | How many bars, `1` to `512`: default `32` for `bars`, `64` for `waveform`. Not for `level` |
| `visualizer.gap` | The part of each bar's room left empty, `0` to `0.9`, default `0.3` (`0` for `level`) |
| `visualizer.round` | Round ends on the bars, default `true` |
| `visualizer.color` | `"#rrggbb"`, default white. Can be animated |
| `visualizer.gradient` | A [gradient](#gradients) over the whole box instead of `color` (not both) |
| `visualizer.low`, `visualizer.high` | The frequencies `bars` show, in Hz, default `50` and `12000`. The bands between are spaced evenly in pitch |
| `visualizer.floor_db` | The quietest sound that shows, in dB under a full-scale sine, `-120` to `-6`, default `-60`. `bars` and `level` are empty there and full at 0 dB |
| `visualizer.gain_db` | Makes the sound look louder (or quieter) by this many dB, `-60` to `60`, default `0`. A `waveform` is multiplied by it |
| `visualizer.attack`, `visualizer.release` | Seconds `bars` and `level` take to rise to a louder sound and to fall back from it, `0` to `2`, default `0.03` and `0.3`, so they move smoothly and do not flicker |
| `visualizer.seconds` | A scrolling `waveform` of the last this many seconds, the newest at the right, above `0` and at most `60`. Without it the waveform is the whole clip's, fixed, and fills as it plays |
| `visualizer.played_color` | The color of what a whole-clip `waveform` has played already; `color` when omitted |
| `visualizer.unplayed_opacity` | How opaque the part of a whole-clip `waveform` still to play is, `0` to `1`, default `0.4` |
| `visualizer.inner` | Where a `radial` layout starts, as a fraction of its radius, `0` to below `1`, default `0.5`: the bars stand on a circle this large, and a `level` disc is never smaller |

The sound it shows is the sound as heard, with volume, fades, filters and
ducking, but before the project's `loudness` gain and `limiter`: the picture
stays the same when the loudness target changes, and a frame can be drawn
without measuring the whole mix. Use `gain_db` and `floor_db` to make a
quiet recording fill the bars. A `track` source hears only that track,
ducked as it is (the tracks it ducks under are listened to, not shown); a
`clip` source hears only that clip, with its own volume and fades.

- **bars**: every 10 ms, the spectrum of about 43 ms of sound around that
  moment (a Hann window) is summed into `count` bands from `low` to `high`.
  Each bar's height goes from `floor_db` to 0 dB, a full-scale sine in one
  band reaching the top.
- **level**: the level (RMS over 50 ms) of the sound, every 10 ms, on the
  same scale. With `layout: radial` it is a disc that grows from `inner` to
  the whole box: put an avatar over it for a ring that pulses with the
  voice. With `bottom` or `center` it is one bar as wide as the box.
- **waveform**: the loudest sample of each bar's share of time, from 0 to
  full scale (times `gain_db`), not in dB. Without `seconds` the bars split
  the whole clip, bars not yet played drawn at `unplayed_opacity` and those
  played in `played_color`: the classic audiogram. With `seconds` they split
  the last `seconds` and the picture moves a whole bar at a time.

What a frame shows depends only on the sound around it: `bars` and `level`
on a fixed stretch before it (seven times the longer of `attack` and
`release`, for the smoothing to settle), so a frame looks exactly the same
in a whole render, a `--range` render, a piece of either, or `dukcut
frame`. A render measures the sound its visualizers need once, before it
draws them. Its pieces are cached by what the visualizer shows and by the
sound of its source: changing the volume of that track draws them again,
changing a title or another track does not.

A visualizer on an audio track is `missing_stream`; a `count` outside `1`
to `512`, `low` and `high` out of order and the like are `invalid_value`;
a `source` that names no track or clip of the same timeline is
`unknown_track` or `unknown_clip`. `dukcut check` reports
`silent_visualizer` when nothing is heard from its source while it is on
screen.

<!-- nav -->

---

[← Text and captions](text-and-captions.md) · [Contents](README.md) · [Color and effects →](color-and-effects.md)

## Morphing an SVG path

By default, give both paths the same sequence of commands. Relative and absolute
coordinates can be mixed. Curves are sampled into corresponding points
and the points interpolate in the original path's coordinate system.
Supply a shared `view` large enough for both shapes. A mismatched command
or arc subdivision reports the first incompatible segment, counting from 1.

```json
"shape": {
  "kind": "path", "size": [0.2, 0.2], "view": [0, 0, 100, 100],
  "path": "M0 0 L100 0 L100 100 L0 100 Z",
  "morph_to": "M50 0 L100 50 L50 100 L0 50 Z",
  "morph": [{"t": 0, "v": 0, "ease": "in_out"}, {"t": 1, "v": 1}]
}
```

Set `"morph_auto": true` to transition between silhouettes with different
commands, such as an arc and a star. Dukcut matches closed contours in
drawing order, compares 64 possible starting offsets and aligns the two
perimeters by distance. It keeps the corners of both paths. Use the same
number of contours (up to 64) with consistent winding across the pair.
For holes, put the corresponding inner contours in the same order. Complex
concave shapes can cross themselves during the transition. Use matching
commands when you want to pick the exact correspondence yourself.

For a chart, use a `line` with `"marker_radius": 0.012` and animate
`trim_end` from 0 to 1. The dot follows the length of the visible stroke
across bends. An empty stroke has no dot.
