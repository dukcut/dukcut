# Transitions

A transition says how a clip takes over from the one before it on the same
track: a dissolve, a dip to black, a wipe, a slide or a push. The sound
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
| `wipe` | A straight edge moving in `direction` uncovers the second |
| `slide` | The second slides in over the first, moving in `direction` |
| `push` | The second pushes the first out |

`direction` is `left` (default: the new picture comes in from the right),
`right`, `up` or `down`.

## How it is drawn

Each clip is drawn as it would be on its own, crop, key, color, effects,
rotation, shadow, opacity and blend mode included, over what the tracks below show; the transition then
combines those two pictures. A blended clip therefore blends with the
tracks below, not with the other clip, except in a `slide`, where the
incoming clip is drawn over the outgoing one and blends with both. An
adjustment clip in a `dissolve`, `dip` or `wipe` changes what the tracks
below show as it would on its own, its `scale`, `position` and `rotation`
included; it cannot `slide` or `push`. Animations keep their own clock: before a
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
