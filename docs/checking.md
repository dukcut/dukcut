# Checking

`dukcut check` measures a project for likely mistakes and prints each one
with what it measured and a fix, often the exact edit to apply. It catches
what is easy to miss even when you can watch and listen: one black frame,
text that fails a contrast ratio, a click, a cut inside a word, the
loudness of the mix.

An agent that can read images, watch video or hear audio still runs it,
and also reviews the stills and the rendered file with those senses (the
[agent skill](installation.md#agent-skill) says how). An agent that cannot
watch or listen uses these findings, and the stills from `frame` and
`sheet`, for the sense it lacks.

The report is one finding per line, earliest first, with the measured
numbers and a fix (often the exact edit), then the loudness of the mix
(an excerpt):

```
warn  upscaled  0.000-3.700  clip c1 is drawn 2.00× larger than its source (960x540), so it looks soft
      fix: use a source of at least 1268x713 pixels, or lower scale to 0.75 or less
warn  audio_cut_mid_word  3.450-3.700  clip c1 ends in the middle of the word "pricing," (11.750-12.200 in talk, cut at 12.000): it sounds chopped
      fix: move the cut to the word's edge: {"op":"trim","clip":"c1","tail":-0.2,"ripple":true}
note  jump_cut  3.700-3.700  clips c1 and c2 show one recording with 0.120s of it left out: the picture jumps
      fix: fine if intended (a removed word); to smooth it, a short dissolve ({"op":"set","clip":"c2","fields":{"transition":{"kind":"dissolve","duration":0.1}}}) or a punch-in (scale 1.1 on c2)
warn  abrupt_audio  3.700-3.710  the sound changes at the cut c1|c2 without a fade (the cut jumps by 0.14 in one sample within one recording): it may click
      fix: cross the sound over, leaving the picture cut: {"op":"set","clip":"c2","fields":{"audio.crossfade":0.02}} (or every cut of the track: {"op":"set_track","track":"v1","fields":{"audio.crossfade":0.01}}), or a 0.067s dissolve
audio  -14.0 LUFS, peak -11.7 dBFS (-21.9 LUFS before normalization)
```

## Reading the output

`warn` is probably a mistake; `note` (level `info`) is often intended and
only worth knowing. Neither changes the exit status, which is `0` for any
valid project. More than three findings of one code on one track are
listed as the first two and one line for the rest (`--all` lists every
one). `--json` gives `findings` (each `code`, `start`, `end`, `message`,
`hint`, `level`, and `clip` (`outer/inner` inside a composition) and `track`
when it is about one), `audio` and `ignored`.

A project that is not valid is not checked: `check`, like `validate`,
lists its issues (exit status 2). Among those about media files,
`asset_unreadable` is a file that cannot be read (a missing one names
`dukcut relink`, which finds files that moved: see
[Media files](media-files.md#files-that-moved)), `asset_not_fetched` an
asset with a `url` that `dukcut fetch` has not downloaded yet, `invalid_url`
an address that cannot be fetched, `sequence_gap` an
[image sequence](images-and-shapes.md#image-sequences) with a file missing
in the middle (named in the message), `sequence_unreadable` one with no
files, a frame of another size or a frame that cannot be read, and
`animation_undecodable` an animated WebP that cannot be decoded; each
comes with a hint.

## Rules

| Code | Level | What it means | Threshold | Usual fix |
|---|---|---|---|---|
| `gap` | warning | No clip shows a picture; only the background is visible | any frame | Extend a clip, or `cut` the range |
| `black` | warning | The picture is black (one frame a second, counted from where each clip starts and ends; dips to black and pictures fading in or out are left out) | average luma ≤ 22 | Check the clip's `in`, or trim it |
| `short_clip` | warning | Footage (media or a composition) seen for a flash, or a sliver of gap between two pieces of footage on an upper track | under 5 frames | `remove_clip` with `ripple`, or lengthen it |
| `upscaled` | warning | Media drawn larger than its source after `crop`, `fit` and its largest `scale`, compositions included; text and shapes in a composition scaled up more than it can be drawn larger for (text, shapes and compositions are drawn for the `scale` they are shown at, so they stay sharp, but a composition on a canvas at most twice the output's each way, shared with the compositions inside it); not SVG images or blurred or pixelated clips | under 0.66 source pixels per output pixel (720p on 1080p passes; text or a shape in a composition at a `scale` above 3.03, or in compositions inside each other whose scales multiply past it) | A larger source, or less `scale`; for text and shapes in a composition, a larger `size` inside it and less `scale` on it |
| `ignored_rotation` | warning | Media whose file asks to be shown turned in a way dukcut does not do (not a quarter turn or a mirror), so it is drawn as stored; compositions included (see [Source orientation](rendering.md#source-orientation)) | any clip of it | `rotation` on the clip, or a copy of the file made upright (`ffmpeg -i in.mp4 out.mp4` does it) |
| `variable_frame_rate` | info | Media recorded at a variable frame rate (screen recordings, phones), whose frames are shown more than once or skipped to fit the output's rate; compositions included, not freeze frames (see [Variable frame rate](rendering.md#variable-frame-rate)) | any clip of it | Fine for most footage; for exact cadence, a constant-rate copy (`ffmpeg -i in.mp4 -fps_mode cfr -r 30 out.mp4`) |
| `undecodable_alpha` | warning | Media whose transparency this build cannot decode (VP8 or VP9 alpha without libvpx), drawn opaque: black where it should be clear; compositions included (see [Sources with transparency](rendering.md#sources-with-transparency)) | any clip of it | A ProRes 4444 copy, which keeps it (`ffmpeg -c:v libvpx-vp9 -i in.webm -c:v prores_ks -profile:v 4444 -pix_fmt yuva444p10le out.mov`) |
| `jump_cut` | info | Two adjacent clips of one recording, framed alike, without a transition, with a little of it left out between them | 1.5 frames to 0.3 s left out | Intended (a removed word)? Otherwise a short dissolve or a punch-in |
| `repeated_frames` | warning | The second of two adjacent clips of one recording plays again what the first just played | 1.5 frames to 0.5 s, and under half of the second clip (more is a replay on purpose) | `trim` its `head` with `ripple` |
| `nothing_beneath` | warning | A `blend` mode or adjustment clip with only the background beneath it | any frame | Move it above the clips it should work on |
| `weak_censor` | warning | An adjustment clip that pixelates or blurs inside a mask (not an inverted one) too lightly to hide what is there, or that fades, dissolves or is less than opaque while it does (see [Hiding part of the picture](compositing.md#hiding-part-of-the-picture)) | `pixelate` under a tenth of the region's shorter side, at its smallest; `blur` under a sixth of it, over a region at most half the canvas each way | Larger blocks, a stronger blur or a cover; opacity 1 and no fades |
| `empty_matte` | warning | A clip with a [track matte](compositing.md#track-mattes) (not inverted) while its matte's track draws nothing, so it is hidden | any frame | Move or lengthen the matte's clips to cover it, or trim the clip |
| `silent_visualizer` | warning | A [visualizer](images-and-shapes.md#sound-visualizers) whose source (the mix, its track or its clip) plays nothing at all while it is on screen, so it draws nothing that moves | its whole clip | Point `visualizer.source` at the track or clip heard there (not muted), or move the clip over it |
| `text_clipped` | warning | Text extends past the edge of the picture | outside it | Move it in, or lower `size`/`max_width` |
| `text_near_edge` | warning | Text closer to an edge than screens reliably show | under 2.5% | Move it in |
| `unsafe_area` | warning | Text inside the title-safe margin, or on a vertical video (height ≥ 1.7 × width) under the top or bottom controls of TikTok, Reels and Shorts | 5% on every side; vertical: 7% top, 15% bottom | The `position` it gives |
| `text_too_small` | warning | Letters too small to read on a phone, at the scale held for most of the clip; a styled word smaller than its text (`words[].size` under 1) by its own size, named | `size` × `scale` (× the word's `size`) under 0.022 (24 px at 1080p) | Raise `text.size`, or that word's `size` |
| `text_too_brief` | warning | Text not on screen long enough to read, counted while all of it is in place (between its `animate` in and out); captions with word times follow the voice and are left out | shorter than 0.3 s + 1 s per 25 characters | Lengthen it, or say less |
| `low_contrast_text` | warning | Letters too close in brightness to the picture right around them (or inside their box), on most of the frames looked at; an `outline` of at least 0.05 that contrasts with the letters counts as readable | WCAG contrast under 3:1 on half the frames | An `outline`, a `background` box or another color |
| `font_not_found` | warning | A text's `font` (or a word's, named: `text t word 1 "50%"`) names a family no font has, among the project's fonts and the installed ones, so the default font (for a word, the text's) is drawn; names it and the closest family names (see [Fonts](text-and-captions.md#fonts)) | any | Fix the name (`dukcut fonts` lists them), or put the font's files in the project's `fonts` folder |
| `font_substituted` | warning | A text's or a word's `font` asks for a weight, style or width its family does not have (or a weight of a variable font, drawn at its default instance), so the nearest face is drawn; names it and its file | any | Name a face the family has (`dukcut fonts "FAMILY"`), or add the file of that face to the project's fonts |
| `font_fallback` | info | Text with characters its font lacks (a word with its own font: that font, said of the word) (emoji, another script), drawn from another installed font, so the picture depends on the fonts of the machine that renders it; names the characters and the font used (see [Scripts, fallback and emoji](text-and-captions.md#scripts-fallback-and-emoji)) | any character | Fine on this machine; for the same picture everywhere, a `text.font` file that has them, kept with the project |
| `missing_glyph` | warning | Text (or a word with its own font) with characters no installed font has: they are drawn as empty boxes | any character | A `text.font` that has them, or another font installed, or take them out |
| `clipping` | warning | The mix exceeds full scale after the limiter | above 0 dBFS | Lower `gain_db`, or set `output.limiter` |
| `silence` | warning | No sound at all | under −60 dBFS for 1 s | Add sound, or cut the range |
| `stretched_audio` | warning | A clip keeps its pitch at a speed below 0.5 or above 2 (either way) | outside 0.5–2 | `pitch: shift`, or `mute` |
| `loudness` | warning | Without `output.loudness`, the whole mix is far from what other videos play at (whole timeline only) | under −24 or over −10 LUFS | `set_output` `loudness: -14` |
| `loudness` | info | With `output.loudness`, the mix stays under it because reaching it would take the limiter more than 3 dB off the peaks | 0.2 LU or more under | Fine as it is; or a lower target, or turn down what peaks |
| `abrupt_audio` | warning | Sound that starts or stops at a hard cut (no fade, no transition, no audio crossfade or split, not continuing the same recording): a click or pop. Not where the video starts or ends | louder side ≥ −30 dBFS over 10 ms, and a level change of 20 dB or a one-sample jump over 0.05 and 4 × the waveform's step (within one recording: over 0.1 and 8 ×) | Between two clips, `audio.crossfade` 0.02 on the second (or on the track for every cut, see [Fades and crossfades](sound.md#fades-and-crossfades)); otherwise `fade_in`/`fade_out` 0.03 |
| `audio_cut_mid_word` | warning | A hard cut inside a word of the asset's transcript (words with estimated times are skipped) | more than 0.03 s inside the word | The `trim` it gives, to the nearer edge of the word |
| `music_over_voice` | warning | While words of a transcript are said (stretches of 1 s or more), another track that does not duck under the speaking track is nearly as loud | under 10 dB below the speech; tracks under −50 dBFS are left out | `duck` it under the voice, or lower it |
| `mono_side` | warning | A clip whose source has sound on one channel only, with `channels` as recorded and no `pan`. Not with `output.channels: "mono"` | the other channel 40 dB lower | `audio.channels` `left` or `right` |
| `unnamed_channels` | warning | A clip plays every channel of a source of more than two whose file names no layout (a field recorder's microphones), so they are all mixed together | | `audio.channels` with the microphone's number, or a pair |
| `unchosen_stream` | warning | A clip plays the main audio stream of a file that has several, without `audio.stream`: the others are not heard | | `audio.stream`; another track for another stream |
| `tail_cut` | warning | A track's `delay` or `reverb` still rings when the timeline ends after its last clip, so the tail is cut off (whole timeline, or a range that reaches its end) | less than half the tail (30 dB down) after the clip | Let the picture run on that much longer, or a shorter `decay` / lower `feedback` |
| `offbeat_cut` | info | With beat markers from `mark_beats`, a cut that just misses a beat on a track whose other cuts (at least 2) are on them | 0.04 s to a quarter of the beat spacing, at most 0.25 s | `snap` |
| `unused_asset` | info | An asset no clip plays (whole timeline only) | | `remove_asset` |
| `unused_composition` | info | A composition no clip plays (whole timeline only) | | `remove_composition` |
| `unused_style` | info | A style no text clip uses (whole timeline only) | | `remove_style` |
| `marker_past_end` | info | A marker after the end of the timeline (whole timeline only) | | `set_marker` or `remove_marker` |
| `hidden_marker` | info | Markers of a clip trimmed out of view, or of the part of a composition that is not played (whole timeline only) | | Keep them, or `remove_marker` |
| `invalid_variant` | warning | Without `--variant`: a [variant](variants.md) that cannot be made, because an operation of its `ops` fails or a size, `focus` or `overlay` is wrong; the message gives where | | What the message's hint says |
| `preset_aspect` | warning | With `--for`: the picture's aspect is not the platform's, so it is shown with bars or cropped | more than 1% off | Add a [variant](variants.md) at that aspect, render it with `--variant` |
| `preset_duration` | warning | With `--for`: longer than the platform takes | the preset's longest | `cut`, or `render --range` |
| `preset_fps` | warning | With `--for`: a frame rate above what the platform plays | 60 fps | Lower `output.fps`, or a variant's `fps` |
| `preset_size` | info | With `--for`: a picture larger than the platform keeps; it scales it down on upload | the preset's largest | A variant at that size |
| `preset_chapters` | warning | With `--for youtube`: [chapters](markers-and-notes.md#chapters) YouTube would not show, being fewer than 3 or one shorter than 10 s (whole timeline only) | 3 chapters, 10 s each | `set_marker` to move a chapter's marker or remove its `chapter` title |

## What it looks at

Rules that look at clips follow compositions down. `black` and
`low_contrast_text` look at small pictures of sampled frames (`--no-pictures`
skips them, the slowest part); the sound rules measure the mix as it is
rendered (`--no-audio` skips them). Everything else reads the project.
`--range START:END` checks a stretch.

What the pictures showed is kept in `.dukcut/check/` next to the project,
under a key that describes what each sampled frame shows (the one render
pieces use), not where it is. A later check only draws the frames whose
picture changed: after a `set` on one clip it takes a few seconds, however
long the video. Frames an edit only moves (a ripple trim, a cut) keep their
keys as long as the clips that draw them are unchanged; a clip the edit
splits or shortens is drawn again where it shows. The findings are the same
with or without what was kept: an entry that does not match its frame, or is
damaged, is measured again. It keeps the 50 000 entries used most recently
(a few megabytes), and deleting the folder is always safe. The frames to draw
are spread over every core, each taking a run of neighbouring frames.

`--variant NAME` checks a [variant](variants.md) as it renders: overlaid
tracks on its own canvas, so captions moved for a vertical cut are checked
against its edges and the controls of short-video apps. `--for PRESET`
adds the platform's limits (the `preset_*` codes) and measures the sound
with the preset's loudness target where the project sets none, as
`render --for` makes it. `dukcut presets` lists the presets.

## Picking rules and accepting findings

To pick rules, `--only upscaled,short_clip` and `--skip jump_cut`. To stop
being told about something looked at and accepted, the project says so:

```json
"check": {"ignore": ["jump_cut", "upscaled:logo", "music_over_voice:m"]}
```

An entry is a code, for every finding of it, or a code and a clip or track
id, for those about it (a clip that plays a composition covers the clips
inside). `{"op": "set_project", "fields": {"check": {"ignore": [...]}}}` sets
it. The answer counts what it left out (`ok  (2 ignored by check.ignore)`,
`"ignored"` in `--json`). An unknown code is an `invalid_value`. It changes
nothing rendered and no cached piece.

<!-- nav -->

---

[← Editing a project](editing.md) · [Contents](README.md) · [Markers and notes →](markers-and-notes.md)
