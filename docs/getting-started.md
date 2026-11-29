# Getting started

This tutorial takes about five minutes. You'll write a small project by
hand, render it, look at it without rendering, change it with an edit and
let `dukcut check` catch a mistake. It needs no media files: dukcut draws
everything in it.

## 1. Install

```bash
curl -fsSL https://raw.githubusercontent.com/duke3fx/dukcut/main/install.sh | sh
dukcut --version
```

That puts `dukcut` in `~/.local/bin`. While the repository is private the
script needs a GitHub token; [Installation](installation.md) shows how, and
lists the systems there are builds for.

## 2. Write a project

A project is a JSON file that describes the video. Save this as
`hello.json`:

```json
{
  "version": 1,
  "output": {"width": 1280, "height": 720, "fps": 30, "background": "#101018"},
  "tracks": [
    {"id": "bg", "kind": "video", "clips": [
      {"id": "card", "start": 0, "duration": 4,
       "shape": {"size": [1, 1], "gradient": {"angle": 135, "stops": ["#1e1e2e", "#4c2a7a"]}}}
    ]},
    {"id": "titles", "kind": "video", "clips": [
      {"id": "hello", "start": 0.5, "duration": 3, "fade_in": 0.4, "fade_out": 0.4,
       "text": {"content": "Hello, dukcut", "size": 0.1}}
    ]}
  ]
}
```

What's in it:

- `output` sets the video's size, frame rate and background color.
- `tracks` are layers, listed bottom to top. `bg` holds a full-screen
  gradient card; `titles` holds a line of text drawn over it.
- Each clip has an `id`, a `start` and a `duration` in seconds, and says
  what it plays: here a `shape` and a `text`. Clips that play video, sound
  or images name an `asset` instead (step 7).
- `fade_in` and `fade_out` fade the title in and out.

Every field is listed in [Project format](project-format.md).

## 3. Validate and render

```bash
dukcut validate hello.json
# ok  2 tracks, 2 clips, 4.000s, 120 frames, 1280x720 @ 30 fps

dukcut render hello.json -o hello.mp4
# rendered  hello.mp4  4.000s, 120 frames in 1.23s (3.3x realtime)
```

When something is wrong, `validate` (and every other command) says what,
where in the file (a JSON pointer) and how to fix it, and exits with status
`2`.

## 4. Look without rendering

You don't have to render the whole video to see what is in it:

```bash
dukcut describe hello.json                      # the timeline, compactly
dukcut frame hello.json --at 2 -o frame.png     # one frame as a PNG
dukcut sheet hello.json -o sheet.png --count 6  # six labelled frames in one picture
```

```
$ dukcut describe hello.json
1280x720 @ 30 fps, 4.000s (120 frames), 2 tracks, 2 clips
bg video
  card  0.000-4.000  rect 1x1 linear 135deg gradient #1e1e2e..#4c2a7a
titles video
  hello  0.500-3.500  text "Hello, dukcut" fade 12/12 frames
```

## 5. Edit

Instead of rewriting the file, change it one operation at a time. Each
edit is validated before it is saved, and the reply says exactly what
changed:

```bash
dukcut edit hello.json '{"op": "set", "clip": "hello", "fields": {"position": [0, -0.2]}}'
# ~ hello position default -> [0.0,-0.2]
# ok  2 tracks, 2 clips, 4.000s, 120 frames, 1280x720 @ 30 fps

dukcut undo hello.json
```

`position` moves a clip away from the center of the canvas: `[0, -0.2]` is
a little above it, `[1, 1]` the bottom-right corner. [Editing a
project](editing.md) lists every operation: trim, split, cut, move and more.

## 6. Check for mistakes

`dukcut check` looks for what is easy to get wrong and hard to notice: gaps,
black frames, text that is too small or gone too fast, clipping, clicks,
cuts in the middle of a word. Make the title too short to read:

```bash
dukcut edit hello.json '{"op": "trim", "clip": "hello", "tail": 2.6}'
dukcut check hello.json
# warn  text_too_brief  0.500-0.900  text hello shows 12 characters for 0.40s; reading them takes about 0.78s
#       fix: lengthen it: {"op":"trim","clip":"hello","tail":-0.38} (if nothing follows it on its track), or shorten the text

dukcut undo hello.json
```

Each finding comes with a fix, often the exact edit to apply. All the rules
are in [Checking](checking.md).

## 7. Use your own footage

Register a media file as an asset, then play it in a clip. `in` is where in
the file the clip starts playing. This swaps the gradient card for 4
seconds of `media/talk.mp4`, starting 12 seconds in:

```bash
dukcut edit hello.json '[
  {"op": "add_asset", "id": "talk", "path": "media/talk.mp4"},
  {"op": "remove_clip", "clip": "card"},
  {"op": "add_clip", "track": "bg", "clip": {"id": "intro", "asset": "talk", "start": 0, "in": 12, "duration": 4}}
]'
dukcut render hello.json -o hello.mp4
```

An array of operations is applied all or nothing. Asset paths are relative
to the project file.

## Where to go next

- [Project format](project-format.md): everything a project can hold.
- [Text and captions](text-and-captions.md), [Animation](animation.md),
  [Transitions](transitions.md), [Sound](sound.md): the building blocks of
  a real edit.
- [Transcripts](transcripts.md): cut talk by its words, and caption it.
- [Commands](commands.md): every command, and `--json` for scripts and
  agents.
- [Working with an agent](working-with-an-agent.md): let a coding agent
  drive dukcut for you, in a directory made by `dukcut init`.

<!-- nav -->

---

[Contents](README.md) · [Installation →](installation.md)
