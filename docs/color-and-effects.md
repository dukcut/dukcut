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
| `grade.curves` | Tone curves: `master` on R', G' and B' alike, then `r`, `g` and `b` on each (see below). Can be animated |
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
diagonal from `[0, 0]` to `[1, 1]`.

A curve moves through keyframes whose values are whole curves, all with the
same number of points; between keys each point moves on its own, with the
key's ease. A look that fades in over the first two seconds starts from a
straight curve with its points on the diagonal:

```json
"grade": {"curves": {"master": [
  {"t": 0, "v": [[0, 0], [0.25, 0.25], [0.75, 0.75], [1, 1]]},
  {"t": 2, "v": [[0, 0], [0.25, 0.2], [0.75, 0.82], [1, 1]], "ease": "in_out"}]},
          "lut": {"path": "looks/teal-orange.cube",
                  "intensity": [{"t": 0, "v": 0}, {"t": 2, "v": 0.7}]}}
```

Keyframes with different numbers of points are `invalid_value`, with a hint
to add points on the diagonal to the straight one; points must stay inside
`0`–`1` and in order on every frame, so an ease that overshoots them is
refused. A curve that holds still costs what a fixed one does.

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

## Linear EXR finishing

Use `dukcut composite` to work on floating-point image passes before
editing the shot into a video. It processes one frame at a time on CPU.
The command writes two versions of each frame into a new directory.

- `linear_%04d.exr` holds premultiplied scene-linear RGBA at 32 bits per
  channel, including light, optical effects and exposure. Values above
  one survive. Use these files to continue grading or compositing.
