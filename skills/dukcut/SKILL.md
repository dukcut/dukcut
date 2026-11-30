---
name: dukcut
description: Edit and render video from the terminal with the dukcut command and a JSON project file. Use when asked to cut, trim, join or reorder video or audio clips, cut by what is said (a topic, a quote, filler words) using transcripts, add titles, captions, subtitles, logos, lower thirds or fades, color correct, blur or stylize clips, key out a green screen, blend overlays such as light leaks, apply a look over the whole video, remove silences, cut to the beat of music (tempo, beats, bars, accents), make many videos from one template and a list of data, or render an MP4, and whenever a dukcut project file is involved.
---

# dukcut

dukcut renders a video from a JSON project file: assets, tracks and clips.
You edit the project with small operations, look at stills instead of
rendering, and render at the end.

Check it is installed with `dukcut --version`. If it is not, say so and point
to the build steps in the dukcut repository; do not fall back to raw ffmpeg
without asking. If it does not know a command or flag described here, it is
older than this skill: suggest `dukcut update`, then `dukcut skills update`
to bring this skill to the new version.

## Project directories

A directory made by `dukcut init` has an `AGENTS.md`, a `STYLE.md` and a
`videos/` directory. When you are in one, read `AGENTS.md` first and do
what it says: it has you ask the user how they want their videos the first
time, and write every decision of theirs down in `STYLE.md` (all videos)
or the video's `NOTES.md` (that video). When the user starts from nothing
and will make more than a quick one-off, offer `dukcut init` (`dukcut init
--video NAME` adds a video to a directory already set up).

## Rules

- Times are decimal seconds. Asset paths are relative to the project file.
- Change an existing project with `dukcut edit`, not by rewriting the file:
  the edit is validated, applied all or nothing, and can be undone.
- After a change, look before rendering: `frame` and `sheet` take about a
  second; a render takes much longer.
- Read stills you produce (they are PNG files) to see the result yourself.
- Exit code 2 means your project or edit is wrong: each problem comes with a
  code, the JSON pointer of the offending value and a fix. Correct and retry.
  Exit code 1 is any other failure.
- Add `--json` when you will parse the answer; the plain text is shorter to
  read.
- Name the moments you work with as markers and refer to them as `@id`
  instead of raw seconds, which every ripple edit changes. Leave notes for
  whoever works on the project next, yourself included (see below).

## Workflow

