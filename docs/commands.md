# Commands

```sh
dukcut --help
dukcut render --help
dukcut schema --answers
```

## Examples

```bash
dukcut init my-channel                      # a directory for videos, set up for a coding agent
dukcut probe clip.mp4                       # duration and stream properties
dukcut probe 'ae/title_%04d.png' --fps 24   # an image sequence at 24 fps
dukcut analyze clip.mp4                     # loudness, silences, shot changes, tempo and beats
dukcut beats project.json --clip song       # the music's beats at timeline times (see Beats)
dukcut transcribe talk.mp4                  # what is said, word by word (see Transcripts)
dukcut words project.json --find "um"       # where it is said on the timeline
dukcut edit project.json "$(dukcut words project.json --fillers --cut)"   # cut every um and uh
dukcut validate project.json                # check a project without rendering
dukcut render project.json -o out.mp4       # render it
dukcut render project.json --preview        # half size, fast, to project.preview.mp4
dukcut render project.json -o part.mp4 --range 2.5:10
dukcut render project.json -o hook.mp4 --range @start:@hook_end   # between two markers
dukcut markers project.json --chapters      # 0:00 Intro, 1:12 Demo … for a video description
dukcut render project.json -o out.mp4 --reencode   # never copy source video
dukcut render project.json -o out.mov --codec prores   # for an editor
dukcut render overlay.json -o overlay.mov   # ProRes 4444 with alpha, for a transparent background
dukcut render project.json -o mix.wav       # the sound alone
dukcut render project.json -o clip.gif --width 400 --fps 12
dukcut render project.json --variant vertical --for tiktok   # project.vertical.mp4
dukcut check project.json --variant vertical --for shorts    # the platform's limits
dukcut bench project.json                   # how fast it renders, and what takes longest
dukcut bench                                # the standard project, to compare machines
dukcut update                               # the latest release (see Update)
dukcut skills install                       # the agent skill, for Claude Code, Codex and OpenCode
```

## Shot changes

`analyze` finds where a video changes shot: a cut, where one frame's
brightness distribution differs from the previous one's by more than
`--scene-threshold` (0.3 by default; 0 is identical, 1 nothing in common),
and a gradual change (a dissolve or fade), where it differs that much from the
frame half a second before and no cut explains it. Each change is reported
once: a cut at the first frame of the new shot, a gradual change at its
middle (`scene  13.000  gradual`; in `--json`, `scenes` lists them all and
`gradual_scenes` those that are gradual). Steady motion, a pan or a zoom do not
count; a change slower than about 2 s is not one either. The video is decoded
in stretches between keyframes, side by side on every core, and the answer is
kept in `.dukcut/analysis/` next to the file under its path, size,
modification time and threshold, so asking again is instant; deleting the
folder is safe.

## Machine-readable output

Add `--json` to any command for machine-readable output. Exit status is `0` on
success, `2` when the project or an edit is invalid (each problem is printed
with a stable code, a JSON pointer to the offending value and a suggested fix),
`130` or `143` when SIGINT or SIGTERM stopped a `render`, `bench` or `watch`
(see below; `watch` only ends that way), and `1` for any other failure. `dukcut schema --answers` prints the JSON
Schema of every command's answer, keyed by command, and of the two failures.

### Progress

With `--json --progress`, stdout carries one JSON object per line, each
with an `event` and `t` (seconds since the command started), and the last
line is `done` (the usual answer with `event` and `t` added), `failed` or
`cancelled`. Without `--progress`, stdout holds the answer alone, as
always; stderr is never part of the stream.

| `event` | When | Fields |
|---|---|---|
| `started` | first, at once | `command` |
| `plan` | a render, once it knows what to do | `frames`, `encode_frames`, `cached_frames`, `copied_frames`, `pieces` (to encode), `cached_pieces`, `workers`, `one_pass`, `sound` (`none`, `cached`, `encode`) |
| `stage` | what it does changes | `stage`: for a render `preparing`, `pieces`, `encoding` (one pass), `sound` (audio only), `assembling`; `transcribing`; the operations of an `edit`; else the command |
| `progress` | at most 4 a second while it moves, at least 1 a second while it runs | `stage`, `done`, `total`, `unit` (`frames`, or `seconds` of sound), `fraction`, `rate` (units per second of work), `eta` (seconds) |
| `note` | something worth knowing now | `message`, e.g. that `--encoder auto` fell back to software |
| `done` | last, on success | the command's answer |
| `failed` | last, on failure | `exit` (`1` or `2`), `error`, `issues` |
| `cancelled` | last, on SIGINT or SIGTERM | `exit`, `signal`, `stage`, `done` |

