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

## Repeated, blended or flowed frames

Output frame `n` of a clip shows the source frame on screen at
`in + n / fps × speed` seconds. Slow motion repeats frames and fast motion
skips them. `frames` says what to do instead where source and output
frames do not line up one to one:

```json
{"id": "drop", "asset": "skate", "start": 10, "in": 4, "duration": 4, "speed": 0.25, "frames": "flow"}
```

- `nearest` (the default) shows the source frame on screen: slow motion
  stutters, each frame held for several.
- `blend` mixes the source frames around the moment: a cross-fade, cheap
  and never wrong, but something that moves far between two frames shows
  twice, faded, rather than once halfway.
- `flow` follows the motion between the two frames around the moment and
  draws the picture in between: a moving thing shows once, part of the way
  along. It is the choice for slowing action down (`0.5` to `0.1`), and
  for 24 fps footage on a 30 or 60 fps timeline.

Both `blend` and `flow` work in the working color space on every plane:

- A moment on a source frame (within 1.4 µs) shows it untouched, so a clip
  at speed `1` from a source of the output's frame rate, starting on one of
  its frames, is exactly what it is with `nearest`.
- A moment between two source frames: with `blend`, both, weighted by how
  close each is (at `0.25`, 100/0, 75/25, 50/50 and 25/75 mixes of each
  frame and the next); with `flow`, the picture a quarter, half and three
  quarters of the way along the motion between them.
- A frame that spans several source frames, faster than `1` or from a
  source with more frames per second than the output, is their average,
  the same with `flow` as with `blend`: it looks at as many evenly spaced
  moments across the source it covers (from what it shows up to what the
  next frame shows) as that holds source frames, rounded, at most 8, each
  mixed as above. At `2`, or 60 fps footage on a 30 fps timeline, each
  picture is the mean of two frames; at `10`, eight moments spread over ten
  frames. Up to 1.5 frames per frame it is a single moment, so 30 fps
  footage on a 24 fps timeline gets no averaging.
- The same goes for ramps, clips played backwards (whose frame covers the
  source from what it shows up to what the frame before it showed; the
  moment between two frames is the same picture forwards and backwards) and
  frame-rate conversion at any speed: 24 fps footage on a 30 fps timeline
  is drawn between frames on four frames out of five.

With transparency, `blend` weights colors by opacity, so a clear pixel
lends no color; `flow` cross-fades such a source the same way, without
following its motion. `frames` applies to clips that play video; it
changes nothing on images and freeze frames, and a composition's clips set
it for themselves. Everything else that applies to the clip's picture
(crop, grade, effects, chroma key, mask, blend mode, transitions) applies
to the mixed picture. A picture depends only on the clip and the frame,
never on what was decoded before, so ranges and pieces render it the same.
Both read the frames they need as they play on (backwards, from the frames
kept for reading backwards), so they decode no more than `nearest` does.
Mixing two 1080p frames takes about 2 ms on one core, averaging several
about 10 ms, and both several times that for a source with transparency.

### How `flow` works, and where it fails

For each pair of source frames, `flow` finds where every 8×8 block of
each frame went in the other: block matching on the luma, coarse to fine
over halved copies of the frames down to about 32 by 16 pixels: every
shift up to 16 pixels each way on copies an eighth the size and smaller
(128 pixels of the frame and more), up to 8 (and every other one up to 16)
at a quarter, 4 at half size, and at full size steps from what the coarser
copy found; then refined to a quarter pixel. Both ways. Vectors the two directions agree on and
that match well are trusted. For each moment it then lets every trusted
block land where it is at that moment, picks for each block of the picture
the vector that matches best in both frames, and samples both frames along
it, mixed by how close the moment is to each. Where one frame shows
something the other covers, only the frame that shows it is used; where
nothing matches, the two frames are cross-faded as `blend` does; when too
little matches anywhere (a cut inside the source), the whole picture is
`blend`'s. Where nothing moves, the result is exactly `blend`'s, and
pixels the same in both frames while the picture pans (a HUD, a logo, a
score) stay where they are.

Finding the motion takes about 200 ms per pair of 1080p frames on one
core, drawing each moment 30 to 60 ms more; it is found once for each pair
of source frames, so at `0.25` four output frames share it. Renders use
every core. Expect a few seconds of 1080p slow motion to take several
times as long as `blend`; `--range` a stretch to look at first.

It can go wrong:

- Very large motion: something that moves more than about its own size,
  or more than a few tenths of the picture's width, between two frames may
  not be found and is cross-faded or drawn in the wrong place.
- Small, fast things: an object only a few blocks across that moves far
  may be lost against the background around it and fade in and out.
- Repeating patterns (fences, grilles, text in a grid) match at the wrong
  place; still ones stay still, but a moving one may be drawn shifted.
- Motion blur already in the footage, smoke, fire, water, reflections and
  transparency do not move as solid things do: they may smear or fade.
- At the edges of moving things, a pixel or two of what lies behind may
  show on one side, or a short smear trail a fast one; a thin still line
  over a fast pan may leave a faint sliver beside it.
