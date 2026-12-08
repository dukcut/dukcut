# Commands

Every command takes `--json` for a machine-readable answer (`dukcut schema
--answers` describes each). Exit code `0` is success, `2` means the project
or the edit is invalid, `1` is anything else.
Ranges are written `START:END` in seconds, e.g. `--range 2.5:10`.

Wherever a command takes a time (`--at`) or a range (`--range`), a marker
can stand in for the seconds: `--at @hook_end` (where it starts),
`--at @b_roll.end` (where it ends), `--at @hook_end+0.5` or `@b_roll.end-1`
(offsets in seconds), `--range @intro:@outro` (either side may be a
number: `--range @intro:12`), and `--range @b_roll` for a marker with a
`duration`. An unknown or trimmed-away marker fails with
`invalid_argument` (exit 2) and names the markers there are.

Each run appends a JSON line to `/tmp/dukcut/runs.jsonl` (`args`, `command`,
`exit`, `elapsed`, `error`, `issues`; a render adds `metrics`: frames
encoded/copied/cached, `realtime`, `pieces`, `workers`, `encoding`,
`assembling`, `bytes`). Read it to see what failed earlier or where a render
spent its time. A long command the system killed (out of memory, say) gets a
line from the next run, with `"killed": true` and no `exit`; one stopped by
SIGINT/SIGTERM (`render`, `bench`, `watch`) writes its own, with `exit`
130/143. `DUKCUT_LOG=off` turns it off, `DUKCUT_LOG=DIR` moves it.

`--json --progress` turns stdout into JSON lines, each with `event` and `t`:
`started` first; `plan` (a render: `frames`, `encode_frames`,
`cached_frames`, `copied_frames`, `pieces`, `cached_pieces`, `workers`,
`one_pass`, `sound`); `stage`; `progress` (`stage`, `done`, `total`, `unit`,
`fraction`, `rate`, `eta`; at least once a second while running, at most 4
a second); `note`; and last `done` (the usual answer plus `event`, `t`),
`failed` (`exit`, `error`, `issues`) or `cancelled` (`exit` 130/143,
`signal`, `stage`, `done`). Without `--progress` stdout is the answer
alone. A preview's counts are its own frames and pieces. `watch` adds its
own events (with `t`) around each render's `plan`/`stage`/`progress`/`note`;
the counts restart per render, `t` runs from the watch's start; nothing is
written while it waits. A `failed` without `exit` is one render of `watch`
failing (it goes on).

Exit status: `0` ok, `2` invalid project, edit or argument, `130`/`143`
SIGINT/SIGTERM stopped `render`, `bench` or `watch` (finished pieces stay
cached, nothing left under the output's name, no hidden `.partial` file),
`1` anything else.

## Starting

| Command | Answer |
|---|---|
| `dukcut init [DIR]` | Lays out a directory to edit videos in (the current one by default): `AGENTS.md`, `STYLE.md`, `media/`, `.gitignore` and a first video `videos/main/` (`project.json` with one placeholder title clip, `NOTES.md`, `media/`, `out/`). Each file is `created` or `kept`: nothing already there is replaced. Ends with the `prompt` to give the agent |
| `dukcut init --video NAME` | Adds `videos/NAME/` to the directory and keeps the rest |

## Media

| Command | Answer |
|---|---|
| `dukcut probe FILE` | Duration, and codec, size, frame rate, sample rate of its streams; each audio stream's `channels`, `stream` number (for `audio.stream`), `layout` (`5.1`, `7.1`, …; `null` when the file names none) and `channel_names` (`FL FR FC LFE BL BR`), and `audio_streams` listing them all when there are several; the video's color (matrix, range, primaries, transfer, bit depth, which of them were assumed, and `hdr` for PQ/HLG); its orientation (`rotation` 0/90/180/270 clockwise and `mirrored`, from the display matrix phones write: the size is the upright one, and dukcut turns the frames; `rotation_ignored` when the matrix is not a quarter turn, drawn as stored); `variable_frame_rate` when frames come at irregular times (screen recordings, phones: `fps` is the average; each frame is shown from its own timestamp, so sound stays in sync); `alpha` when the pictures have transparency that is kept (ProRes 4444, PNG, QuickTime Animation, GIF, VP8/VP9 with alpha), `alpha_undecodable` when the file's transparency needs a decoder this build lacks (VP8/VP9 alpha without libvpx: drawn opaque). Animated GIF/APNG/WebP are video (one frame: `still`), not called variable rate. `dukcut probe 'frames/shot_%04d.png' --fps 24` probes an image sequence: `sequence` gives its `first` number and `frames` count; its `chapters` (`start`, `end`, `title`) and container `tags` (FFmpeg's own `encoder` and MP4 brands included): check a render's with it |
| `dukcut analyze FILE` | Its `loudness` in LUFS, its `tempo` (BPM, confidence, whether it varies), `bars`, `beats` (count and the first 16 times), `accents` and `onsets`, then one line per `silence START-END LENGTH` and per `scene TIME` (a shot change) |
| `dukcut fetch PROJECT` | Downloads every asset with a `url` and no file into `media/` beside the project (`.dukcut/downloads/` without one; `--into DIR`), named `<last segment made safe>-<8 hex of the url>.<ext>` (ext from `Content-Type` when the url has none), checks it (not empty, `Content-Length`, readable as media: `fetch_not_media`, `sha256` when pinned: `sha256_mismatch`) and writes its `path` and `fingerprint` as an edit (`undo` takes it back). Prints `ID  downloaded  PATH  BYTES bytes  sha256 HEX`: pin it as the asset's `sha256`. `--asset ID` (repeatable), `--update` (asks again with ETag/Last-Modified: `unchanged` or `updated`), `--max-size MB` (4096: `fetch_too_large`), `--timeout S`, `--dry-run`. Refuses non-http(s) (`invalid_url`), localhost/private/link-local hosts (`fetch_refused_private`; `--allow-private` or `DUKCUT_FETCH_ALLOW_PRIVATE=1`), more than 5 redirects or https→http (`fetch_refused_redirect`). Credentials in urls are shown as `***`. Needs `curl`. `--json`: `saved`, `folder`, `changes`, `assets[]` (`id`, `url`, `status`, `path`, `bytes`, `sha256`) |
| `dukcut relink PROJECT` | Finds missing asset files, transcripts and `fonts` entries under the project's folder (or `--search DIR`, repeatable; `--depth` 8, `--max-files` 100000; hidden folders skipped) and writes their new paths as an edit (relative inside the project's folder, absolute outside). Linked when the file matches the asset's `fingerprint` (size + hash of its first and last MB; found under another name too); a same-named file of unknown or other content is `name_only` (linked with `--accept-name`), several are `ambiguous`; `--asset ID=PATH` links by hand. `--remember` records the fingerprint of every asset file that is there (do it while files are in place; fingerprinted files keep their render cache when moved). `--dry-run`. `--json`: `saved`, `changes`, `searched`, `truncated`, `outside` (absolute paths outside the folder), `files[]` (`kind`, `id`, `pointer`, `was`, `status`, `by`, `path`, `candidates`) |
| `dukcut sync A B [C…]` | When each file after the first starts against the first, by their sound (a camera and a recorder, several cameras): `FILE  starts S s after A (confidence C, drift P ppm, O s shared)`, or `no match` below confidence 0.4. `--json`: `files[]` with `offset` (seconds into A where it begins; negative earlier), `confidence` 0–1, `matched`, `drift_ppm` (null under 20 s shared), `overlap`, `duration`. A file without audio: exit 2, `no_sound`. Analysis kept in `.dukcut/analysis` |