`done`, `total` and `fraction` are `null` for work that is not counted
(`check`, `analyze`, `sheet`, the analyses of `edit`): those send
heartbeats with their `stage` only. A render counts frames as they are
done: cached frames at once, encoded ones as each worker finishes them,
copied ones as they are copied, so `fraction` never goes back and reaches 1
just before `done`. `rate` and `eta` come from the frames that needed
encoding, not from those that were free, once the work has run a second.

`watch` renders again and again, so its stream is longer: `started`, its
own `watching`, then for each render that render's `plan`, `stage`,
`progress` and `note` lines followed by its own `rendered`, `invalid` or
`failed` ([Watching](rendering.md#watching) has those), and `cancelled`
last when a signal stops it. Its own lines carry `t` too. `t` runs from the
start of the watch and never goes back; the counts (`done`, `fraction`,
`rate`) start again with each render, and each render that finishes ends at
`fraction` 1 before its `rendered` (with `--changed`, the changed stretch is
a render of its own, first). Between renders nothing is written, not even a
heartbeat. A `failed` from `watch` itself has no `exit`: one render failed
and the watch goes on; the `failed` that ends a command always has one.
Without `--progress`, `watch --json` prints its own events alone, without
`t`.

Lines come from one writer, each whole and flushed. A heartbeat every
second means the process is alive; a `done` that stops moving for long
while the `stage` stays the same means it is stuck on something; no line for
several seconds means it is gone.

SIGINT or SIGTERM stops a `render` (or `bench`) at the next frame: the
pieces already encoded stay in the cache, so the next render starts from
them; the output is written under a hidden name beside it
(`.out.<pid>.partial.mp4`) and only renamed when complete, so nothing is
left under the output's name, and the hidden file is removed; and it exits
with `130` (SIGINT) or `143` (SIGTERM) after the `cancelled` line. `watch`
renders the same way and ends the same way, whether it was rendering (its
`cancelled` line names the render's `stage` and `done`) or waiting for a
change (`stage` `watching`). A second signal ends any of them at once.
Other commands end on the signal as before.

Without `--json`, a render draws one line on stderr that updates in place
(done, rate, time left) when stderr is a terminal; `--progress` prints such
a line every ten seconds when it is not.

## Run log

Every run of `dukcut` appends one JSON line to `/tmp/dukcut/runs.jsonl` (the
system's temporary directory elsewhere): when it ran, the arguments and
working directory, the command, its exit status and how long it took, and,
when it failed, the error and the codes of the problems found. A render adds
what it measured: the output's size, frames encoded, copied and taken from
the cache, how much faster than real time it went, and how many pieces and
workers it used and how long encoding and assembling took. Mistyped commands
are logged too; `--help` and `--version` are not.

```bash
tail -n 20 /tmp/dukcut/runs.jsonl | jq -c 'select(.exit != 0) | {args, error}'   # what failed
jq -c 'select(.command == "render") | .metrics' /tmp/dukcut/runs.jsonl           # render timings
```

A run the system kills (out of memory, say) cannot write its line when it
ends. So `render`, `watch`, `check`, `analyze`, `transcribe`, `frame`,
`sheet` and `bench` keep a locked file in `/tmp/dukcut/running/` while they run, and the
next run of `dukcut` that finds one whose run is gone writes that run's line:
its start `time`, `pid`, `args` and `command`, `"killed": true` and an
`error`, but no `exit` or `elapsed`. A render or a watch stopped by SIGINT
or SIGTERM is not killed: it writes its own line, with `exit` 130 or 143
and an `error` of `cancelled by SIGTERM`, which for `watch` is how it
usually ends.

```bash
jq -c 'select(.killed) | {time, args}' /tmp/dukcut/runs.jsonl                   # runs that died
```

Past 16 MB the log moves to `runs.1.jsonl` and a new one starts.
`DUKCUT_LOG=DIR` writes it to `DIR` instead, and `DUKCUT_LOG=off` turns it
off. Writing it never makes a command fail.

<!-- nav -->

---

[← Generating projects](templates-and-sdk.md) · [Contents](README.md) · [Building from source →](building.md)