- When two things pass each other, the one moving with most of the picture
  is taken to be behind.

When it does, use `blend` for that clip, or shoot at a higher frame rate.

## Motion blur of footage

Game capture, screen recordings and footage shot at a fast shutter show
each frame sharp, so fast motion strobes. A clip's
[`motion_blur`](animation.md#motion-blur) (or the project's
`output.motion_blur`) adds the blur a camera would have recorded: with
`footage` on (the default), each picture of a video is smeared along the
motion found in it, by optical flow, as far as a shutter open for
`shutter` of the frame would have seen it move.

```json
{"id": "clutch", "asset": "gameplay", "start": 0, "in": 42, "duration": 6, "motion_blur": {}}
```

The motion is found as `flow` finds it (see above), between the source
frame shown and the next one; the last frame of a source goes by the
motion from the frame before it. Each pixel moves by its block's vector,
or between blocks that move alike by theirs interpolated; at the edges of
moving things, and where blocks are too plain to match, by whichever
vector around it matches the pixel best and comes back when followed there
and back. What moves otherwise than most of the picture is taken to be in
front. Each pixel then looks at moments spread evenly across the exposure,
centred on the frame, one for about every pixel of the longest motion
around it, at most 32: at each, what is in front and passes over it then,
or what it shows itself, taken from where that was at the moment. A
moving thing streaks beyond its outline over the background and thins out
at its own edges; something that stays where it is while the picture pans
under it (a HUD, a score, a logo) stays sharp, and the pan does not smear
it nor pick up its colors.

How far a thing streaks follows how much of the source each output frame
covers: its motion from one source frame to the next, times `shutter`,
times the source frames one output frame spans. At speed `1` with a
`0.5` shutter, half its motion between two frames; at `0.25` a quarter of
that, at `4` four times as much; along a ramp, what each frame covers.
Played backwards it is the same streak, centred the same way. With `frames`:

- `nearest`: the source frame shown, smeared.
- `blend` in slow motion: each of the two frames mixed smeared along its
  own motion, then mixed as `blend` mixes them.
- `flow` in slow motion: the picture drawn between the two frames,
  smeared along the motion found for that moment, from the same estimate.
- `blend` or `flow` faster than 1.5 frames a frame: the average of the
  frames covered already blurs the motion across the whole frame, as a
  shutter of `1` would, in steps of a source frame; it is left as it is.
  For a shutter-controlled streak at speed, use `nearest`.

Nothing is smeared where nothing can be followed: a freeze frame, an
image, a source with transparency, two frames too unlike each other (a cut
inside the source, a flash), and any pixel whose motion is under a pixel
or found unreliable, which keeps its value exactly. A clip without motion
in its footage looks exactly as it does without `motion_blur`.

It can go wrong where `flow` does (see the list above): very large or
very small fast motion, repeating patterns, smoke and water, motion blur
already in the footage (switch `footage` off for real camera footage).
When two moving things cross, the one more of the picture moves with is
taken to be behind.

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

## Looping

`"loop": true` plays an asset or visual composition over and over for the
clip's whole `duration`: past the end it starts again from its beginning.
`in` is only where the first pass starts. It suits short animated GIFs,
stickers (see [Animated images](images-and-shapes.md#animated-images)),
reusable animated compositions (such as flapping wings or cyclic motifs),
and any video source, with any `speed`: backwards, a media loop plays
down to the asset's start and goes on from its end.

```json
{"id": "spin", "asset": "logo_spin", "start": 0, "duration": 12, "loop": true}
{"id": "bird", "composition": "wing_cycle", "start": 0, "in": 0.2, "duration": 12, "loop": true}
```

A looping clip never reads past its source, so `source_overrun` does not
apply, and its handles are unlimited. Its sound is not played: a loop is
silent, and to repeat a sound, place clips of it one after the other. A
loop is always drawn, never stream-copied, since its jump back is in no
run of the source's packets. Only clips that play a video asset or a
visual composition loop; `loop` on text, a shape, a still image or an
audio track is an error, as is an `in` past the source's end.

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
`"frames": "blend"` or `"flow"` only where its frames fall exactly on the
source's (see
[Stream copy](rendering.md#stream-copy)).

## Performance

Motion blur of footage finds the motion between each two source frames
(about 200 ms for 1080p on one core, shared with `flow` where both apply)
and smears each picture: about 0.7 s for a 1080p frame panning 24 pixels
a frame at a `0.5` shutter on one core, more for longer streaks, far less
where little moves. Renders use every core.

Reading backwards, each decoder keeps up to 256 MB of decoded frames (about
80 of 1080p, 20 of 4K), decoded forward from the keyframe before them; a
source with keyframes further apart is decoded again for each such window,
so a clip played backwards renders a few times slower than forwards. Its
sound is decoded in chunks of 65 536 samples.

<!-- nav -->

---

[← Transitions](transitions.md) · [Contents](README.md) · [Compositions →](compositions.md)
