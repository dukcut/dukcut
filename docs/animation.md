# Animation

Almost every visual setting, and the volume, can change over time. Give it a
list of keyframes instead of a single value, and pick an ease for the
motion between them.

`scale`, `position`, `anchor`, `opacity`, `rotation`, `crop`, `radius`, `speed`,
`gain_db`, `audio.pan`, `text.color`, the `value` of a text's
[`number`](text-and-captions.md#numbers-that-count), `shape.color`, `shape.fill_opacity`, `shape.size`, `shape.radius`, `shape.outline`, `shape.width`, `shape.trim_start`, `shape.trim_end`, `shape.trim_offset`, `shape.morph`, `plane.depth`, `plane.tilt`,
`plane.camera.position`, `plane.camera.depth`, `plane.camera.tilt`, `plane.camera.fov`, every
number and color of a [gradient](images-and-shapes.md#gradients) (a shape's,
a visualizer's or `output.background`'s: `angle`, `center`, `radius`, and the
`at`, `color` and `opacity` of its stops), the `size`, `position`, `radius` and
`feather` of a `mask`, every value of `grade` and `effects` (`grade.lut.intensity`
and the points of [`grade.curves`](color-and-effects.md#curves-and-luts)
included; in `effects`, `lens`, `sharpen`,
`vignette`, `blur`, `pixelate` and every number of `rgb_split`, `glow`, `directional_blur`,
`zoom_blur` and `spin_blur`, their `center` included), the `tolerance`, `softness`
and `spill` of a `chroma_key`, the `threshold` and `softness` of a
`luma_key`, the `amount`, `rotation` and `scale` of a
[`shake`](#shake) and the `shutter` of a [`motion_blur`](#motion-blur) accept
keyframes instead of a single value. `t` is in seconds from
the start of the clip; a key's `ease` shapes the move from it to the next
key (the default is `linear`).

A text can also come in and go out by letter, word or line, one after
another, with [`text.animate`](text-and-captions.md#animating-text)
(`{"in": "typewriter"}`, `{"in": "rise", "out": "fade"}`); those units take
the same eases, and the clip's keyframes apply over them.

```json
"position": [{"t": 0, "v": [-1.3, 0], "ease": "out_back"}, {"t": 0.8, "v": [0, 0]}],
"opacity": [{"t": 0, "v": 0}, {"t": 0.5, "v": 1}],
"crop": [{"t": 0, "v": [0, 0, 1, 1], "ease": "in_out"}, {"t": 4, "v": [0.25, 0.25, 0.5, 0.5]}],
"scale": [{"t": 0, "v": 0.6, "ease": {"kind": "spring", "bounce": 0.4}}, {"t": 0.6, "v": 1}]
```

## Eases

| `ease` | Move from the key to the next |
|---|---|
| `linear` | Constant speed (the default) |
| `in`, `out`, `in_out` | Starts slowly, ends slowly, both: the same as `in_cubic`, `out_cubic`, `in_out_cubic` |
| `hold` | Stays, then jumps at the next key |
| `in_sine`, `in_quad`, `in_cubic`, `in_quart`, `in_quint`, `in_expo`, `in_circ` | Starts slowly, from gentlest (`sine`) to sharpest (`expo`, `circ`); each also as `out_…` and `in_out_…` |
| `in_back`, `out_back`, `in_out_back` | Pulls back before it starts, or goes about 10% past the next key and comes back: overshoots |
| `in_elastic`, `out_elastic`, `in_out_elastic` | Winds up, or springs past the next key and rings into it: overshoots |
| `in_bounce`, `out_bounce`, `in_out_bounce` | Bounces on the next key (or off this one), never past it |
| `[x1, y1, x2, y2]` | A cubic bezier, as CSS `cubic-bezier()`: `[0.25, 0.1, 0.25, 1]` is CSS `ease`. `x1` and `x2` from 0 to 1; `y1` or `y2` outside 0 to 1 overshoots |
| `{"kind": "spring", "bounce": 0.3}` | A damped spring that lands on the next key at its time. `bounce` from 0 (glides in, never past) to 0.9 (rings many times), 0.3 when left out; above 0 it overshoots |
| `{"kind": "steps", "count": 4}` | `count` equal jumps, as CSS `steps()`: holds this key's value for a quarter of the time, then jumps a quarter of the way, and so on |

The named curves are the usual ones (easings.net, Robert Penner's). A
spring cannot run freely, since the next key fixes when it arrives: it is
stiff enough that its motion dies down by a factor of 1000 over the
segment, whatever the bounce, and the little that is left is spread evenly
over the segment so it lands exactly.

## Overshoot and limits

An ease that overshoots takes the value past its keys. Where a setting has
a range, the value is held inside it (opacity, radius, crop, `pan`, the
values of `grade` but `hue`, of `effects` but the `angle` of a
`rgb_split` or `directional_blur`, and of `chroma_key` and `luma_key`,
`lut.intensity`, a mask's values, a gradient stop's opacity, a gradient's
`radius` (at 0), each channel
of a color; a `scale` that overshoots past 0 between keys on the same side of 0
shows nothing, or on an adjustment clip only the background, while keys on
opposite sides of 0 flip through it); `position`, `anchor`, `rotation`,
`gain_db`, `grade.hue`, the `angle` of an `rgb_split` or `directional_blur`
and a gradient's `angle` and `center` move freely. A gradient stop's `at`
and the points of a curve must stay from 0 to 1 the whole way: `validate`
refuses an ease that takes them out. A `speed` ramp takes only eases that stay
between its keys (`validate` names the others): back, elastic, a spring
with bounce and a bezier with `y1` or `y2` outside 0 to 1 are refused there.

## Colors, gradients and crops

Colors move channel by channel between their `"#rrggbb"` values, in R'G'B'
as written (gamma-encoded, like CSS), gradient stops' colors too. A shape
or a background whose gradient moves is drawn again on every frame where it
changes, as one whose color moves is; a fixed gradient, and a moving one
where it holds still, is drawn once. A background's keys are in seconds
from the start of the output. The number of a gradient's stops is fixed; a
stop whose `at` moves behind the one ahead of it is held at that one's
place, as CSS does. A curve's keys are whole curves (see
[Curves and LUTs](color-and-effects.md#curves-and-luts)). An animated
`crop` moves in steps of two pixels of the asset, since its edges fall on
even pixels: for a slow, smooth push-in animate `scale` and `position`
instead. Keyframes on `speed` make a [speed ramp](speed.md).

## Shake

```json
"shake": {"amount": [{"t": 0, "v": 0.02, "ease": "out"}, {"t": 0.3, "v": 0}], "rotation": 1}
```

`shake` jitters a clip's picture like a handheld or hit camera: smooth
noise, not a new random place on every frame. On footage, an image, text,
a shape or a composition it moves the clip's own picture; on an
[adjustment clip](compositing.md#adjustment-clips) it moves everything
beneath it, the usual way to shake the whole frame on a beat. `{}` is a
typical shake.

| Field | Meaning |
|---|---|
| `amount` | The most the picture moves each way, across and down alike, as a fraction of the canvas height (like `shadow.offset`; in `position` units that is twice as much down, and twice the height over the width across): `0.02` is about 22 pixels at 1080p. It moves about a third of that on average. `0` to `0.5`, default `0.02`. Can be animated |
| `frequency` | How fast it moves: about how many times a second it changes direction, as After Effects' `wiggle`. `3` is a handheld sway, `12` a shake, `25` a rattle. `0.1` to `60`, default `12`. Fixed, it cannot be animated |
| `rotation` | The most it turns each way, in degrees. `0` to `45`, default `0`. Can be animated |
| `scale` | The most it grows or shrinks, as a fraction of its size: `0.05` zooms between 0.95 and 1.05 times. `0` to `0.5`, default `0`. Can be animated |
| `seed` | An integer; another one gives another shake of the same character. Default `0` |
| `phase` | Seconds into the shake at the clip's start, default `0`. Edits set it (see below); there is seldom a reason to write it |

The jolt adds to the clip's `position` and `rotation` and multiplies its
`scale`, about wherever they put it, with every ease of theirs. Across,
down, the turn and the zoom move independently of each other, and none of
them ever goes past its peak. The motion is a function of time alone,
seconds from the clip's start, like its keyframes: `speed` does not change
it, and every frame shows the same jolt however it is rendered (a range,
in parallel pieces, from the cache). A shake whose peaks are all `0`, keys
included, is no shake: it costs nothing and changes nothing.

A moved picture uncovers what is beneath it at its edges, the background
if nothing is. To keep the frame full, scale the clip up to at least
`1 + 2 × amount` (for a picture that fills the frame; `amount` is its
peak), plus about `0.03` for each degree of the shake's `rotation` on a
16:9 or 9:16 frame, plus the shake's own `scale`: `"scale": 1.06` covers a
shake of `0.02`, `1.08` one of `0.02` that also turns by `0.5`°. An
adjustment clip is no different: pair its `shake` with a `scale` of its
own. Nothing scales up for you.

For an impact, start an adjustment clip on the beat and ease the amount to
nothing over a fraction of a second:

```json
{"id": "hit", "adjustment": {}, "start": 8.3, "duration": 0.3, "scale": 1.06,
 "shake": {"amount": [{"t": 0, "v": 0.02, "ease": "out"}, {"t": 0.3, "v": 0}], "frequency": 14}}
```

`{"op": "move_clip", "clip": "hit", "start": "@beat_12"}` puts it on a beat
marker (see [Beats](beats.md)).

`describe --clip` lists a shake's keys with the other animations, and
`dukcut check` judges shaking text where the shake can take it, as it does
animated text. To streak a shake as a camera would, give the clip
[`motion_blur`](#motion-blur).

## Motion blur

```json
"motion_blur": {}
"motion_blur": {"shutter": 1, "footage": false}
```

`motion_blur` blurs whatever moves during a frame along the way it moves,
as a camera whose shutter stays open part of the frame would. It blurs two
kinds of motion:

- what dukcut moves: the clip's animated `scale`, `position` and
  `rotation` and its `shake`. On an [adjustment
  clip](compositing.md#adjustment-clips) that is everything beneath it, as
  the adjustment clip moves it: a zoom punch or an impact shake on the beat
  streaks the whole frame. A clip that plays a composition blurs the
  motion of the composition's picture as a whole; the clips inside set
  their own.
- with `footage` (on by default), what moves inside a video, found by
  optical flow between its source frames: see [Motion blur of
  footage](speed.md#motion-blur-of-footage). It does nothing for pictures,
  text, shapes, compositions and adjustment clips.

| Field | Meaning |
|---|---|
| `shutter` | How long the shutter is open, as a fraction of the time between two frames: `0.5` (the default) is film's 180° shutter, `1` streaks each thing the whole way it moves from one frame to the next, and up to `2` overlaps the frames around it for an exaggerated streak. `0` is no blur. Can be animated: the value at each frame's time applies to that frame |
| `footage` | Whether motion inside a video's footage is blurred too. Default `true`. It costs a motion estimate per source frame and more (see [Performance](speed.md#performance)); `false` blurs only what the clip moves |

`output.motion_blur` gives every clip on a video track that has no
`motion_blur` of its own the same setting, so one line turns it on for a
whole montage. A clip's own `motion_blur` takes its place entirely (fields
it leaves out take their defaults, not the project's), and
`"motion_blur": {"shutter": 0}` turns it off for that clip. Clips on audio
tracks ignore it, as they ignore every picture setting.

The shutter is open for `shutter` of a frame's time, centred on the
frame's time. dukcut follows the corners of the clip's picture (for an
adjustment clip, of the canvas it moves) across that stretch, then draws
the picture at one moment for about every pixel the farthest-travelling
corner goes, each moment in the middle of its share of the exposure, and
averages them, colour weighted by how much of each pixel the picture
covers. A move, a zoom and a turn streak alike: along their path, along
radii, along arcs; a moving title's edges fade out over the background as
its letters pass. It draws at most 32 moments; past 32 pixels of travel
in one frame's exposure the copies are more than a pixel apart. A picture
that goes nowhere during the exposure (under a pixel) is drawn once, at
the frame's time, exactly as without motion blur, so a clip that rests
costs nothing. Before a clip's start and after its end its animation holds
its first and last values, as keyframes do, so its first and last frames
are blurred only by the motion within the clip. Opacity, fades, `grade`,
`effects`, the mask and the shadow are taken once per frame, at the
frame's time; the shadow moves with the picture and is blurred with it.

Each moment is a whole draw of the picture, so a full-frame clip panning
40 pixels a frame at the default shutter costs 20 draws: about 0.4 s a
1080p frame on one core. A small title costs far less.

```json
{"id": "title", "text": {"content": "HEADSHOT", "size": 0.15}, "start": 2, "duration": 1.5,
 "position": [{"t": 0, "v": [-1.5, 0], "ease": "out_cubic"}, {"t": 0.4, "v": [0, 0]}],
 "motion_blur": {"shutter": 1}}
```

`describe --clip` shows `motion_blur` with its shutter, and `footage` where
it blurs a video's footage.

## Punch-ins

A punch-in pushes the picture in on a phrase, holds it there and comes
back. The `punch_in` edit writes it as `scale` keyframes:

```bash
dukcut edit project.json '{"op":"punch_in","track":"v1","range":[5,7],"scale":1.2,"ramp":0.2,"out":0.4}'
```

| Field | Meaning |
|---|---|
| `track` or `clip` | The clips of the track that play in `range`, or one clip |
| `range` | The stretch held pushed in: `[start, end]` in timeline seconds or marker references (`["@w3", "@w5.end"]`), or `"@id"` for a marker that spans it |
| `scale` | How far in, times the clip's scale outside the punch: 1.15 by default. On a clip at scale 1.3, 1.2 holds 1.56. Below 1 pulls out |
| `ramp` | Seconds the push in takes, ending at the start of `range`: 0.2 by default. 0 is a hard punch, a jump on the first frame of `range` |
| `out` | Seconds the way back takes, from the end of `range`: `ramp` by default. 0 jumps back on that frame |
| `ease`, `ease_out` | The ease of both ramps (`in_out_cubic` by default), and of the way back only |
| `to` | The point of the canvas to push in on, as `position` writes it (`[0, 0]` the centre, `[1, 1]` the bottom-right corner). That point stays where it is on screen and the picture grows about it, so `position` gets keys too. By default the clip's own centre, and only `scale` changes |

The picture is fully in from the start of `range` to its end: take the
`range` of a phrase from `dukcut words` and it is already in when the
phrase begins. On a clip that starts at 4 s, the edit above writes:

```json
"scale": [{"t": 0.8, "v": 1.0, "ease": "in_out_cubic"}, {"t": 1.0, "v": 1.2},
          {"t": 3.0, "v": 1.2, "ease": "in_out_cubic"}, {"t": 3.4, "v": 1.0}]
```

Keys fall on frames, in seconds from the clip's start: `in` and `speed`
do not change them. A hard punch is a key with the `hold` ease on the
frame before the jump.

With `track`, the range may run over cuts, such as a talk cut into pieces
by `cut_silences`. Each clip gets its part: across a cut both clips stay
pushed in, the ramp in is on the first clip and the way back on the last.
A ramp that does not fit in its clip is shortened to what fits, down to a
hard punch on the clip's first or last frame, and the edit's notes say so.
Any clip on a video track takes a punch-in. On an adjustment clip it
pushes in on everything beneath it, like a camera.

The punch multiplies what the clip's `scale` (and with `to`, `position`)
is around it, which must hold still there: a fixed value, or keys that
keep one value over the punch and its ramps. Outside the ramps nothing
changes. Several punches on one clip add up, one after another in one
edit too:

```bash
dukcut edit project.json '[{"op":"punch_in","track":"v1","range":[5.7,8]},
                           {"op":"punch_in","track":"v1","range":[14.2,15.1],"ramp":0}]'
```

A punch that would overlap another (ramps included) is refused, naming
where the value already moves. To change one, set `scale` (and
`position`) back with `set` and apply the punches again;
`{"op":"set","clip":"b","fields":{"scale":null,"position":null}}` removes
every punch of clip `b`, or edit its keys with `set` as for any animation.

## Following a point

A label that stays on a person, a blur that stays on a face: `dukcut
track` follows a point of a video through it, and the `follow` edit writes
the track as `position` keys of another clip.

```bash
dukcut track project.json --clip interview --at 4.2 --point 0.31,-0.18
dukcut edit project.json '{"op":"follow","clip":"name","target":"interview","at":4.2,"point":[0.31,-0.18],"offset":[0,-0.25]}'
```

`point` is where the point is on the canvas at `at`, in `position` units
(`[0, 0]` the centre, `[1, 1]` the bottom-right corner): read it off a
`dukcut frame` of that moment. The track is worked out in the footage's
own pixels and put back on the canvas through the clip's `crop`, `fit`,
`scale`, `position`, `rotation` and `shake` on each frame, and its source
frame through `in`, `speed`, ramps, reversed and looped play, so it lands
where the point is seen.

| Field of `follow` | Meaning |
|---|---|
| `clip` | The clip that moves: a text, a shape, an image, a composition, or with `property: "mask"` an adjustment clip's mask |
| `target` | The clip whose footage is followed: a video on the project's own timeline (not inside a composition) |
| `at`, `point` | The moment (timeline seconds or a marker) and the point on the canvas then |
| `offset` | Added to the point, in `position` units: `[0, -0.25]` keeps the clip an eighth of the canvas above it. `[0, 0]` by default |
| `property` | `position` (the default), or `mask`: the `mask.position` of an adjustment clip that does not move its own picture, whose mask is then in canvas units. That is how a moving face is censored: a masked adjustment clip with a blur or pixelate, following the face |
| `range` | Only this stretch of the timeline; by default wherever `clip` plays |
| `size` | The side of the square of picture matched, as a fraction of the footage's height: `0.08` by default. Larger holds on better through noise; smaller keeps to a small thing |
| `tolerance` | How far the keys may stray from the track, in canvas pixels: `0.5` by default. The track is thinned to as few keys as come that close, on frames, `linear` between |

The square around the point on the frame at `at` is looked for on every
frame after it and before it, searched around where it was going, matched
against that first square (so the track does not drift) and placed
between pixels. Where it no longer matches well (it is covered, turns,
grows, blurs or changes its look) or reaches the edge of the picture, the
track stops, and both `dukcut track` and the edit say where and why; the
clip holds its last place after it. Pick a point with detail, a corner or
a texture, not an even wall: one without detail is refused. To go on past
a loss, follow again from a moment after it with a `range` that starts
there, and keep both sets of keys by giving each its own stretch.

The `follow` edit replaces the clip's earlier `position` keys (or its
mask's). `dukcut track` prints the same keys the edit writes (`--all`
every frame, with how alike each match was), and `--json` answers with
them. The footage is matched at most 640 pixels wide: a 1080p frame at a
third of its size, and a track is kept in `.dukcut/analysis` beside the
video, so asking again is instant.

What it does not do: follow something that turns, grows or changes its
look a lot (it is lost), stretches of `frames: blend` or `flow` (the
nearest source frame is used), or a clip inside a composition.

## Stabilizing

```bash
dukcut edit project.json '{"op":"stabilize","clip":"handheld","strength":0.7}'
```

`stabilize` takes the shake out of a clip's footage. The camera's motion
from each frame to the next (a move, a turn and a zoom) is found from the
optical flow that slow motion uses, on frames at most 320 pixels wide,
taking the motion most of the picture agrees on, so a person walking
across the shot does not pull it along. A turn or zoom is only taken when
it fits clearly more of the picture than a plain move does: from one frame
to the next they are a fraction of a degree, as small as the error of
the measure, which would otherwise add up to a turn that is not there. A
slow roll of the camera is therefore kept, a sudden one taken out. The motions chained give the
camera's path; the path is smoothed, and each frame is moved from where
the camera put it to where the smoothed path does. That move is written
as ordinary `position`, `rotation` and `scale` keys on the clip, thinned
to as few as come within a quarter of a pixel (and a hundredth of a
degree, and 0.02% of the scale), with a zoom about the clip's centre so
no edge shows.

| Field | Meaning |
|---|---|
| `clip` | A clip of a video on the project's own timeline |
| `strength` | How much of the motion is taken out, from `0` (none) to `1` (held still, as far as the zoom allows). The smoothing is a Gaussian about `0.5 × strength / (1 − strength)` seconds wide: `0.5` smooths over half a second and keeps a deliberate pan, `0.8` over two seconds. `0.7` by default |
| `crop` | `"auto"` (the default): the least zoom that keeps covered the part of the canvas the clip covered, at most `1.3`. Or a zoom from `1` to `4` to use as it is |

The keys combine with what the clip already did: on each frame the
stabilizing move is applied to the picture as the clip's own `position`,
`scale` and `rotation` put it (a `punch_in`, a slow push), so those stay.
That also means stabilizing twice stabilizes twice: to redo it, `set`
`position`, `scale` and `rotation` back (`null`) and apply it again. A
`punch_in` after it is refused, as the scale now moves; push in first,
then stabilize. A `shake` of the clip still shakes it after.

The edit's notes say how many keys it wrote, the zoom, and how far the
picture moved on average from one frame to the next, before and after.
Where holding it that still needs more than the zoom (a long pan at
`strength` 1, a jolt), edges show on those frames and the notes name
them: lower `strength` or give `crop` a larger zoom. Pairs of frames with
nothing in common (a cut, a white flash) are taken to be still, and noted.
The analysis is kept in `.dukcut/analysis` beside the video, so applying
it again is instant. Reading and analysing a 10 s 1080p clip at 30 fps
takes well under half a minute, most of it decoding; following a point
through it about as long.

Rolling shutter (the wobble of a fast pan on a phone), lens distortion
and the parallax of a camera moving through a scene are not corrected:
only a move, turn and zoom of the whole picture. A clip with
`fit: stretch` out of its proportions is refused.

## Animation and edits

Edits keep animations in place on the timeline: trimming or splitting a
clip shifts its keyframes to match, and the times of a caption's `words`
with them. Keys may lie before a clip's start or after its end, so a split
inside an eased move keeps both keys in each half and each half shows
exactly the values it showed before, whatever the ease. A `shake` moves
the same way: an edit that takes time off a clip's start adds it to the
shake's `phase`, so each half of a split, or what is left after trimming
the head, shakes exactly as it did; moving a clip takes its shake along. `dukcut describe
project.json --clip ID` lists each animated setting's keys and eases.

A caption's timed `words` are not keyframes but change the picture over
time too: rendering, the cache and `diff` follow how far its words have
got frame by frame (see [Captions word by word](text-and-captions.md#captions-word-by-word)).

<!-- nav -->

---

[← Compositing](compositing.md) · [Contents](README.md) · [Transitions →](transitions.md)

## Perspective planes

Planes and native scenes share [physical lenses, Bézier paths and orbits](scenes.md#lens-travel-and-focus).

Put a `plane` on a clip to tilt its picture or move a camera past it. Put
one on a composition to move all its contents together. Leave a title or a
prompt outside that composition with no plane to keep it in screen space.

```json
{
  "id": "panel", "composition": "chart", "start": 0, "duration": 4,
  "plane": {
    "depth": 0.2,
    "tilt": [{"t": 0, "v": [8, -22]}, {"t": 3, "v": [0, 0]}],
    "camera": {
      "position": [{"t": 0, "v": [-0.1, 0]}, {"t": 3, "v": [0.1, 0]}],
      "depth": 0.1, "fov": 50, "near": 0.02
    }
  }
}
```

| Field | Default | Meaning |
|---|---|---|
| `plane.depth_sort` | false | Draw participating planes in order from farthest to nearest |
| `plane.depth` | 0 | Distance behind the original canvas, in canvas heights |
| `plane.tilt` | [0, 0] | Pitch, then yaw in degrees. Positive pitch pushes the bottom away, positive yaw brings the right side closer |
| `plane.camera.position` | [0, 0] | Camera offset right and down in canvas heights on both axes |
| `plane.camera.depth` | 0 | Travel forward from one canvas height in front of the original canvas |
| `plane.camera.tilt` | [0, 0] | Camera pitch and yaw in degrees, with the same axes as the plane |
| `plane.camera.fov` | ≈53.13 | Vertical field of view in degrees from 1 to 179. The default matches the original framing at depth zero |
| `plane.camera.near` | 0.01 | Smallest visible distance along the viewing axis in canvas heights. Positive and fixed |

All fields above except `near` and `depth_sort` accept keyframes in clip-local seconds.
For parallax, give clips with the same start the same camera and different
depths. The SDK can reuse one camera object. A nested composition renders
its own layers first, then projects the result as one flat picture.

Clip placement uses the usual canvas coordinates. Scale and clockwise
rotation precede tilt about the anchor. Masks travel with the texture,
track mattes cut the projected picture and later tracks cover earlier
ones by default. With `depth_sort: true`, each run of participating
planes is sorted by `plane.depth` at the current frame. Equal depths
keep track order. Other active video layers and transitions separate
runs. Use a shared camera. Sorting orders whole planes, so intersecting
planes never split into partially occluding surfaces.

Adjustment clips cannot carry a plane. With motion blur enabled, camera
position, depth, tilt, field of view and the plane transform are sampled
throughout the shutter. Projected corner travel sets the sample count
(up to 32). The draw order stays fixed during the exposure. Large planes
can be expensive. See [Cameras, paths and carousels](templates-and-sdk.md#cameras-paths-and-carousels)
for synchronized camera moves.

The [dashboard example](../sdk/typescript/examples/dashboard.ts) generates
a complete project. From the repository root, with a built binary:

```sh
bun sdk/typescript/examples/dashboard.ts > dashboard.json
target/debug/dukcut render dashboard.json -o dashboard.mp4
```

Use `--control` on the Bun command for the same design without the camera,
cursor, line marker and icon morph.
