---
name: dukcut
description: Edit and render video from the terminal with the dukcut command and a JSON project file. Use when asked to cut, trim, join or reorder video or audio clips, cut by what is said (a topic, a quote, filler words) using transcripts, add titles, captions, subtitles, logos, lower thirds or fades, color correct, blur or stylize clips, key out a green screen, blend overlays such as light leaks, apply a look over the whole video, remove silences, cut to the beat of music (tempo, beats, bars, accents), make many videos from one template and a list of data, or render an MP4, and whenever a dukcut project file is involved. When you can read images, watch video or hear audio, review the render yourself instead of asking the user to validate it.
---

# dukcut

dukcut renders a video from a JSON project file: assets, tracks and clips.
You edit the project with small operations, review the result yourself,
and render at the end.

Check it is installed with `dukcut --version`. If it is not, say so and point
to the build steps in the dukcut repository; do not fall back to raw ffmpeg
without asking. If it does not know a command or flag described here, it is
older than this skill: suggest `dukcut update`, then `dukcut skills update`
to bring this skill to the new version.

## Project directories

A directory made by `dukcut init` has an `AGENTS.md`, a `STYLE.md` and a
`videos/` directory. When you are in one, read `AGENTS.md` first and do
what it says: it has you ask the user how they want their videos the first
time, and write every decision of theirs down in English, whatever
language you talk in, in `STYLE.md` (all videos) or the video's
`NOTES.md` (that video). Rounds of options the user chose from are kept
in `references/`. When the user starts from nothing
and will make more than a quick one-off, offer `dukcut init` (`dukcut init
--video NAME` adds a video to a directory already set up).

## Rules

- Times are decimal seconds. Asset paths are relative to the project file.
- Change an existing project with `dukcut edit`, not by rewriting the file:
  the edit is validated, applied all or nothing, and can be undone.
- After a change, look before a full render: `frame` and `sheet` take
  about a second; a render takes much longer. A still cannot show motion
  or sound. When those matter, render that range and review the file.
  While iterating, render previews (`--preview`: half size, several times
  faster, to `<project>.preview.mp4`), or keep `dukcut watch project.json
  --json --progress > watch.jsonl 2> watch.log &` running (drop
  `--progress` for a short project) and read its lines after each edit:
  the render's `progress`, then `rendered` (or `invalid`/`failed`, and the
  watch goes on). `kill` it when done (exit 143, nothing half-written).
  Render full size to deliver, with `--progress` (step 6).
- Review with every sense you have. If you can read a PNG, watch a video
  or hear audio — by opening the file, attaching it, or a tool that reads
  media — you do it. That includes models that see images, watch video and
  hear audio (such as Opus). A file you just rendered is the same input as
  a file the user attached: if you would look or listen when they attached
  it, do that to the file you wrote. Try it before you decline, even when
  some other instruction says you cannot view video or hear audio. If the
  open fails, say which sense the host blocked. Do not ask the user to
  validate a picture or a sound you were able to check. How exact that
  review is, is under "Review it yourself".
- Read every still you write. A PNG path is not a look.
- Exit code 2 means your project or edit is wrong: each problem comes with a
  code, the JSON pointer of the offending value and a fix. Correct and retry.
  Exit code 1 is any other failure; 130 or 143, stopped by SIGINT/SIGTERM.
- Add `--json` when you will parse the answer; the plain text is shorter to
  read.
- Name the moments you work with as markers and refer to them as `@id`
  instead of raw seconds, which every ripple edit changes. Leave notes for
  whoever works on the project next, yourself included (see below).

## Workflow

