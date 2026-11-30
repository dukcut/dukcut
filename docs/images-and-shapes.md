# Images and shapes

Besides video, a clip can show a still image (PNG, JPEG, SVG…) or a shape
that dukcut draws itself: a band behind a caption, a badge, an arrow, an icon
pasted in as SVG path data, filled with a color or a gradient.

## Images

An asset can be an image (PNG, JPEG, …). It shows for as long as the clip
lasts, and transparency in the image is kept, so a PNG logo can sit over
footage.

An `.svg` file is an image too, with everything it holds: strokes,
gradients, groups, text (in fonts this machine has). It is drawn once, at
the size that covers the canvas, and kept under `.dukcut/svg` next to the
project, so it stays sharp at any `fit` up to scale `1`; a larger `scale`
enlarges that picture. Its size is the `width` and `height` of the SVG (or
its `viewBox`).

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
| `shape.size` | Width and height as fractions of the canvas width and height. For `rect`, `ellipse`, `polygon`, `star` and `path` |
| `shape.color` | `"#rrggbb"`, default white. Can be animated |
| `shape.gradient` | Fills the shape with a [gradient](#gradients) instead of `color` (not both) |
| `shape.radius` | Corner rounding of a rectangle, a polygon or a star, as a fraction of the canvas height |
| `shape.outline` | Width of a border, as a fraction of the canvas height |
| `shape.outline_color` | Color of the border, default black |
| `shape.points` | The points a `line` or an `arrow` goes through, two or more, in the coordinates of `position`: `[-1, -1]` is the top-left corner of the canvas, `[1, 1]` the bottom-right one |
| `shape.width` | Thickness of a `line` or an `arrow`, as a fraction of the canvas height, default `0.01` |
| `shape.path` | What a `path` draws: SVG path data, the `d` of a `<path>` |
| `shape.view` | The part of the path's own coordinates that `size` holds, `[x, y, width, height]`, like an SVG `viewBox`. The box around the path when omitted |
| `shape.fill_rule` | `nonzero` (default) or `evenodd`, as in SVG |
| `shape.sides` | Sides of a `polygon` (default `6`) or points of a `star` (default `5`), `3` to `100` |
| `shape.inner` | How far a `star`'s inner corners are from its middle, as a fraction of its points' distance, above `0` and below `1`, default `0.4`: smaller is spikier |

A shape is one color or a gradient: a band behind a caption, a full-canvas
card, a dot, a badge. Like text it is centered on `position` and takes `scale`, `opacity`,
fades and animation. A clip has exactly one of `asset`, `text`, `shape`,
`composition` and `adjustment`.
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
```

| Field | Meaning |
|---|---|
| `gradient.kind` | `linear` (default) or `radial` |
| `gradient.stops` | Two or more colors from the start of the gradient to its end: `"#rrggbb"`, or `{"at": 0.3, "color": "#rrggbb", "opacity": 0.5}`. Stops without `at` are spread evenly between their neighbours (the first at `0`, the last at `1`), as in CSS; two at one place make a hard edge |
| `stop.at` | Where the stop lies, `0` to `1`, in order |
| `stop.color` | `"#rrggbb"`. Can be animated |
| `stop.opacity` | `0` (clear) to `1` (default). Can be animated |
| `gradient.angle` | Direction of a `linear` gradient in degrees, as CSS `linear-gradient` reads it: the way the gradient goes, clockwise from up. `180` (default) runs from the top (first stop) to the bottom (last), `90` from left to right, `0` from bottom to top, `135` from the top-left corner to the bottom-right one. Can be animated |
| `gradient.center` | Center of a `radial` gradient as fractions of the box, `[0, 0]` its top-left corner, default `[0.5, 0.5]` |
| `gradient.radius` | How far from `center` a `radial` gradient reaches its last stop, as a fraction of the box (`0.5` reaches the middle of the sides from the middle); the farthest corner when omitted. The circle is stretched with the box: an ellipse in a box that is not square |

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
gradient cannot be animated (use a full-canvas shape for that), and stops
that are not opaque show black through them.

<!-- nav -->

---

[← Text and captions](text-and-captions.md) · [Contents](README.md) · [Color and effects →](color-and-effects.md)
