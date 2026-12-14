# Transitions

A transition says how a clip takes over from the one before it on the same
track: a dissolve, a dip to black, a wipe, a slide or a push, or one of the
fast camera moves of montage edits, a zoom, a whip pan or a spin. The sound
crosses over with the picture.

```json
{"id": "c1", "asset": "interview", "start": 0, "in": 5, "duration": 4},
{"id": "c2", "asset": "interview", "start": 4, "in": 15, "duration": 3,
 "transition": {"kind": "dissolve", "duration": 0.5}}
```

A clip's `transition` says how it takes over from the clip on the same
track that ends where it starts. The transition is centred on the cut: for
`duration / 2` before it the first clip plays on past its end, and for as
long after it the second has already begun, so the timeline keeps its
length. Both clips need that much spare source (`describe --clip` shows
it); `validate` says how much is missing and which `trim` makes room. Text,
shapes, images and freeze frames never run out.

## Kinds

| `kind` | Effect |
|---|---|
| `dissolve` | The pictures blend into each other |
| `dip` | The first fades to `color` (default `"#000000"`), then the second fades in from it |
| `wipe` | An edge moving in `direction` uncovers the second; set `softness` (`0` to `1`, default `0`) to feather the edge |
| `slide` | The second slides in over the first, moving in `direction` |
| `push` | The second pushes the first out |
| `zoom` | The first zooms in (or `out`) ever faster; the second takes over mid-zoom and slows to rest |
| `whip` | A whip pan: the first flies off in `direction`, the second arrives still moving and slows to rest |
| `spin` | Both turn about the center, by `angle` degrees in all (default 360, clockwise) |

`direction` is `left` (default: the new picture comes in from the right),
`right`, `up` or `down`.

## Zoom, whip and spin

```json
{"id": "c2", "asset": "clip2", "start": 4, "in": 2, "duration": 3,
 "transition": {"kind": "whip", "duration": 0.3, "direction": "right"}}
```

These three move both pictures as one fast camera move, blurred by that
move, so that the cut in the middle is hidden in the blur. They are made
for short durations, 0.2 to 0.5 s.

| Kind | Fields | Default |
|---|---|---|
| `zoom` | `zoom`: `in` or `out` | `in`: the first picture grows to 3× by the cut, the second grows from ⅓ to its own size |
| `whip` | `direction`: `left`, `right`, `up` or `down` | `left`: each picture travels 1.5 frame widths (heights, up or down), the second coming in from the right |
| `spin` | `angle`: degrees in all, half by the cut; negative turns counter-clockwise; from -1440 to 1440, not 0 | `360`: a whole turn clockwise |
| all three | `shutter`: how long the shutter of the blur is open, as a fraction of the time between two frames, from 0 to 2 | `1.5` |

The move eases in and out as one: the first picture starts at rest and
speeds up (`(2t)³` of its way at `t` of the transition), the second slows
down to rest the same way, and both go fastest, at the same speed, at the
cut. The first and last frames of the transition are nearly still, so
there is no jump into or out of it.

The blur is the motion blur of the move itself: each pixel is the mean of
what passes over it while the shutter is open, centred on its frame,
streaked straight across for a whip, along circles about the center for a
spin and along lines through the center for a zoom, whose middle stays
sharp. The streaks are smooth however long they are. Part of the exposure
before the cut shows the first picture and the part after it the second,
so with the default shutter the frames either side of the cut each see a
little of the other picture. `"shutter": 1` blurs each point the whole way
it moves from one frame to the next; `"shutter": 0` moves the pictures
without blur, with a hard cut in the middle.

The frame is always filled: around each picture, its mirror images go on
in every direction, so a picture that has moved, turned or shrunk shows
mirrored copies of itself where it has left the frame, never the
background.

The project's or a clip's `motion_blur` is independent of these: it blurs
what a clip itself moves (its animation and shake, and its footage), while
the transition blurs its own move. Clips that stand still look the same in
the transition with or without it.

## How it is drawn

Each clip is drawn as it would be on its own, crop, key, color, effects,
rotation, shadow, opacity and blend mode included, over what the tracks below show; the transition then
combines those two pictures. A blended clip therefore blends with the
tracks below, not with the other clip, except in a `slide`, where the
incoming clip is drawn over the outgoing one and blends with both. A `zoom`,
`whip` or `spin` moves these two pictures whole, the tracks below
included, as a camera move would; inside a composition drawn by itself,
what the clips cover moves with them. An adjustment clip in a `dissolve`,
`dip`, `wipe`, `zoom`, `whip` or `spin` changes what the tracks below show
as it would on its own, its `scale`, `position` and `rotation` included;
it cannot `slide` or `push`. Animations keep their own clock: before a
clip's start its time is negative, and a value holds before the first key
and after the last. A clip with a transition cannot also have a `fade_in`,
nor can the clip before it have a `fade_out`.

## The sound

The sound crosses over in the same time: linearly between two parts of the
same file, so the level neither dips nor rises; at equal power between
different files; through silence for `dip`. A muted clip or one without
sound simply lets the other fade. On an `audio` track every kind is a
crossfade.

## Transitions and edits

Edits keep a transition while a clip still ends where its clip starts:
`remove_clip`, `move_clip`, `trim` without `ripple` or `cut` that open a
gap before it drop it, and the edit's reply lists that change. The second
half of a `split` meets the first with a plain cut. An edit that leaves a
transition without enough spare source is refused like any other invalid
edit.

The old way, two overlapping clips on different tracks with the upper one
fading in, still works and allows uneven overlaps.

<!-- nav -->

---

[← Animation](animation.md) · [Contents](README.md) · [Speed →](speed.md)
