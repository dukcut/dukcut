# Commands

Every command takes `--json` for a machine-readable answer. Exit code `0` is
success, `2` means the project or the edit is invalid, `1` is anything else.
Ranges are written `START:END` in seconds, e.g. `--range 2.5:10`.

Wherever a command takes a time (`--at`) or a range (`--range`), a marker
can stand in for the seconds: `--at @hook_end` (where it starts),
`--at @b_roll.end` (where it ends), `--at @hook_end+0.5` or `@b_roll.end-1`
(offsets in seconds), `--range @intro:@outro` (either side may be a
number: `--range @intro:12`), and `--range @b_roll` for a marker with a
`duration`. An unknown or trimmed-away marker fails with
`invalid_argument` (exit 2) and names the markers there are.

## Media

| Command | Answer |
|---|---|
| `dukcut probe FILE` | Duration, and codec, size, frame rate, sample rate of its streams; the video's color (matrix, range, primaries, transfer, bit depth, which of them were assumed, and `hdr` for PQ/HLG) |
| `dukcut analyze FILE` | Its `loudness` in LUFS, then one line per `silence START-END LENGTH` and per `scene TIME` (a shot change) |

| `dukcut transcribe FILE` | Writes `FILE.transcript.json`: what is said, word by word (speech recognition; only in builds with the `whisper` feature) |
| `dukcut transcribe FILE --import T` | The same from another tool's transcript: whisper.cpp JSON (`-oj`/`-ojf`), OpenAI Whisper JSON (`verbose_json`, or `whisper --word_timestamps True --output_format json`), `.srt`, `.vtt` |

`transcribe` answers `transcript  PATH  N segments, N words to END, language L`,
then `origin` (what made it), `estimated  N of the words have times
guessed…` when the source had no word times (subtitles, segment-only JSON),
and its first segments. `--json`: `output`, `language`, `origin`,
`segments`, `words`, `estimated_words`, `end`. Options: `-o PATH`,
`--language es` (detected by default), `--model ggml-base.en.bin` (default
`$DUKCUT_WHISPER_MODEL`), `--threads N`, `--translate` (English instead).
Without the `whisper` feature it fails (exit 1) saying so; `--import` always
works. Models are not downloaded for you: `curl -LO
https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin`.

`analyze` options: `--silence-db -35` (level below which sound is silence),
`--min-silence 0.5` (shortest silence reported), `--scene-threshold 0.3`
(lower finds more shot changes), `--no-silence`, `--no-scenes`,
`--no-loudness`. Shot
detection decodes the whole video; pass `--no-scenes` when you only want
silences.

## Reading a project

| Command | Answer |
|---|---|
| `dukcut validate PROJECT` | `ok` and a summary, or every problem |
| `dukcut describe PROJECT` | One line per clip: `id  start-end  what it plays  settings` |
| `dukcut describe PROJECT --at 12.5` | What is on screen and audible at that time, track by track; inside a transition, both clips and how far it has gone |
| `dukcut describe PROJECT --clip c3` | One clip in full: timeline and source range, spare footage before and after, neighbours |
| `dukcut describe PROJECT --range 10:20` | Only clips touching that range |
| `dukcut markers PROJECT` | Every marker in time order: `id  TIME  frame N, plays CLIPS  note "…"`; for a clip's marker `on clip ID (source S)`; one not on the timeline says why (trimmed away, or in a composition not played) |
| `dukcut diff OLD NEW` | What changed between two project files. `--image out.png` adds a before/after picture |
| `dukcut words PROJECT` | What is said on the timeline: one line per phrase, `TIME  CLIP  words`, from the transcripts the assets name |
| `dukcut words PROJECT --find "um" --find "the pricing"` | Each place a phrase is said, `START-END  CLIP  text`, then how many |

`words` options: `--range START:END`, `--clip ID` (also the clips inside a
composition it plays), `--find PHRASE` (repeatable; case and punctuation
do not matter; matches across cuts). Words are those of each clip's own
source range (through `in`, `speed` and ramps), at timeline times; a word
an edit cut through goes to the clip holding its middle and is marked
`partial`. Muted clips, freeze frames, clips played backwards and muted
compositions say nothing and are listed as `unheard` (reason `muted`,
`frozen`, `reversed` or `no sound`). Lines inside a composition name `outer/inner`
clips. With `--json`: `words` (each with `text`, `start`, `end`, `clip`,
`track`, `asset`, `source_start`, `source_end`, and when they apply `via`,
`probability`, `estimated`, `partial`), `lines` and `unheard`; with `--find`,
`matches` with `phrase`, `start`, `end`, `clips`, `text`, `words`,
`previous_end` and `next_start` (where the words around it end and start:
cut `[start, next_start]` to take the pause after it too). Without any
asset naming a transcript it fails with `no_transcript` (exit 2).

