# Commands

Every command at a glance, with a link to where it is explained.

| Command | What it does | Read more |
|---|---|---|
| `init [DIR]` | Lay out a directory to edit videos in with a coding agent (`--video NAME` adds a video) | [Working with an agent](working-with-an-agent.md) |
| `probe FILE` | Duration and stream properties of a media file (each audio stream, when it has several, with its number for `audio.stream`; a layout of more than two channels with each channel's name), how its color and orientation are read, whether its frame rate is variable, whether it has transparency, and its chapters and tags. A numbered image sequence is named with its pattern (`'frames/shot_%04d.png'`), played at `--fps` (default 30): it reports its files (`sequence.first`, `sequence.frames`) | [Source color](rendering.md#source-color), [Image sequences](images-and-shapes.md#image-sequences), [Source orientation](rendering.md#source-orientation), [Variable frame rate](rendering.md#variable-frame-rate), [Sources with transparency](rendering.md#sources-with-transparency), [Metadata](rendering.md#metadata) |
| `analyze FILE` | Loudness, silences, shot changes, tempo, beats and onsets (the `cut_silences` edit cuts the silences: [Transcripts](transcripts.md#removing-silences)) | [Beats](beats.md) |
| `sync FILE_A FILE_B [FILE…]` | When each recording starts against the first, by their sound, with a confidence and the drift between their clocks (the `sync` edit moves clips by it) | [Syncing recordings](sound.md#syncing-recordings) |
| `fetch PROJECT` | Download the assets that name a `url` into `media/` and write their paths (`--asset ID`, `--update`, `--into DIR`, `--max-size MB`, `--timeout S`, `--allow-private`, `--dry-run`) | [Assets from an address](media-files.md#assets-from-an-address) |
| `relink PROJECT` | Find the files of a project that moved or were renamed and write where they are (`--search DIR`, `--asset ID=PATH`, `--accept-name`, `--remember`, `--depth N`, `--max-files N`, `--dry-run`) | [Files that moved](media-files.md#files-that-moved) |
| `transcribe FILE` | Write down what is said, word by word | [Transcripts](transcripts.md) |
| `correct TRANSCRIPT` | Replace words of a transcript (`--replace 'FROM=TO'`, `--dry-run`, `-o`), or list those recognition was unsure of (`--unsure [P]`); say who speaks (`--speaker ID` with `--range`/`--find`, `--rename OLD=NEW`, `--name ID=NAME`, `--by-channel LEFT,RIGHT`) | [Correcting a transcript](transcripts.md#correcting-a-transcript), [Speakers](transcripts.md#speakers) |
| `transcripts merge FILE FILE… --speaker ID… -o OUT` | One transcript of the transcripts of one recording per person, each word with its speaker; `--offset ID=SECONDS` from `dukcut sync`, bleed between mics dropped | [Speakers](transcripts.md#speakers) |
| `validate PROJECT` | Check a project (or with `--variant`, one of its variants) without rendering it | [Project format](project-format.md) |
| `capabilities` | List this binary's version, build features, commands, flags and operations | [Project context](working-with-an-agent.md#project-context) |
| `mcp PROJECT` | Serve local JSON-RPC tools over stdio. Use `--allow-edits` to expose editing | [Optional MCP server](working-with-an-agent.md#optional-mcp-server) |
| `context PROJECT` | Read the revision, clips, validation problems and decisions in notes | [Working with an agent](working-with-an-agent.md#project-context) |
| `describe PROJECT` | The timeline, compactly; or what plays at `--at`, one `--clip`, a `--range` | [Editing](editing.md) |
| `beats PROJECT --clip ID` | A music clip's beats at their timeline times | [Beats on the timeline](beats.md#beats-on-the-timeline) |
| `track PROJECT --clip ID --at T --point X,Y` | Follow a point of a video clip through it: the track as keys (`--tolerance` pixels), every frame with `--all`, and where it was lost; `--range`, `--size` | [Following a point](animation.md#following-a-point) |
| `reframe PROJECT [--variant NAME]` | Plan where a frame of another aspect sits over the footage, shot by shot, to keep the subject in view, as the `reframe` edit writes it: each shot's behaviour (locked, pan, cut, centred), confidence and path; `--clip ID` (repeatable), `--smooth`, `--sheet OUT.png` draws the frame and the subject found on the whole picture | [Reframing automatically](variants.md#reframing-automatically) |
| `markers PROJECT` | The markers, their notes and what plays there; `--chapters` lists the chapters a render writes as lines for a video description (`--range` those of a ranged render) | [Markers and notes](markers-and-notes.md), [Chapters](markers-and-notes.md#chapters) |
| `words PROJECT` | What is said on the timeline; `--find` searches it, `--fillers` finds hesitation sounds, `--cut` prints the `cut_ranges` edit that removes the matches (`--pad` keeps air), `--speaker ID` keeps one person's words, `--dialogue` prints it turn by turn | [Words on the timeline](transcripts.md#words-on-the-timeline) |
| `edit PROJECT OPS` | Apply edit operations, all or nothing (`--dry-run`, `--preview`, `--if-revision`, `--idempotency-key`) | [Edit operations](editing.md#edit-operations) |
| `subtitles PROJECT [FILE]` | Add subtitles as text clips, from an `.srt`/`.vtt` or the transcripts; `--font`, `--color`, `--outline`, `--outline-color`, `--upper` style them, `--use STYLE` gives them a project style; `--use-speaker ID=STYLE` and `--names` style and name each speaker; `--export OUT.srt` (or `.vtt`, or `.json` cues to translate) writes a subtitle file of the timeline instead, `--from TRACK` of a track's text clips; a `.json` FILE is a translation, checked with `--against SOURCE` (or only checked, with `--check`) | [Cutting by words](transcripts.md#cutting-by-words), [Exporting](transcripts.md#exporting-a-subtitle-file), [Translating subtitles](transcripts.md#translating-subtitles) |
| `undo PROJECT`, `redo PROJECT` | Step back and forward through changes | [Undo and history](editing.md#undo-history-and-schemas) |
| `diff OLD NEW` | What changed between two versions of a project | [Editing](editing.md) |
| `frame PROJECT --at T -o F.png` | Render one frame; a PNG with alpha for a transparent background | [Editing](editing.md), [Transparent output](rendering.md#transparent-output) |
| `sheet PROJECT -o F.png` | A contact sheet: many labelled frames in one picture | [Editing](editing.md) |
| `options PROJECT -o DIR --try 'LABEL=OPS'…` | Show the same frame (`--at`) or stretch (`--range`, as clips) with different edits applied, to choose between: a picture of each, `sheet.png`, `index.html` and `options.json` in DIR; `--title`, `--scale` | [Options to choose from](working-with-an-agent.md#options-to-choose-from) |
| `choose PROJECT DIR OPTION` | Apply an option of such a round, by letter or label, and mark it as chosen there (`--dry-run`) | [Options to choose from](working-with-an-agent.md#options-to-choose-from) |
| `check PROJECT` | Look for likely mistakes, and measure the mix's loudness; `--for PRESET` adds a platform's limits | [Checking](checking.md) |
| `render PROJECT [-o OUT]` | Render to a video, a GIF or a sound file; `-o` takes a file path or a directory (creating missing folders; a directory gets `<name>[.<variant>][.preview].<ext>`, named after the video's folder for `project.json`); `--for PRESET` picks encoder settings for a platform; `--encoder auto` uses the machine's hardware encoder; without `-o`, `<project>.mp4` beside the project; an overlay with alpha for a transparent background; `--scale S` or `--preview` for a fast preview at a fraction of the size, `<project>.preview.mp4` | [Rendering](rendering.md), [Presets](variants.md#export-presets), [Hardware encoders](rendering.md#hardware-encoders), [Transparent output](rendering.md#transparent-output), [Previews](rendering.md#previews) |
| `watch PROJECT [-o OUT]` | Render a preview (`--scale 0.5` unless given) and again after every change to the project or a file it uses, printing each render and which stretch changed (one JSON object per line with `--json`); `--changed` also writes that stretch to its own file; an invalid project is reported and the watch goes on | [Watching](rendering.md#watching) |
| `presets` | The export presets `--for` takes, with their settings and limits | [Export presets](variants.md#export-presets) |
| `encoders` | The video encoders this dukcut has, software and hardware, and whether each hardware one works on this machine | [Hardware encoders](rendering.md#hardware-encoders) |
| `measure PROJECT` | Text sprite dimensions before placement in pixels. Use `-` to read a project from stdin | [Interface videos](templates-and-sdk.md#interface-videos) |
| `fonts [QUERY] [--project P]` | The fonts a text can name by family, with their weights, styles and files, the project's own first; with QUERY, the face a name finds and what of it is missing, or the closest family names | [Fonts](text-and-captions.md#fonts) |
| `bench [PROJECT]` | How fast a project renders, and where the time goes; a standard project without one | [Benchmarking](rendering.md#benchmarking) |
| `template FILE` | Make projects by filling a template's `{{placeholders}}` | [Templates](templates-and-sdk.md#templates) |
| `templates find`, `show`, `use`, `add` | Search reusable project templates and building blocks (`dukcut/templates` by default), inspect them, combine them into a new project, or merge blocks into an existing one | [Template registry](templates-and-sdk.md#template-registry-dukcut-templates) |
| `schema` | JSON Schemas for a project, edit operations, transcripts or answers. Select one with `--op`, `--section` or `--command` | [Machine-readable output](#machine-readable-output) |
| `update [VERSION]` | Replace the binary with a release | [Update](installation.md#update) |
| `skills install`, `skills update`, `skills status` | Install, update or inspect agent skills. Preview writes with `--dry-run` | [Agent skill](installation.md#agent-skill) |

`render`, `watch`, `frame`, `sheet`, `options`, `check`, `describe`, `markers` and `validate`
take `--variant NAME` to work on one of the project's
[variants](variants.md), the project at another size.

`dukcut help COMMAND` lists every flag of a command.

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

Add `--json` to a command for machine-readable output. Most commands write a
single JSON answer to stdout. `watch` writes a stream of events. Explicit
`--help` and `--version` requests print text.

Exit status is `0` on success, `2` for invalid arguments, projects or edits,
`130` or `143` when SIGINT or SIGTERM stops a `render`, `bench` or `watch`, and
`1` for any other failure. Invalid input produces `{"ok":false,"issues":[…]}`.
Each issue has a stable `code`, a `path` with a JSON pointer where applicable,
a `message` and an optional `hint`. Usage errors, including unknown commands
and missing or incompatible flags, use `invalid_argument` with an empty `path`.
Other failures produce `{"ok":false,"error":"…"}`. A cancelled `render` or
`bench` uses that same answer when run with `--json` alone.

`dukcut schema --answers` prints the JSON Schema of the command answers and
failure shapes. For a smaller response, pick one selector. Each result
includes the definitions it references.

```sh
dukcut schema --op trim                 # one operation object
dukcut schema --section text            # a project definition
dukcut schema --section tracks          # a top-level project field
dukcut schema --command render          # a JSON answer
dukcut schema --command 'words --find'  # exact key from --answers
```

Add `--compact` to any schema query for one line without indentation.
The full schemas remain available with `schema`, `schema --ops`,
`schema --transcript` and `schema --answers`. With
`--json --progress`, the schema fields are part of the `done` line.

### Progress

With `--json --progress`, stdout carries one JSON object per line, each
with an `event` and `t` (seconds since the command started), and the last
line is `done` (the usual answer with `event` and `t` added), `failed` or
`cancelled`. Usage errors also produce `started` and `failed` lines.
Stderr is separate from the JSON stream.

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

SIGINT or SIGTERM stops a `render` or `bench` at the next frame. Encoded pieces
stay in the cache for the next render. The command writes the output under a
hidden name such as `.out.<pid>.partial.mp4` and renames it when complete. On
cancellation, it removes the hidden file and exits with `130` for SIGINT or
`143` for SIGTERM. With `--json --progress`, it emits `cancelled` before exiting.
The `cancelled` line for `watch` names the render's `stage` and `done` or the
`watching` stage if it was waiting for a change. A second signal ends any of
these commands at once.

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
