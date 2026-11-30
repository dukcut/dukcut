# Color and effects

Give footage a look: correct exposure and white balance, apply tone curves
or a `.cube` LUT, then bend it like a lens, split its colors, sharpen it,
make it glow, vignette it, blur it (out of focus, along a direction,
outward from a point or round one) or turn it into a mosaic. All of it works on any clip, and every
value can be animated.

```json
{"id": "c1", "asset": "interview", "start": 0, "duration": 4,
 "grade": {"contrast": 1.1, "saturation": 1.2, "temperature": 0.15},
 "effects": {"vignette": 0.3}}
```

## Color correction

`grade` corrects the color of whatever the clip draws: footage, images,
text or shapes. Its settings are defined on R'G'B' and apply in this order,
the basic corrections first, then the curves, then the LUT:

| Field | Meaning |
|---|---|
| `grade.brightness` | Added to every component, `-1` to `1`, default `0`: `0.1` lightens everything by a tenth of the way from black to white |
| `grade.contrast` | Spreads the components away from mid gray (above `1`) or draws them in, `0` to `4`, default `1`; `0` is flat gray |
| `grade.gamma` | Lightens the mid tones (above `1`) or darkens them, keeping black and white, `0.1` to `10`, default `1`. Changes brightness only |
| `grade.saturation` | `0` is black and white, `2` twice as vivid, up to `4`; default `1`. Brightness stays |
| `grade.hue` | Turns every color around the color wheel, in degrees: `120` takes red toward green and green toward blue. Default `0` |
| `grade.temperature` | White balance, `-1` (cooler, toward blue) to `1` (warmer, toward orange), default `0`. Black stays black, the shift grows toward white, and brightness is kept |
| `grade.tint` | White balance on the other axis, `-1` (toward green) to `1` (toward magenta), default `0` |
| `grade.curves` | Tone curves: `master` on R', G' and B' alike, then `r`, `g` and `b` on each (see below) |
| `grade.lut.path` | A `.cube` LUT file, relative to the project file, applied last (see below) |
| `grade.lut.intensity` | How much of the LUT's change to apply, `0` to `1`, default `1`. Can be animated |

## Curves and LUTs

```json
"grade": {"contrast": 1.05,
          "curves": {"master": [[0, 0], [0.25, 0.2], [0.75, 0.82], [1, 1]], "b": [[0, 0.04], [1, 0.96]]},
          "lut": {"path": "looks/teal-orange.cube", "intensity": 0.7}}
```

A curve is a list of `[input, output]` points, each from `0` to `1`, with
inputs rising and at least two points. Between points it is a smooth
monotone cubic (Fritsch–Carlson), so it passes through every point and
never overshoots them: between two points the output stays between theirs.
Before the first point and after the last the curve stays level, so
`[[0, 0.1], [1, 0.9]]` lifts black and lowers white. `master` applies to all
three components first, then each component's own curve; a curve left out
or empty changes nothing, and so does one whose points all lie on the
diagonal from `[0, 0]` to `[1, 1]`. Points cannot be animated.

`lut` reads an Adobe/Resolve `.cube` file: a 3D LUT (`LUT_3D_SIZE` from `2`
to `256`, interpolated tetrahedrally) or a 1D one (`LUT_1D_SIZE`, one curve
per component, interpolated linearly), with optional `TITLE`, `DOMAIN_MIN`,
`DOMAIN_MAX` (or `LUT_3D_INPUT_RANGE` / `LUT_1D_INPUT_RANGE`) and `#`
comments. Inputs outside the domain are held at its edge. The LUT works on
full-range R'G'B' in the working space, BT.709 SDR, so a LUT made for log
footage or another color space needs footage in that space. `intensity`
mixes its result with what went in: `0.5` goes halfway. A file with both a
1D and a 3D table (a shaper LUT) or other keywords is not accepted.

The file is read when the project is checked: a missing file is a
`lut_unreadable` issue and a malformed one `invalid_lut`, at
`/…/grade/lut/path`, with the line at fault in the message. Pieces in the
render cache are keyed by what the file holds, so editing a `.cube` file
re-renders what uses it.

Curves and the LUT go through R'G'B' one 2×2 block of pixels at a time:
each pixel keeps its own brightness and the block shares the mean of their
colors, as 4:2:0 pictures do.

## Effects

`effects` filter the picture after `grade`, always in this order, whatever
order they are written in:

1. `lens`
2. `rgb_split`
3. `sharpen`
4. `glow`
5. `vignette`
6. `blur`
7. `directional_blur`
8. `zoom_blur`
9. `spin_blur`
10. `pixelate`

So a glow is darkened by the vignette and streaked by a zoom blur, and the
colors a split pulls apart are blurred with the rest. Lengths are
fractions of the canvas height at scale `1`, the units of `shadow.blur`,
so they grow with `scale`; angles are degrees clockwise, as for
`rotation`; centers are offsets from the middle of the picture, as for
`mask.position`: `[1, 1]` is its bottom-right corner.