`describe` shows the project's note, track and clip notes (` note "…"` at
the end of their line), and a `markers` block in time order after the
tracks (with `--range`, those touching it); `--at` adds a `marker` line for
each marker at that frame, `--clip` the clip's `note` and its `marker`s.
`markers --json` answers `markers`, each with `id`, `start`, `end` (timeline
seconds; `null` when not on the timeline), `span`, `frame` (on screen at
`start`), `frames` (`[first, end)` of a stretch), `note`, `clip` and
`source` (a clip's marker, in seconds of its source), `composition`, `via`
(the clips playing the compositions it is seen through), `visible`,
`hidden` (why not), `past_end` and `playing` (`[{"track", "clip"}]`, top
track first).

A problem looks like this, and as an object with the same four fields under
`issues` with `--json`:

```
error  unknown_asset  /tracks/0/clips/1/asset  clip c2: no asset named "intro"
       fix: known assets: music, talk
```

## Editing

```sh
dukcut edit PROJECT '<one operation, or an array>' [--dry-run] [--preview out.png]
dukcut edit PROJECT - < ops.json        # read the operations from standard input
dukcut undo PROJECT
dukcut redo PROJECT
```

All operations of one call are applied, or none. The answer lists what
changed, one line each, then the new summary. `--preview` writes a picture
with the state before the edit on the top row and after it below.

| Operation | Fields | Effect |
|---|---|---|
| `add_asset` | `id`, `path`, `transcript`? | Registers a media file, with the transcript of what is said in it |
| `set_asset` | `id`, `fields` | Sets `path` or `transcript`, e.g. `{"transcript": "talk.mp4.transcript.json"}`; `null` removes the transcript |
| `remove_asset` | `id` | Drops one no clip uses |
| `add_track` | `id`, `kind`, `index`?, `composition`? | Adds a track on top, or at `index` (0 is the bottom); to that composition when named |
| `remove_track` | `id` | Removes a track and its clips |
| `add_clip` | `track`, `clip` | Adds a clip object; an id is made up when it has none |
| `remove_clip` | `clip`, `ripple`? | Removes a clip; `ripple` closes the gap on its track |
| `move_clip` | `clip`, `start`?, `track`? | Moves a clip in time and/or to another track |
| `trim` | `clip`, `head`?, `tail`?, `ripple`? | Removes that many seconds from the start/end; negative extends. `ripple` keeps what follows adjacent |
| `split` | `clip`, `at`, `new_id`? | Splits in two at a timeline time; the second half gets `new_id` |
| `set` | `clip`, `fields` | Sets any clip fields except `id`; `null` resets one to its default |
| `set_track` | `track`, `fields` | Sets track fields except `id` and `clips`, e.g. `{"duck": {"under": ["voice"]}}` or `{"audio": {"compressor": {}}}`; `null` resets one |
| `set_output` | `fields` | Sets output fields, e.g. `{"width": 1080, "height": 1920}` or `{"loudness": -14}`; `null` resets one |
| `cut` | `start`, `end` | Deletes that time range from every track of the project and closes the gap |
| `cut_ranges` | `ranges` | Deletes several `[start, end]` ranges, all in times from before the edit: overlapping ones are joined and the latest is cut first. Use it to drop many words at once |
| `add_composition` | `id`, `params`? | Adds an empty composition; fill it with `add_track` (`composition`) and `add_clip` |
| `remove_composition` | `id` | Removes one no clip plays |
| `set_composition` | `composition`, `fields` | Sets its `params`, e.g. `{"params": {"name": "Name"}}` |
| `group` | `clips`, `composition`, `clip`?, `track`? | Moves those clips into a new composition and leaves one clip playing it: id `clip` (default the composition's id), on `track` (default the topmost track they were on). Refuses adjustment clips and clips with a `blend` mode, which inside it would only see its clips |
| `add_marker` | `id`, `at`, `duration`?, `note`?, `clip`?, `composition`? | Marks a moment (or a stretch of `duration` seconds) on the project's timeline, a composition's, or a clip. Times are timeline seconds; a clip's marker must lie within the clip and is kept in seconds of its source |
| `remove_marker` | `id` | Removes a marker |
| `set_marker` | `id`, `at`?, `duration`?, `note`?, `rename`? | Moves it, changes its length or note (`""` removes the note), or renames it |
| `set_project` | `fields` | Sets the project's `note`; `null` removes it |

Times of operations (`cut`'s `start`/`end`, `split`'s `at`, `move_clip`'s
`start`, `add_marker`/`set_marker`'s `at`) take a marker reference as a
string, `"@hook_end"`, `"@b_roll.end-0.5"`; a `cut_ranges` range is
`[start, end]` (either side a reference) or `"@id"` for a marker that spans
a stretch. References are read on the timeline the time is for, as it is
before that operation. Notes go on clips with `set` (`{"note": "…"}`), on
tracks with `set_track`, on compositions with `set_composition`.

Timeline markers move with the edits that move everything after a point:
`cut` and `cut_ranges` (the project's markers), ripple `trim` and ripple
`remove_clip` (the markers of that clip's timeline). A marker inside a
removed range moves to the cut, a stretch across it gets shorter; the
answer's `notes` say so (`note  marker m was inside the removed …`). A
clip's markers move with the clip; trimming hides those outside it, `split`
and a `cut` through a clip give each part the ones it shows.

Each is written `{"op": "<name>", ...fields}`. Examples:

```json
{"op": "add_clip", "track": "titles", "clip": {"id": "t2", "text": {"content": "Part two"}, "start": 30, "duration": 2}}
{"op": "move_clip", "clip": "logo", "start": 4.5, "track": "overlay"}
{"op": "trim", "clip": "c3", "head": 0.5}
{"op": "set", "clip": "song", "fields": {"gain_db": -18, "fade_out": 2}}
{"op": "group", "clips": ["band", "name"], "composition": "title"}
```

`trim` with `head` keeps the rest of the clip where it was on the timeline
unless `ripple` is set. Edits keep keyframe animations in place on the
timeline. On a clip with a `speed`, `trim` and `split` times are timeline
seconds and `in` moves by the source they play, along a speed ramp too.
A clip played backwards ends on its `in`: `tail` moves it, `head` does not,
and the second half of a `split` keeps it. An edit that leaves a gap
before a clip with a `transition` drops the transition (the answer shows
`~ c2 transition {...} -> default`); `split` joins its halves with a plain
cut.

Clips and tracks inside a composition are edited by id like any others;
`ripple` there moves only the clips of that composition, whose times are
its own. After `group`, the new clip's settings (`set` its `opacity`,
`position`, `scale`, fades) apply to all the grouped clips as one.

Undo history is kept in `.dukcut/` beside the project. It also captures
changes made to the file by hand, so `undo` works after those too.

## Looking

| Command | Result |
|---|---|
| `dukcut frame PROJECT --at 12.5 -o f.png` | One frame. `--width 640` scales it down |
| `dukcut sheet PROJECT -o sheet.png` | 12 frames spread evenly, each labelled with its time and topmost clip |
| `dukcut sheet PROJECT -o cuts.png --cuts` | The frame before and after every cut |
| `dukcut sheet PROJECT -o marks.png --markers` | The frame at every marker, labelled `id TIME CLIP` |

`sheet` options: `--count 12`, `--range START:END`, `--columns 4`,
`--width 480` (of each frame). Use `--range` with `--count` to look closely
at one stretch, such as an animation. `--markers` instead shows the frame at
every marker on the timeline, labelled with its id (a marker that spans a
stretch: its first frame and, labelled `id.end`, its last).

## Checking

`dukcut check PROJECT` prints one finding per line, or `ok  nothing found`:

| Code | Meaning |
|---|---|
| `gap` | A stretch where no clip shows a picture |
| `black` | The picture is black |
| `clipping` | The mixed sound exceeds full scale; lower a `gain_db` or set `output.limiter` |
| `silence` | A long stretch without sound |
| `text_clipped` | Text extends past the edge of the picture |
| `stretched_audio` | A clip keeps its pitch at a speed below 0.5 or above 2 (either way: `-4` counts as 4), which sounds choppy; set `pitch` to `shift` or `mute` it |
| `text_near_edge` | Text sits closer to the edge than 2.5% |
| `nothing_beneath` | A clip with a `blend` mode, or an adjustment clip, has nothing but the background beneath it; move it above the clips it should work on |

It also prints the loudness (LUFS) and peak of the mix as it will be
rendered, after ducking, normalization and limiter: `audio  -14.0 LUFS, peak
-1.0 dBFS`. With `--range`, of that range only. With `--json` that is `"audio": {"loudness", "peak_db",
"before_normalization"}`.

Options: `--range START:END`, `--no-pictures` (skips the slowest check),
`--no-audio`. A finding is something to look at, not always a mistake: a
deliberate black pause is reported too.

## Rendering

```sh
dukcut render PROJECT -o out.mp4
dukcut render PROJECT -o part.mp4 --range 2.5:10
dukcut render PROJECT -o hook.mp4 --range @start:@hook_end
dukcut render PROJECT -o out.mov --codec prores   # for an editor
dukcut render PROJECT -o mix.wav                  # only the sound
dukcut render PROJECT -o clip.gif --width 400 --fps 12
```

The extension picks the format: `.mp4` (H.264, or `--codec hevc`/`av1`),
`.mov` (H.264, `hevc`, `prores`), `.mkv` (any), `.webm` (VP9 or `av1`, Opus
sound), `.gif`, and for the sound alone `.wav`, `.flac`, `.m4a`, `.mp3`,
`.opus`, `.ogg`. An audio file is exactly the mix of a video render. HEVC,
VP9, AV1, MP3, Opus and Vorbis depend on the FFmpeg build; when one is
missing the error lists what this build can write.

| Option | Meaning |
|---|---|
| `--codec C` | `h264`, `hevc`, `prores`, `vp9`, `av1` or `gif` |
| `--preset veryfast` | `ultrafast` … `veryslow`: slower is smaller at the same quality |
| `--crf N` | Quality on the codec's scale, lower is better; default 23 (h264), 28 (hevc), 33 (vp9), 35 (av1) |
| `--profile hq` | ProRes only: `proxy`, `lt`, `standard`, `hq` |
| `--width N`, `--fps N` | GIF only; default 480 wide (at most the project's width) at 15 fps |
| `--keyint N` | Most frames between keyframes |
| `--reencode` | Encode every frame, even those that could be copied from their source |
| `--no-cache` | Do not reuse or keep encoded pieces in `.dukcut/cache` |
| `--workers N` | Pieces encoded at once; one per core by default |

Where the output shows a source's frames unchanged (one clip filling the
canvas, same size and frame rate, H.264 source and H.264 output in
`.mp4`/`.mov`), its video is copied instead of re-encoded. That is much faster and loses no quality, so match
`output` to the main source's size and frame rate when the job is mostly
cutting.
Only BT.709, limited-range SDR sources are copied (untagged HD counts as
that; untagged SD is BT.601 and is re-encoded).

Every source is converted to BT.709, limited range, 8-bit SDR before
compositing, whatever its own matrix, range or bit depth. HDR (PQ or HLG)
is tone mapped to SDR; there is no HDR output.

## Generating

| Command | Result |
|---|---|
| `dukcut subtitles PROJECT FILE.srt` | One text clip per subtitle on track `subs`; also `.vtt` or a dukcut transcript (`.json`), placed at their own times |
| `dukcut subtitles PROJECT` | The same from the words on the timeline (the transcripts the assets name), so it matches the edited video |
| `dukcut subtitles PROJECT --words --style pop --max-words 3` | Captions that follow the voice word by word: each clip carries its words' times and a `karaoke` style |
| `dukcut template TEMPLATE --list` | The variables a template takes |
| `dukcut template TEMPLATE --set name=Ana -o out.json` | One project |
| `dukcut template TEMPLATE --vars rows.json -o '{{index}}.json'` | One project per row |
| `dukcut schema` / `dukcut schema --ops` | JSON Schema of the project format / of the operations |

`subtitles` options: `--track subs`, `--size 0.05`, `--y 0.8` (0 is the
middle, 1 the bottom edge), `--offset SECONDS`, `--no-background`,
`--dry-run`, `--preview out.png`. From a transcript or the timeline,
subtitles break at a pause (`--pause 0.8` seconds), after a sentence, and
at `--max-chars 42`; `--max-words 2` makes captions of a few words. Another
tool's JSON must be converted with `transcribe --import` first.
`--words` (from a transcript or the timeline, not `.srt`/`.vtt`) gives each
clip its `words` with clip-local times and a `karaoke` by `--style`:
`karaoke` (default, word being said in yellow), `pop` (words pop in as
said), `pill` (box behind the word being said), `plain` (times only);
`--active-color '#rrggbb'` sets the word being said. When some word times
were estimated, the answer has a note (`notes` in `--json`).
`dukcut schema --transcript` prints the JSON Schema of transcripts.
