# Color and effects

Give footage a look: correct exposure and white balance, apply tone curves
or a `.cube` LUT, then sharpen, vignette or blur. All of it works on any
clip, and every value can be animated.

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

`effects` filter the picture after `grade`, in this order:

| Field | Meaning |
|---|---|
| `effects.sharpen` | Crisper fine detail, `0` to `4`: `0.5` is gentle, `1` strong. Works on the source's own pixels, before scaling |
| `effects.vignette` | Darkens the picture toward its corners, `0` to `1`: `1` turns them black |
| `effects.blur` | Softens like a lens out of focus, `0` to `0.5`, as a fraction of the canvas height at scale `1`: the units of `shadow.blur`, so `0.01` is slight and `0.05` heavy. It grows with `scale` |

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
follows the softened outline. `{}` and the defaults change nothing (as do a LUT at
`intensity` `0` and curves on the diagonal), and a clip whose `grade` or
`effects` change its picture is never copied from its source (see
[Stream copy](rendering.md#stream-copy)). To treat part of the picture, or everything
the tracks below show at once, use an [adjustment clip](compositing.md#adjustment-clips)
with a mask.

<!-- nav -->

---

[← Images and shapes](images-and-shapes.md) · [Contents](README.md) · [Compositing →](compositing.md)