`lens`, `sharpen`, `vignette`, `blur` and `pixelate` are numbers. The others are
objects: written at all, even as `{}`, they are on, with the defaults in
their tables, which make a typical one; their strength (`amount`, or
`angle` for `spin_blur`) at `0` turns them off.

| Field | Meaning |
|---|---|
| `effects.lens` | Lens distortion, `-1` to `1`, default `0`: see [Lens](#lens) |
| `effects.rgb_split` | Red and blue pulled apart: see [RGB split](#rgb-split) |
| `effects.sharpen` | Crisper fine detail, `0` to `4`: `0.5` is gentle, `1` strong. Works on the source's own pixels, before scaling |
| `effects.glow` | Light bleeding from bright parts: see [Glow](#glow) |
| `effects.vignette` | Darkens the picture toward its corners, `0` to `1`: `1` turns them black |
| `effects.blur` | Softens like a lens out of focus, `0` to `0.5`, as a fraction of the canvas height at scale `1`: the units of `shadow.blur`, so `0.01` is slight and `0.05` heavy. It grows with `scale` |
| `effects.directional_blur` | Streaks along one direction: see [Directional blur](#directional-blur) |
| `effects.zoom_blur` | Streaks outward from a point: see [Zoom blur](#zoom-blur) |
| `effects.spin_blur` | Whirls about a point: see [Spin blur](#spin-blur) |
| `effects.pixelate` | A mosaic of flat blocks, `0` to `0.5`: the side of a block as a fraction of the canvas height at scale `1`, like `blur`. See [Pixelate](#pixelate) |

Every value can be animated, so a clip can fade to black and white or come
into focus:

```json
"grade": {"saturation": [{"t": 0, "v": 1}, {"t": 2, "v": 0}]},
"effects": {"blur": [{"t": 0, "v": 0.04, "ease": "out"}, {"t": 0.6, "v": 0}]}
```

A blurred picture without transparency keeps its edges: its edge pixels
are repeated outward, so full-frame footage does not darken at the borders.
Text, shapes, images with transparency and pictures with rounded corners
blur their outline too, which spreads past where it was; their shadow
follows the softened outline. The same holds for the glow, the RGB split
and the directional, zoom and spin blurs: on a picture with transparency,
their light, fringes and streaks reach past its outline, and its clear
parts do not darken them. `{}` and the defaults change nothing (as do a
LUT at `intensity` `0`, curves on the diagonal and an effect whose strength
is `0`), and a clip whose `grade` or `effects` change its picture is never
copied from its source (see [Stream copy](rendering.md#stream-copy)). To
treat part of the picture, or everything the tracks below show at once, use
an [adjustment clip](compositing.md#adjustment-clips) with a mask: there
the effects work on the whole frame, and its borders are not darkened. To
hide a face, a plate or a screen, see
[Hiding part of the picture](compositing.md#hiding-part-of-the-picture).

### Lens

```json
"effects": {"lens": [{"t": 0, "v": 0.4, "ease": "out_cubic"}, {"t": 0.3, "v": 0}]}
```

| Field | Meaning |
|---|---|
| `effects.lens` | `-1` to `1`, default `0`. Positive is barrel distortion, a bulge: the middle grows and straight lines bow outward, as through a fisheye; `0.3` is a clear punch. Negative is pincushion, a pinch: the middle shrinks and lines bow inward |

Distances are measured from the middle of the picture as a fraction of half
its diagonal, so circles stay circles, and the picture is read bilinearly.
At `1` the very middle is magnified without limit; `-1` is the strongest
pinch that still folds nothing.

Footage and other pictures without transparency keep the frame covered: a
bulge keeps the corners where they are and draws everything else from
nearer the middle, and a pinch enlarges the picture just enough that the
middles of its shorter sides stay where they are, cropping a little of the
corners. Nothing from beyond the picture's edges shows.

A picture with transparency (text, a shape, an image with alpha, a
picture with rounded corners or a mask) is never cut. A bulge swells its
middle past its own box, so on a title the middle letters grow taller and
wider than the line while the first and last keep their place; the
picture grows by as much as that takes. A pinch keeps the corners of its
box where they are and draws everything else in toward the middle,
without the enlarging footage gets: the letters at the ends stay whole and
come a little nearer, and the middle ones shrink.

### RGB split

```json
"effects": {"rgb_split": {"amount": 0.006, "angle": 30}}
```

| Field | Meaning |
|---|---|
| `rgb_split.amount` | How far red and blue each move, `0` to `0.1` of the canvas height, default `0.005`: `0.004` is a subtle fringe, `0.02` a hard hit |
| `rgb_split.angle` | The direction red moves, in degrees clockwise from pointing right, default `0`. Blue moves the opposite way; green stays |

Red and blue end `2 × amount` apart, so a white edge gets a red fringe on
one side and a blue one on the other, with yellow and cyan just inside. The
picture goes to R'G'B' with each pixel's color read between the half-size
chroma samples, red and blue are read where they moved from, bilinearly,
and the result goes back the way [curves](#curves-and-luts) do: a flat area
keeps its color exactly. A pixel of a picture with transparency is as
opaque as the most opaque of the three places it reads.

### Glow

```json
"effects": {"glow": {"amount": 0.8, "radius": 0.04, "threshold": 0.7}}
```

| Field | Meaning |
|---|---|
| `glow.amount` | How strong the light is, `0` to `4`, default `0.6` |
| `glow.radius` | How far it spreads, `0` to `0.5` of the canvas height, as `blur` does, default `0.03` |
| `glow.threshold` | How bright a pixel's brightest R'G'B' component must be to give off light, `0` to `1`, default `0.6`. At `0` the whole picture glows; at `1` nothing does |

Each pixel gives off its own color, scaled so that its brightest component
is how far that was above `threshold`, as a fraction of the way to white:
a white pixel gives off white, a pure red one red. The light is blurred like
`blur`, multiplied by `amount`, and screened onto the picture, `1 − (1 −
picture) × (1 − light)` on each component, with the light held to `1`: what
is lit gets brighter but never past white, so highlights do not clip into
flat patches. Blocks of the picture the light does not reach stay exactly
as they were. A wide glow (`radius` of 16 pixels of the picture or more) is
worked out on a grid two or four times coarser than the picture and read
back smoothly, which its own blur hides.

### Directional blur

```json
"effects": {"directional_blur": {"amount": 0.08, "angle": 0}}
```

| Field | Meaning |
|---|---|
| `directional_blur.amount` | The length of the streak, `0` to `0.5` of the canvas height, default `0.05` |
| `directional_blur.angle` | Its direction in degrees clockwise from pointing right, default `0`: `0` streaks across, `90` up and down, `45` along the diagonal from top left to bottom right |

Each point becomes the mean of the picture over a segment `amount` long,
centred on it: a box, as a moving camera's shutter makes, not a Gaussian.
The cost does not depend on the length.

### Zoom blur

```json
"effects": {"zoom_blur": {"amount": 0.25, "center": [0, 0]}}
```

| Field | Meaning |
|---|---|
| `zoom_blur.amount` | How far toward the center each point streaks, as a fraction of its distance from it, `0` to `1`, default `0.2`: at `0.2` a point at the edge streaks a fifth of the way in |
| `zoom_blur.center` | Where the center is, from the middle of the picture, `-1` to `1` each way, default `[0, 0]`. Can be animated |

Each point becomes the mean of the picture along the segment from it toward
the center, so detail streaks outward and the center itself stays sharp.
Along each streak the picture is read at up to 128 places, spaced at most
1.5 pixels apart where streaks are longest; streaks longer than about 190
pixels of the picture show fine bright detail as separate copies near their
far ends. A picture with transparency spreads past its outline by at most
its own size.

### Spin blur

```json
"effects": {"spin_blur": {"angle": 12, "center": [0, 0]}}
```

| Field | Meaning |
|---|---|
| `spin_blur.angle` | Degrees of arc each point sweeps, half each way, `0` to `90`, default `8`: `8` is a quick turn, `30` a fast spin |
| `spin_blur.center` | The point it turns about, from the middle of the picture, `-1` to `1` each way, default `[0, 0]`. Can be animated |

Each point becomes the mean of the picture along an arc about the center,
so the center stays sharp and the edges whirl. As for the zoom blur, each
arc is read at up to 128 places, at most 1.5 pixels apart where arcs are
longest.

### Pixelate

```json
"effects": {"pixelate": 0.04}
```

| Field | Meaning |
|---|---|
| `effects.pixelate` | The side of a block, `0` to `0.5` of the canvas height at scale `1`, default `0`: `0.02` is a fine mosaic, `0.04` hides a face that fills a third of the frame's height. Can be animated |

The picture becomes square blocks, each the mean of the picture it
covers (luma and chroma alike, rounded), so a block does not flicker the
way a picked pixel would, and a flat area keeps its color exactly. A block
is a whole, even number of pixels of the picture, the nearest to the size
asked for; below one pixel nothing changes. Blocks are laid out so that
four meet at the middle of the clip's mask, or of its picture when it has
none: when the mask moves to follow something, the blocks move with it
and do not crawl. Blocks cut by the picture's edges are the mean of the
part inside. On a picture with transparency the colors are weighted by
opacity, and each block is as opaque as the mean of its pixels. It comes
last, after the blurs, so whatever else is on, the result is flat blocks.

<!-- nav -->

---

[← Images and shapes](images-and-shapes.md) · [Contents](README.md) · [Compositing →](compositing.md)
