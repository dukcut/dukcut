# Compositing

How a clip's picture sits over what is beneath it: show only part of it with
a mask or through another track, give it a shadow, remove a green screen or
a black one, blend it like a light leak, change everything below it at once
with an adjustment clip, or hide a face or a licence plate.

## Masks

```json
{"id": "face", "asset": "interview", "start": 0, "duration": 8,
 "mask": {"kind": "ellipse", "size": [0.5, 0.9], "feather": 0.05}}
```

| Field | Meaning |
|---|---|
| `mask.kind` | `rect` (default), `ellipse` or `path` |
| `mask.size` | Width and height as fractions of the clip's picture, from 0 to 4, default `[1, 1]`. Can be animated: a reveal can grow from `[0, 0]`, which shows nothing |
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

## Luma key

```json
{"id": "smoke", "asset": "smoke_on_black", "start": 0, "duration": 6,
 "luma_key": {"threshold": 0.05, "softness": 0.6}}
```

| Field | Meaning |
|---|---|
| `luma_key.keep` | `bright` (default) removes what is dark; `dark` removes what is bright |
| `luma_key.threshold` | How close to black (with `keep: dark`, to white) a pixel may be and still be removed entirely, `0` to `1`, default `0.1`. Can be animated |
| `luma_key.softness` | How much farther pixels fade from transparent back to opaque, `0` (hard) to `1`, default `0.2`. Can be animated |
| `luma_key.unmultiply` | Takes the black (with `keep: dark`, the white) out of the colors of what is left partly transparent. Default `true` |

A luma key makes the dark parts of a clip's picture transparent, or with
`keep: dark` the bright ones. Brightness is the picture's luma from black
(`0`) to white (`1`); a pixel within `threshold` of the end that goes is
removed entirely, and over the next `softness` it fades back to opaque.
`{"threshold": 0, "softness": 1}` turns brightness straight into opacity:
the usual key for smoke, sparks, fire, dust and light leaks shot on black.
It does what the `screen` blend mode does for such elements, and more:
the result is a picture with transparency, so it can be masked, matted,
given a shadow, blended in any mode and drawn over a transparent output.
With `keep: dark` it knocks the white background out of a scanned logo or
a drawing.

A pixel left partly transparent was a mix of the element's own color and
the black around it. `unmultiply` gives it its own color back (its color
divided by its opacity, the "unmultiply" of other editors), so a spark's
glow stays bright and warm over a light picture instead of leaving a dark
ring. With `keep: dark` it takes out white the same way. Set it to `false`
to keep the colors as they are.

It applies where the chroma key does, right after it when a clip has both:
`mask`, rounded corners, `grade`, `effects`, the shadow and the `blend` mode
follow the outline it leaves. It works on clips that play an asset or a
composition; on text, shapes and adjustment clips it is an `invalid_value`.
A keyed clip is never copied from its source.

## Track mattes

```json
{"tracks": [
  {"id": "footage", "kind": "video", "clips": [
    {"id": "beach", "asset": "beach", "start": 0, "duration": 5,
     "matte": {"track": "title"}}]},
  {"id": "title", "kind": "video", "clips": [
    {"id": "word", "text": {"content": "SUMMER", "size": 0.35, "font": "DejaVu Sans Bold"},
     "start": 0, "duration": 5, "scale": [{"t": 0, "v": 0.8}, {"t": 5, "v": 1.1}]}]}]}
```

| Field | Meaning |
|---|---|
| `matte.track` | Id of a video track of the same timeline (the project's, or the composition the clip is in) whose picture says where the clip shows |
| `matte.from` | `alpha` (default): the clip shows where the track's picture covers. `luma`: where it is bright, from black (hidden) to white (shown), times where it covers |
| `matte.invert` | `true` shows the clip where the matte does not let it through instead: the matte cuts a hole |

A track matte shows a clip's picture only where another track draws
something at the same moment. That track is the matte: its clips are
drawn only as the matte of the clips that name it, never by themselves.
Anything can be on it, placed, animated and timed in its own right: text
(with its `animate`, shadow and emoji), shapes and SVG paths, pictures and
video with transparency, compositions. The four classic uses:

- Video inside text: the footage shows through the letters of a title, as
  above. Animate the text and the window moves and grows with it.
- A reveal through a brush stroke or an ink bleed: a stock video of white
  strokes on black, with `"from": "luma"`, paints the picture in.
- A picture inside a moving shape or a logo: a `shape` (an ellipse, a
  star, an SVG `path`) on the matte track, keyframed like any clip.
- A gradient wipe: a gray-scale clip (a gradient shape whose stops move,
  or a video) with `"from": "luma"` reveals the picture from dark to
  light; with `invert`, it hides it the same way.

Several clips can name the same track. Where the matte's track draws
nothing (between its clips, before the first, after the last) the clip is
hidden, or with `invert` shown whole; `check` reports the stretches where
a clip is hidden that way as `empty_matte`. A matte's clips are still
heard: give them `mute` when their sound is not wanted.

In order, a matted clip's picture is keyed, cropped, given its corners,
`mask`, `grade` and `effects`, then placed on the canvas with its `scale`,
`position`, `rotation`, `opacity`, fades and motion blur, and only then
cut by the matte, which lies where its own clips put it on the canvas. Its
shadow is cast by what the matte leaves, and its `blend` mode applies last.
In a transition the matte stays where it is while the clip slides or
pushes under it. The matte's clips go through all of that in their own
right before they become the matte; their `blend` mode plays no part.

A matted clip is never copied from its source, nor is anything beneath
it; a matte's track alone covers nothing. Changing a matte's clips renders
again the frames of the clips it mattes. Removing the matte's track is
refused while a clip names it (set that clip's `matte` to `null` first).
A clip cannot be matted by its own track or by an audio track, a matte's
clips cannot have mattes of their own, and an adjustment clip can neither
have a matte (use its `mask`) nor be on a matte's track: each is an
`invalid_value`; a track that is not there is `unknown_track`.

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

- `scale`, `position`, `anchor` and `rotation` move everything beneath it as one
  picture, as they would a clip that fills the canvas: `scale` (uniform or
  `[x, y]`, negative to flip) and `rotation` (in degrees clockwise) about
  `anchor` (default `[0, 0]`, the middle of the canvas; `[0, 1]` is the bottom
  edge), then `position` in the same units (`[0.5, 0]` moves it right by a
  quarter of the width). They can be animated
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
`chroma_key`, `luma_key`, `matte` and `blend` are `invalid_value`,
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
text and shapes around their outlines, keyed, masked and matted pictures, and
compositions where their clips draw nothing. Opacity, blend modes, masks,
color correction, effects and transitions all work on what is visible.

A project with `"output": {"background": "transparent"}` has nothing at the
bottom: rendered to ProRes 4444 or VP9, or as a PNG frame, it is an overlay
for another editor or another dukcut project (see
[Transparent output](rendering.md#transparent-output)).

<!-- nav -->

---

[← Color and effects](color-and-effects.md) · [Contents](README.md) · [Animation →](animation.md)
