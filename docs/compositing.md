# Compositing

How a clip's picture sits over what is beneath it: show only part of it with
a mask, give it a shadow, remove a green screen, blend it like a light leak,
change everything below it at once with an adjustment clip, or hide a face
or a licence plate.

## Masks

```json
{"id": "face", "asset": "interview", "start": 0, "duration": 8,
 "mask": {"kind": "ellipse", "size": [0.5, 0.9], "feather": 0.05}}
```

| Field | Meaning |
|---|---|
| `mask.kind` | `rect` (default), `ellipse` or `path` |
| `mask.size` | Width and height as fractions of the clip's picture, default `[1, 1]`. Can be animated |
| `mask.position` | Center offset from the picture's center: `[1, 1]` is its bottom-right corner. Can be animated |
| `mask.radius` | Corner rounding of a `rect`, as a fraction of the picture's height. Can be animated |
| `mask.feather` | Width of a soft edge, as a fraction of the picture's height. Sharp when `0`. Can be animated |
| `mask.path`, `mask.view`, `mask.fill_rule` | The outline of a `path` mask, as for a [shape](images-and-shapes.md#shapes). It keeps its proportions inside `size` |
| `mask.invert` | `true` shows what is outside the shape instead: the shape cuts a hole |

A mask shows only the part of what a clip draws that lies inside a shape.
It is set in the picture's own proportions (after `crop`), so it moves,
scales and turns with the clip, and it works on text and shapes too. The
soft edge is centered on the shape's edge. The clip's `shadow` follows the
mask, and `grade` and `effects` apply to what is left. `size`, `position`,
`radius` and `feather` can be animated: an iris that opens, a spotlight
that follows someone. A masked clip is never copied from its source.

## Shadows

```json
{"id": "sticker", "asset": "badge", "start": 0, "duration": 4, "scale": 0.3, "rotation": -8,
 "shadow": {"color": "#000000", "opacity": 0.5, "offset": [0, 0.01], "blur": 0.01}}
```

| Field | Meaning |
|---|---|
| `shadow.color` | `"#rrggbb"`, default black |
| `shadow.opacity` | `0` to `1`, default `0.5` |
| `shadow.offset` | `[right, down]` as fractions of the canvas height, default `[0, 0.01]` |
| `shadow.blur` | How soft its edge is, as a fraction of the canvas height, like the blur radius of a CSS shadow. Default `0.01`; `0` is sharp |

Any clip can cast a shadow. Its shape is what the clip draws: the letters
of text (and their box or contour), a shape, a picture with its rounded
corners and transparency. `{}` gives the defaults. The offset and blur
grow with `scale`, like `radius`, and the shadow fades with the clip's
opacity. It turns with the clip but keeps falling in the same direction,
as if lit from one side.

## Chroma key

```json
{"id": "host", "asset": "greenscreen", "start": 0, "duration": 12,
 "chroma_key": {"color": "#00b140", "tolerance": 0.15, "softness": 0.1, "spill": 0.5}}
```

| Field | Meaning |
|---|---|
| `chroma_key.color` | The screen's color, `"#rrggbb"`. Default `#00b140`, chroma key green; `#0047bb` is a usual blue |
| `chroma_key.tolerance` | How far a color's chroma may be from the key's and still be removed entirely, `0` to `1`, default `0.15`. Can be animated |
| `chroma_key.softness` | How much farther colors fade from transparent back to opaque: the soft edge of the matte, `0` (hard) to `1`, default `0.1`. Can be animated |
| `chroma_key.spill` | How much of the screen's color cast to take out of what is kept, `0` (none) to `1`, default `0.5`. Can be animated |

A chroma key makes the parts of a clip's picture whose color is close to
`color` transparent, so a person filmed in front of a green screen stands
over whatever the tracks below show. Closeness is the distance between
chroma (Cb and Cr, each spanning `1` from one end of its range to the
other), which leaves brightness out: the screen's shadows and bright spots
go with it, while gray, black and white are far from any screen color.
Each pixel's chroma is read between the half-size chroma samples, so the
matte is as sharp as the luma and its edge is smooth. `spill` then removes
the part of each kept color that leans toward the key's: the green a
screen casts on hair and skin. Colors that lean away from it, such as
skin tones, are untouched, and so is brightness.

The key applies first, to the picture after `crop`: `mask`, rounded
corners, `grade`, `effects`, the shadow and the `blend` mode all follow
the outline it leaves. It works on clips that play an asset or a
composition (a composition keyed as one picture); on text, shapes and
adjustment clips it is an `invalid_value`, and a gray `color`, which no
chroma tells apart, is one too. `{}` gives the defaults. A keyed clip is
never copied from its source.

## Blend modes

```json
{"id": "leak", "asset": "light_leak", "start": 0, "duration": 5, "blend": "screen", "opacity": 0.8}
```

`blend` says how a clip's picture combines with what is beneath it. Each
mode works on full-range R'G'B' from `0` to `1`, component by component,
with the picture as the source `s` and what is beneath as the backdrop `b`,
as in the W3C compositing spec and most editors:

| `blend` | Result | Use |
|---|---|---|
| `normal` | `s` | The picture covers what is beneath it (default) |
| `multiply` | `s × b` | Darkens: white disappears, shadows and textures stay |
| `screen` | `1 − (1 − s)(1 − b)` | Lightens: black disappears; light leaks, flares, glows |
| `overlay` | `2sb` where `b ≤ 0.5`, else `1 − 2(1 − s)(1 − b)` | More contrast, the backdrop's lights and darks kept |
| `soft_light` | The W3C soft light | A gentler overlay |
| `darken` / `lighten` | `min(s, b)` / `max(s, b)` | |
| `add` | `min(1, s + b)` | Linear dodge: brighter than `screen` |
| `difference` | `abs(s − b)` | |

The result is then mixed in by the picture's own transparency (a key, a
mask, rounded corners, text's letters) times `opacity` and fades, so
`"opacity": 0.5` goes halfway from what was beneath to the blended
result. The clip's shadow is drawn as usual, beneath it; only the picture
itself blends. The compositor works on 4:2:0 Y'CbCr, so each 2×2 block of
pixels goes to R'G'B' and back with its shared chroma: every pixel keeps
its own brightness and the block gets the mean of their colors.

A clip that plays a composition can blend the whole of it. Inside a
composition a clip blends only with the composition's own clips, and
where none is beneath it, it shows as it is; the composition is then
always drawn by itself. Over nothing but `output.background`, `check`
reports `nothing_beneath`. Text and shapes can blend too. A blended clip is
never copied from its source, nor is a clip beneath one while it plays.

## Adjustment clips

```json
{"id": "look", "adjustment": {}, "start": 0, "duration": 60,
 "grade": {"contrast": 1.1, "saturation": 0.85, "lut": {"path": "looks/film.cube", "intensity": 0.6}},
 "effects": {"vignette": 0.25}}
```

An adjustment clip draws nothing of its own: its `grade` and `effects`
(curves and LUTs included) apply to everything the tracks beneath it show,
for as long as it lasts, as one picture: a look over the whole video, a
blurred background behind a title, a graded corner. Clips on tracks above
it are left alone. `{}` is all there is to `adjustment`; the other fields
say what it does:

- `scale`, `position` and `rotation` move everything beneath it as one
  picture, as they would a clip that fills the canvas: `scale` about the
  middle of the canvas (`1.2` is 20% larger), then `position` in the same
  units (`[0.5, 0]` moves it right by a quarter of the width), then
  `rotation` in degrees clockwise about its middle. They can be animated
  with any ease, overshooting ones included, which makes a punch-in zoom
  or a camera move over many clips. Where the moved picture no longer
  reaches, the canvas shows `output.background`: the picture beneath is
  replaced by its moved self, never drawn over the unmoved one. The
  picture is moved first and then given the `grade` and `effects`, so a
  vignette stays on the frame while the picture zooms under it, and a blur
  is measured on the canvas.
- `shake` jitters everything beneath it the same way, on top of `scale`,
  `position` and `rotation` (see [Shake](animation.md#shake)): an impact on
  a beat. Pair it with a `scale` a little above 1 so the bare edges stay
  out of the frame.
- `motion_blur` streaks everything beneath it along the way the adjustment
  clip moves it during each frame (see [Motion blur](animation.md#motion-blur)):
  a zoom punch blurs out along radii from the middle, which stays sharp,
  and a shake blurs along its jolts, then nothing once it dies away. It
  blurs only the motion the adjustment clip gives; footage beneath it is
  blurred by its own clips' `motion_blur`.
- `mask` limits it to a shape, in the proportions of the canvas: a
  `position` of `[-0.5, 0]` and a `size` of `[0.5, 1]` is the left half.
  It can be animated and feathered like any mask.
- `opacity`, `fade_in` and `fade_out` mix the changed picture with the
  unchanged one, so a look can fade in. The mask does not move with the
  picture; a moved picture shows only inside it, the unmoved one outside.
- `effects.blur` is measured on the canvas, and a picture with no
  transparency keeps its edges, so a blurred adjustment does not darken
  the frame's borders.

It has no picture of its own, so `crop`, `radius`, `shadow`, `speed`,
`chroma_key` and `blend` are `invalid_value`,
as are `asset`, `text`, `shape` or `composition` beside it
(`invalid_clip`); on an `audio` track it is a `missing_stream`. It can come
in or go out with a `dissolve`, `dip` or `wipe`, which work on the picture
it changes, but not with a `slide` or `push`. Inside a composition it
changes only that composition's picture: the colors of what its clips drew
there, and when it moves them, where they are. What they cover moves with
them, so where the moved picture no longer reaches, the composition is
transparent and what is beneath its clip shows through. The composition is
then always drawn by itself. An adjustment clip that changes nothing (a
neutral `grade`, no `effects`, `scale` 1, `position` `[0, 0]` and a
`rotation` of whole turns) costs nothing. While one plays, nothing beneath
it is copied from its source, even when it only moves the picture. While
one moves the picture, `check` leaves the clips beneath it out of the rules
about where text sits on the canvas (`text_clipped`, `text_near_edge`,
`unsafe_area`, `low_contrast_text`).

An adjustment clip with a mask, and no `scale`, `position`, `rotation` or
`shake`, works only on the part of the frame its mask lets through and
what its effects read around it, when its effects are among `blur`,
`sharpen` and `pixelate` (any `grade` too): a heavy blur over a small
region costs about the region, not the frame. Inside the region the
pixels are those the whole frame would give, but for the blur's rounding,
which can differ by one step.

## Hiding part of the picture

A face, a licence plate, a name on a screen: an adjustment clip with a
mask, on a track above the footage, hides what every track beneath it
shows inside the mask. The `censor` edit writes one:

```bash
dukcut edit project.json '{"op":"censor","clip":"street","region":{"kind":"ellipse","size":[0.12,0.3],"position":[0.2,-0.1]}}'
```

```json
{"id": "censor", "adjustment": {}, "start": 0, "duration": 6,
 "mask": {"kind": "ellipse", "size": [0.12, 0.3], "position": [0.2, -0.1]},
 "effects": {"pixelate": 0.027}}
```

`region` is a [mask](#masks) on the canvas: `rect` (with `radius` for
rounded corners) or `ellipse`, its `size` in fractions of the canvas each
way and `position` from its middle, as for any clip. `how` picks one of
three, from the strongest:

| `how` | What it writes | Hides |
|---|---|---|
| `cover` | `"grade": {"contrast": 0}`: flat gray | Everything. A [shape](images-and-shapes.md#shapes) clip over the region does the same in any color or gradient |
| `pixelate` (default) | `"effects": {"pixelate": …}`, blocks an eighth of the region's shorter side | Faces and text, with few enough blocks across them |
| `blur` | `"effects": {"blur": …}`, a radius a quarter of the region's shorter side | Less: shapes and colors stay, and a light blur can be undone |

`amount` sets the block side or the blur radius, in fractions of the
canvas height. The stretch is `range` (`[start, end]` or a marker), or as
long as a `clip` shows, its transitions included; it is rounded out to
whole frames. The clip goes on a new video track on top (`censor`), or on
the `track` named, which must be above the clip hidden; its id is
`censor`, `censor2`, … or `id`.

To follow something that moves, give `size` and `position` keyframes, in
seconds from the start of the stretch, as on any clip:

```json
"region": {"kind": "ellipse", "size": [0.12, 0.3],
           "position": [{"t": 0, "v": [0.2, -0.1]}, {"t": 1.5, "v": [0.35, -0.08], "ease": "linear"},
                        {"t": 3, "v": [0.5, -0.05]}]}
```

The blocks of a mosaic are laid out from the middle of the mask, so they
travel with it. A `feather` softens the edge; the edit adds it outside
the region, growing the mask by the feather, so that everything inside
the region asked for is hidden in full. `"invert": true` does the
opposite: everything but the region is blurred or pixelated, a spotlight.

What is hidden stays hidden: the mask applies on every frame the clip
covers, the first and last included, and to whatever the tracks beneath
show, transitions and motion blur included; a render of part of the
timeline (`--range`) or from the cache makes the same frames, and nothing
beneath an adjustment clip is ever copied from its source. To be safe:

- Draw the region larger than the thing hidden, with room for how far it
  moves between keyframes, for any `shake` on the footage and for the
  streaks of its motion blur: the mask stays where its keyframes put it.
- Prefer a cover, or a mosaic with few blocks across the region, to a
  blur: a light blur leaves shapes readable. `check` reports
  `weak_censor` when a mosaic has more than 10 blocks across the region's
  shorter side, or a blur over a region at most half the canvas each way
  has a radius under a sixth of that side, or the clip fades, dissolves
  or is less than opaque (see [Checking](checking.md)).
- Keep `opacity` at `1` and leave out `fade_in`, `fade_out` and
  transitions on the censoring clip: while it fades, what it hides shows
  through.
- Make the censor its own track above everything: an adjustment clip
  changes only the tracks beneath it.
- After a ripple edit moves the clip hidden, move the censor with it, or
  run `censor` again.

## Transparency

Anything clear lets what is beneath show through: images and video with an
alpha channel (ProRes 4444, PNG, QuickTime Animation, GIF, VP8 or VP9 with
alpha; see [Sources with transparency](rendering.md#sources-with-transparency)),
text and shapes around their outlines, keyed and masked pictures, and
compositions where their clips draw nothing. Opacity, blend modes, masks,
color correction, effects and transitions all work on what is visible.

A project with `"output": {"background": "transparent"}` has nothing at the
bottom: rendered to ProRes 4444 or VP9, or as a PNG frame, it is an overlay
for another editor or another dukcut project (see
[Transparent output](rendering.md#transparent-output)).

<!-- nav -->

---

[← Color and effects](color-and-effects.md) · [Contents](README.md) · [Animation →](animation.md)
