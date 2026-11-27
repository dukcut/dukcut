# Speed

Play footage faster or slower, freeze it, play it backwards, or ramp the
speed with keyframes. The sound follows, keeping its pitch or not.

```json
{"id": "rush", "asset": "interview", "start": 4, "in": 20, "duration": 3, "speed": 2}
```

`speed` plays the asset faster or slower: `2` twice as fast, `0.5` at half
speed, anything from `0.1` to `10`. `duration` stays the clip's length on
the timeline, so this clip plays 6 seconds of the asset, from 20 to 26, and
`in + duration × speed` cannot run past its end.

## Repeated or blended frames

Output frame `n` of a clip shows the source frame on screen at
`in + n / fps × speed` seconds. Slow motion repeats frames and fast motion
skips them, unless the clip blends them:

```json
{"id": "drop", "asset": "skate", "start": 10, "in": 4, "duration": 4, "speed": 0.25, "frames": "blend"}
```

`"frames": "blend"` makes each picture from the source frames around the
moment it shows, in the working color space, on every plane including
transparency:

- A moment between two source frames shows both, weighted by how close
  each is: at `0.25` the pictures are 100/0, 75/25, 50/50 and 25/75 mixes of
  each frame and the next. A moment on a source frame (within 1.4 µs)
  shows it untouched, so a clip at speed `1` from a source of the output's
  frame rate, starting on one of its frames, is exactly what it is without
  blending.
- A frame that spans several source frames, faster than `1` or from a
  source with more frames per second than the output, is their average: it
  looks at as many evenly spaced moments across the source it covers (from
  what it shows up to what the next frame shows) as that holds source
  frames, rounded, at most 8, each mixed as above. At `2`, or 60 fps footage
  on a 30 fps timeline, each picture is the mean of two frames; at `10`,
  eight moments spread over ten frames. Up to 1.5 frames per frame it is a
  single mix, so 30 fps footage on a 24 fps timeline gets no averaging.
- The same goes for ramps, clips played backwards (whose frame covers the
  source from what it shows up to what the frame before it showed) and
  frame-rate conversion at any speed: 24 fps footage on a 30 fps timeline
  is mixed on four frames out of five.

With transparency, colors are weighted by opacity, so a clear pixel lends
no color. `frames` applies to clips that play video; it changes nothing on
images and freeze frames, and a composition's clips set it for
themselves. Everything else that applies to the clip's picture (crop,
grade, effects, chroma key, mask, blend mode, transitions) applies to the
mixed picture. A blended picture depends only on the clip and the frame,
never on what was decoded before, so ranges and pieces render it the same.
Blending reads the frames it needs as it plays on (backwards, from the
frames kept for reading backwards), so it decodes no more than `nearest`
does. Mixing two 1080p frames takes about 2 ms on one core, averaging
several about 10 ms, and both several times that for a source with
transparency; 10 s of 1080p at `0.25` rendered in about 3.2 s instead of
2.8 s on six cores.

Blending is a cross-fade of whole frames, not motion-compensated
interpolation: something that moves far between two frames shows twice,
faded, rather than halfway. That is the smoother choice for slow motion down
to about `0.25` and for frame-rate conversion, but there is no optical-flow
mode; for smooth slow motion of fast action, shoot at a higher frame rate.

## Freeze frames

`"speed": 0` is a freeze frame: the frame at `in` for the whole clip, with
no sound.

## Playing backwards

A negative speed plays the asset backwards, from `-0.1` to `-10`:

```json
{"id": "rewind", "asset": "interview", "start": 7, "in": 20, "duration": 3, "speed": -2}
```