- `shot_%04d.png` holds straight RGBA at 16 bits per channel after the
  OCIO view, optional display LUT and grain. The generated `project.json`
  plays these PNGs as an [image sequence](images-and-shapes.md#image-sequences).
  The normal video compositor and SDR export retain their existing
  precision. Choose the sRGB display for this path. Other displays are
  for review with a matching external viewer.

### Reproduce the harbour comparison

Use a fresh directory from the repository root. The first two commands
install Python dependencies for the optional compositor and Blender.
Use the path to your dukcut binary in place of `dukcut`.

```sh
uv venv --python 3.11 target/blender
uv pip install --python target/blender/bin/python bpy==4.5.3 numpy==1.26.4 \
  OpenEXR==3.5.5 opencolorio==2.6.0 opencv-python-headless==4.11.0.86
target/blender/bin/python scripts/cycles-city.py target/finish
cp examples/finishing/* target/finish/
dukcut cycles target/finish/city.blend target/finish/city --python target/blender/bin/python -- \
  --hdri target/finish/sunset.hdr --samples 5 --denoise --view AgX --passes --resume
dukcut composite target/finish/harbour.json target/finish/harbour --python target/blender/bin/python
dukcut render target/finish/compare.json -o target/finish/comparison.mp4 --crf 16
```

The [example recipe](../examples/finishing/harbour.json) grades 48 frames.
For another look, change the recipe and run `composite` with a new output
directory. The original EXRs can be reused without running Cycles again.
For a fast numerical check, run
`target/blender/bin/python -B scripts/check-composite.py`.

### Recipe

Paths are relative to the recipe. Use positive `fps` (a number or a
fraction string such as `"24000/1001"`), inclusive `first` (default 1)
and `last`. Inputs can be still EXRs or sequences with `%d` or `%04d`.
All inputs must have the same even dimensions and use the same scene-linear
color space with premultiplied alpha. Single-part files are supported.
A missing alpha channel falls back to Combined alpha or full opacity.

```json
{
  "fps": 24, "first": 1, "last": 48,
  "layers": [
    {"source": "city/passes_%04d.exr", "ao": 0.15, "focus": 20, "radius": 3, "shutter": 0.25},
    {"source": "city/passes_%04d.exr", "pass": "Emit", "mode": "add", "opacity": 0.12}
  ],
  "exposure": 0.25, "bloom": 0.2, "threshold": 1.5,
  "view": "AgX", "lut": "dusk.cube", "lut_mix": 0.6
}
```

Layers are listed back to front. Per-layer options are evaluated in this order.

| Setting | Meaning |
|---|---|
| `source`, `layer`, `pass` | EXR path, optional Blender view layer and color pass (default `Combined`). Flat RGB(A) works directly. Specify the layer if more than one is present. |
| `gain` | Linear RGB multiplier, 0–64, default 1. |
| `ao` | 0–1. Multiply surface colors by the AO pass, leaving the sky alone using depth. |
| `light` | World-space vector toward a fill light. Its length controls strength up to 8. Uses the normal pass for diffuse relighting. |
| `objects` | Array of integer `IndexOB` values to keep. Read the IDs in `passes.json`. Zero selects the background. This is a hard mask. |
| `focus`, `radius` | Set both to enable depth blur. Focus distance in scene units, maximum blur radius in pixels (0.01–128). Four blur levels per side of focus approximate lens defocus. |
| `shutter` | 0–1 frame. Nine samples along the Cycles Vector pass. This screen-space approximation cannot reveal occluded surfaces. |
| `opacity`, `mode` | Scale premultiplied RGBA by opacity (0–1), then composite `over` or `add`. Add sums RGB and keeps maximum coverage. |

Global `exposure` is in stops (−20 to 20). `bloom` (0–3) spreads excess
light at three scales and `flare` (0–1) adds tinted reflections across the
optical center. Both use the same linear `threshold` (default 1).
`aberration` shifts red and blue radially by up to 32 pixels at the corners.

For delivery, `config` selects an OCIO configuration with the
`scene_linear` role. By default the command locates the installed Blender
configuration. Explicit configurations work without bpy. `display` and
`view` default to `sRGB` and `AgX`. A display-referred `.cube` path in
`lut` runs after the display transform. `lut_mix` blends it from 0 to 1
(default 1). `grain` (0–0.25) adds deterministic luminance noise strongest
in the midtones. All effects default to off. No display transform, LUT
or grain is baked into the linear master.

## Effects

`effects` filter the picture after `grade`, always in this order, whatever
order they are written in:

1. `lens`
2. `displace`
3. `rgb_split`
4. `sharpen`
5. `glow`
6. `vignette`
7. `blur`
8. `directional_blur`
9. `zoom_blur`
10. `spin_blur`
11. `pixelate`
12. `posterize`
13. `glitch`
14. `scan_lines`
15. `grain`

So a glow is darkened by the vignette and streaked by a zoom blur, and the
colors a split pulls apart are blurred with the rest. Grain comes last, so
nothing blurs, grades or pixelates it away, and a glitch tears what the
mosaic made, so a pixelated picture stays hidden however it is torn. Lengths are
fractions of the canvas height at scale `1`, the units of `shadow.blur`,
so they grow with `scale`; angles are degrees clockwise, as for
`rotation`; centers are offsets from the middle of the picture, as for
`mask.position`: `[1, 1]` is its bottom-right corner.

`lens`, `sharpen`, `vignette`, `blur`, `pixelate` and `scan_lines` are numbers. The others are
objects: written at all, even as `{}`, they are on, with the defaults in
their tables, which make a typical one (`"grain": {}` is fine film
grain); their strength (`amount`, or `angle` for `spin_blur`) at `0`
turns them off.

| Field | Meaning |
|---|---|
| `effects.lens` | Lens distortion, `-1` to `1`, default `0`: see [Lens](#lens) |
| `effects.displace` | Smooth 2D turbulent displacement (line boil, heat shimmer): see [Displace](#displace) |
| `effects.rgb_split` | Red and blue pulled apart: see [RGB split](#rgb-split) |
| `effects.sharpen` | Crisper fine detail, `0` to `4`: `0.5` is gentle, `1` strong. Works on the source's own pixels, before scaling |
| `effects.glow` | Light bleeding from bright parts: see [Glow](#glow) |
| `effects.vignette` | Darkens the picture toward its corners, `0` to `1`: `1` turns them black |
| `effects.blur` | Softens like a lens out of focus, `0` to `0.5`, as a fraction of the canvas height at scale `1`: the units of `shadow.blur`, so `0.01` is slight and `0.05` heavy. It grows with `scale` |
| `effects.directional_blur` | Streaks along one direction: see [Directional blur](#directional-blur) |
| `effects.zoom_blur` | Streaks outward from a point: see [Zoom blur](#zoom-blur) |
| `effects.spin_blur` | Whirls about a point: see [Spin blur](#spin-blur) |
| `effects.pixelate` | A mosaic of flat blocks, `0` to `0.5`: the side of a block as a fraction of the canvas height at scale `1`, like `blur`. See [Pixelate](#pixelate) |
| `effects.posterize` | Tonal banding for a graphic, cel-shaded or painterly illustration look: see [Posterize](#posterize) |
| `effects.glitch` | Bands torn sideways and damaged blocks, in a pattern that jumps every few frames: see [Glitch](#glitch) |
| `effects.scan_lines` | Every other band of lines darker, as on a CRT or a VHS tape, `0` to `1`: see [Scan lines](#scan-lines) |
| `effects.grain` | Film grain, different on every frame: see [Grain](#grain) |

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

### Displace

```json
"effects": {"displace": {"amount": 0.003, "size": 0.04, "hold": 3}}
```

| Field | Meaning |
|---|---|
| `displace.amount` | Maximum displacement distance, `0` to `0.2` of the canvas height at scale `1`, default `0.008`: `0.002` is subtle hand-drawn line boil, `0.01` heat shimmer. Can be animated |
| `displace.size` | Wavelength of the smooth 2D noise field, `0.002` to `1` of the canvas height at scale `1`, default `0.06`. Can be animated |
| `displace.speed` | Continuous upward/diagonal drift in cycles per second, `0` to `20`, default `0`: `0` stays static (or steps with `hold`), `0.5`–`2` gives rising heat haze or water shimmer |
| `displace.hold` | Frames each pattern is held before stepping, `0` to `60`, default `0`: `0` evolves smoothly with `speed` (or stays static at speed `0`); `3` or `4` produces classic hand-drawn animation line boil |
| `displace.seed` | Another number gives another pattern of the same character, default `0` |
| `displace.phase` | Seconds into the displacement at the clip's start, default `0`. Set by edits that trim or split the clip |

Warps the picture smoothly using deterministic 2-octave quintic 2D noise. Pictures with transparency automatically grow on every side by enough clear pixels that displaced outlines are never clipped.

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
after the blurs, so whatever else is on, the result is flat blocks; a
`glitch` on the same clip then tears those blocks, and `grain` lies over
them, neither of which shows what they hide.

### Posterize

```json
"effects": {"posterize": {"levels": 10, "softness": 0.4, "amount": 0.8}}
```

| Field | Meaning |
|---|---|
| `posterize.levels` | Number of tonal steps per R'G'B' channel, `2` to `64`, default `6`: `4`–`6` gives bold graphic poster bands, `12`–`18` a subtle painterly illustration look. Can be animated |
| `posterize.softness` | How smoothly adjacent bands blend into each other, `0` to `1`, default `0`: `0` makes crisp cel-shaded steps, `0.3`–`0.6` gives soft gouache-like transitions. Can be animated |
| `posterize.amount` | Mix with the original picture, `0` (unchanged) to `1` (full effect, default). Can be animated |

Quantizes each R'G'B' component per pixel after blurs and mosaic and before `grain`, so smooth glows and gradients step into painterly bands while film or paper grain remains crisp on top.

### Grain

```json
"effects": {"grain": {}}
```

| Field | Meaning |
|---|---|
| `effects.grain.amount` | How strong, `0` to `1`, default `0.3`: `0.15` is barely there, `0.3` fine film grain, `0.6` heavy, `1` very coarse. The noise's standard deviation in the midtones is `14 × amount` code values of luma, of 219 from black to white |
| `effects.grain.size` | How large a grain is, `0` to `0.02` of the canvas height at scale `1`, like `blur`, default `0.002` (about two pixels at 1080p, four at 4K, so both look alike). `0` makes every pixel of the picture its own grain, as a sensor's noise |
| `effects.grain.chroma` | How much of it is color, `0` to `1`, default `0`: `0` is grain in brightness only, as film's; `1` colored specks as strong as the bright ones, as a phone's in the dark |
| `effects.grain.response` | How much less of it there is in blacks and whites than in the midtones, `0` to `1`, default `0.8`: `0` puts as much everywhere, `1` none in pure black or white |
| `effects.grain.hold` | Frames each grain pattern is held before changing, `0` to `60`, default `1`: `1` changes every frame like film, `0` stays fixed like paper or print stock, and `2` or `3` boils like hand-printed animation |
| `effects.grain.seed` | Another number gives other grain of the same character, default `0` |
| `effects.grain.phase` | Seconds into the noise at the clip's start, default `0`. Edits that trim the clip's start or split it set it, so every frame keeps its grain; leave it out |

The numbers can be animated. Grain is noise on a grid of `size`, read
smoothly between its points, moved on every frame so no grid shows; its
mean is zero, so the picture keeps its brightness. Every frame of the clip
has its own: the noise follows the clip's frames, not its source's, so a
freeze frame (`speed` 0) or an image still shimmers, which is what makes
it read as grain rather than dirt on the lens. For plain sensor or static
noise, use the same effect: `{"amount": 0.5, "size": 0, "response": 0,
"chroma": 0.6}`.

Each frame's grain is worked out from the `seed` and the frame's number
within the clip alone, so it is the same in a whole render, a `--range`
render, any piece and with any number of workers, and moving the clip on
the timeline (a ripple edit before it) keeps its pieces in the cache. A
clip with grain changes on every frame, so it is never copied from its
source and every frame of it is encoded.

Grain is expensive to encode: noise cannot be predicted from frame to
frame. 5 s of clean 1080p at the default quality (CRF 23) went from 0.7 MB
to 8.8 MB with `"amount": 0.3` and to 28 MB with `1`, and took three to
four times as long to render; footage that already has noise in it grows less.
Over a whole video, give it a higher `--crf`, or a lower `amount`.

### Glitch

```json
"effects": {"glitch": {"amount": 0.5}}
```

| Field | Meaning |
|---|---|
| `effects.glitch.amount` | How much damage, `0` to `1`, default `0.5`: `0.15` is a flicker of bad signal, `0.5` a clear glitch, `1` a wreck. At `0` the picture is exactly as without it |
| `effects.glitch.hold` | Frames each pattern is held before the next, `1` to `60`, default `2`: `1` changes it every frame, `2` or `3` stutters as real glitches do. Not animatable |
| `effects.glitch.split` | How far red and blue part on a torn band, `0` to `1`, as a share of how far the band moves, default `0.5`: `0` tears without color fringes |
| `effects.glitch.blocks` | How many blocks are damaged, `0` to `1`, along with `amount`, default `0.5`: `0` tears bands only |
| `effects.glitch.seed` | Another number gives another pattern, default `0` |
| `effects.glitch.phase` | As for `grain`: set by edits, leave it out |

Each pattern tears up to 12 horizontal bands of the picture (from 1% to
8% of the canvas height tall) sideways by up to a fifth of the canvas
height, wrapping around, their red and blue pulled apart with the [RGB
split](#rgb-split); then up to 8 blocks have their colors flattened to a
few levels or their top rows smeared down over them. Bands start on even
rows and move by even numbers of pixels, so color does not smear between
them. `amount`, `split` and `blocks` can be animated; the pattern itself
changes only every `hold` frames, from the clip's start, and is the same in
any render, as grain's is.

A glitch is mostly a hit, not a look: animate `amount` so it comes and
goes, on a clip or on an adjustment clip over everything beneath:

```json
{"id": "hit_1", "adjustment": {}, "start": 8.3, "duration": 0.2,
 "effects": {"glitch": {"amount": [{"t": 0, "v": 0.8}, {"t": 0.1, "v": 0.3}, {"t": 0.2, "v": 0}], "hold": 2}}}
```

That is six frames at 30 fps, on the beat at 8.3 s. Find the beats with
`dukcut beats` or mark them with `mark_beats`, and move each hit onto one
with `{"op": "move_clip", "clip": "hit_1", "start": "@beat_9"}`; give
each its own `seed` so no two look alike. A `censor` above a glitch still
hides what it covers: it is drawn on what the glitch made.

### Scan lines

```json
"effects": {"scan_lines": 0.3}
```

| Field | Meaning |
|---|---|
| `effects.scan_lines` | How dark every other band of lines is, `0` to `1`, default `0`: `0.3` is a faint texture, `1` takes half the light out of the dark ones. Can be animated |

The bands are 1/540 of the canvas height at scale `1` tall (two pixels at
1080p, four at 4K), never under one pixel. Only brightness changes.

### A VHS look

There is no VHS effect: it is grain, a slight color fringe, a weak glitch
and scan lines together, over everything on an adjustment clip:

```json
{"id": "vhs", "adjustment": {}, "start": 0, "duration": 30,
 "grade": {"saturation": 0.8, "contrast": 0.9, "temperature": 0.05},
 "effects": {"rgb_split": {"amount": 0.003}, "blur": 0.002, "scan_lines": 0.25,
             "glitch": {"amount": 0.08, "hold": 1, "split": 0.3, "blocks": 0},
             "grain": {"amount": 0.35, "size": 0.003, "chroma": 0.5, "response": 0.5}}}
```

The split and the blur stand in for the bleeding color of tape, the weak
glitch for its horizontal jitter. Raise the glitch's `amount` for a moment
of bad tracking.

<!-- nav -->

---

[← Images and shapes](images-and-shapes.md) · [Contents](README.md) · [Compositing →](compositing.md)
