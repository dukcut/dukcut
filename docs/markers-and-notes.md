# Markers and notes

Name the moments that matter ("hook ends", "she laughs") and write down why
things are the way they are. Markers stay in the right place through cuts
and trims, and every command that takes a time takes a marker too.

Seconds change with every ripple edit, and a project has nowhere else to
say why something is the way it is. Markers give moments and stretches
names that stay right as the timeline changes; notes keep intent where it
applies. Neither changes a pixel, a sample, a cached piece or what is
stream-copied. A marker with a `chapter` title also becomes a chapter of
the rendered file ([Chapters](#chapters) below).

```json
{
  "note": "Rough cut for the client; music is a placeholder",
  "markers": [
    {"id": "hook_end", "at": 4.2, "note": "hook ends"},
    {"id": "b_roll", "at": 10, "duration": 6, "note": "needs b-roll"}
  ],
  "tracks": [
    {"id": "v1", "kind": "video", "note": "camera A", "clips": [
      {"id": "c1", "asset": "interview", "start": 0, "in": 5, "duration": 14,
       "note": "client wants this shorter",
       "markers": [{"id": "laugh", "at": 12.5, "note": "she laughs"}]}
    ]}
  ]
}
```

## Fields

| Field | Meaning |
|---|---|
| `id` | Unique among all markers, those of compositions and clips included. Letters, digits and `_` |
| `at` | Seconds on the timeline it belongs to; on a clip, seconds of the clip's source (see below). Kept as written, not snapped: wherever it is used, it counts as that many seconds would, so `--at @m` shows the frame on screen at `at` |
| `duration` | Seconds it spans; `0` (the default) marks a moment |
| `note` | Free text |
| `chapter` | The title of a chapter of the rendered file that starts here. Only markers with one become chapters |

Markers live on the project's timeline (`markers`), on a composition's
(`compositions.<id>.markers`, in its own seconds) or on a clip
(`clip.markers`). A marker may lie past the end of the timeline (`dukcut
markers` says so); one at exactly the end is a fine way to name it.

## Clip markers follow the recording

**A clip's markers are anchored in its source**, in the same seconds as its
`in`: seconds of the asset, or of the composition it plays. So "the moment
she laughs" stays on that moment of the recording whatever happens to the
clip: it moves with the clip, survives trimming its head (which changes
`in` and where the clip starts), and follows `speed`, speed ramps and
playing backwards, since dukcut maps source time to the timeline the same
way it plays the clip. Trimmed out of view it is kept, hidden, and shows
again when the clip is lengthened. `split` gives each half the markers it
shows, the second half those from the split point on; a `cut` through a
clip does the same, the markers inside the cut staying with the first part,
hidden. Clip-local seconds would move with trims of the head and say the
wrong moment, which is why they are not used. A freeze frame (`speed` 0)
counts its markers from `in` at speed 1. `add_marker` and `set_marker` take
timeline seconds for a clip's marker too, and store their source seconds.

## Timeline markers follow edits

**Timeline markers follow the edits that shift the timeline.** `cut` and
`cut_ranges` move the project's later markers earlier; a moment inside a
removed range moves to where the cut is, and a stretch loses what was inside
it (inside entirely, it becomes a moment at the cut). The edit's `notes` say
when that happens. Ripple `trim` and ripple `remove_clip` move every later
clip on all tracks of their timeline, so they move that timeline's markers
the same way, as if the stretch they take out (or, lengthening, open) had
been cut. `move_clip`, `split`, `set` and edits without `ripple` move no
timeline marker. Edits change the markers of the timeline they act on: the
project's for `cut`, a composition's for a ripple edit inside it. Undo and
redo restore them like everything else.

## Marker references

**A marker reference stands for a time** wherever one is taken:

| Reference | Means |
|---|---|
| `@hook_end` | Where the marker starts |
| `@b_roll.end` | Where it ends (`.start` is accepted too) |
| `@hook_end+0.5`, `@b_roll.end-1` | Seconds after or before it |
| `@intro:@outro`, `@a:12`, `3:@a+1` | A range, each side a number or a reference |
| `@b_roll` as a range | The stretch a marker spans |

The command line takes them in `--at` (`frame`, `describe`) and `--range`
(`render`, `describe`, `words`, `sheet`, `check`); edit operations take them
as strings where a time goes: `{"op": "cut", "start": "@hook_end", "end":
"@b_roll.end"}`, `{"op": "cut_ranges", "ranges": ["@b_roll", [12, "@outro"]]}`.
A reference is read on the timeline the time is for (a composition's for
`split` of a clip inside one) as it is before the edit. From the project's
timeline, a marker inside a composition is where a clip first shows it. An
unknown id, or a marker that is trimmed away, is an error naming the
markers there are.

## Working with markers

```bash
dukcut markers project.json
# hook_end  4.200  frame 126, plays c1 note "hook ends"
# laugh  7.500  frame 225, plays c1 on clip c1 (source 12.500) note "she laughs"
# b_roll  10.000-16.000  frames 300-480, plays c1 note "needs b-roll"
dukcut sheet project.json -o marks.png --markers   # one picture per marker, labelled with its id
dukcut edit project.json '{"op": "add_marker", "id": "outro", "at": 58}'
dukcut edit project.json '{"op": "add_marker", "id": "sigh", "clip": "c1", "at": 9.1}'   # timeline seconds; stored as source 14.1
dukcut edit project.json '{"op": "set_marker", "id": "hook_end", "at": "@hook_end+0.3", "note": "after the beat"}'
dukcut edit project.json '{"op": "set", "clip": "c1", "fields": {"note": "client wants this shorter"}}'
dukcut edit project.json '{"op": "set_project", "fields": {"note": "TODO: replace music"}}'
```

`dukcut describe` lists the markers in time order under the tracks, notes
after what they belong to, the markers at an instant under `--at`, and a
clip's own markers and note under `--clip`. `dukcut markers --json` gives,
for each marker, `start`/`end` in timeline seconds, `frame` (and `frames`
for a stretch), `note`, the `clip` and `source` seconds of a clip's marker,
`visible`, `hidden` (why it is not on the timeline), `past_end` and the
clips `playing` there. Edits and `diff` report marker changes like clip
changes: `+ marker hook_end 4.200`, `~ markers a..c (3 markers) moved
-2.000s`, `~ marker laugh trimmed away from clip c1`.

## Chapters

**Markers with a `chapter` title are the chapters of the rendered file**;
the others stay edit notes. A chapter starts at its marker's `at` (snapped
to the frame there) and runs to the next chapter or the end; a marker's
`duration` plays no part. Players and sites want chapters to start at 0,
so when none does, one more comes first, titled `Intro`: give a marker at 0
a `chapter` title to name it yourself.

```json
"markers": [
  {"id": "setup", "at": 0, "chapter": "The setup"},
  {"id": "demo", "at": 42.5, "chapter": "Demo"},
  {"id": "fix_audio", "at": 50, "note": "hum here"}
]
```

Markers of the project, of its clips and of the compositions it plays all
count, wherever they are on the rendered timeline (a clip's marker only
where the clip shows it). Two on the same frame make one chapter, the first
in time order; one at or past the end makes none. A variant has the
project's chapters, moved by its own `ops` like any marker.

The chapters are written into MP4, MOV, M4V, M4A and Matroska/WebM files,
and wherever else FFmpeg's muxer keeps them; a GIF and formats such as WAV
leave them out without a word. MP4 keeps chapter times to the millisecond.
With `--range`, the render holds the chapters of that stretch, counted from
its start: one that began earlier starts at 0. They are written when the
file is put together, after the pieces and the sound are encoded, so a
chapter added, moved or renamed re-encodes nothing; only the cheap final
assembly runs again.

`dukcut markers --chapters` prints them as lines to paste into a video
description, `M:SS` (or `H:MM:SS` from an hour on), rounded down to the
second:

```bash
dukcut markers project.json --chapters
# 0:00 The setup
# 0:42 Demo
dukcut markers project.json --chapters --range 30:90 --json   # those of a --range render
dukcut probe out/video.mp4                                     # the chapters and tags in the file
```

`--json` gives each chapter's `start`/`end` in seconds of the render,
`frames`, `title`, the `marker` it starts at (`null` for the added `Intro`)
and the `timestamp`. YouTube shows chapters only when there are at least
three and each lasts 10 s or more; `dukcut check --for youtube` says when
they do not (`preset_chapters`). Add or rename one with `{"op":
"add_marker", "id": "demo", "at": 42.5, "chapter": "Demo"}` or `{"op":
"set_marker", "id": "demo", "chapter": "Live demo"}` (`""` removes it).

The project's [`metadata`](rendering.md#metadata) (title, artist and so
on) is written alongside them.

<!-- nav -->

---

[← Checking](checking.md) · [Contents](README.md) · [Transcripts →](transcripts.md)