The clip plays the same stretch of the asset as it would at `2`, from `in`
to `in + duration × |speed|` (20 to 26 here), but from its end down: it
starts on 26 and ends on `in`. So flipping the sign of `speed` reverses a
clip without touching `in`, and at `-1` its frames are those of the clip at
`1` in reverse order: output frame `n` of a clip of `N` frames shows the
source frame at `in + (N − 1 − n) / fps × |speed|`. The sound plays
backwards too, through `pitch`, effects, fades and transitions like any
other. `in + duration × |speed|` cannot run past the asset's end; `dukcut
describe project.json --clip rewind` shows the stretch and that it plays
backwards.

A rewind, the picture running back over what was just seen, is two clips of
the same asset: the forward one, then one at a negative speed whose stretch
ends where the first one stops.

```json
{"id": "run", "asset": "interview", "start": 0, "in": 20, "duration": 3},
{"id": "back", "asset": "interview", "start": 3, "in": 20, "duration": 1, "speed": -3}
```

## Speed ramps

Keyframes make a speed ramp (see [Animation](animation.md)):

```json
{"id": "punch", "asset": "interview", "start": 7, "in": 26, "duration": 3,
 "speed": [{"t": 0, "v": 1, "ease": "in_out"}, {"t": 1, "v": 4, "ease": "hold"}, {"t": 2, "v": 4, "ease": "in_out"}, {"t": 3, "v": 1}]}
```

This clip eases from normal speed up to 4× over its first second, holds it
for a second and eases back. It plays as much of the asset as its speeds add
up to (the area under the curve, here 9 seconds), and that cannot run past
the asset's end; `dukcut describe project.json --clip punch` shows the
source range it reads. Every keyframe must be between `0.1` and `10`, or
every one between `-10` and `-0.1` for a ramp played backwards: a ramp
cannot change direction, so a slow-down that turns into a rewind is two
clips, one ramping down to `0.1`, then one ramping from `-0.1` on. To end
a ramp on a still picture, follow the clip with one at speed `0`. Before the
first key and after the last the speed holds, as for any animation. A
ramp's eases must stay between its keys, so `back`, `elastic`, a spring
with bounce and a bezier that overshoots are refused on `speed`; every
other ease is followed exactly, its area worked out in closed form or, for
a spring, by a fixed Gauss–Legendre sum accurate to about 1e-12.

## The sound

The sound follows the speed. With `"pitch": "keep"` (the default) it is
stretched in time and keeps its pitch, which sounds natural between speeds
`0.5` and `2` and grows choppy or echoing beyond them (`dukcut check`
reports `stretched_audio` there). `"pitch": "shift"` resamples it instead,
so the pitch rises and falls with the speed, like a tape. Either way it
lasts exactly as long as the clip, and follows a ramp sample by sample.
Played backwards, `|speed|` is what counts: at `-1` the samples are those
of the stretch in reverse order, exactly.

## Edits and speed

Edits work in timeline seconds: trimming `head` from a clip at speed `2`
moves its `in` by twice that, and splitting it starts the second half where
the first one's source ends; a ramp stays where it was on the timeline, each
half keeping its share. Played backwards it is the other way round, since
the clip ends on its `in`: trimming `head` keeps `in`, trimming `tail` moves
it up by the source the tail played, and of the two halves of a `split` the
second keeps `in` and the first starts where the second ends (`in` 20,
`duration` 3, `speed` -2 split at 1 s: the first half has `in` 24, the
second `in` 20). Either way each half shows the frames it showed before.
In a transition a clip played backwards plays on into the source above its
stretch before its start, and below its `in` after its end. Animation keys
are in timeline seconds too and are not affected by `speed`. A clip with a
speed other than `1` is never copied from its source, and one with
`"frames": "blend"` only where its frames fall exactly on the source's (see
[Stream copy](rendering.md#stream-copy)).

## Performance

Reading backwards, each decoder keeps up to 256 MB of decoded frames (about
80 of 1080p, 20 of 4K), decoded forward from the keyframe before them; a
source with keyframes further apart is decoded again for each such window,
so a clip played backwards renders a few times slower than forwards. Its
sound is decoded in chunks of 65 536 samples.

<!-- nav -->

---

[← Transitions](transitions.md) · [Contents](README.md) · [Compositions →](compositions.md)