1. **Know the material.** `dukcut probe file.mp4` gives duration, size and
   frame rate (the upright size: phone video stored on its side is turned,
   and `rotation` says how; `variable_frame_rate` marks screen recordings
   and phone clips whose frames come at irregular times, which dukcut
   follows by timestamp; `alpha` marks video with transparency, such as
   ProRes 4444 overlays, which shows the tracks beneath where clear).
   Animated GIF/PNG/WebP play as video (add `"loop": true` to repeat one
   for a clip's length), and a numbered image sequence is an asset path
   with `%04d` and an `fps` (`dukcut probe 'ae/title_%04d.png' --fps 24`). `dukcut analyze file.mp4` lists silences and shot changes,
   which is where to cut (`{"op":"cut_silences"}` cuts the silences in one
   edit), and for sound the tempo, beats, bars and accents
   (you cannot hear the music: this is how you know where its beats are). For speech, `dukcut transcribe file.mp4` writes
   what is said, word by word (or `--import` a transcript you were given).
   Names come out wrong unless `--prompt` spells them; fix what is still
   wrong with `dukcut correct file.mp4 --replace 'de grefg=TheGrefg'`
   (`--unsure` lists the doubtful words), before adding captions. Then
   name it in the asset (`"transcript": "file.mp4.transcript.json"`) and
   `dukcut words project.json` shows what is said on the timeline, at
   timeline times, with `--find "phrase"` to locate it and `--fillers`
   for um, uh and the like; add `--cut` to print the `cut_ranges` edit
   that removes what was found (`dukcut edit project.json "$(dukcut
   words project.json --fillers --cut)"`) To underline a phrase, push the picture
   in on it: `{"op":"punch_in","track":"v1","range":[41.2,43]}` (see
   "Punch in on the key phrases" in `references/recipes.md`).
2. **Start the project.** Write the JSON file (format below), then
   `dukcut validate project.json`.
3. **Edit.** `dukcut edit project.json '<op or array of ops>'`. The answer
   lists only what changed.
4. **Look.** `dukcut sheet project.json -o cuts.png --cuts` shows the frame
   before and after every cut. `dukcut frame project.json --at 12.5 -o f.png`
   shows one moment.
5. **Lint.** Run `dukcut check project.json` after every round of edits:
   it is how you find what you cannot see or hear (the first run draws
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
   (see `references/commands.md`). For finished sound set
   `output.loudness` (e.g. `-14`) and `duck` the music under the voice;
   clean up a voice with `audio` (highpass, gate, compressor) on its clip
   or track (see `references/recipes.md`).
6. **Render.** `dukcut render project.json -o out.mp4`. A later render after
   a small edit only encodes what changed. When rendering is slow, `dukcut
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
   project.

To find your place in a long project without reading the file, use
`dukcut describe project.json` (compact, one line per clip), or narrow it
with `--at 12.5`, `--clip c3` or `--range 10:20`.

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

You cannot hear, so let dukcut find the beats, then work in timeline times.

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
- A clip shows exactly one of `asset`, `text`, `shape` and `composition`,
  or is an adjustment clip (`"adjustment": {}`) that changes what is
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
  text (with styled and timed words for captions), images, shapes (boxes, polygons, stars, lines, arrows, SVG paths, gradients), masks, fades,
  color correction and effects, chroma key, blend modes, adjustment clips,
  camera shake, motion blur, keyframe animation (eases: cubic, quad, expo, back, elastic, bounce, CSS
  cubic beziers, springs, steps), placement, compositions (reusable blocks and groups),
  markers and notes, variants (the project at another aspect),
  mixing and sound effects (channels, pan, filters, EQ, gate, compressor).
- [references/commands.md](references/commands.md): every command and flag,
  every edit operation, what the answers look like.
- [references/recipes.md](references/recipes.md): marking moments and cutting
  between them, punching in on the key phrases, a montage cut to the beat, whip, zoom and spin transitions on its cuts, a big cut on the drop, leaving notes for the next session, removing silences,
  cutting by what is said, removing filler words, subtitles (also after
  editing), word-by-word captions (karaoke, pop-in, pill), lower thirds (one, or one design reused with different names), popping in with a bounce, sliding in and settling, picture in picture, dissolves, vertical video,
  a looping sticker GIF over footage, an After Effects PNG sequence as an overlay,
  cleaning up a voice recording, a microphone on one channel, playing a
  clip backwards and rewinds,
  color looks, a look over the whole video, glow, an RGB split hit on the beat, an impact shake on a beat, a zoom blur punch, motion blur on gameplay, green screen, light leaks and overlays, blurring part of a picture, many videos from a template, building projects in TypeScript.

`dukcut schema` and `dukcut schema --ops` print the exact JSON Schema of the
project format and of the edit operations; `dukcut schema --answers`, of
every command's `--json` answer.

## Limits

- The output's extension picks its format: `.mp4` is H.264 with AAC sound;
  `.mov --codec prores`, `.webm`, `.gif` and `.wav` (sound only) also work
  (see `references/commands.md`). An overlay for another editor (lower
  third, animated title) is a project with `"background": "transparent"`
  rendered to `.mov` (ProRes 4444 with alpha) or `.webm` (VP9, libvpx
  builds only); `.mp4` cannot hold transparency and is refused. `dukcut
  frame` of it writes a PNG with alpha.
- VP8/VP9 `.webm` with alpha is drawn opaque by builds without libvpx
  (the released binary): `alpha_undecodable` in `probe`, and `check`
  warns `undecodable_alpha` with the ffmpeg command that converts it to
  ProRes 4444.
- Speech recognition (`dukcut transcribe` without `--import`) exists only in
  builds with the `whisper` feature and needs a model file (`--model` or
  `DUKCUT_WHISPER_MODEL`); otherwise it says so. Then convert a transcript
  or subtitles you were given with `--import`; words from `.srt`/`.vtt` have
  estimated times (`"estimated": true`), so look before trusting a cut on
  them. Word times are good to a few hundredths of a second on clear
  speech; leave a little air when cutting. Put the proper names, brands and
  jargon said in `--prompt "TheGrefg, Ibai"`, or they come out as they
  sound. It takes minutes (progress on stderr); run it in the background.
- Color is corrected per clip with `grade` (brightness, contrast, gamma,
  saturation, hue, white balance, tone `curves`, a `.cube` `lut`) and
  filtered with `effects` (lens bulge or pinch, RGB split, sharpen, glow,
  vignette, and out-of-focus, directional, zoom and spin blurs), or over everything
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
  blue screen) by its chroma; `blend` has `multiply`, `screen`, `overlay`,
  `soft_light`, `darken`, `lighten`, `add` and `difference`.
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
- Text has one font per clip; `words` give parts of it their own color,
  size or box, and with times (`dukcut subtitles --words`) a `karaoke`
  style highlights, pops in or builds up the words as they are said.
  Define a look shared by many text clips once, in the project's
  `styles` (`add_style`), and use it with `"text": {"style": "caption"}`
  (`dukcut subtitles --use caption`): a field set on the clip wins, and
  `set_style` restyles every clip that uses it.
  Letters are placed left to right without complex shaping, so Arabic,
  Hebrew and other joined or right-to-left scripts do not render correctly.
- Shapes are rectangles, ellipses, regular polygons, stars, lines, arrows
  and filled SVG path data (`shape.path`), in one color or a linear or
  radial `gradient` (stops can fade to clear: a scrim behind captions);
  `output.background` takes a gradient too. A whole `.svg` file works as an
  image asset. A clip's
  `mask` cuts it to a rectangle, an ellipse or a path; it can move and
  change size over time, but not change kind or path.
- Sound: per clip `audio.channels` (`left`, `right`, `mono`, `swap`) and
  `audio.pan`; per clip or track `highpass`, `lowpass`, `eq` bands, a
  noise `gate` and a `compressor`. The gate only quiets pauses; there is no
  spectral noise reduction, reverb or de-essing.
- Transitions: dissolve, dip to a color, wipe, slide and push, and the
  montage camera moves zoom, whip pan and spin (motion blurred, mirrored
  edges so no background shows), between clips that meet on one track.
  Nothing fancier (no 3D, no custom masks).
- Beats are found in music with a clear pulse (within 0.5 BPM on most
  produced music); bars only when one beat in 4 (or 3) is clearly
  stronger, else none are reported.
