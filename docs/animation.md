# Animation

Almost every visual setting, and the volume, can change over time. Give it a
list of keyframes instead of a single value, and pick an ease for the
motion between them.

`scale`, `position`, `opacity`, `rotation`, `crop`, `radius`, `speed`,
`gain_db`, `audio.pan`, `text.color`, `shape.color`, a shape's `gradient.angle` and the
`color` and `opacity` of its stops, the `size`, `position`, `radius` and
`feather` of a `mask`, every value of `grade` and `effects` (`grade.lut.intensity`
included, the points of `grade.curves` not; in `effects`, `lens`, `sharpen`,
`vignette`, `blur` and every number of `rgb_split`, `glow`, `directional_blur`,
`zoom_blur` and `spin_blur`, their `center` included), the `tolerance`, `softness`
and `spill` of a `chroma_key`, and the `amount`, `rotation` and `scale` of a
[`shake`](#shake) accept keyframes instead of a single value. `t` is in seconds from
the start of the clip; a key's `ease` shapes the move from it to the next
key (the default is `linear`).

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
`rgb_split` or `directional_blur`, and of `chroma_key`,
`lut.intensity`, a mask's values, a gradient stop's opacity, each channel
of a color; a `scale` at 0 or below shows nothing, or on an adjustment clip
only the background); `position`, `rotation`,
`gain_db`, `grade.hue`, the `angle` of an `rgb_split` or `directional_blur`
and a gradient's `angle` move freely. A `speed` ramp takes only eases that stay
between its keys (`validate` names the others): back, elastic, a spring
with bounce and a bezier with `y1` or `y2` outside 0 to 1 are refused there.

## Colors, gradients and crops

Colors move channel by channel between their `"#rrggbb"` values. A shape
whose gradient moves is drawn again on every frame, as one whose color
moves is; a fixed gradient is drawn once. An animated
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
animated text.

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