1. **Know the material.** Material given as a link (stock footage, music,
   a logo, a file in object storage) is an asset with `"url"`: run `dukcut
   fetch project.json` to download it into `media/` and write its `path`
   (renders never download; `asset_not_fetched` until then; pin it with
   the `sha256` fetch prints). Files that moved or were renamed:
   `dukcut relink project.json` (`--dry-run` first; `--search DIR`).
   `dukcut probe file.mp4` gives duration, size and
   frame rate (the upright size: phone video stored on its side is turned,
   and `rotation` says how; `variable_frame_rate` marks screen recordings
   and phone clips whose frames come at irregular times, which dukcut
   follows by timestamp; `alpha` marks video with transparency, such as
   ProRes 4444 overlays, which shows the tracks beneath where clear).
   Animated GIF/PNG/WebP play as video (add `"loop": true` to repeat one
   for a clip's length), and a numbered image sequence is an asset path
   with `%04d` and an `fps` (`dukcut probe 'ae/title_%04d.png' --fps 24`). `dukcut analyze file.mp4` lists silences and shot changes,
   which is where to cut (`{"op":"cut_silences"}` cuts the silences in one
   edit), and for sound the tempo, beats, bars and accents (these are the
   exact times; if you can hear, also listen, and reject a tempo that came
   out at half or double). A camera and a separate recorder (or several
   cameras) of one take: `dukcut sync recorder.wav cam.mp4` says how they
   line up, and `{"op":"sync","clips":["cam","recorder"],"reference":"recorder","mute":"others"}`
   moves the camera to the recorder's sound and mutes its own; sync first,
   then cut (cuts take every track with them). For speech, `dukcut transcribe file.mp4` writes
   what is said, word by word (or `--import` a transcript you were given).
   Names come out wrong unless `--prompt` spells them; fix what is still
   wrong with `dukcut correct file.mp4 --replace 'de grefg=TheGrefg'`
   (`--unsure` lists the doubtful words), before adding captions. With
   several people, say who speaks: one mic each, transcribe each file and
   `dukcut transcripts merge a.wav b.wav --speaker ana --speaker ben
   --offset ben=SECONDS -o both.json` (the offset from `dukcut sync`);
   one person per channel, `dukcut correct file.wav --by-channel ana,ben`;
   one mixed mic, label by hand from `dukcut words project.json
   --dialogue` with `dukcut correct file --speaker ben --range 12.5:40`.
   Then
   name it in the asset (`"transcript": "file.mp4.transcript.json"`) and
   `dukcut words project.json` shows what is said on the timeline, at
   timeline times, with `--find "phrase"` to locate it and `--fillers`
   for um, uh and the like; add `--cut` to print the `cut_ranges` edit
   that removes what was found (`dukcut edit project.json "$(dukcut
   words project.json --fillers --cut)"`) To underline a phrase, push the picture
   in on it: `{"op":"punch_in","track":"v1","range":[41.2,43]}` (see
   "Punch in on the key phrases" in `references/recipes.md`). To glue a
   label (or a blur's mask) to something that moves in the footage,
   `dukcut track project.json --clip ID --at T --point X,Y` follows the
   point and says where it is lost, and `{"op":"follow","clip":"label",
   "target":"ID","at":T,"point":[x,y],"offset":[0,-0.2]}` writes it as
   position keys; `{"op":"stabilize","clip":"ID","strength":0.7}` steadies
   a handheld shot with position, rotation and scale keys and the zoom to
   hide the edges (see "A label that follows a person", "Censor a moving
   face" and "Steady a handheld shot" in `references/recipes.md`). For a
   vertical cut of wide footage, `{"op":"reframe","variant":"vertical"}`
   writes the variant's `focus` keys that keep the subject in frame, shot
   by shot (no face detector: motion, skin colour, contrast);
   `dukcut reframe project.json --variant vertical --sheet plan.png` shows
   the plan first, and the notes list the shots to check by hand (see
   "Vertical video from horizontal footage").
2. **Start the project.** Write the JSON file (format below), or start from
   reusable templates and building blocks in the registry (`dukcut/templates`
   by default): `dukcut templates find "QUERY"` searches projects and blocks
   (filter with `--kind project|block`, `--tag`, `--aspect`), `dukcut templates
   show ID` inspects its `$vars`, provided compositions/styles and `pairs_with`
   recommendations so you can suggest combinations to the user, `dukcut
   templates use BASE --with BLOCK --append OUTRO --set k=v -o project.json`
   builds a combined project, and `dukcut templates add BLOCK project.json`
   merges a block into an existing project (with `--at 0 --ripple` for intros
   or `--at end` for outros; undoable with `dukcut undo`). Then run
   `dukcut validate project.json`.
3. **Edit.** `dukcut edit project.json '<op or array of ops>'`. The answer
   lists only what changed.
4. **Look.** `dukcut sheet project.json -o cuts.png --cuts` shows the frame
   before and after every cut. `dukcut frame project.json --at 12.5 -o f.png`
   shows one moment. Open each PNG and look, whenever you can read images.
5. **Lint.** Run `dukcut check project.json` after every round of edits.
   It measures what a glance misses (the first run draws
   frames across the whole video; later ones only redraw what an edit
   changed, kept in `.dukcut/check`). It reports gaps, black
   pictures, flashes, soft (upscaled) footage, text that is cut off, too
   small, too brief, hard to read or under app controls, clipping, silence,
   clicks at cuts, cuts inside words, music too loud under speech, one-sided
   microphones, and prints the loudness of the sound. Each `warn` line comes
   with numbers and a fix, often the exact op: apply it, or look with
   `frame`. `note` lines (level `info`: jump cuts, near-beat cuts, unused
   assets, lost markers) are often intended; act only if they were not.
   When you or the user accept a finding, add it to the project's
   `check.ignore` (`{"op":"set_project","fields":{"check":{"ignore":["jump_cut:c4"]}}}`)
   so it is not reported again; `--only`/`--skip` pick rules for one run
   (see `references/commands.md`). When you can see or hear, the check does
   not finish the review: look or listen at the time it names, and also
   where it is silent, then apply the fix or accept it. For finished sound set
   `output.loudness` (e.g. `-14`) and `duck` the music under the voice;
   clean up a voice with `audio` (denoise, highpass, gate, compressor) on
   its clip or track (see `references/recipes.md`).
6. **Render.** `dukcut render project.json -o out.mp4` (or pass a directory
   such as `-o renders/` or `-o out/`; missing folders are created and a
   `project.json` in `videos/NAME/` is named `NAME.mp4`). A later render after
   a small edit only encodes what changed. A long one (minutes): run
   `dukcut --json --progress render … > render.log &` in the background and
   read its last line now and then (`progress` with `fraction` and `eta`
   every second; no line for 10 s means it died; `kill` it to stop, and the
   next render resumes from the cache). When rendering is slow, `dukcut
   bench project.json` says where the time goes and which clips cost most.
   For drafts and long exports on the user's own machine, offer
   `--encoder auto`: the GPU's encoder (Mac, NVIDIA, Intel) is several times
   faster, falls back to software where there is none, but makes larger
   files, differs from machine to machine and is never cached, so keep the
   default for the final file and for anything run on a server;
   `dukcut encoders` lists what the machine has.
   For a platform, `--for youtube|shorts|tiktok|reels|x` picks its encoder
   settings (and -14 LUFS when the project sets no loudness), and `dukcut
   check project.json --for tiktok` reports its limits (aspect, length,
   fps, size). For another aspect of the same video (a 9:16 cut of a 16:9
   edit), add a `variants` entry instead of a second project and render it
   with `--variant vertical` (writes `project.vertical.mp4` when `-o` is
   left out; see `references/project-format.md`).
   For a subtitle file to upload beside the video, `dukcut subtitles
   project.json --export out/video.srt` (or `.vtt`; `--from subs` for the
   captions on track `subs` as they are shown); it does not change the
   project. Then review that file, as under "Review it yourself". To
   translate, `--export cues.json`, write each cue's `text` in the other
   language yourself (keep `id`, `start`, `end`, `speaker`; set
   `"language"`), check it with `dukcut subtitles project.json cues.es.json
   --check --against cues.json`, fix what it reports, then export
   `dukcut subtitles project.json cues.es.json --export out/video.es.vtt`
   (or add it as captions with `--track subs_es`).

To find your place in a long project without reading the file, use
`dukcut describe project.json` (compact, one line per clip), or narrow it
with `--at 12.5`, `--clip c3` or `--range 10:20`.

## Review it yourself

The rendered file is the result, not the JSON and not your memory of the
edit. Use each sense this session actually has, and say which you used.

A file you rendered is the same input as one the user attached. Try it
before you decide you cannot: open the PNG, the `.mp4` (or `.mov`,
`.webm`, `.gif`) or the mix. If the open fails, say which sense the host
blocked and fall back for that sense only. Do not invent a viewing, and
do not ask the user to review a part you were able to check.

- **Images, for layout.** Read the PNG from `frame` or `sheet`. This is
  the accurate check for a clipped letter, a face out of frame, contrast,
  a key, a mask, a grade. A playing video is the wrong tool for that.
  On a contact sheet, look at each cell, and `frame` any cell that looks
  wrong.
- **Video, for time.** When the change moves — a fade, a wipe, a whip, a
  punch-in, shake, a speed ramp, motion blur, captions changing — render
  that stretch (`dukcut render project.json -o out/part.mp4 --range 12:18`)
  and watch the file from its start to its end. Pause on each cut. Stills
  at the start, middle and end of a move do not replace a watch you are
  able to do.
- **Audio, for sound.** Listen to that same file, or to
  `dukcut render project.json -o out/mix.wav` when you only need the mix.
  A LUFS number is not a listen.

Before you deliver, review the file you are handing over. On a long video,
render `--range` for each stretch you changed, plus the open and the
close, and review those files through. Sample on purpose: every cut, every
marker, the first and last frame, the middle of each transition, each new
title, and every time `check` named. Cross three things and do not stop at
the first that looks fine: the intent (`STYLE.md`, `NOTES.md`, the edit),
the `check` line, and what you saw or heard.

At the times they happen, decide each of these:

- The cut lands where it should (on the beat, on a word edge). No flash
  frame, no jump you did not mean, no bare edge, no stuck frame.
- Text is complete, readable, inside the frame, and says the right words.
  For captions, the word on screen at the first word, a middle word and
  the last word is the word you hear. Estimated transcript times
  (`"estimated": true`) always get this listen.
- The voice is whole: not cut mid-word, no click or pop at a cut. Music
  stays under the voice and comes back in the gaps. No surprise silence,
  no clipping, fades at the ends. If you can hear, also catch what `check`
  does not score: a wrong cue, a harsh voice, a word the transcript missed.

Fix what you find and review that stretch again, plus one frame to either
side of a cut you moved. Then report the review with times and the sense
you used: "the dissolve at 12.4s covers the cut" is a review; "looks good"
is not. Ask the user only for a choice the project does not already
answer. Do not ask them to re-watch or re-listen.

If you can read images but not watch video, cover each move with
`dukcut sheet project.json --range 12:18 --count 8` and say you did not
watch it in motion. If you cannot hear, say so and use the `check` mix
numbers for that sense. Still do not ask the user to check the layout, or
any other part you could check.

## Let the user choose by looking

When a choice is about taste (a font, a color, a caption style, a look, a
transition, how loud the music is), do not describe the options: show
them. `dukcut options` renders the same moment once per option, on the
user's own material, without changing the project.

```sh
dukcut options project.json -o references/caption-font --at 12.5 \
  --title "Which font for the captions?" \
  --try 'Inter={"op":"set_style","style":"captions","fields":{"font":"Inter Bold"}}' \
  --try 'Serif={"op":"set_style","style":"captions","fields":{"font":"Lora Bold"}}' \
  --try 'As it is=[]'
dukcut choose project.json references/caption-font b   # the user said B
```

- `--at` for a frame; `--range START:END` (a few seconds) for anything
  that moves or is heard: each option becomes a looping clip.
- Two to four options, one thing per round, clearly different. Look at
  `sheet.png` first; then give the user the path of `index.html`, or send
  `sheet.png` where they cannot open a file.
- `choose` applies the option as an edit (`undo` takes it back) and marks
  it in the round's `options.json`. Keep the round: it is the record of
  what was offered and picked. In a directory made by `dukcut init`,
  rounds go in `references/` and the decision in `STYLE.md`.

## Markers and notes

Seconds go stale: after a ripple trim or a cut, "12.4" points at something
else. A marker keeps its name and moves with the edits, so mark a moment as
soon as you find it and use `@id` from then on.

```sh
# A moment and a stretch of the timeline, with what they are for
dukcut edit project.json '[{"op":"add_marker","id":"hook_end","at":4.2,"note":"hook ends"},
  {"op":"add_marker","id":"b_roll","at":10,"duration":6,"note":"needs b-roll"}]'
# A moment of a clip's recording: it stays on that moment however the clip is trimmed or moved
dukcut edit project.json '{"op":"add_marker","id":"laugh","clip":"c3","at":12.5,"note":"she laughs"}'
dukcut markers project.json            # where each one is now, its note, what plays there
dukcut frame project.json --at @laugh -o laugh.png
dukcut sheet project.json -o marks.png --markers   # one labelled picture per marker
dukcut edit project.json '{"op":"cut","start":"@hook_end","end":"@b_roll.end"}'
dukcut render project.json -o part.mp4 --range @hook_end:@outro
```

- `@id` is where a marker starts, `@id.end` where it ends, `@id+0.5` and
  `@id.end-1` offsets; a range is `@a:@b` (either side may be a number) or
  `@id` for a marker with a `duration`. `--at` and `--range` of every
  command take them, and so do the times of edit operations (`cut`,
  `cut_ranges`, `split`, `move_clip`, `add_marker`, `set_marker`, the
  `range` of `mark_beats`, `cut_silences` and `punch_in`).
- A clip's marker (`"clip": ...`) is given in timeline seconds and kept in
  seconds of the clip's source. Use it for "the moment she says X": find it
  with `dukcut words --find`, then mark it on the clip.
- `cut`, `cut_ranges` and ripple edits move the timeline markers after the
  cut; a marker inside a removed range moves to the cut, and the edit's
  `notes` say so. Check `dukcut markers` after a big edit.
- Write notes where they apply: `{"op":"set","clip":"c3","fields":{"note":"client wants this shorter"}}`,
  `set_track` for a track, `{"op":"set_project","fields":{"note":"TODO: replace music"}}`
  for the project, `"note"` on a marker. Notes and markers change nothing
  rendered. At the start of a session, `dukcut describe` and `dukcut markers`
  show what was left for you; when you stop with work undone, leave a note
  saying what and where.
- A marker with `"chapter": "Title"` is a chapter of the rendered file
  (`Intro` is added at 0 when none starts there); `"metadata": {"title":
  …}` on the project writes the file's tags. Neither re-encodes anything.
  `dukcut markers project.json --chapters` prints the `0:00 Intro` lines
  for a YouTube description; `dukcut probe out.mp4` shows what the file
  holds; `check --for youtube` warns when YouTube would not show them.

## Cutting to music

Beat times come from dukcut; work in those times. If you can hear, listen
too: a tempo at half or double, or a cut that misses the hit, is yours to
catch. A listen is not a substitute for the beat times.

```sh
dukcut beats project.json --clip song             # the music clip's beats where it plays them, a line per bar
dukcut beats project.json --clip song --what accents   # drops, new sections: where the big cuts go
dukcut edit project.json '{"op":"mark_beats","clip":"song"}'           # bar_N markers on the music clip
dukcut edit project.json '{"op":"snap","track":"v1","of":"song"}' --dry-run   # each cut to the nearest beat
```

- `snap` is a rolling edit: the clips on both sides of each cut change,
  nothing else moves. Its notes say, cut by cut, what moved and what could
  not (no beat within `within`, default 0.25 s; not enough source; a
  transition that would not fit). `"to": "bars"` snaps to downbeats only.
- `mark_beats` marks bars when dukcut could tell them apart, otherwise
  every 4th beat; use `"what"`, `"every"`, `"range"` to choose. Then place
  clips with `@bar_12` like any marker. Do not mark every beat of a long
  song.
- The first `beats`/`mark_beats`/`snap` on a file analyzes it (about 2 s
  for a song) and keeps the answer in `.dukcut/beats`; later calls are
  instant.
- Check `confidence`: below about 0.3 the pulse is weak (speech, ambient,
  rubato), and with no steady pulse there are no beats at all, only onsets.
  The tempo can come out at half or double for very fast or slow music.

## A minimal project

```json
{
  "version": 1,
  "output": {"width": 1920, "height": 1080, "fps": 30},
  "assets": {
    "talk": {"path": "media/talk.mp4"},
    "music": {"path": "media/music.mp3"}
  },
  "tracks": [
    {"id": "v1", "kind": "video", "clips": [
      {"id": "c1", "asset": "talk", "start": 0, "in": 5, "duration": 4},
      {"id": "c2", "asset": "talk", "start": 4, "in": 15, "duration": 3}
    ]},
    {"id": "titles", "kind": "video", "clips": [
      {"id": "title", "text": {"content": "Hello"}, "start": 0.5, "duration": 2, "fade_in": 0.3}
    ]},
    {"id": "m", "kind": "audio", "clips": [
      {"id": "song", "asset": "music", "start": 0, "duration": 7, "gain_db": -12}
    ]}
  ]
}
```

- `start` is where the clip sits on the timeline, `in` where it begins in its
  source, `duration` how long it plays.
- Tracks are listed bottom to top: later video tracks draw over earlier
  ones. Clips on one track cannot overlap.
- A clip shows exactly one of `asset`, `text`, `shape`, `visualizer` and
  `composition`, or is an adjustment clip (`"adjustment": {}`) that changes what is
  beneath it.
- Every clip needs an id that is unique in the project. Ids never change, so
  later edits can name the clip.

## Common edits

```sh
# Shorten a clip by 0.4 s at its end and pull everything after it earlier
dukcut edit project.json '{"op":"trim","clip":"c3","tail":0.4,"ripple":true}'

# Delete a time range from every track and close the gap
dukcut edit project.json '{"op":"cut","start":12,"end":14.5}'

# Several at once, with a before/after picture of what changed
dukcut edit project.json '[{"op":"split","clip":"c1","at":2.5},{"op":"set","clip":"c2","fields":{"fade_in":0.5}}]' --preview change.png

# Try it without saving
dukcut edit project.json '{"op":"remove_clip","clip":"c2","ripple":true}' --dry-run

dukcut undo project.json
```

When cutting several ranges, use one `cut_ranges` with every range in
times from before the edit (`{"op":"cut_ranges","ranges":[[2.0,2.6],[5.3,5.5]]}`):
it joins overlapping ranges and cuts the latest first. An array of `cut`
works only ordered from the last range to the first, since each `cut`
moves everything after it. Cutting removes the range from every track, so
cut first and add music, titles and logos afterwards.

## Read these when you need them

- [references/project-format.md](references/project-format.md): every field;
  text (with styled and timed words for captions), images, shapes (boxes, polygons, stars, lines, arrows, SVG paths, gradients), sound visualizers, masks, fades,
  color correction and effects, chroma key, blend modes, adjustment clips,
  camera shake, motion blur, keyframe animation (eases: cubic, quad, expo, back, elastic, bounce, CSS
  cubic beziers, springs, steps), placement, compositions (reusable blocks and groups),
  markers and notes, variants (the project at another aspect),
  mixing and sound effects (denoise, channels and streams of a source,
  mono output, pan, filters, EQ, gate, compressor, delay, reverb).
- [references/commands.md](references/commands.md): every command and flag,
  every edit operation, what the answers look like.
- [references/recipes.md](references/recipes.md): marking moments and cutting
  between them, punching in on the key phrases, a montage cut to the beat, whip, zoom and spin transitions on its cuts, a big cut on the drop, leaving notes for the next session, removing silences,
  cutting by what is said, removing filler words, subtitles (also after
  editing), word-by-word captions (karaoke, pop-in, pill), lower thirds (one, or one design reused with different names), stat reveals, countdowns and timers, popping in with a bounce, sliding in and settling, picture in picture, dissolves, vertical video,
  a looping sticker GIF over footage, an After Effects PNG sequence as an overlay,
  cleaning up a voice recording, a microphone on one channel, playing a
  clip backwards and rewinds,
  color looks, a look over the whole video, glow, an RGB split hit on the beat, an impact shake on a beat, a zoom blur punch, motion blur on gameplay, green screen, light leaks and overlays, hiding a face, a plate or a screen, many videos from a template, building projects in TypeScript.

`dukcut schema` and `dukcut schema --ops` print the exact JSON Schema of the
project format and of the edit operations; `dukcut schema --answers`, of
every command's `--json` answer.

## Limits

- The output's extension picks its format: `.mp4` is H.264 with AAC sound;
  `.mov --codec prores`, `.webm`, `.gif` and `.wav` (sound only) also work
  (see `references/commands.md`). An overlay for another editor (lower
  third, animated title) is a project with `"background": "transparent"`
  rendered to `.mov` (ProRes 4444 with alpha) or `.webm` (VP9 with alpha);
  `.mp4` cannot hold transparency and is refused. `dukcut frame` of it
  writes a PNG with alpha.
- VP8/VP9 `.webm` with alpha is decoded in the released binaries (which
  include libvpx); custom builds without libvpx draw it opaque
  (`alpha_undecodable` in `probe`, and `check` warns `undecodable_alpha`
  with the ffmpeg command that converts it to ProRes 4444).
- Speech recognition (`dukcut transcribe` without `--import`) exists only in
  builds with the `whisper` feature and needs a model file (`--model` or
  `DUKCUT_WHISPER_MODEL`); otherwise it says so. Then convert a transcript
  or subtitles you were given with `--import`; words from `.srt`/`.vtt` have
  estimated times (`"estimated": true`), so look before trusting a cut on
  them. Word times are good to a few hundredths of a second on clear
  speech; leave a little air when cutting. Put the proper names, brands and
  jargon said in `--prompt "TheGrefg, Ibai"`, or they come out as they
  sound. It takes minutes (progress on stderr); run it in the background.
  `--translate` writes English only, with estimated word times; any
  other language you translate yourself through a cue file.
- Color is corrected per clip with `grade` (brightness, contrast, gamma,
  saturation, hue, white balance, tone `curves`, a `.cube` `lut`, all of
  them animatable: a curve's keys are whole curves with as many points) and
  filtered with `effects` (lens bulge or pinch, RGB split, sharpen, glow,
  vignette, out-of-focus, directional, zoom and spin blurs, a
  `pixelate` mosaic, `glitch` hits, `scan_lines` and film `grain`, whose
  noise changes every frame yet is the same in every render), or over everything
  beneath an adjustment clip, whose `scale`, `position` and `rotation`
  also zoom, move and turn everything beneath it as one picture (a
  punch-in; the `punch_in` edit writes those keys for you on any clip). `shake` jitters a clip's picture, or on an adjustment clip
  everything beneath it, with smooth noise (`amount` a fraction of the
  canvas height, animatable for a hit that dies away; pair it with a
  `scale` a little above 1 so no bare edge shows). `motion_blur` (`{}`, or
  `output.motion_blur` for every clip) streaks what moves during a frame as
  a camera shutter would: what a clip or adjustment clip moves, and with
  `footage` (default on) what moves inside a video, by optical flow; a HUD
  over a pan stays sharp. `shutter` `0.5` default, up to `2`; it costs a
  draw per pixel of travel, and footage blur about a second per 1080p
  frame on one core. `chroma_key` removes one color (a green or
  blue screen) by its chroma; `luma_key` removes what is dark (smoke,
  sparks, light leaks on black; `{"threshold": 0, "softness": 1}`, and it
  unmultiplies so no dark ring is left) or with `keep: dark` what is
  bright; `matte: {"track": "title"}` shows a clip only where another video
  track draws (video inside text, a reveal through an ink-bleed video with
  `"from": "luma"`, a picture inside a moving shape, a gradient wipe), and
  that track is then never drawn itself; `blend` has `multiply`, `screen`, `overlay`,
  `soft_light`, `darken`, `lighten`, `add` and `difference`.
- To hide a face, a plate or a screen, the `censor` edit adds an
  adjustment clip with a mask over the region on a new track on top:
  `{"op":"censor","clip":"street","region":{"kind":"ellipse","size":[0.12,0.3],"position":[0.2,-0.1]}}`
  pixelates it (`"how": "blur"` or `"cover"`), for as long as the clip
  shows, transitions included. Give `position` keyframes to follow
  something that moves, draw the region larger than what it hides, and
  keep the censor opaque, unfaded. A mosaic with few blocks or a cover is
  safer than a blur; `check` reports `weak_censor` when it hides too
  little.
- `speed` plays a clip faster, slower, frozen (`0`) or backwards (`-1`;
  the same stretch, `in` to `in + duration × |speed|`, from its end down
  to `in`), fixed or as a ramp that keeps one direction. Slow motion
  repeats frames unless the clip has `"frames": "blend"`, which mixes the
  source frames around each moment (and averages them when faster, or
  converts 24 or 60 fps footage to the output's rate), or `"frames":
  "flow"`, which draws the moment by following the motion between them
  (motion-compensated slow motion: a moving thing shows once, not twice
  faded; slower to render, and it smears on smoke, water, repeating
  patterns and very large motion, where `blend` is safer).
- `words` give parts of a text their own font, color, size or box (a
  price in a heavier face: `{"text": "$19", "font": "Inter Black",
  "color": "#ffd400"}`; a word holding `{#}` styles a counting number),
  still one paragraph that wraps as a whole; `set` one part with
  `"text.words.N.font"`. With times (`dukcut subtitles --words`) a `karaoke`
  style highlights, pops in or builds up the words as they are said.
  Define a look shared by many text clips once, in the project's
  `styles` (`add_style`), and use it with `"text": {"style": "caption"}`
  (`dukcut subtitles --use caption`): a field set on the clip wins, and
  `set_style` restyles every clip that uses it.
  A counting number (stat reveal, percentage, countdown, `mm:ss` timer)
  is one clip: `"content": "{#} users"` with `"number": {"value": [keyframes]}`
  (its digits are tabular, so the text around it stays still).
  `letter_spacing` (fraction of `size`), `shadow` (`true` for a soft drop
  shadow under the letters; offset `[0, 0]` is a glow) and `digits`
  (`tabular`) are text fields a style can carry. Readable caption over
  busy footage: `outline` plus a soft `shadow`.
  Titles that come in by letter, word or line are one clip:
  `"animate": {"in": "typewriter"}` (presets `typewriter`, `pop`, `rise`,
  `fade`, or an object: `by`, total `duration`, `stagger` 0-1, `order`,
  `ease`, and the `opacity`/`offset`/`scale`/`rotation` each unit comes
  from); `out` the same at the end, written like `in` it plays it
  backward. Not with `words` (captions use `karaoke.entrance`) or
  `number`; a style can carry it.
  Text is shaped (kerning, joined Arabic, Indic clusters) and ordered
  right to left where the script is; characters the font lacks and
  emoji (in color) come from installed fonts, which `check` reports as
  `font_fallback` (or `missing_glyph`, empty boxes): for the same picture
  on any machine give a `text.font` that has every character.
  Name a font by family, weight and style (`"font": "Inter Semi Bold"`,
  `"Inter 600 Italic"`) or by file; `dukcut fonts [NAME] --project P`
  lists what is there and which face a name finds. For the same text
  everywhere, put the font files in a `fonts` folder beside the project
  (searched first; more folders in the project's `fonts` list). `check`
  says `font_not_found` (default font drawn; lists close names) or
  `font_substituted` (nearest weight or style drawn).
- Shapes are rectangles, ellipses, regular polygons, stars, lines, arrows
  and filled SVG path data (`shape.path`), in one color or a linear or
  radial `gradient` (stops can fade to clear: a scrim behind captions);
  `output.background` takes a gradient too, and every number and color of
  a gradient (angle, center, radius, each stop's `at`, color and opacity)
  takes keyframes: a drifting background, a shine across a shape. A whole `.svg` file works as an
  image asset. A `visualizer` clip draws the sound like a shape: `bars`
  (the spectrum), `waveform` (the whole clip's, filling with
  `played_color` as it plays, or scrolling with `seconds`) or `level` (a
  disc that pulses: an avatar ring); `source` `{"track": "voice"}` or
  `{"clip": id}` shows one sound, else the mix (as heard, before
  `loudness` and `limiter`). A clip's
  `mask` cuts it to a rectangle, an ellipse or a path; it can move and
  change size over time, but not change kind or path.
- Sound: per clip `audio.channels` (`left`, `right`, `mono`, `swap`, or
  channels of a source with more picked by number or name: `1`,
  `"center"`, `[1, 2]`), `audio.stream` (one of several audio streams,
  from 1), `audio.pan` and `audio.denoise` (spectral, for steady noise: hiss, fan,
  hum; not traffic, voices or music behind); `audio.crossfade` and
  `audio.split` cross the sound over or make a J/L-cut at a hard picture
  cut, `audio.curve` shapes fades (`equal_power`, `exp`…); a track's
  `audio.crossfade` (0.01) declicks every cut; per clip or track
  `highpass`, `lowpass`, `eq` bands, a noise `gate` and a `compressor`;
  per track a `delay` (echoes) and a `reverb`, whose tails stop where the
  timeline ends. A 5.1/7.1 source is mixed down to stereo per BS.775 (LFE
  left out); `output.channels: "mono"` delivers one channel. No surround
  output, de-essing, pitch correction or voice changing.
- Transitions: dissolve, dip to a color, wipe, slide and push, and the
  montage camera moves zoom, whip pan and spin (motion blurred, mirrored
  edges so no background shows), between clips that meet on one track.
  Nothing fancier (no 3D, no custom masks).
- Beats are found in music with a clear pulse (within 0.5 BPM on most
  produced music); bars only when one beat in 4 (or 3) is clearly
  stronger, else none are reported.
