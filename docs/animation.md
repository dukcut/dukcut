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
`zoom_blur` and `spin_blur`, their `center` included) and the `tolerance`, `softness`
and `spill` of a `chroma_key` accept keyframes instead of a single value. `t` is in seconds from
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

## Animation and edits

Edits keep animations in place on the timeline: trimming or splitting a
clip shifts its keyframes to match, and the times of a caption's `words`
with them. Keys may lie before a clip's start or after its end, so a split
inside an eased move keeps both keys in each half and each half shows
exactly the values it showed before, whatever the ease. `dukcut describe
project.json --clip ID` lists each animated setting's keys and eases.

A caption's timed `words` are not keyframes but change the picture over
time too: rendering, the cache and `diff` follow how far its words have
got frame by frame (see [Captions word by word](text-and-captions.md#captions-word-by-word)).

<!-- nav -->

---

[← Compositing](compositing.md) · [Contents](README.md) · [Transitions →](transitions.md)