| `dukcut transcribe FILE` | Writes `FILE.transcript.json`: what is said, word by word (speech recognition; only in builds with the `whisper` feature) |
| `dukcut transcribe FILE --import T` | The same from another tool's transcript: whisper.cpp JSON (`-oj`/`-ojf`), OpenAI Whisper JSON (`verbose_json`, or `whisper --word_timestamps True --output_format json`), `.srt`, `.vtt` |
| `dukcut transcribe FILE --prompt "TheGrefg, Ibai"` | Recognize with the proper names, brands and jargon said spelled right (whisper's initial prompt): put the names there, or they come out as they sound. Progress and the real-time factor go to stderr |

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

| Command | Answer |
|---|---|
| `dukcut correct T --replace 'FROM=TO'` | Rewrites transcript `T` (or the `T.transcript.json` beside media file `T`): TO wherever the words FROM are said in a row, matched as `words --find` matches; repeatable, applied in order; `'um='` removes. One line `TIME  old -> new` per replacement, `not found  "FROM"` for a rule that matched nothing (still exit 0), then `corrected  PATH  N replacements` |
| `dukcut correct T --unsure [P]` | Changes nothing: the words recognized with probability under P (0.5), `TIME  PROB  before [word] after` |
| `dukcut correct T --speaker ID [--range S:E] [--find PHRASE]` | Gives ID to every word, or those whose middle is within S:E (media seconds) or found by PHRASE; segments split where the speaker changes. `speaker  ID (Name)  N words, N unsure` per speaker, then `speakers  PATH  N words labelled, N segments` |
| `dukcut correct T --rename S1=ana --name 'ana=Ana Ruiz'` | Renames a speaker id everywhere (the new one must be free; unknown: exit 2) / sets the name captions and dialogues show |
| `dukcut correct MEDIA --by-channel ana,ben [--margin 6]` | One person per channel: each word to the speaker of the louder channel (left first); closer than the margin in dB, or silent, it is `speaker_unsure` and listed as `unsure  START-END  ID  text`. A transcript path needs `--media FILE`. Levels kept in `.dukcut/analysis` |
| `dukcut transcripts merge A B --speaker ana --speaker ben --offset ben=2.21 -o both.json` | One transcript of one per person: words interleaved by time, each segment one speaker. `--offset ID=S` adds S seconds (what `sync A B` says of B). The same word in both within 0.3 s is kept once, from the surer transcript (`bleed  TIME  "word" from X's mic is Y's, dropped`). `--dry-run`. `--json`: `output`, `saved`, `segments`, `words` by speaker, `bleed[]` (`start`, `end`, `text`, `kept`, `dropped`), `before_start`, `notes` |

`--prompt` is the first remedy for misspelled names, `correct` the second.
TO is written as given (spelling, capitals); the old words' punctuation
stays unless TO has its own. As many new words keep the old times one by
one; one new word spans all the old ones; any other number shares the
stretch by length, marked `estimated`. New words have no probability.
`--dry-run` writes nothing, `-o OUT` writes elsewhere. A rule without `=`
or without a word in FROM is `invalid_argument` (exit 2). `--json`:
`file`, `output`, `saved`, `replacements`, `rules` (`from`, `to`,
`count`), `changes` (`rule` index, `start`, `end` in media seconds,
`from`, `to`), `notes`; with `--unsure`: `file`, `below`, `rated`,
`words` (`text`, `start`, `end`, `probability`, `before`, `after`).
Captions already added keep the old spelling: `remove_track` their track
and run `dukcut subtitles` again. Speaker flags (`--speaker`, `--rename`,
`--name`, `--by-channel`) cannot be combined with `--replace`; they take
`--dry-run` and `-o` too, and answer `file`, `output`, `saved`,
`labelled`, `relabelled`, `renamed`, `segments`, `speakers` (by id:
`name`, `words`, `unsure`), `unsure[]` (`start`, `end`, `speaker`,
`text`), `notes`.

`analyze` options: `--silence-db -35` (level below which sound is silence),
`--min-silence 0.5` (shortest silence reported), `--scene-threshold 0.3`
(lower finds more shot changes), `--no-silence`, `--no-scenes`,
`--no-loudness`, `--no-beats`, `--all` (every beat and accent, not the
first 16). Shot
detection decodes the whole video once (the answer is then kept in
`.dukcut/analysis` next to the file); pass `--no-scenes` when you only want
silences. It finds cuts and gradual changes (dissolves, fades), each once:
`scene  13.000  gradual` (`gradual_scenes` in `--json`).

Its rhythm part, in seconds of the file:

```
tempo     149.9 BPM, confidence 0.49
bars      4 beats a bar, first downbeat 1.230
beats     576 from 0.432 to 230.438
          0.432 0.838 1.230 1.634 ... 560 more
accents   1  0.431
onsets    1644  (--json lists them with their strength)
```

`tempo` says `none: no steady pulse (confidence 0.04)` for speech,
silence or ambient sound, `(low: check the beats)` under confidence 0.3,
and `varies 100.0-110.0` when it drifts. `bars  not told apart` when no
beat in 4 (or 3) is clearly stronger. With `--json`, `rhythm` is
`{"tempo", "confidence", "tempo_range", "meter", "beats": [{"time",
"strength", "bar", "position"}], "onsets": [{"time", "strength",
"accent"}]}` (`null` without sound or with `--no-beats`). An accent is an
onset where the sound gets at least 4 dB louder for the next second: a
drop, a new section.

## Reading a project

| Command | Answer |
|---|---|
| `dukcut validate PROJECT` | `ok` and a summary, or every problem |
| `dukcut describe PROJECT` | One line per clip: `id  start-end  what it plays  settings` |
| `dukcut describe PROJECT --at 12.5` | What is on screen and audible at that time, track by track; inside a transition, both clips and how far it has gone |
| `dukcut describe PROJECT --clip c3` | One clip in full: timeline and source range, spare footage before and after, neighbours |
| `dukcut describe PROJECT --range 10:20` | Only clips touching that range |
| `dukcut beats PROJECT --clip song` | The music clip's beats at the timeline times it plays them, one line per bar (`bar 20   1.630  2.033 …`, `-` for beats of a bar it does not play), or 8 a line without bars; then its `accents` and counts |
| `dukcut track PROJECT --clip ID --at T --point X,Y` | Follows the point (canvas, position units, at `--at`) of a video clip through it: `CLIP  followed on N frames from A to B`, then the keys the `follow` edit would write (`--tolerance` px, 0.5), or every frame with `--all` (position, source pixel, likeness 0-1), then `lost forward/backward at T: why`. `--range START:END`, `--size` (patch side, 0.08 of the footage's height). Kept in `.dukcut/analysis` |
| `dukcut reframe PROJECT [--variant NAME]` | Plans where the frame of the variant (without one: the project's canvas over each clip) sits over the footage, shot by shot, to keep the subject in view, as the `reframe` edit writes it, without writing: per shot `START-END CLIP BEHAVIOUR confidence C inside N%` (`locked`, `pan`, `cut`, `centred`; `LOOK` when it needs checking) and the path of the frame's middle as `T:[x, y]` fractions of the picture. `--clip ID` (repeat), `--smooth` (0.5), `--sheet OUT.png` (the frame kept white, the subject yellow, on the whole picture). Kept in `.dukcut/analysis` |
| `dukcut markers PROJECT` | Every marker in time order: `id  TIME  frame N, plays CLIPS chapter "…" note "…"`; for a clip's marker `on clip ID (source S)`; one not on the timeline says why (trimmed away, or in a composition not played) |
| `dukcut markers PROJECT --chapters` | The chapters a render writes, as lines for a video description: `0:00 Intro`, `1:02:05 Q&A` (`H:MM:SS` from an hour on, rounded down). `--range START:END` gives those of a ranged render, from its start. `--json`: `chapters` with `start`, `end` (seconds), `frames`, `title`, `marker` (`null` for the added `Intro`), `timestamp` |
| `dukcut diff OLD NEW` | What changed between two project files. `--image out.png` adds a before/after picture |
| `dukcut words PROJECT` | What is said on the timeline: one line per phrase, `TIME  CLIP  words`, from the transcripts the assets name |
| `dukcut words PROJECT --find "um" --find "the pricing"` | Each place a phrase is said, `START-END  CLIP  text`, then how many |
| `dukcut words PROJECT --fillers` | The hesitation sounds of the transcript's language (um, uh, eh, mm, ...), listed as `--find` lists |
| `dukcut words PROJECT --speaker ben --find "pricing"` | Only that speaker's words (id or name, repeatable), for `--find`, `--fillers` and `--cut` too. Lines show `Name: words` when transcripts have speakers |
| `dukcut words PROJECT --dialogue` | Turn by turn: `Name M:SS  text` paragraphs; `--json` adds `turns[]` (`speaker`, `name`, `start`, `end`, `text`) |
| `dukcut words PROJECT --fillers --find "you know" --cut` | Only the edit that removes them on stdout, one `cut_ranges` op, for `dukcut edit PROJECT "$(...)"`; `cut  N matches in N range(s), S out of every track` and notes on stderr. Nothing found: exit 1 |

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
`previous_end` and `next_start` (where the words around it end and start),
`cut` (the `[start, end]` that `--cut` takes for it, or null), then `op`
and `removed` (seconds) with `--cut`, null without, and `notes`. Without any
asset naming a transcript it fails with `no_transcript` (exit 2).

`--fillers` adds, as if each were a `--find`: English (`en`) um, uh, uhm,
er, erm, hmm, mm; Spanish (`es`) eh, em, ehm, mmm; any other or no
`language` um, uh, eh, mm, hmm (a note says so). Drawn-out spellings
match (`Ummm,`, `uhh`, `eeeh`). Real words ("like", "so", "este", "o
sea") are never in it: add them with `--find` after reading the matches.
`--cut` takes for each match its words and the shorter of the two pauses
around it (the pause before on a tie), so the longer one stays; a side
where the next word is another clip's, or no word, has no pause to take.
`--pad SECONDS` (0) keeps that much air next to the words that stay,
shrinking a cut; one left with nothing is dropped, with a note. Notes also
count the words cut whose times are guesses (`estimated`, `partial`).
`cut_ranges` takes the time out of every track and closes the gap. `--cut`
without `--find` or `--fillers` is `invalid_argument` (exit 2).

`beats` options: `--what beats|bars|accents|onsets`, `--every N` (every
Nth, counted in the file), `--range START:END` (seconds or markers). Times
follow the clip's `start`, `in`, `speed`, ramp and direction; a clip in a
composition gives the composition's seconds. The first call on a media
file analyzes it and keeps the answer in `.dukcut/beats/` (keyed by path,
size and modification time), so later calls, `mark_beats` and `snap` are
instant; the header says `(kept from before)`. With `--json`: `tempo`,
`timeline_tempo` (at the clip's speed), `confidence`, `tempo_range`,
`meter`, `cached`, `missing` (why there is nothing of `--what`, e.g. no
bars told apart), `beats` and `onsets`, each `{"time", "source", "number",
"strength", "bar", "position", "accent"}`.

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
| `add_asset` | `id`, `path` (or `url`), `transcript`?, `fps`?, `url`?, `sha256`? | Registers a media file, with the transcript of what is said in it; `fps` for an image sequence (`frames/shot_%04d.png`); `url` alone for a file `dukcut fetch` downloads |
| `set_asset` | `id`, `fields` | Sets `path`, `transcript`, `url`, `sha256` or `fingerprint`, e.g. `{"transcript": "talk.mp4.transcript.json"}`; `null` removes one |
| `remove_asset` | `id` | Drops one no clip uses |
| `add_track` | `id`, `kind`, `index`?, `composition`? | Adds a track on top, or at `index` (0 is the bottom); to that composition when named |
| `remove_track` | `id` | Removes a track and its clips; refused while a clip's `matte` names it |
| `add_clip` | `track`, `clip` | Adds a clip object; an id is made up when it has none |
| `remove_clip` | `clip`, `ripple`? | Removes a clip; `ripple` closes the gap on its track |
| `move_clip` | `clip`, `start`?, `track`? | Moves a clip in time and/or to another track |
| `trim` | `clip`, `head`?, `tail`?, `ripple`? | Removes that many seconds from the start/end; negative extends. `ripple` keeps what follows adjacent |
| `split` | `clip`, `at`, `new_id`? | Splits in two at a timeline time; the second half gets `new_id` |
| `set` | `clip` or `track`, `fields` | Sets any clip fields except `id`, on one clip or on every clip of `track`; `null` resets one to its default |
| `set_track` | `track`, `fields` | Sets track fields except `id` and `clips`, e.g. `{"duck": {"under": ["voice"]}}` or `{"audio": {"compressor": {}}}`; `null` resets one |
| `set_output` | `fields` | Sets output fields, e.g. `{"width": 1080, "height": 1920}` or `{"loudness": -14}`; `null` resets one |
| `cut` | `start`, `end` | Deletes that time range from every track of the project and closes the gap |
| `cut_ranges` | `ranges` | Deletes several `[start, end]` ranges, all in times from before the edit: overlapping ones are joined and the latest is cut first. Use it to drop many words at once |
| `add_composition` | `id`, `params`? | Adds an empty composition; fill it with `add_track` (`composition`) and `add_clip` |
| `remove_composition` | `id` | Removes one no clip plays |
| `set_composition` | `composition`, `fields` | Sets its `params`, e.g. `{"params": {"name": "Name"}}` |
| `add_style` | `id`, `fields`? | Defines a look for text clips, e.g. `{"font": "fonts/Anton.ttf", "size": 0.07, "outline": 0.14}`; clips use it with `text.style` |
| `set_style` | `style`, `fields` | Sets its fields like `set`: whole replacement, `null` removes, dotted names (`"karaoke.active_color"`). Every clip using it changes |
| `remove_style` | `id` | Removes one no text clip uses; names the clips that still do |
| `group` | `clips`, `composition`, `clip`?, `track`? | Moves those clips into a new composition and leaves one clip playing it: id `clip` (default the composition's id), on `track` (default the topmost track they were on). Refuses adjustment clips and clips with a `blend` mode, which inside it would only see its clips |
| `add_marker` | `id`, `at`, `duration`?, `note`?, `chapter`?, `clip`?, `composition`? | Marks a moment (or a stretch of `duration` seconds) on the project's timeline, a composition's, or a clip. Times are timeline seconds; a clip's marker must lie within the clip and is kept in seconds of its source |
| `remove_marker` | `id` | Removes a marker |
| `set_marker` | `id`, `at`?, `duration`?, `note`?, `chapter`?, `rename`? | Moves it, changes its length, note or chapter title (`""` removes either), or renames it |
| `set_project` | `fields` | Sets the project's `note`, `check` (`{"ignore": ["jump_cut"]}`), `fonts` (`["../../media/fonts"]`) or `metadata` (`{"title": "…", "artist": "…"}`, replaced whole); `null` removes one |
| `mark_beats` | `clip`, `what`?, `every`?, `prefix`?, `range`? | Marks the music clip's `bars` (default, when told apart; else every 4th of the `beats`), `beats`, `accents` or `onsets` as markers on it, in its source seconds: `bar_N`, `beat_N`, `accent_N`, `onset_N` (numbered in the file; `prefix` changes the name). Replaces that clip's markers with the same prefix |
| `snap` | `track` or `clips`, `of`, `to`?, `every`?, `within`? | Moves each cut of `track` (or at the edges of the `clips`) to the frame nearest the closest of clip `of`'s `beats` (or `bars`, `accents`, `onsets`) within `within` seconds (0.25): a rolling edit, the clip before the cut changes at its tail and the one after at its head. Cuts that cannot move stay; the notes say why |
| `cut_silences` | `track`? or `clips`?, `min`?, `keep`?, `threshold_db`?, `range`? | Cuts the silences inside what `track` (or the `clips`; by default every track that does not duck) plays, as one `cut_ranges`: each silence of `min` seconds (0.5) or more below `threshold_db` (-35) keeps `keep` seconds (0.15) at either side, one at the start or end of the timeline is cut to its edge. Never cuts into a transcript's word, a gap with no clip listened to, a speed ramp or a composition with sound (the notes name those). Note `cut N silences, S`; nothing to cut fails (exit 2) |
| `sync` | `clips` and `reference`?, or `asset`, `with` and `track`; `adjust`?, `mute`?, `min_confidence`?, `force`?, `drift`? | Lines up clips that recorded the same moment by their sound: every clip of `clips` but `reference` (the first) moves so the same moment plays at the same time (`adjust` `"start"`, default; `"in"` keeps it in place and changes what it plays), `start` on a frame and the rest in `in`, so its sound lines up to the sample; shortened to what both files cover. `mute` `"others"` mutes them (the camera, once the recorder is the reference), `"reference"` the reference. With `asset`/`with`/`track`: every clip of `asset` (pieces left by cuts) gets a clip `<clip>_<with>` of `with` on `track`, same place and length, same moment. Refused below `min_confidence` (0.4), the message gives the confidence; `force` takes it anyway. `drift: true` adds a `speed` like 1.000014 with `pitch: "shift"` to cancel clock drift. Notes: each clip's offset, confidence, drift, what changed. Clips must play a file forwards at a fixed speed on one timeline |
| `censor` | `clip` or `range`, `region`, `how`?, `amount`?, `track`?, `id`? | Hides `region` (a mask on the canvas: `kind` `rect`/`ellipse`, `size`, `position`, `radius`, `feather`; keyframes in seconds from the start of the stretch follow what it hides) for `range`, or as long as `clip` shows with its transitions, rounded out to frames: an adjustment clip (`censor`, `censor2`, … or `id`) on a new video track on top (`censor`), or on `track` (above the clip), that pixelates it (`how` `pixelate`, default; blocks an eighth of the region's shorter side), blurs it (`blur`; radius a quarter of it) or covers it in flat gray (`cover`, `"grade": {"contrast": 0}`). `amount` is the block side or radius in canvas heights. A `feather` is added outside the region, which is hidden in full. Notes what it added |
| `punch_in` | `track` or `clip`, `range`, `scale`?, `ramp`?, `out`?, `to`?, `ease`?, `ease_out`? | Holds the clips of `track` that play in `range` (or the one `clip`) `scale` times larger (1.15, times their own scale) from its start to its end, as `scale` keys on frames: in over `ramp` seconds (0.2; 0 is a hard punch, a jump) ending at the start of `range`, back over `out` (= `ramp`) from its end, eased `in_out_cubic`. Across a cut both clips stay in. `to` `[x, y]` (as `position`) is the point of the canvas pushed in on, kept where it is by keys on `position`; default the clip's centre. A ramp that does not fit its clip is shortened (noted). Refused where the clip's scale (or position) already moves, as in an overlapping punch; `set` `scale` to `null` removes them |
| `follow` | `clip`, `target`, `at`, `point`, `offset`?, `property`?, `range`?, `size`?, `tolerance`? | Follows `point` (`[x, y]` on the canvas in position units at `at`) of the video clip `target` forward and back through its footage (through its `in`, `speed`, crop, fit, scale, position, rotation, shake) and writes it plus `offset` (`[0, 0]`) as `position` keys of `clip` on frames, `linear`, thinned to within `tolerance` pixels (0.5), replacing its earlier ones; `property: "mask"` moves the `mask.position` of an adjustment clip that does not move its own picture instead. `size` is the side of the matched patch, a fraction of the footage's height (0.08). Stops where the patch is covered, changes or leaves the picture: note `the track was lost forward at T (why)`, and the clip holds there. Only clips of the project's own timeline |
| `stabilize` | `clip`, `strength`?, `crop`? | Finds the camera's move, turn and zoom between frames of the video clip (what most of the picture agrees on), smooths the path by `strength` (0 none … 0.7 default … 1 locked) and writes the difference as `position`, `rotation` and `scale` keys combined with what the clip's own did, zoomed in about its centre by the least that keeps covered what it covered (`crop` `"auto"`, at most 1.3), or by `crop` (1 to 4). Notes: the keys, the zoom, the motion a frame before and after; the frames where edges show; frames with no motion found. Applying it twice corrects twice: `set` the three to `null` to redo |
| `reframe` | `variant`?, `clips`? or `track`?, `smooth`? | Estimates the subject of the footage without a model (motion against the camera's, skin colour, contrast, kept where it persists), per shot (cut where the picture or the clip cuts), and writes where the frame goes: the variant's `focus` keys, or without `variant` each clip's `position` keys on the project's canvas (a `contain` clip made `cover`). The frame holds while the subject stays in the dead zone, pans (limited speed and acceleration) when it walks, cuts when it jumps; `smooth` 0 follows closely … 1 holds longest (0.5). Notes: per shot behaviour, confidence, share of frames with the subject inside, `two subjects`; then `look at A-B, …` for shots under 0.35 or with the subject out of frame. Errors: a `contain` variant, an unknown one, `clips` with `track` |

Times of operations (`cut`'s `start`/`end`, `split`'s `at`, `move_clip`'s
`start`, `add_marker`/`set_marker`'s `at`) take a marker reference as a
string, `"@hook_end"`, `"@b_roll.end-0.5"`; a `cut_ranges` range (and the
`range` of `mark_beats`, `cut_silences`, `punch_in` and `censor`) is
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

In every `set*` operation a field's value replaces it whole, objects too
(`{"transition": {"kind": "whip", "duration": 0.3}}` is the whole new
transition), and `null` resets it. A dotted name sets one field inside an
object and keeps the rest: `"text.font"`, `"grade.saturation"`,
`"karaoke"` under text as `"text.karaoke.active_color"`; missing objects
on the way are made, `null` at the end removes just that field. A number
in the path picks an existing item of a list, from 0: `"text.words.1.font"`
sets one part's font, `"text.words.1": {...}` replaces that item; items
are added or removed only by setting the list whole. Change
the `kind` of a transition or other tagged object by setting it whole.

Each is written `{"op": "<name>", ...fields}`. Examples:

```json
{"op": "add_clip", "track": "titles", "clip": {"id": "t2", "text": {"content": "Part two"}, "start": 30, "duration": 2}}
{"op": "move_clip", "clip": "logo", "start": 4.5, "track": "overlay"}
{"op": "trim", "clip": "c3", "head": 0.5}
{"op": "set", "clip": "song", "fields": {"gain_db": -18, "fade_out": 2}}
{"op": "set", "track": "subs", "fields": {"text.font": "fonts/Anton.ttf", "text.outline": 0.12}}
{"op": "group", "clips": ["band", "name"], "composition": "title"}
```

`snap` answers with one note per cut: `cut a|b at 2.100 -> 2.033 (-0.067s),
the beat at 2.033`, or `cut c|d at 5.800: stays, …` with the reason (no beat
within `within`, a clip without enough source, a transition that would no
longer fit, a clip shorter than a frame), then `snap: N cuts moved, M
stayed`. Try it with `--dry-run` first. `mark_beats` answers `marked 7 bars
of clip song: bar_19 at 0.031 to bar_25 at 9.632`; many markers added or
removed at once show as one change (`+ markers bar_19..bar_25 (7 markers)
…`), and `describe` lists such a series in one line.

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

| `dukcut options PROJECT -o DIR --at 12.5 --try 'LABEL=OPS' --try …` | The same frame once per option (a label and the edit operations that make it, applied in memory; `[]` is the project as it is), for the user to choose: `DIR/a.png`, `b.png`…, `sheet.png` (all, labelled), `index.html` (side by side, for a browser), `options.json` (each option's operations, and `chosen`) |
| `dukcut options PROJECT -o DIR --range 12:15 --try …` | The same with a clip of that stretch per option (`a.mp4`…, with sound, looping on the page): for what moves or is heard |
| `dukcut choose PROJECT DIR b` | Applies option `b` (letter or label) as an edit and marks it chosen in `DIR/options.json` and the page. `--dry-run` |

`options` options: `--title TEXT` (the page's heading, in the user's
language), `--scale 0.5` (size of pictures and clips), `--variant NAME`.
OPS may be a file. A bad option fails before anything is drawn. Open
`sheet.png` yourself before showing the page.

`sheet` options: `--count 12`, `--range START:END`, `--columns 4`,
`--width 480` (of each frame). Use `--range` with `--count` to look closely
at one stretch, such as an animation. `--markers` instead shows the frame at
every marker on the timeline, labelled with its id (a marker that spans a
stretch: its first frame and, labelled `id.end`, its last).

## Checking

`dukcut check PROJECT` prints one finding per line, earliest first, with
the measured numbers and a fix (often the exact edit op), or
`ok  nothing found`. `warn` lines are probably mistakes; `note` lines
(level `info`) are often intended: read them, act only if it was not
meant. The exit status is `0` either way for a valid project. More than
three of one code on one track show as the first two and a `… and N more`
line; `--all` lists them all. What the pictures showed is kept in
`.dukcut/check` by what each frame shows, so a check after a small edit only
redraws the frames it changed, with the same findings.

| Code | Level | Meaning | Threshold | Usual fix |
|---|---|---|---|---|
| `gap` | warning | No clip shows a picture | any frame | Extend a clip or `cut` the range |
| `black` | warning | The picture is black (dips and pictures fading in/out excluded) | luma ≤ 22, sampled once a second | Check `in`, or trim |
| `short_clip` | warning | Footage seen for a flash, or a sliver of gap between two pieces of footage on an upper track | under 5 frames | `remove_clip` with `ripple`, or lengthen |
| `upscaled` | warning | Media drawn larger than its source (crop, fit, largest scale, compositions); text and shapes in a composition scaled up past what it is drawn larger for (text, shapes and compositions are drawn at the scale they are shown at, a composition on at most twice the output each way, shared with compositions inside it); not SVGs, blurred or pixelated clips | under 0.66 source px per output px (composition `scale` above 3.03, or nested scales multiplying past it, for text and shapes) | Larger source or less `scale`; text and shapes: larger `size` inside the composition, less `scale` on it |
| `ignored_rotation` | warning | Media whose file asks for a turn other than a quarter turn or mirror; drawn as stored | any clip of it | `rotation` on the clip, or an upright copy (`ffmpeg -i in.mp4 out.mp4`) |
| `variable_frame_rate` | info | Media recorded at a variable frame rate; frames repeated or skipped to fit the output's rate (not freeze frames) | any clip of it | Usually fine; for exact cadence a constant-rate copy (`ffmpeg -i in.mp4 -fps_mode cfr -r 30 out.mp4`) |
| `undecodable_alpha` | warning | Media with transparency this build cannot decode (VP8/VP9 alpha without libvpx), drawn opaque: black where clear | any clip of it | A ProRes 4444 copy: `ffmpeg -c:v libvpx-vp9 -i in.webm -c:v prores_ks -profile:v 4444 -pix_fmt yuva444p10le out.mov` |
| `jump_cut` | info | Adjacent clips of one recording, framed alike, no transition, a little left out | 1.5 frames–0.3 s | Intended? else short dissolve or punch-in |
| `repeated_frames` | warning | The next clip replays what the previous one of the same recording just played | 1.5 frames–0.5 s, under half the clip | `trim` `head` with `ripple` (given) |
| `nothing_beneath` | warning | A `blend` mode or adjustment clip over nothing but the background | | Move it above the clips it should work on |
| `weak_censor` | warning | An adjustment clip pixelating or blurring inside a mask (not inverted) too lightly to hide what is there, or fading while it does | `pixelate` < region's shorter side / 10; `blur` < side / 6 over a region ≤ half the canvas each way; opacity < 1, fades, transition | Bigger blocks, more blur or a cover; opacity 1, no fades |
| `empty_matte` | warning | A clip with a track matte while the matte's track draws nothing, so it is hidden | | Move or lengthen the matte's clips, or trim the clip |
| `silent_visualizer` | warning | A visualizer whose source plays nothing while it is on screen | whole clip | Point `visualizer.source` at the track or clip heard there |
| `text_clipped` | warning | Text extends past the edge of the picture | | Move it in or make it smaller |
| `text_near_edge` | warning | Text closer to an edge than screens reliably show | under 2.5% | Move it in |
| `unsafe_area` | warning | Text in the title-safe margin, or on a vertical video under the top/bottom app controls | 5% each side; vertical (h ≥ 1.7 w): 7% top, 15% bottom | The `position` given |
| `text_too_small` | warning | Letters too small for a phone, at the scale held most of the clip | `size` × `scale` < 0.022 | Raise `text.size` |
| `text_too_brief` | warning | Not on screen long enough to read, counted while all of it is in place between `animate` in and out (captions with word times exempt) | < 0.3 s + 1 s per 25 characters | Lengthen it (`trim` given) or say less |
| `low_contrast_text` | warning | Letters too close in brightness to the picture around them, on most frames looked at; a contrasting `outline` ≥ 0.05 counts as readable | WCAG < 3:1 | `outline`, `background` box or another color |
| `font_not_found` | warning | A `font` name no font has (project's or installed): the default font is drawn; lists close family names | any | Fix the name (`dukcut fonts`), or put the font files in the project's `fonts` folder |
| `font_substituted` | warning | A `font` name asks for a weight, style or width its family lacks (or a weight of a variable font): the nearest face is drawn, named with its file | any | Name a face the family has (`dukcut fonts "FAMILY"`), or add that face's file to the project's fonts |
| `font_fallback` | info | Characters the text's font lacks (emoji, another script) drawn from another installed font: the picture depends on the machine's fonts | any | Fine here; for the same picture everywhere, a `text.font` that has them |
| `missing_glyph` | warning | Characters no installed font has: drawn as empty boxes | any | A `text.font` that has them, or remove them |
| `clipping` | warning | The mix exceeds full scale | > 0 dBFS after the limiter | Lower `gain_db` or set `output.limiter` |
| `silence` | warning | A long stretch without sound | < −60 dBFS for 1 s | Add sound or cut it |
| `stretched_audio` | warning | Pitch kept at a speed below 0.5 or above 2 (`-4` counts as 4) | | `pitch: shift` or `mute` |
| `loudness` | warning | No `output.loudness` and the mix is far from usual levels (whole timeline only) | < −24 or > −10 LUFS | `set_output` `loudness: -14` |
| `loudness` | info | `output.loudness` not reached: the limiter would take over 3 dB off the peaks | ≥ 0.2 LU under | fine; or a lower target, or tame the peaks |
| `abrupt_audio` | warning | Sound starts/stops at a hard cut without fade: a click (not where the video starts or ends; jump cuts in one recording only when the jump is large) | ≥ −30 dBFS at the edge and a 20 dB step or a sample jump | `audio.crossfade` 0.02 on the second clip of the cut (or on the track for all cuts); else `fade_in`/`fade_out` 0.03 |
| `audio_cut_mid_word` | warning | A hard cut inside a transcript word | > 0.03 s inside | The `trim` given (to the nearer word edge) |
| `music_over_voice` | warning | While words are said, another track not ducked under the speech is nearly as loud | < 10 dB below the voice, over ≥ 1 s | `duck` (op given) or lower it |
| `mono_side` | warning | A clip's source has sound on one channel only (not with a mono output) | other side ≥ 40 dB lower | `audio.channels` `left`/`right` (op given) |
| `unnamed_channels` | warning | A clip plays all channels of a source of more than two whose file names no layout (recorder mics, each on its own): all summed | | `audio.channels` the mic's number, or `[a, b]` |
| `unchosen_stream` | warning | A clip of a file with several audio streams sets no `audio.stream`: only the main one is heard | | `audio.stream`; a second track for the other |
| `tail_cut` | warning | A track's `delay` or `reverb` still rings when the timeline ends after its last clip | under half the tail fits | Let the picture run on, or a shorter `decay` / lower `feedback` |
| `offbeat_cut` | info | With `mark_beats` markers, a cut just missing a beat on a track otherwise cut on them | 0.04–0.25 s off | `snap` |
| `unused_asset`, `unused_composition`, `unused_style` | info | Nothing plays or uses it (whole timeline only) | | `remove_asset`, `remove_composition`, `remove_style` |
| `marker_past_end`, `hidden_marker` | info | A marker after the end, or trimmed out of view (whole timeline only) | | `set_marker`, or keep/remove it |
| `invalid_variant` | warning | Without `--variant`: a variant whose `ops` fail or whose size, `focus` or `overlay` is wrong (message gives `/variants/NAME/...`) | | The hint given |
| `preset_aspect` | warning | With `--for`: aspect is not the platform's (bars or cropping) | > 1% off | Add a variant at that aspect (hint gives it), `--variant` |
| `preset_duration` | warning | With `--for`: longer than the platform takes | the preset's longest | `cut`, or `render --range` |
| `preset_fps` | warning | With `--for`: frame rate above what it plays | 60 | Lower `output.fps` or a variant's `fps` |
| `preset_size` | info | With `--for`: larger than it keeps; scaled down on upload | the preset's largest | A variant at that size |
| `preset_chapters` | warning | With `--for youtube`: fewer than 3 chapters, or one shorter than 10 s, so YouTube shows none (whole timeline only) | 3, 10 s | `set_marker` (move it, or `"chapter": ""`) |

`--variant NAME` checks a variant as it renders (overlaid captions on its
own canvas); `--for PRESET` adds the `preset_*` limits and hears the mix at
the preset's loudness target when the project sets none.

It also prints the loudness (LUFS) and peak of the mix as it will be
rendered, after ducking, normalization and limiter: `audio  -14.0 LUFS, peak
-1.0 dBFS`. With `--range`, of that range only. With `--json`:
`{"ok": true, "findings": [...], "audio": {"loudness", "peak_db",
"before_normalization"}, "ignored": N}`, each finding with `code`, `start`,
`end`, `message`, `hint`, `level` (`warning` or `info`), and `clip`
(`outer/inner` inside a composition) and `track` when it is about one.

Options: `--range START:END`, `--no-pictures` (skips `black` and
`low_contrast_text`, the slowest part), `--no-audio` (skips the sound
rules), `--only CODE,CODE`, `--skip CODE,CODE`, `--all`.

A finding you looked at and accept goes in the project, so later checks
stop repeating it: `{"op":"set_project","fields":{"check":{"ignore":["jump_cut","upscaled:logo"]}}}`.
An entry is a code (all of them) or `code:id` with a clip or track id
(a composition clip covers the clips inside it). Ignored findings are
counted (`(2 ignored by check.ignore)`). It changes nothing rendered.

## Rendering

```sh
dukcut render PROJECT -o out.mp4
dukcut render PROJECT -o part.mp4 --range 2.5:10
dukcut render PROJECT -o hook.mp4 --range @start:@hook_end
dukcut render PROJECT -o out.mov --codec prores   # for an editor
dukcut render PROJECT -o mix.wav                  # only the sound
dukcut render PROJECT -o clip.gif --width 400 --fps 12
dukcut render PROJECT --variant vertical --for tiktok   # PROJECT.vertical.mp4
dukcut presets                                          # --for values, settings and limits
dukcut render PROJECT -o draft.mp4 --encoder auto       # hardware encoder if any, else software
dukcut render PROJECT --preview                         # half size, fast: PROJECT.preview.mp4
dukcut watch PROJECT --json --progress > watch.jsonl 2> watch.log &   # a preview again after every change
dukcut encoders                                         # which encoders work on this machine
dukcut fonts --project p.json                           # fonts a text can name, the project's first
dukcut fonts "Inter Semi Bold" --project p.json         # which face (file) a name finds, or close names
dukcut --json --progress render PROJECT -o out.mp4 > render.log &   # long render: read the lines as it goes
```

A long render: run it in the background with `--json --progress`, its
stdout to a file, and read the last lines now and then. `plan` says what it
will cost (`encode_frames`; all cached means it ends at once). A line every
second means it is alive; `done` moving means it is working, `eta` how long
it has left; no line for 10 s means it died (look at the run log). Stop it
with SIGTERM (`kill PID`): finished pieces stay cached, no output is left,
and the next render picks up from the cache.

`-o` takes either a file path or a directory path (existing directory,
trailing `/`, or no file extension), creating missing directories
automatically. Into a directory it writes
`<name>[.<variant>][.preview].<ext>` — using the video's folder name when
the project file is `project.json` (`videos/main/project.json` ->
`renders/main.mp4`), with `.mov` for `--codec prores`, `.webm` for `vp9`,
`.gif` for `gif`, and `.mp4` otherwise. Without `-o`, `render` writes
`<project>.mp4` beside the project file, or `<project>.<variant>.mp4` with
`--variant`, with `.preview` before `.mp4` for a preview. `render`, `frame`,
`sheet`, `check`, `describe`, `markers` and `validate` take `--variant NAME`;
an unknown name is an `unknown_variant` error listing the names.

`--for PRESET` (`youtube`: crf 18, AAC 384k; `shorts`, `tiktok`, `reels`,
`x`: crf 20, AAC 192k; all H.264 in `.mp4`/`.mov`/`.m4v`, -14 LUFS) fills in
settings left open. Flags win over it (`--crf`, `--codec`; with another
codec its crf is not used), then the project's `output.loudness`/`limiter`,
then the preset. Another extension without `--codec` is an error. It never
changes size or fps: use a variant. `dukcut presets --json` answers
`{"ok": true, "presets": [{"name", "description", "codec", "extensions",
"crf", "audio_bitrate", "loudness", "aspect", "max_duration", "max_fps",
"max_size"}]}` (limits `null` when none).

The extension picks the format: `.mp4` (H.264, or `--codec hevc`/`av1`),
`.mov` (H.264, `hevc`, `prores`), `.mkv` (any), `.webm` (VP9 or `av1`, Opus
sound), `.gif`, and for the sound alone `.wav`, `.flac`, `.m4a`, `.mp3`,
`.opus`, `.ogg`. An audio file is exactly the mix of a video render. HEVC,
VP9, AV1, MP3, Opus and Vorbis depend on the FFmpeg build; when one is
missing the error lists what this build can write. H.264, HEVC and AV1 (from
SVT-AV1) in `.mp4`/`.mov`/`.m4v` render in cached pieces, so a re-render after
a small edit encodes only what changed; only H.264 also stream-copies from
sources. `.mkv`, `.webm` and the other codecs render in one pass, uncached.

A project with `"background": "transparent"` keeps its transparency:
`.mov` and `.mkv` get ProRes 4444 with alpha (no `--codec` needed),
`.webm` VP9 with alpha, and `dukcut frame` a PNG with alpha. Any other
video output is refused, naming those. It is encoded in one pass.

| Option | Meaning |
|---|---|
| `--codec C` | `h264`, `hevc`, `prores`, `vp9`, `av1` or `gif` |
| `--for P` | Settings for a platform: `youtube`, `shorts`, `tiktok`, `reels`, `x` |
| `--variant V` | Render the project's variant `V`; with `DUKCUT_SHARP_VARIANTS=1` its fitted picture is drawn for the size it is shown at (sharp text and graphics, about 3× slower), else at the project's size and enlarged |
| `--preset veryfast` | `ultrafast` … `veryslow`: slower is smaller at the same quality |
| `--crf N` | Quality on the codec's scale, lower is better; default 23 (h264), 28 (hevc), 33 (vp9), 35 (av1) |
| `--profile hq` | ProRes only: `proxy`, `lt`, `standard`, `hq`, `4444`; a transparent project is always `4444` |
| `--width N`, `--fps N` | GIF only; default 480 wide (at most the project's width) at 15 fps |
| `--keyint N` | Most frames between keyframes |
| `--reencode` | Encode every frame, even those that could be copied from their source |
| `--no-cache` | Do not reuse or keep encoded pieces (or the encoded sound) in `.dukcut/cache` |
| `--workers N` | Pieces encoded at once; one per core by default |
| `--encoder E` | `software` (default), `auto`, `videotoolbox`, `nvenc`, `qsv` |
| `--scale S` | A preview at `S` of the size, `0 < S ≤ 1`; to `<project>.preview.mp4` without `-o` |
| `--preview` | `--scale 0.5` |

`--scale` draws the same video on a smaller canvas: same layout, timing,
sound and line breaks of text (letters drawn at the small size, so their
edges differ slightly). The size is even with the project's exact aspect
(1920x1080 at 0.5 is 960x540). Sources are read at the same fraction of
their size; `ultrafast` unless `--preset`; no stream copy. Its pieces are
cached apart from the full render's and its sound is shared with it.
Iterate on previews, render full size to deliver.

`dukcut watch PROJECT [-o OUT] [render flags] [--changed]` renders a
preview (`--scale 0.5` unless given; `--scale 1` for full size) and again
whenever the project or a file it uses (media, fonts, LUTs, transcripts)
changes and has held still for 0.1 s. Only changed pieces are encoded.
`--changed` also writes the stretch that changed, with a second each side,
to `<output>.changed.mp4` first. An invalid project is reported and the last
video kept; outputs are written as `render` writes them (hidden, renamed
when complete). With `--json`, one object per line, flushed: `{"event":
"watching", "project", "output", "scale", "files"}`, `{"event": "rendered",
"output", "width", "height", "frames", "encoded_frames", "cached_frames",
"duration", "changed": [start, end] | null, "changed_output", "elapsed"}`,
`{"event": "invalid", "issues"}`, `{"event": "failed", "error"}`; with
`--progress` also each render's progress lines and `t` on every line, and
`cancelled` last. SIGINT/SIGTERM stops it (exit 130/143), mid-render too,
cleanly.

The loop for an agent: `dukcut watch PROJECT --json --progress > watch.jsonl
2> watch.log &` (stderr apart keeps every line JSON; `--progress` matters
for long projects), edit, read the lines after the last `rendered` until
the next `rendered`/`invalid`/`failed`, repeat; `kill` it at the end; then
`dukcut --json --progress render PROJECT -o out.mp4` in full to deliver.
It reads no input.

Where the output shows a source's frames unchanged (one clip filling the
canvas, same size and frame rate, H.264 source and H.264 output in
`.mp4`/`.mov`), its video is copied instead of re-encoded. That is much faster and loses no quality, so match
`output` to the main source's size and frame rate when the job is mostly
cutting.
Only BT.709, limited-range SDR sources are copied (untagged HD counts as
that; untagged SD is BT.601 and is re-encoded), and never one stored on its
side (`rotation` or `mirrored` in `probe`). Of a variable-frame-rate
source only the groups of frames that fall on output frames are copied.

`--encoder` encodes with the machine's hardware: `videotoolbox` (Mac:
h264, hevc, prores), `nvenc` (NVIDIA: h264, hevc, av1), `qsv` (Intel: h264,
hevc, av1). It is faster, but files are larger at the same `--crf`, bytes
differ between machines, and the whole output is encoded in one pass: no
cached pieces, no stream copy. `auto` takes the first that works for the
codec, else software, and says which on stderr (`note: …`); `--json` adds
`encoder` (e.g. `libx264`, `h264_nvenc`; `null` for sound alone) and
`encoder_note` (`null` without `--encoder`). A named family that does not
work here is exit 1 with what the machine has; one without the codec
(`qsv` for prores, any family for a `.wav`) is exit 2, `invalid_argument`.
Released binaries have VideoToolbox (macOS) and NVENC (Linux, driver 530+);
no Quick Sync, no VAAPI. `dukcut encoders` lists every codec's software
encoder and every hardware one with `available` and `reason`; `--json`:
`{"ok": true, "encoders": [{"codec", "kind", "encoder", "available",
"reason"}]}` (`kind` is `software` or the family).

Every source is converted to BT.709, limited range, 8-bit SDR before
compositing, whatever its own matrix, range or bit depth. HDR (PQ or HLG)
is tone mapped to SDR; there is no HDR output.

## Benchmarking

```sh
dukcut bench PROJECT                  # how fast it renders, and where the time goes
dukcut bench PROJECT --range 10:20    # one stretch
dukcut bench                          # a standard project: 10 s of 1080p30 made on the spot
```

Renders as `render` does, without the cache, to a file it throws away, and
prints frames per second, how many times realtime, the milliseconds per
frame of each stage (`prepare`, `decode`, `compose`, `encode`, `audio`,
`assemble`, added up over the workers, one per core) and the five clips
that took longest to draw (decoding included; `--json` lists them all,
with `share` from 0 to 1). The background is a row of its own, filling
the canvas under the clips (`background` in `--json`: `frames`,
`seconds`, `share`, or null when no frame showed it), never part of a
clip's time. Takes `--codec`, `--preset`, `--crf`,
`--reencode`, `--workers` and `--encoder` as `render` does (`--encoder auto`
measures what the hardware encoder gains). Use it when a render is
slow: `decode` high means heavy sources (4K, HEVC, HDR), a clip far above
the others is its effects (`blur`, `frames: flow`, `motion_blur`) or its
source, `background` high is a gradient background that moves (drawn
again on every frame), and `encode` high calls for a faster `--preset`.

## Generating

| Command | Result |
|---|---|
| `dukcut subtitles PROJECT FILE.srt` | One text clip per subtitle on track `subs`; also `.vtt` or a dukcut transcript (`.json`), placed at their own times |
| `dukcut subtitles PROJECT` | The same from the words on the timeline (the transcripts the assets name), so it matches the edited video |
| `dukcut subtitles PROJECT --words --style pop --max-words 3` | Captions that follow the voice word by word: each clip carries its words' times and a `karaoke` style |
| `dukcut subtitles PROJECT --words --use caption` | The same captions using the project's style `caption`: `"text": {"style": "caption", ...}`, with no look of their own |
| `dukcut subtitles PROJECT --export out.srt` | No clips: writes the subtitles of the words on the timeline to an `.srt` or `.vtt` file (by its extension), cues made as the clips would be; the project is not changed |
| `dukcut subtitles PROJECT --export out.vtt --from subs` | The same from the text clips of track `subs`, as they are shown (`content`, or the `words` joined; no speakers) |
| `dukcut subtitles PROJECT --export cues.json` | A cue file to translate: `{"language", "cues": [{"id", "start", "end", "speaker", "text"}]}`; answer has `format: "json"`, `language` |
| `dukcut subtitles PROJECT cues.es.json --check --against cues.json` | Adds nothing: checks a translation. Errors (exit 2, issues at `/cues/ID`): `cue_missing`, `cue_unknown`, `cue_duplicate`, `cue_empty`, `cue_times`. Warnings: `cue_retimed`, `cue_speaker`, `cue_too_fast` (>20 chars/s; 10 CJK), `cue_too_long` (>2 lines of 42; 16 CJK), `cue_digits` (a number of the source missing). `--json`: `file`, `against`, `cues`, `errors`, `warnings`, `findings[]` (`code`, `severity`, `id`, `message`, `hint`) |
| `dukcut subtitles PROJECT cues.es.json --against cues.json --track subs_es` | The translation as captions on its own track at the source's times, checked first (errors refuse it, warnings are notes); the track gets `"language": "es"` from the file (or `--language`). Every caption track is drawn: one language per render through variants |
| `dukcut subtitles PROJECT cues.es.json --export out.es.vtt` | A subtitle file of a cue file (or of any FILE), one per language |
| `dukcut subtitles PROJECT --use-speaker ana=host --names` | Captions of speaker `ana` use style `host` (else a transcript speaker's `style` or `color`), each led by `ANA: `; a cue never holds two speakers. `--names` not with `--words` |
| `dukcut template TEMPLATE --list` | The variables a template takes |
| `dukcut template TEMPLATE --set name=Ana -o out.json` | One project |
| `dukcut template TEMPLATE --vars rows.json -o '{{index}}.json'` | One project per row |
| `dukcut templates find [QUERY...] [--kind project\|block] [--tag TAG] [--aspect 16:9]` | Search reusable projects and building blocks (`dukcut/templates` by default; `--registry owner/repo` or local dir; `--refresh` bypasses cache); `--json`: `registry`, `query`, `total`, `templates[]` (`id`, `name`, `kind`, `summary`, `tags`, `aspect`, `duration`, `provides`, `pairs_with`, `variables`, `score`) |
| `dukcut templates show ID [--raw]` | Inspect one template's metadata, `$vars`, `provides`, `pairs_with` and README (`ID` can also be `owner/repo:id` or a local `.json` file) |
| `dukcut templates use BASE [--with BLOCK]... [--append TEMPLATE]... [--set K=V]... [-o OUT]` | Create a project from a template, combining overlay blocks and sequential appends cleanly; shared variables flow to every template that declares them |
| `dukcut templates add TEMPLATE PROJECT [--at TIME\|@id\|end] [--ripple] [--prefix STR] [--replace] [--only PART] [--set K=V] [--dry-run]` | Merge a template's compositions, styles, tracks, variants or markers into an existing project without ID collisions; records undo history |
| `dukcut schema` / `dukcut schema --ops` | JSON Schema of the project format / of the operations |
| `dukcut fonts [NAME] [--project P]` | The fonts a text can name by family: each face's weight, style and file, the project's own first / with NAME, the face it finds, what is missing (`missing`), or `similar` names; `--json`: `{"fonts": [...], "query": {"found", "missing", "similar"}}` |
| `dukcut schema --answers` | JSON Schema of what each command prints with `--json`, by command |
| `dukcut update` / `dukcut update v0.2.0` | Replaces the `dukcut` that runs it with the latest release / that one; does nothing when it is already that version |
| `dukcut skills install` / `dukcut skills update` | Installs this skill, the version built into that `dukcut`, for Claude Code, Codex and OpenCode (or the agents named: `claude`, `codex`, `opencode`, `agents`; `--project` for the current directory's project) / replaces the copies already installed; each copy is `installed`, `current` or `linked` (left as it is) |

`subtitles` options: `--track subs`, `--size 0.05`, `--y 0.8` (0 is the
middle, 1 the bottom edge), `--offset SECONDS`, `--no-background`,
`--font NAME` (a family like `"Inter Bold"`, or a file relative to the project file), `--color`, `--outline 0.12`,
`--outline-color`, `--upper` (capitals), `--dry-run`, `--preview out.png`.
Exported `.srt` names speakers in capitals (`ANA: text`), `.vtt` with
`<v Ana>`; both read back with their speakers. Lines over 42 characters
(16 CJK) are broken in two in exported files.
`--use STYLE` gives the clips `text.style` and only the look flags given
(no default `--size`, no box; not with `--no-background`); with `--words`
the style's `karaoke` applies unless `--style` or `--active-color` is
given, which write a `karaoke` of the clip's own. An unknown style fails
(`unknown_style`) before anything is written.
From a transcript or the timeline,
subtitles break at a pause (`--pause 0.8` seconds), after a sentence, and
at `--max-chars 42`; `--max-words 2` makes captions of a few words. Another
tool's JSON must be converted with `transcribe --import` first. Captions
never run past where the timeline ended: the last ones are cut short (or
left out), and the notes say so.
`--export OUT` takes `--from TRACK`, `--range START:END` (times then
start at START, like `render --range`), `--upper` and, without `--from`,
`--pause`/`--max-chars`/`--max-words`; the flags that style or place
clips, `--dry-run` and a FILE are refused with it. Cues never overlap: one
ends where the next begins at the latest. Answer: `{"ok": true, "output":
"out.srt", "format": "srt", "cues": 42, "end": 183.4, "notes": []}`.
`--words` (from a transcript or the timeline, not `.srt`/`.vtt`) gives each
clip its `words` with clip-local times and a `karaoke` by `--style`:
`karaoke` (default, word being said in yellow), `pop` (words pop in as
said), `pill` (box behind the word being said), `plain` (times only);
`--active-color '#rrggbb'` sets the word being said. When some word times
were estimated, the answer has a note (`notes` in `--json`).
`dukcut schema --transcript` prints the JSON Schema of transcripts.
