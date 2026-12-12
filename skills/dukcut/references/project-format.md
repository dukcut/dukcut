# Project format

A project is one JSON file. Times are decimal seconds, asset paths are
relative to the project file, and unknown fields are rejected.
`dukcut schema` prints the exact JSON Schema.

## Top level

| Field | Meaning |
|---|---|
| `version` | Always `1` |
| `output.width`, `output.height` | Even numbers of pixels |
| `output.fps` | A number (`30`, `29.97`) or an exact fraction (`"30000/1001"`) |
| `output.sample_rate` | Audio sample rate, default `48000` |
| `output.background` | `"#rrggbb"` or a [gradient](#gradients) shown where no clip covers the canvas, default black. Its gradient can be animated (keys in seconds from the start). `"transparent"` makes an overlay: rendered to `.mov` (ProRes 4444) or `.webm` (VP9) with alpha, PNG frames with alpha |
| `output.loudness` | Integrated loudness to bring the whole mix to, in LUFS: `-14` for online video, `-23` for broadcast. Turns the limiter on |
| `output.channels` | `stereo` (default) or `mono`: each sample is (left + right) / 2 (a centred sound keeps its level, one side only is −6 dB), before loudness (measured on the one channel) and the limiter. Every output writes one channel. No surround output |
| `output.limiter` | `{"ceiling_db": -1, "release": 0.1}` keeps every sample at or below the ceiling. Off by default; `{}` uses those values |
| `output.motion_blur` | Motion blur for every clip on a video track without its own `motion_blur`: `{}` turns it on for a whole montage. Off by default. See [Motion blur](#motion-blur) |
| `assets` | Media files by id: `{"talk": {"path": "media/talk.mp4"}}`; a path with `%04d` is an image sequence, with `fps` (see [Images](#images)). `"transcript": "media/talk.mp4.transcript.json"` names what `dukcut transcribe` wrote for it (relative to the project); `dukcut words` and `dukcut subtitles` read it, and it changes nothing rendered. `"url": "https://…"` in place of `path` names where the file comes from: `dukcut fetch` downloads it and writes `path` (until then `asset_not_fetched`); `"sha256"` pins it; `"fingerprint"` (`size`, `ends`, `duration_ms`, `streams`; written by `fetch` and `relink --remember`) is how `dukcut relink` recognizes it after a move |
| `compositions` | Reusable blocks of clips by id, each with `tracks` and optional `params` (see [Compositions](#compositions)) |
| `styles` | Looks for text clips by id, used with `text.style` (see [Styles](#styles)) |
| `fonts` | Font folders and files, relative to the project file, searched for fonts named by family after the `fonts` folder beside the project and before the installed ones: `["../../media/fonts"]` |
| `tracks` | Bottom to top. Each has `id`, `kind` (`video` or `audio`) and `clips`, and may have a `note` and a `language` (of its captions, e.g. `es`; changes nothing rendered) |
| `markers` | Named moments and stretches of the timeline, with notes (see [Markers and notes](#markers-and-notes)) |
| `note` | Free text about the project, for whoever works on it next |
| `check` | `{"ignore": ["jump_cut", "upscaled:logo"]}`: findings of `dukcut check` that were accepted, by code or `code:clip-or-track-id`. Changes nothing rendered |
| `variants` | The project at other sizes, by name, rendered with `--variant NAME` (see [Variants](#variants)) |
| `metadata` | Tags of the rendered file: `{"title": "…", "artist": "…", "comment": "…", "date": "2026", "copyright": "…"}`, each optional. Only what is set is written; it changes no picture, sound or cached piece |

### Variants

```json
"variants": {
  "vertical": {"width": 1080, "height": 1920, "focus": [0.4, 0.5], "overlay": ["subs"],
    "ops": [{"op": "remove_track", "id": "lower_third"},
            {"op": "set", "track": "subs", "fields": {"position": [0, 0.55], "text.size": 0.035}}]},
  "square": {"width": 1080, "height": 1080, "fit": "contain", "background": "#101010"}
}
```

A variant is the whole project drawn into another canvas, without a second
project file. In order: its `ops` (any edit operations) change a copy of
the project in memory (a failing one is an error at
`/variants/NAME/ops/N`); the copy is resolved at the project's size; its
picture is fitted into `width` × `height` with `fit` `cover` (default,
crops; `focus` `[x, y]` fractions of the picture, default `[0.5, 0.5]`,
says what stays in view; keyframes in timeline seconds move it, which the
`reframe` edit writes) or `contain` (all of it, `background` around it,
the project's by default); the tracks in `overlay` are left out of that
picture and drawn over it on the variant's canvas, so their `position` and
text `size` are fractions of the variant's canvas. Use `overlay` for
captions on a vertical cut so they are not cropped. `fps` sets another
frame rate. The sound is the project's. Variants are added by editing the
project file; `{"op":"reframe","variant":"vertical"}` writes the focus keys
that follow the subject.

A `video` track's clips show their picture and play their own sound. An
`audio` track's clips only contribute sound; put music and voice-over there.
Clips on one track cannot overlap; use another track to layer.

## Mixing

The sound of all tracks is added together. Three settings shape the result,
in this order:

1. `duck` on a track lowers it while other tracks play:

   ```json
   {"id": "music", "kind": "audio", "duck": {"under": ["voice"], "amount_db": -12}, "clips": [...]}
   ```

   | Field | Meaning |
   |---|---|
   | `duck.under` | Ids of the tracks whose sound lowers this one. Required |
   | `duck.amount_db` | How much lower, default `-12`. Negative |
   | `duck.threshold_db` | Level (RMS, dBFS) above which those tracks count as playing, default `-40` |
   | `duck.attack` | Seconds to go down, default `0.1`. It starts early, so it is fully down when they begin |
   | `duck.hold` | Seconds it stays down after they stop, default `0.25`, so pauses between words do not let it up |
   | `duck.release` | Seconds to come back up after the hold, default `0.5` |

   It follows the actual sound of those tracks, not where their clips sit:
   silence inside a voice clip lets the music back up.

2. `output.loudness` measures the whole mix (ITU-R BS.1770 / EBU R128) and
   applies one gain so it reaches the target. Quiet and loud parts keep their
   difference.

3. `output.limiter` lowers peaks that would pass its ceiling, a few
   milliseconds ahead of them. `loudness` always comes with it, using the
   defaults when `limiter` is not set.

`dukcut check` reports the loudness and peak of the mix as it will be rendered.

### Sound effects (`audio`)

A clip's `audio` processes its own sound (a composition clip's: the whole
composition's sound); a track's `audio` processes the sum of its clips,
before ducking. Tracks inside compositions can have one too. Every part is
off when omitted.

```json
"audio": {"denoise": {}, "channels": "left", "highpass": 80, "eq": [{"kind": "peak", "freq": 3000, "gain_db": 2}],
          "gate": {"threshold_db": -45}, "compressor": {}, "pan": -0.2}
```

Order, per clip: source (its `stream` and picked channels, made stereo) at its `speed` → `denoise` → `channels` →
`highpass` → `lowpass` → `eq` → `gate` → `compressor` → `gain_db`, fades,
`crossfade` / `split` or transition crossfade → `pan`. Per track: sum of its clips → `highpass` →
`lowpass` → `eq` → `gate` → `compressor` → `delay` → `reverb` → `duck`.
Then the mix → summed to mono (`output.channels: "mono"`) → `output.loudness` → limiter.

| Field | Meaning |
|---|---|
| `channels` | Clips only. `stereo` (default), `left` / `right` (that channel on both sides), `mono` (their average), `swap`. Or channels of the source, as they are: a number from 1 or a name (`front_left`, `front_right`, `center`, `lfe`, `surround_left`/`surround_right` = side channels if any, else back; `back_left`, `back_right`) plays it on both sides; a list of two plays them as left and right. Unknown for the source: `unknown_channel`. By default a mono source plays 3 dB down on each side; 5.1/7.1 is mixed down per BS.775 (L = FL + 0.707 FC + 0.707 SL/BL, LFE out, not scaled down: use a limiter); more than two channels with no layout named (recorder mics) are mixed as the usual layout for that count, and `check` says `unnamed_channels` |
| `stream` | Clips that play an asset only. Which audio stream of the file, from 1 (`probe` lists them); the main one when omitted, and `check` says `unchosen_stream` when the file has others. Unknown: `unknown_stream` |
| `pan` | Clips only. `-1` (left only) to `1` (right only), default `0`: the far side is lowered, 3 dB at ±0.5, silent at ±1. Can be animated |
| `highpass` / `lowpass` | Cutoff in Hz, 12 dB/octave, −3 dB at the cutoff. Below half of `output.sample_rate` |
| `eq` | Bands `{"kind": "peak" \| "low_shelf" \| "high_shelf", "freq", "gain_db" (−24..24), "q" (0.05..20, default 0.707)}` |
| `gate` | `threshold_db` (−50), `range_db` (−40, how much it lowers when closed), `attack` (0.002), `hold` (0.1), `release` (0.15). Quiets pauses; does not remove noise under speech |
| `compressor` | `threshold_db` (−20), `ratio` (3, 1..20), `attack` (0.01), `release` (0.15), `makeup_db` (0), `knee_db` (6). Stereo-linked. `{}` suits speech |
| `denoise` | Clips that play an asset only. `amount` (0.5, 0..1: noise down by up to `amount` × 40 dB; above 0.7 speech turns thin), `profile` (`[start, end]` source seconds of noise alone; default: the quietest tenth of the source). Spectral (Wiener gains, decision-directed SNR) for steady noise: hiss, fan, hum. The noise is measured once per source and kept in `.dukcut/analysis`; the sound stays where it was to the sample. `{}` suits a voice |
| `delay` | Tracks only. `time` (0.25 s, 0.01..5), `feedback` (0.35, 0..0.95: each echo next to the last), `mix` (0.3: dry at `1 - mix`, first echo at `mix`), `ping_pong` (false: echoes alternate left and right) |
| `reverb` | Tracks only. `mix` (0.15: dry at `1 - mix`), `decay` (0.6 s to fall 60 dB, 0.1..10: 0.3 small room, 1 hall, 3 cathedral), `damping` (0.5, 0 bright..1 dark), `pre_delay` (0.01 s, 0..0.5). Stereo, deterministic. `{}` is a subtle room |
| `crossfade` | Clip: seconds the sound crosses over from the clip before it (which must end where it starts), centred on where the sound cuts; the picture still cuts hard. Track: the same at every hard cut between its clips (no transition, fade or own crossfade there), shortened to the spare source. 0..10 |
| `split` | Clips only. Seconds the sound leads its picture at that cut (J-cut; the clip before stops as early); negative: the clip before goes on under this picture (L-cut). −30..30 |
| `curve` | Clips only. Shape of the sound's fades and of the crossfade into it: `linear`, `equal_power` (`sin`), `s_curve`, `exp` (even in dB: natural music fade out), `log`. Default: linear fades; crossfades linear within one recording, equal power otherwise |

`crossfade` and `split` need both clips at speed 1, no fade at that cut,
and spare source: the incoming clip `split` + half the crossfade before its
`in`, the outgoing one half the crossfade − `split` after its end (the
error gives the `trim`). They never change the picture or its cached
pieces. With a transition too, the transition makes the picture and these
the sound.

Ignored on clips without sound (text, shapes, adjustment clips, freeze
frames, muted clips), like `gain_db`. With any of these but `channels`, `pan`,
`crossfade`, `split` and `curve`, `render --range` mixes from the start of the timeline so the range
sounds exactly like the full render.

A delay's echoes and a reverb's tail ring on past the end of a clip, over
gaps and under the next clip, but stop where the timeline ends (after its
last clip): `check` reports `tail_cut`; let the picture run on longer.
Inside a composition they stop where the clip playing it ends. To echo one
word, put its clip on a track of its own with the `delay`.

## Clip

| Field | Meaning |
|---|---|
| `id` | Unique among all clips of the project, those inside compositions included |
| `asset` / `text` / `shape` / `scene` / `visualizer` / `composition` / `adjustment` | What it shows (a `visualizer` draws the sound, see [Sound visualizers](#sound-visualizers)), or `"adjustment": {}` for a clip that changes what is beneath it (see [Adjustment clips](#adjustment-clips)). Exactly one of the seven |
| `params` | Values for the params of the composition it plays. Compositions only |
| `start` | Where the clip begins on the timeline |
| `in` | Offset into the asset or composition where playback begins, default `0`. A clip played backwards ends on it |
| `duration` | How long the clip plays, on the timeline |
| `speed` | `2` plays the asset twice as fast, `0.5` at half speed (`0.1` to `10`); `0` freezes the frame at `in`, silently; `-1` plays it backwards (`-10` to `-0.1`). Default `1`. Assets only. Can be animated (a speed ramp, keys all from `0.1` to `10` or all from `-10` to `-0.1`) |
| `pitch` | How the sound follows `speed`: `keep` (default) keeps its pitch, `shift` lets it rise and fall like a tape |
| `frames` | How pictures are made where source and output frames do not line up (slow or fast motion, ramps, a source of another frame rate): `nearest` (default) repeats or skips source frames, `blend` mixes them, `flow` draws the moments between them by following the motion. Assets only. See [Speed](#speed) |
| `crop` | Part of the asset's picture to show: `[x, y, width, height]` as fractions of it. Assets and compositions only. Can be animated |
| `fit` | How a picture is sized onto the canvas: `contain` (default), `cover`, `stretch` |
| `mask` | Shows only the part of the clip inside a shape (see [Masks](#masks)) |
| `radius` | Rounds the picture's corners, as a fraction of the canvas height at scale `1`. Assets only; a large value makes a square picture a circle. Can be animated |
| `scale` | Size multiplier applied after `fit`, default `1`. A single number scales uniformly, or `[x, y]` scales each axis independently; negative values mirror that axis (`[-1, 1]` flips horizontally). Can be animated |
| `position` | Center offset from the canvas center. Can be animated |
| `anchor` | Pivot for `scale` and `rotation`, relative to the picture's center: `[-1, -1]` top-left, `[0, 0]` center (default), `[1, 1]` bottom-right. Can be animated |
| `opacity` | `0` to `1`, default `1`. Can be animated |
| `plane` | Perspective for a picture or composition. Animate `depth` (positive away), `tilt` (pitch and yaw in degrees) and `camera` fields `position` (x right, y down), `depth` (positive forward), `tilt` and `fov` (vertical degrees, 1–179, default 53.13). Distances are in canvas heights. Camera starts one height back. Fixed `camera.near` is positive, default 0.01. Track order controls overlap. Omit on screen overlays |
| `rotation` | Turns the picture about its `anchor` (center by default), in degrees clockwise (`-8` tilts it left), default `0`. Can be animated |
| `shake` | Jitters the picture like a shaken camera, about where `position`, `rotation` and `scale` put it; on an adjustment clip, everything beneath it. `{}` is a typical shake. See [Shake](#shake) |
| `motion_blur` | Streaks what moves during each frame, as a camera's shutter would: what the clip moves (on an adjustment clip, everything beneath it) and what moves in a video's footage. `{}` for both at a half-frame shutter; replaces `output.motion_blur`, `{"shutter": 0}` turns it off. See [Motion blur](#motion-blur) |
| `shadow` | A soft shadow under the clip. See [Shadows](#shadows) |
| `grade` | Color correction: brightness, contrast, gamma, saturation, hue, white balance, curves, `.cube` LUT. See [Color and effects](#color-and-effects) |
| `effects` | Lens, RGB split, sharpen, glow, vignette, and blurs (out of focus, directional, zoom, spin). See [Color and effects](#color-and-effects) |
| `chroma_key` | Removes a color, such as a green screen. Assets and compositions only. See [Chroma key](#chroma-key) |
| `luma_key` | Removes what is dark (or bright): smoke or sparks shot on black, a white background. Assets and compositions only. See [Luma key](#luma-key) |
| `matte` | Shows the picture only where another video track draws, which is then not drawn itself: `{"track": "title"}`. See [Track mattes](#track-mattes) |
| `blend` | How the picture combines with what is beneath it: `normal` (default), `multiply`, `screen`, `overlay`, `soft_light`, `darken`, `lighten`, `add`, `difference`. See [Blend modes](#blend-modes) |
| `fade_in`, `fade_out` | Seconds over which picture and sound fade at the clip's edges |
| `transition` | How it takes over from the clip that ends where it starts on the same track. See [Transitions](#transitions) |
| `gain_db` | Volume change in decibels, default `0`. Can be animated |
| `mute` | `true` silences the clip's own sound |
| `loop` | `true` plays the asset over and over for the clip's whole `duration` (past its end it starts again from its beginning; `in` is where the first pass starts), so a short GIF or clip fills any length. Moving pictures only; a looping clip is silent, never reads past its source and is never stream-copied |
| `audio` | Denoise, channels, pan, filters, EQ, gate, compressor of its sound. See [Sound effects](#sound-effects-audio) |
| `note` | Free text about the clip. Changes nothing rendered |
| `markers` | Markers on moments of its source, in seconds of its asset or composition (like `in`). See [Markers and notes](#markers-and-notes) |

Clip edges snap to the nearest output frame. `in + duration × |speed|` cannot
run past the end of the asset.

### Speed

`duration` is always the length on the timeline: at `"speed": 2` a 3 s clip
plays 6 s of the asset. Output frame `n` of the clip shows the source frame
at `in + n / fps × speed`; slow motion repeats frames. `"frames": "blend"`
mixes them instead: a moment between two source frames shows both, weighted
by how close each is (at `0.25`: 100/0, 75/25, 50/50, 25/75), and a frame
that spans several source frames (faster than `1`, or 60 fps footage on a
30 fps timeline) is their average, of at most 8. A moment on a source frame
shows it untouched, so at speed `1` on a source of the output's rate nothing
changes. 24 fps footage on a 30 fps timeline is converted the same way. It
is a cross-fade: moving things look doubled between frames rather than
moved. `"frames": "flow"` instead finds the motion between the two source
frames (block matching, both ways) and draws the moment in between, so a
moving thing shows once, part of the way along; everything else is as with
`blend` (frames on source frames untouched, fast motion averaged, a source
with transparency or two unrelated frames cross-faded). It is the one for
slowing action to `0.5`-`0.1`; it costs about 200 ms per pair of 1080p
source frames on one core, and fails on very large motion, small fast
things, repeating patterns, motion blur, smoke and water (smears or fades
there: use `blend` for that clip). `"speed": 0` holds the frame at `in` (a freeze frame) and is
silent. Sound with `pitch` `keep` is time-stretched: fine between `0.5` and
`2`, choppy beyond (`check` reports `stretched_audio`); use `shift` or `mute`
there. `trim`, `split` and `cut` work in timeline seconds and move `in` by the
source those seconds play.

A negative `speed` plays the asset backwards: the same stretch as at the
positive speed, `in` to `in + duration × |speed|`, from its end down to
`in`. Flipping the sign reverses a clip without touching `in`; at `-1` its
frames are those at `1` in reverse order, and its sound is the samples in
reverse order. Since the clip ends on `in`, trimming its `head` keeps `in`
and trimming its `tail` moves `in` up; of a `split`, the second half keeps
`in`. In a transition it plays on into the source above its stretch before
its start and below `in` after its end. Its words are not heard (`words`
lists it as `unheard`, `reversed`). Never copied from the source; renders a
few times slower than forwards.

```json
{"id": "rewind", "asset": "interview", "start": 7, "in": 20, "duration": 3, "speed": -2}
```

plays 26 s down to 20 s of the asset.

Keyframes on `speed` make a ramp, here up to 4× and back:

```json
{"id": "punch", "asset": "interview", "start": 7, "in": 26, "duration": 3,
 "speed": [{"t": 0, "v": 1, "ease": "in_out"}, {"t": 1, "v": 4, "ease": "hold"}, {"t": 2, "v": 4, "ease": "in_out"}, {"t": 3, "v": 1}]}
```

The clip then plays as much of the asset as its speeds add up to (the area
under the curve: 9 s here), which cannot run past the asset's end;
`describe --clip ID` shows the source range, `describe --at T` the speed at
one moment. Every key must be between `0.1` and `10`, or every one between
`-10` and `-0.1` (a ramp backwards): a ramp cannot change direction, so
slowing to a stop and rewinding is two clips. A ramp's eases must not
overshoot (no `back`, `elastic`, spring with bounce, or bezier with y
outside 0..1). To end a ramp on a
still picture, follow the clip with one at speed `0`. The sound follows the
ramp with either `pitch`. Edits keep a ramp in place on the timeline.

### Position

`[0, 0]` is the center of the canvas. `[1, 1]` puts the clip's center on the
bottom-right corner, `[-1, -1]` on the top-left. So `[0, 0.8]` is centered
near the bottom, and `[0.75, -0.75]` is toward the top-right.

A picture scaled to `0.25` and placed at `[0.7, 0.7]` is a small window in
the bottom-right corner.

## Images

An asset can be an image (PNG, JPEG, …). It shows for as long as the clip
lasts; `in` does not apply. Transparency is kept, so a PNG logo can sit over
footage.

An `.svg` file is an image too, with everything it holds: strokes,
gradients, groups, text (in fonts this machine has). It is drawn once, at
the size that covers the canvas, and kept under `.dukcut/svg` next to the
project, so it stays sharp at any `fit` up to scale `1`; a larger `scale`
enlarges that picture. Its size is the `width` and `height` of the SVG (or
its `viewBox`).

An animated GIF, PNG (APNG) or WebP is a video source: as long as its
frames add up to, each shown for its own delay, transparency kept. One
frame is a still. Add `"loop": true` to repeat it for the clip's length.
An animated WebP dukcut cannot decode is `animation_undecodable`.

A numbered image sequence is an asset whose file name holds `%04d` (or
`%d`): `{"path": "ae/title_%04d.png", "fps": 24}` plays `title_0001.png`,
`title_0002.png`, ... from the lowest number present, at `fps` (the
project's when omitted), as many frames as there are files, transparency
kept. A missing file in the middle is `sequence_gap` (named in the
message); a frame of another size or unreadable is `sequence_unreadable`.
Replacing a file renders again. `fps` on a single file is `invalid_value`.

## Text

```json
{"id": "title", "start": 1, "duration": 3, "position": [0, -0.1], "fade_in": 0.5,
 "text": {"content": "Hello", "size": 0.12, "color": "#ffe066"}}
```

| Field | Meaning |
|---|---|
| `text.content` | The words. `\n` breaks a line; long lines wrap. May be left out when `words` is given |
| `text.size` | Letter height as a fraction of the canvas height, default `0.06` |
| `text.color` | `"#rrggbb"`, default white. Can be animated |
| `text.font` | A font by name, `"Inter Bold"`, `"Inter 600 Italic"`, `"DejaVu Sans Mono"`, `"Inter-Bold"` (family first, longest that exists, then weight, `Italic`, width), looked for in the project's `fonts` folder, then its `fonts` list, then the installed fonts; or a `.ttf`/`.otf` file relative to the project (a value with an extension or a `/` is a file). A system sans-serif font when omitted. A missing name draws the default font (`check`: `font_not_found`), a missing weight the nearest (`font_substituted`); a variable font draws its default instance. Characters it lacks, and emoji (in color), come from other installed fonts (`check`: `font_fallback`) |
| `text.align` | `left`, `center` (default) or `right`: how lines line up with each other |
| `text.max_width` | Widest a line may be, as a fraction of the canvas width, default `0.9` |
| `text.background` | Color of a box behind the text, for legibility over footage |
| `text.background_opacity` | How opaque that box is, default `0.6` |
| `text.outline` | Width of a contour around the letters, as a fraction of `size`: `0.1` is a thick, TikTok-style one |
| `text.outline_color` | Color of the contour, default black |
| `text.highlight` | A part of `content` drawn in `text.highlight_color` (default `#ffd400`). Must match exactly |
| `text.line_height` | Distance between lines as a multiple of `size`, like CSS `line-height`. Display fonts often need `1` |
| `text.letter_spacing` | Extra space between letters as a fraction of `size` (`0.05` = 5%; negative tightens; `-0.5` to `1`). Between clusters only, not after a line's last letter, not between joined Arabic letters; ligatures off while set. Default `0` |
| `text.shadow` | A shadow under the letters and outline (not the box): `true` = soft drop shadow, `false` = none (over a style's), or `{"color", "opacity" (0.6), "offset" ([0.05, 0.05]), "blur" (0.1)}`, lengths as fractions of `size`; offset `[0, 0]` is a glow. Unlike `clip.shadow`, it can be in a style and `check` ignores it for edges |
| `text.digits` | `tabular` (every digit as wide: counters do not jitter) or `proportional`. Default tabular with a `number`, proportional otherwise |
| `text.words` | Parts of the text with their own style, and for captions when each is said (below) |
| `text.karaoke` | How timed `words` look as they are said (below) |
| `text.style` | Id of one of the project's `styles`: its fields apply where the text leaves them out (below) |
| `text.number` | A number, fixed or animated, written where `content` says `{#}` (below) |
| `text.animate.cursor` | Draw a caret in the text color during a forward typewriter entrance, e.g. `{"in":"typewriter","cursor":true}` inside `animate` |
| `text.animate` | Letters, words or lines that come in (`in`) and go out (`out`) one after another (below) |

The whole block of text is centered on `position`, whatever `align` is. Text
clips go on a `video` track. `dukcut check` reports text that is cut off or
closer than 2.5% to an edge.

### Styles

Define a look once and use it on any text clip, those in compositions too:

```json
"styles": {"caption": {"font": "fonts/Anton.ttf", "size": 0.07, "outline": 0.14,
                       "karaoke": {"entrance": "pop", "active_color": "#ffd400"}},
           "title": {"font": "fonts/Inter-Black.ttf", "size": 0.12, "color": "#ffe066"}}
```
```json
"text": {"style": "title", "content": "Hello", "color": "#ffffff"}
```

- A style holds `size`, `color`, `font`, `align`, `max_width`,
  `background`, `background_opacity`, `outline`, `outline_color`,
  `highlight_color`, `line_height`, `letter_spacing`, `shadow`, `digits` and `karaoke`; not `content`, `words` or
  `highlight`. Unknown fields are refused.
- A field the clip's `text` sets wins, even at its default (`"outline": 0`
  turns the style's off); left out or `null` takes the style's.
- `karaoke` is taken whole: a clip's own replaces the style's, nothing is
  merged. A style's `karaoke` applies only to clips whose words have times.
- An animated `color` in a style uses each clip's own seconds. Font paths
  are relative to the project file.
- `add_style`, `set_style` (dotted names, `null` removes) and
  `remove_style` (refused while a clip uses it) edit them; changing a style
  changes, and re-renders, only the clips that use it. A styled clip renders
  and caches exactly like the same clip with the fields written out.
- `unknown_style` at the clip's `text/style`; a wrong value in a style is
  reported at `/styles/<id>/<field>`. `dukcut check` notes `unused_style`.

### Words with their own style

```json
"text": {"content": "This is BIG news", "words": [{"text": "BIG", "color": "#ff3b30", "size": 1.4, "background": "#000000"}]}
```

| Field | Meaning |
|---|---|
| `word.text` | The part as written in `content`; each word is found after the one before it, matched exactly (`words_mismatch` otherwise) |
| `word.color` | Its letters' color |
| `word.size` | Letter height as a multiple of the text's `size`, `0.25`–`4` |
| `word.background` | Color of a rounded box behind just this part |
| `word.font` | Its own font, named like `text.font` (`"Inter Black"`, `"DejaVu Serif Italic"`, or a file); the text's when omitted |
| `word.start`, `word.end` | Seconds from the clip's start when it is said: on every word or none |

- Without `content` the text is the words joined by spaces; a word ending
  in `\n` ends its line. Write `content` when the words are not separated
  by spaces (Chinese, Japanese) or need other punctuation between them.
- `highlight` and `words` cannot be combined (`highlight_with_words`).
- The text is laid out once, as one paragraph: a larger word or a box
  never moves the others. Each part is shaped in its own font (no ligature
  across a part's edge); lines wrap and align over the whole text, parts
  share the baseline, a line is as tall as its tallest part (`line_height`
  multiplies that). Outline, shadow, box, `letter_spacing` and tabular
  digits are the text's, across every part.
- To style the second of two equal parts, list the first too, with
  nothing set. Weight and italic come with the font name, not flags. A
  part's font is not in a style; restyle it with `set`
  `"text.words.N.font"` (N counted from 0).
- `check` reports a word's font (`font_not_found`, `font_substituted`,
  `font_fallback`, `missing_glyph`: `text t word 1 "50%": ...`; a name no
  font has draws with the text's font), and a word with `size` under 1 by
  its own size (`text_too_small`).

### Numbers that count (`number`)

```json
"text": {"content": "{#} users", "number": {"value": [{"t": 0, "v": 0, "ease": "out"}, {"t": 1.5, "v": 12500}], "separator": ","}}
```

- `value`: fixed or keyframes (seconds in a time form). `decimals` (0-6,
  all written), `separator` (`","`, `"."`, `" "`; none by default),
  `decimal_mark` (`"."`), `pad` (fewest whole digits, zeros in front),
  `sign` (`auto`, `always`), `form` (`plain`, `compact` for `1.2K`/`3.4M`,
  `mm:ss`, `h:mm:ss`), `round` (`nearest`, `down`, `up`).
- Only `{#}` is replaced (other braces are literal; no clash with
  `{{template}}` or `${param}`). Without `content` the number is alone.
  Content without `{#}` is refused. A word without times may hold the
  whole `{#}` to style the number alone (`{"text": "{#}%", "font": "Inter
  Black"}`); `number` with timed words (a caption) is `number_with_words`.
- Between keys whose ease does not overshoot, rounding never shows past
  them: a count to 100 ends on exactly `100`.
- `align` `left`/`right` grows the text from that edge (no jitter); centered
  it grows both ways. `check` measures the widest value.

### Text that comes in by letter, word or line (`animate`)

```json
"text": {"content": "Stop scrolling", "animate": {"in": "pop", "out": "fade"}}
"text": {"content": "Jane Doe\nDirector", "animate": {"in": {"preset": "rise", "by": "line", "duration": 0.6}}}
```

- `in` (from the clip's start) and `out` (ending on its last frame): a
  preset or an object. Presets: `typewriter` = `{"by": "letter",
  "duration": 1, "stagger": 1, "ease": "linear", "opacity": 0}`; `fade` =
  `{"by": "word", "duration": 0.8, "stagger": 0.5, "ease": "out_cubic",
  "opacity": 0}`; `rise` = `fade` + `"offset": [0, 0.5]`; `pop` = `fade` +
  `"duration": 0.6, "ease": "out_back", "scale": 0`. An object's fields
  left out are its `preset`'s (`fade` without one).
- `by`: `letter` (a letter with its accents, an emoji, a ligature; a
  joined Arabic word stays whole), `word`, `line`. `duration`: seconds for
  the whole entrance, not per unit. `stagger` 0-1: share of it spent
  starting units in turn (0 together, 1 each at once = typewriter).
  `order`: `forward` (reading order; RTL starts right), `backward`,
  `center`, `random` (+ `seed`); default `forward` in, `backward` out, so
  `out` written like `in` is the entrance reversed. `ease`: any ease.
  From-values: `opacity` (0-1), `offset` `[x, y]` in multiples of `size`
  (-4 to 4), `scale` (0-4), `rotation` (degrees).
- Laid out once: units move from their final places with their outline
  and shadow; the box is there from the start. Once all are in place the
  frame (and its cache) is the same text without `animate`. The clip's
  own keyframes apply on top. No cursor.
- Refused: with `words` (`animate_with_words`), with `number`
  (`animate_with_number`), in + out longer than the clip
  (`animate_too_long`). `{}` turns off a style's. `check`'s
  `text_too_brief` counts reading time while all of it is in place.

### Captions word by word (`karaoke`)

```json
{"id": "cap3", "start": 4.2, "duration": 1.6, "position": [0, 0.55],
 "text": {"size": 0.06, "outline": 0.12,
          "words": [{"text": "this", "start": 0, "end": 0.32}, {"text": "changes", "start": 0.32, "end": 0.8},
                    {"text": "everything", "start": 0.8, "end": 1.6}],
          "karaoke": {"active_color": "#ffffff", "active_background": "#7c3aed", "active_scale": 1.1}}}
```

| Field | Meaning |
|---|---|
| `karaoke.active_color` | Letters of the word being said (also over a word's own `color`), default `#ffd400` |
| `karaoke.active_background` | A rounded box (pill) behind the word being said |
| `karaoke.active_scale` | Size of the word being said, `0.5`–`2`, default `1` |
| `karaoke.spoken_color` | Words already said; the text's `color` when omitted |
| `karaoke.unspoken_color` | Words still to come; the text's `color` when omitted |
| `karaoke.unspoken_opacity` | Words still to come, `0`–`1`, default `1`; `0` builds the line up word by word |
| `karaoke.entrance` | `none` (default), `pop` or `fade`: how a word comes in when it starts; such words are hidden until then |
| `karaoke.entrance_duration` | Seconds, default `0.15` |

- `{}` is a ready karaoke: the word being said in yellow. `{"entrance":
  "pop", "active_scale": 1.1}` pops words in one by one; `{"active_color":
  "#ffffff", "active_background": "#7c3aed"}` is the pill.
- A word is being said from `start` to `end`, rounded to frames; in a pause
  none is. Words do not overlap and come in text order
  (`words_out_of_order`); one may end after the clip, but not lie wholly
  outside it (`word_outside_clip`). `karaoke` needs times
  (`missing_word_times`); times without `karaoke` show nothing.
- `trim`/`split` shift word times like keyframes; each part keeps the words
  whose middle it has. A split leaving a half without words is refused; a
  `cut` removes captions it leaves without words.
- `dukcut subtitles --words` writes these from a transcript; `--use STYLE`
  makes them use a style instead of carrying the look.
- In a composition, `${name}` works in `word.text`; the times stay the
  composition's.

## Shapes

```json
{"id": "band", "start": 1, "duration": 3, "position": [0, 0.7], "opacity": 0.85,
 "shape": {"size": [0.5, 0.16], "color": "#101418", "radius": 0.03}}
```

| Field | Meaning |
|---|---|
| `shape.kind` | `rect` (default), `ellipse`, `polygon`, `star`, `line`, `arrow` or `path` |
| `shape.size` | Width and height as fractions of the canvas width and height. Required for `rect`, `ellipse`, `polygon`, `star` and `path`; not allowed on a `line` or an `arrow`. Can be animated |
| `shape.color` | `"#rrggbb"`, default white. Can be animated |
| `shape.fill_opacity` | Opacity of the interior fill, `0` (clear, outline only) to `1` (default). Can be animated |
| `shape.gradient` | A [gradient](#gradients) fill instead of `color`; both is `color_and_gradient` |
| `shape.radius` | Corner rounding of a rectangle, a polygon or a star, as a fraction of the canvas height. Can be animated |
| `shape.outline` | Width of a border, as a fraction of the canvas height. Can be animated |
| `shape.outline_color` | Color of the border, default black |
| `shape.points` | The points a `line` or an `arrow` goes through, two or more, in the coordinates of `position`: `[-1, -1]` is the top-left corner of the canvas, `[1, 1]` the bottom-right one |
| `shape.width` | Thickness of a `line` or an `arrow`, as a fraction of the canvas height, default `0.01`. Can be animated |
| `shape.trim_start`, `shape.trim_end` | Where along a `line`, `arrow`, or closed shape's `outline` the stroke starts (`0`, default) and ends (`1`, default). Can be animated for progressive stroke reveals and progress rings |
| `shape.marker_radius` | Dot at the visible end of a `line`, in canvas heights, 0 to 0.25. Uses the stroke's color and follows its trim |
| `shape.morph_to`, `shape.morph` | Target SVG path and animated fraction from 0 (original) to 1 (target). Match commands, contours and arc subdivisions. Both use the original view box |
| `shape.trim_offset` | Shifts the trimmed stroke window along the path (wraps around closed outlines). Default `0`. Can be animated |
| `shape.path` | What a `path` draws: SVG path data, the `d` of a `<path>` |
| `shape.view` | The part of the path's own coordinates that `size` holds, `[x, y, width, height]`, like an SVG `viewBox`. The box around the path when omitted |
| `shape.fill_rule` | `nonzero` (default) or `evenodd`, as in SVG |
| `shape.sides` | Sides of a `polygon` (default `6`) or points of a `star` (default `5`), `3` to `100` |
| `shape.inner` | A `star`'s inner corners' distance from its middle as a fraction of its points', above `0` and below `1`, default `0.4` (smaller is spikier) |

A shape is one color or a gradient, centered on `position`. `[1, 1]` covers the
canvas. For a circle, the two sizes must account for the canvas shape: on a
16:9 canvas `[0.1, 0.1778]` is round. The border is drawn inside the edge,
so `size` stays the outer size; it follows `radius` and ellipses.

```json
{"id": "pointer", "start": 2, "duration": 3,
 "shape": {"kind": "arrow", "points": [[-0.5, 0.4], [0.2, -0.1]], "width": 0.012, "color": "#ffd400"}}
{"id": "star", "start": 2, "duration": 3, "position": [0.7, -0.6],
 "shape": {"kind": "path", "size": [0.2, 0.2], "color": "#ffd400",
           "path": "M12 2l3.1 6.3 6.9 1-5 4.9 1.2 6.8L12 17.8 5.8 21l1.2-6.8-5-4.9 6.9-1z"}}
```

- A `line` is a stroke through its `points`, with round ends and corners; an
`arrow` is a line with a head at its last point. They are placed by their
points rather than by `size`: `position` moves them from there, and `scale`
and `rotation` work about their middle.
- A `path` fills SVG path data (every
command, curves and arcs included), so the `d` of an icon or a logo can be
pasted in. It keeps its proportions and is as large as fits in `size`. To
build a drawing from several paths of one SVG, give each its own clip with
the same `size`, `position` and `view` (the SVG's `viewBox`), so they line
up. `outline` works on all of them. Only fills are drawn: for strokes or a
whole drawing, use the `.svg` file as an asset.
- A `polygon` is regular with a corner at the top (`"sides": 3` is a
triangle pointing up, `6` a hexagon); a `star` has `sides` points, one at
the top. Both keep their proportions and are as large as fits in `size`,
centered in it, so `[0.2, 0.2]` on a 16:9 canvas is limited by its height.
`radius` rounds every corner; outline, gradient, mask, shadow, rotation
work as on any shape. No need to write their SVG path by hand.

```json
{"id": "badge", "start": 0, "duration": 3, "position": [0.6, 0],
 "shape": {"kind": "star", "size": [0.25, 0.4], "inner": 0.45, "outline": 0.006,
           "outline_color": "#ffffff", "gradient": {"stops": ["#ffe066", "#ff8a00"]}}}
{"id": "hex", "start": 0, "duration": 3, "position": [-0.6, 0],
 "shape": {"kind": "polygon", "sides": 6, "size": [0.25, 0.4], "radius": 0.01, "color": "#7c3aed"}}
```

### Gradients

```json
"gradient": {"stops": ["#ff512f", "#dd2476"]}
"gradient": {"angle": 90, "stops": ["#ff512f", {"at": 0.3, "color": "#f09819"}, "#dd2476"]}
"gradient": {"kind": "radial", "center": [0.5, 0.4], "radius": 0.7, "stops": ["#ffffff", "#1e1e2e"]}
"gradient": {"stops": [{"color": "#000000", "opacity": 0}, {"color": "#000000", "opacity": 0.8}]}
```

| Field | Meaning |
|---|---|
| `kind` | `linear` (default) or `radial` |
| `stops` | Two or more, from the start to the end: `"#rrggbb"` or `{"at": 0.3, "color": "#rrggbb", "opacity": 0.5}`. Without `at`, stops are spread evenly between their neighbours (first `0`, last `1`), as in CSS; two at one `at` make a hard edge |
| `stop.at`, `stop.color`, `stop.opacity` | `opacity` `0` (clear) to `1` (default). All three can be animated |
| `angle` | `linear` only. Degrees as in CSS `linear-gradient`: the way it goes, clockwise from up. `180` (default) top to bottom, `90` left to right, `0` bottom to top, `135` top-left to bottom-right. Can be animated |
| `center` | `radial` only. `[x, y]` as fractions of the box, default `[0.5, 0.5]`. Can be animated |
| `radius` | `radial` only. Where the last stop is reached, as a fraction of the box (`0.5` reaches the middle of the sides from the middle); the farthest corner by default. An ellipse in a box that is not square. Can be animated |

- It is laid over the shape's box (for a polygon, star or path, the box it
  fits in; for a line, the box around its points) and turns and scales with
  the shape; on `output.background`, over the whole canvas. The `outline`
  keeps its solid color.
- Colors mix in R'G'B' as written, like CSS, with opacity premultiplied (a
  color fading to clear keeps its hue). Drawing is dithered, so slow
  gradients do not band.
- Where stops are not opaque the shape is see-through, and its shadow fades
  with it. The scrim behind captions: a black stop at opacity `0` going to
  one at `0.8` (see recipes).
- Every number and color moves with keyframes, on shapes, visualizers and
  `output.background` (its keys in seconds from the start of the output);
  the number of stops cannot change. A stop whose `at` moves behind the
  one ahead is held at that one's place (CSS); fixed `at`s must be in
  order. Colors move channel by channel in R'G'B'. Drawn again only on the
  frames where it changes; where it holds, it renders and caches like a
  fixed one.
- Issues: `invalid_gradient` (fewer than two stops, `at` outside `0`–`1` on
  any frame, fixed `at`s out of order), `color_and_gradient`,
  `invalid_value` (`angle` on a radial gradient, `center`/`radius` on a
  linear one), `invalid_animation` (keys out of order). A background's
  stops that are not opaque show black.

## Sound visualizers

```json
{"id": "bars", "start": 0, "duration": 30, "position": [0, 0.6],
 "visualizer": {"kind": "bars", "source": {"track": "voice"}}}
{"id": "wave", "start": 0, "duration": 30, "position": [0, 0.5],
 "visualizer": {"kind": "waveform", "size": [0.9, 0.15], "played_color": "#ffd400"}}
{"id": "ring", "start": 0, "duration": 30, "position": [0, -0.2],
 "visualizer": {"kind": "level", "size": [0.4, 0.4], "inner": 0.7, "color": "#ff5a5f"}}
```

| Field | Meaning |
|---|---|
| `visualizer.kind` | `bars` (default, the spectrum), `waveform` (loudness along time) or `level` (loudness now, one value) |
| `visualizer.source` | `{"track": id}` or `{"clip": id}` of the same timeline; the whole mix when omitted. Always as heard (volume, fades, filters, ducking), before `loudness` and `limiter` |
| `visualizer.size` | Box as fractions of the canvas, default `[0.8, 0.25]`, centered on `position` |
| `visualizer.layout` | `bottom` (default of `bars`), `center` (default of `waveform`), `radial` (default of `level`: a disc growing from `inner`) |
| `visualizer.count` | Bars, `1`–`512`: `32` for `bars`, `64` for `waveform`; not for `level` |
| `visualizer.gap` | Empty part of each bar's room, `0`–`0.9`, default `0.3` (`0` for `level`) |
| `visualizer.round` | Round ends, default `true` |
| `visualizer.color` / `visualizer.gradient` | White by default; animatable; a gradient over the whole box instead (not both: `color_and_gradient`) |
| `visualizer.low`, `visualizer.high` | Band range of `bars` in Hz, default `50`–`12000`, log-spaced |
| `visualizer.floor_db` | Quietest sound shown, `-120`–`-6`, default `-60`; full at 0 dB (a full-scale sine) |
| `visualizer.gain_db` | Looks louder by this many dB, default `0`; a waveform is multiplied by it |
| `visualizer.attack`, `visualizer.release` | Seconds to rise and fall, default `0.03` and `0.3` (`bars` and `level`) |
| `visualizer.seconds` | Scrolling waveform of the last N seconds; the whole clip's when omitted |
| `visualizer.played_color`, `visualizer.unplayed_opacity` | Whole-clip waveform: color of the part played (`color` when omitted), opacity of the rest (default `0.4`) |
| `visualizer.inner` | Radial start as a fraction of the radius, default `0.5` |

It is drawn like a shape: position, scale, rotation, opacity, fades,
keyframes, masks, shadows, effects, blend modes and track mattes all apply,
and it can itself be a matte. A frame depends only on the sound around it,
so pieces, `--range` renders and `dukcut frame` agree exactly. Errors: on
an audio track `missing_stream`; a source that names nothing
`unknown_track`/`unknown_clip`. `check` reports `silent_visualizer` when
its source plays nothing while it is on screen.

## Masks

```json
{"id": "face", "asset": "interview", "start": 0, "duration": 8,
 "mask": {"kind": "ellipse", "size": [0.5, 0.9], "feather": 0.05}}
```

| Field | Meaning |
|---|---|
| `mask.kind` | `rect` (default), `ellipse` or `path` |
| `mask.size` | Width and height as fractions of the clip's picture, default `[1, 1]`. Can be animated |
| `mask.position` | Center offset from the picture's center: `[1, 1]` is its bottom-right corner. Can be animated |
| `mask.radius` | Corner rounding of a `rect`, as a fraction of the picture's height. Can be animated |
| `mask.feather` | Width of a soft edge, as a fraction of the picture's height. Sharp when `0`. Can be animated |
| `mask.path`, `mask.view`, `mask.fill_rule` | The outline of a `path` mask, as for a shape. It keeps its proportions inside `size` |
| `mask.invert` | `true` shows what is outside the shape instead |

- Any clip can have one. Only the part of what it draws inside the shape
  shows. Sizes are fractions of the clip's picture after `crop`, not of the
  canvas, so the mask moves, scales and turns with the clip.
- An `ellipse` of size `[1, 1]` is as wide and tall as the picture: for a
  circle on a 16:9 picture use `[0.5625, 1]`, or `crop` to a square first.
- `shadow` follows the mask; `grade` and `effects` apply to what is left.
- `size`, `position`, `radius` and `feather` take keyframes (an iris that
  opens, a spotlight that follows someone); the kind and the path do not.
- A masked clip is never stream-copied.
- To dim or blur everything but one area, put an adjustment clip above
  with an inverted mask (`"invert": true`); its mask is placed on the
  canvas, not on a picture.

## Shadows

```json
"shadow": {"color": "#000000", "opacity": 0.5, "offset": [0, 0.01], "blur": 0.01}
```

| Field | Meaning |
|---|---|
| `shadow.color` | `"#rrggbb"`, default black |
| `shadow.opacity` | `0` to `1`, default `0.5` |
| `shadow.offset` | `[right, down]` as fractions of the canvas height, default `[0, 0.01]`. From `-1` to `1` |
| `shadow.blur` | Softness, as a fraction of the canvas height, like a CSS shadow's blur radius. Default `0.01`; `0` is sharp. At most `0.5` |

Any clip can have one; `"shadow": {}` takes the defaults. It has the shape
of what the clip draws: letters with their contour or box, a shape, a
picture with its rounded corners and transparency. Offset and blur grow
with `scale`, the shadow fades with the clip, and it turns with the clip
while still falling in the same direction.

## Color and effects

```json
"grade": {"contrast": 1.1, "saturation": 1.2, "temperature": 0.15},
"effects": {"vignette": 0.3, "blur": 0.01}
```

`grade` corrects the color of whatever the clip draws (footage, images,
text, shapes), in this order (basic corrections, then curves, then the LUT):

| Field | Meaning |
|---|---|
| `grade.brightness` | Added to R'G'B', `-1` to `1`, default `0`. `0.1` is a tenth of black to white |
| `grade.contrast` | Away from mid gray (above `1`) or toward it, `0` to `4`, default `1` |
| `grade.gamma` | Mid tones lighter (above `1`) or darker, black and white kept, `0.1` to `10`, default `1` |
| `grade.saturation` | `0` black and white, `1` unchanged (default), `2` twice as vivid; up to `4` |
| `grade.hue` | Degrees around the color wheel, default `0`: `120` takes red toward green |
| `grade.temperature` | White balance, `-1` cooler (blue) to `1` warmer (orange), default `0`. `0.2` is a gentle shift; black stays black |
| `grade.tint` | `-1` toward green to `1` toward magenta, default `0` |
| `grade.curves` | `{"master": [[0, 0], [0.25, 0.2], [0.75, 0.82], [1, 1]], "r": …, "g": …, "b": …}`: `[input, output]` points in `0`–`1`, inputs rising, at least two. Smooth and never overshooting; level outside the first and last point. `master` first, then each component's. Animated with keys whose `v` is a whole curve, all with the same number of points (`invalid_value` otherwise; add diagonal points to a straight one), mixed point by point |
| `grade.lut` | `{"path": "looks/film.cube", "intensity": 0.7}`: a `.cube` file (3D or 1D, relative to the project file) applied last, on full-range BT.709 R'G'B'. `intensity` `0`–`1`, default `1`, can be animated |

`effects` come after `grade`, always in this order, however they are
written: `lens`, `rgb_split`, `sharpen`, `glow`, `vignette`, `blur`,
`directional_blur`, `zoom_blur`, `spin_blur`, `pixelate`, `glitch`, `scan_lines`,
`grain` (last, so nothing blurs it away). Lengths are fractions of the
canvas height at scale `1` (like `shadow.blur`), angles degrees clockwise
(like `rotation`), centers offsets from the picture's middle (like
`mask.position`: `[1, 1]` is the bottom-right corner).

| Field | Meaning |
|---|---|
| `effects.lens` | `-1` to `1`, default `0`. Positive bulges the middle (barrel, fisheye; `0.3` is a punch), negative pinches it. Footage keeps the frame covered (a bulge keeps the corners, a pinch enlarges until the middles of the shorter sides stay). Text and shapes are never cut: a bulge swells the middle letters past the line, a pinch keeps the box's corners and draws the rest in |
| `effects.rgb_split` | `{"amount": 0.005, "angle": 0}`: red moves `amount` along `angle`, blue as far the other way, green stays. `amount` `0` to `0.1` (`0.004` subtle, `0.02` a hard hit) |
| `effects.sharpen` | Crisper detail, `0` to `4`: `0.5` gentle, `1` strong |
| `effects.glow` | `{"amount": 0.6, "radius": 0.03, "threshold": 0.6}`: what is brighter than `threshold` (`0`–`1`, on its brightest R'G'B' component) is blurred by `radius` (`0`–`0.5`) and screened back on by `amount` (`0`–`4`). Never clips past white |
| `effects.vignette` | Darker toward the picture's corners, `0` to `1`: `1` turns them black |
| `effects.blur` | Out of focus, `0` to `0.5`, as a fraction of the canvas height at scale `1` like `shadow.blur`: `0.01` slight, `0.05` heavy |
| `effects.directional_blur` | `{"amount": 0.05, "angle": 0}`: a box streak `amount` long (`0`–`0.5`) centred on each point, along `angle` (`0` across, `90` up and down) |
| `effects.zoom_blur` | `{"amount": 0.2, "center": [0, 0]}`: each point streaks toward `center` over `amount` (`0`–`1`) of its distance to it; the center stays sharp |
| `effects.spin_blur` | `{"angle": 8, "center": [0, 0]}`: each point sweeps an arc of `angle` degrees (`0`–`90`) about `center`, half each way |
| `effects.pixelate` | A mosaic, `0` to `0.5`: the side of a block, each the mean of what it covers (`0.04` hides a face a third of the frame high). Blocks are laid out from the middle of the clip's mask (or picture), so they move with it |
| `effects.glitch` | `{"amount": 0.5, "hold": 2, "split": 0.5, "blocks": 0.5, "seed": 0}`: up to 12 bands torn sideways (even pixels, wrapping) with red and blue pulled apart by `split`, and blocks flattened or smeared by `blocks`; the pattern jumps every `hold` frames (`1`–`60`, not animatable). `amount` `0`–`1`: `0.15` a flicker, `0.5` clear, `1` a wreck; animate it for a hit |
| `effects.scan_lines` | `0` to `1`: every other band of lines (1/540 of the canvas height) darker, `1` by half. A CRT or VHS texture |
| `effects.grain` | `{"amount": 0.3, "size": 0.002, "chroma": 0, "response": 0.8, "seed": 0}`: film grain, other on every frame of the clip (a freeze frame still shimmers). `amount` `0`–`1` (`0.15` barely there, `0.3` fine film, `0.6` heavy); `size` `0`–`0.02` of the canvas height (`0` = per pixel, sensor noise); `chroma` `0`–`1` colored specks; `response` `0`–`1` less in blacks and whites. Plain sensor noise: `{"amount": 0.5, "size": 0, "response": 0, "chroma": 0.6}` |

- The object effects are on as soon as they are written (`"glow": {}` is a
  typical glow) and off when their strength (`amount`, or `angle` for
  `spin_blur`) is `0`. Every number in them can be animated, `center`
  included.
- Grain and glitch are worked out from their `seed` and the frame within
  the clip, so renders, ranges and pieces agree and moving the clip keeps
  its cache. Edits set their `phase`; leave it out. A clip with either is
  re-encoded on every frame, and grain makes the file much larger (5 s of
  clean 1080p: 0.7 MB → 8.8 MB at `0.3`, 28 MB at `1`): raise `--crf` for
  a long grainy video.
- The zoom and spin blurs read each streak at up to 128 places, at most 1.5
  pixels apart where streaks are longest: longer streaks show fine bright
  detail as separate copies near their ends.

- Every value can be animated: `"saturation": [{"t": 0, "v": 1}, {"t": 2, "v": 0}]`
  fades to black and white, `"blur": [{"t": 0, "v": 0.04}, {"t": 0.6, "v": 0}]`
  brings a title into focus.
- Footage keeps its edges when blurred (edge pixels repeat), so a full-frame
  blur does not darken the borders; the same holds for every effect, and on
  adjustment clips. Text, shapes, images with transparency and pictures
  with `radius` blur their outline too, and glow, fringes and streaks
  reach past it.
- `set` with `"grade"` or `"effects"` replaces the whole object: send every
  value you want to keep, or change one with a dotted name,
  `{"grade.saturation": 0}`. `null` resets it.
- A graded or filtered clip is never stream-copied, so it renders slower.
- A missing `.cube` file is a `lut_unreadable` issue, a malformed one
  `invalid_lut` (the message names the line); `dukcut check` reports both.
  Editing the file re-renders what uses it.
- A LUT made for log footage or another color space will look wrong: the
  LUT sees BT.709 SDR R'G'B'. Lower `intensity` to tone a look down.
- To treat part of the picture, or everything beneath at once, use an
  adjustment clip with a `mask` (see below and `references/recipes.md`).

## Chroma key

```json
{"id": "host", "asset": "greenscreen", "start": 0, "duration": 12,
 "chroma_key": {"color": "#00b140", "tolerance": 0.15, "softness": 0.1, "spill": 0.5}}
```

| Field | Meaning |
|---|---|
| `chroma_key.color` | The screen's color. Default `#00b140` (green); `#0047bb` is a usual blue. Pick it from a frame of the footage for the best key |
| `chroma_key.tolerance` | Chroma distance from `color` within which pixels are removed, `0` to `1`, default `0.15` |
| `chroma_key.softness` | How much farther they fade back in: the matte's soft edge, `0` (hard) to `1`, default `0.1` |
| `chroma_key.spill` | How much of the screen's cast to take out of what is kept, `0` to `1`, default `0.5` |

- Works on chroma (Cb, Cr) only, so the screen's shadows go with it;
  gray, black and white are never removed. Raise `tolerance` if patches of
  screen remain, lower it if the subject gets holes; raise `softness` for
  hair.
- `spill` only takes out color that leans toward the screen's: skin stays.
- Applies first: `mask`, `grade`, `effects`, `shadow` and `blend` follow
  the keyed outline. `{}` gives the defaults; every number can be animated.
- Assets and compositions only (`invalid_value` on text, shapes and
  adjustment clips; a gray `color` is one too). Never stream-copied.

## Luma key

```json
{"id": "smoke", "asset": "smoke_on_black", "start": 0, "duration": 6,
 "luma_key": {"keep": "bright", "threshold": 0.05, "softness": 0.6, "unmultiply": true}}
```

| Field | Meaning |
|---|---|
| `luma_key.keep` | `bright` (default) removes what is dark; `dark` removes what is bright (a white background) |
| `luma_key.threshold` | How close to black (`keep: dark`: white) a pixel may be and still be removed entirely, `0` to `1`, default `0.1` |
| `luma_key.softness` | How much farther it fades back to opaque, `0` (hard) to `1`, default `0.2` |
| `luma_key.unmultiply` | Takes the black (`keep: dark`: white) out of the colors of what is left partly clear, so a glow keeps its color with no dark ring. Default `true` |

- `{"threshold": 0, "softness": 1}` turns brightness into opacity: the key
  for smoke, sparks, fire, dust and light leaks on black. Unlike
  `blend: screen` the result has transparency, so it can be masked,
  matted, shadowed, blended in any mode or rendered transparent.
- Applies right after `chroma_key`, before `mask`, `grade`, `effects`,
  `shadow` and `blend`. Every number can be animated.
- Assets and compositions only (`invalid_value` on text, shapes and
  adjustment clips). Never stream-copied.

## Track mattes

```json
{"id": "footage", "kind": "video", "clips": [
  {"id": "beach", "asset": "beach", "start": 0, "duration": 5, "matte": {"track": "title"}}]},
{"id": "title", "kind": "video", "clips": [
  {"id": "word", "text": {"content": "SUMMER", "size": 0.35}, "start": 0, "duration": 5}]}
```

| Field | Meaning |
|---|---|
| `matte.track` | Id of a video track of the same timeline (project or composition) |
| `matte.from` | `alpha` (default): where the track covers. `luma`: its brightness (black hidden, white shown) times where it covers |
| `matte.invert` | `true` shows the clip where the matte does not let it through: a hole |

- The matte's track is never drawn by itself; its clips (text with
  `animate`, shapes, SVG paths, pictures, video with alpha, compositions)
  are placed and animated in their own right. Several clips may name it.
  Its clips are still heard (`mute` them if needed).
- Where the track draws nothing the clip is hidden (with `invert`, shown):
  `check` reports `empty_matte`.
- Order: key, crop, corners, `mask`, `grade`, `effects`, then placed with
  `scale`/`position`/`rotation`/`opacity`/fades/motion blur, then cut by
  the matte (where its clips are on the canvas), then the shadow (cast by
  what is left) and `blend`. In a transition the matte stays put.
- Not allowed (`invalid_value`): the clip's own track or an audio track as
  matte, a `matte` on a matte track's clip, an adjustment clip with a
  matte or on a matte track. Unknown id: `unknown_track`.
- `remove_track` of a matte's track is refused while a clip names it; set
  that clip's `matte` to `null` first. Split, cut and ripple need nothing:
  every piece stays on its track. Never stream-copied.

## Blend modes

```json
{"id": "leak", "asset": "light_leak", "start": 0, "duration": 5, "blend": "screen", "opacity": 0.8}
```

On R'G'B' `0`–`1`, component by component (source `s`, backdrop `b`):
`multiply` `s×b` (darkens, white vanishes), `screen` `1−(1−s)(1−b)`
(lightens, black vanishes: light leaks, flares), `overlay` (contrast,
backdrop kept), `soft_light` (gentler), `darken` `min`, `lighten` `max`,
`add` `min(1, s+b)`, `difference` `abs(s−b)`.

- Mixed in by the picture's transparency times `opacity` and fades:
  `0.5` goes halfway from the backdrop to the blended result.
- The shadow is drawn normally beneath it; only the picture blends.
- Inside a composition it blends only with the composition's own clips
  (where none is beneath, it shows as it is); the clip that plays a
  composition can blend the whole.
- Over nothing but the background, `check` reports `nothing_beneath`.
- Never stream-copied, nor is what is beneath while it plays.

## Adjustment clips

```json
{"id": "look", "adjustment": {}, "start": 0, "duration": 60,
 "grade": {"contrast": 1.1, "saturation": 0.85, "lut": {"path": "looks/film.cube", "intensity": 0.6}},
 "effects": {"vignette": 0.25}}
```

Draws nothing itself; its `grade` and `effects` apply to everything the
tracks beneath it show, for as long as it lasts. Tracks above it are left
alone.

- `scale`, `position`, `anchor` and `rotation` (animatable, any ease) move everything
  beneath it as one picture, like a clip that fills the canvas: scaled (or
  flipped with negative `[x, y]`) and turned clockwise about `anchor` (default
  the middle), moved in clip `position` units.
  Where it no longer reaches, `output.background` shows (inside a
  composition: transparent). Moved first, then graded, so a `vignette`
  stays on the frame while the picture zooms.
- `shake` jitters everything beneath it on top of those (see [Shake](#shake));
  pair it with a `scale` a little above 1 to keep the bare edges out.
- `motion_blur` streaks everything beneath it along the way the clip moves
  it during each frame: a zoom punch blurs along radii (the middle stays
  sharp), a shake along its jolts. Footage beneath is blurred only by its
  own clips' `motion_blur`. See [Motion blur](#motion-blur).
- `mask` limits it to a shape in the canvas's proportions (`"size": [0.5, 1],
  "position": [-0.5, 0]` is the left half); `opacity` and fades mix it in.
  The mask stays put; the moved picture shows inside it, the unmoved one
  outside. Unmoved, with only `grade`, `blur`, `sharpen` and `pixelate`,
  it works on the mask's region alone, so a heavy blur of a small region
  is cheap.
- To hide a region (a face, a plate), the `censor` edit writes such a clip
  with `pixelate`, `blur` or `"grade": {"contrast": 0}` (a flat gray
  cover); `check` reports `weak_censor` for a mosaic of more than 10
  blocks across the region's shorter side, a blur under a sixth of it, or
  a censor that fades.
- Not allowed (`invalid_value`): `crop`, `radius`, `shadow`, `speed`,
  `chroma_key`, `luma_key`, `matte`, `blend`; nor an `asset`,
  `text`, `shape` or `composition` beside it (`invalid_clip`), nor an
  `audio` track (`missing_stream`).
- Transitions: `dissolve`, `dip`, `wipe`, `zoom`, `whip` and `spin` work
  (the last three move what the tracks below show as it changes it);
  `slide` and `push` do not.
- Inside a composition it changes only that composition's picture.
- `group` refuses adjustment clips and clips with a `blend` mode: inside
  the group they would see only its clips.

## Transitions

```json
{"id": "c2", "asset": "interview", "start": 4, "in": 15, "duration": 3,
 "transition": {"kind": "dissolve", "duration": 0.5}}
```

On the clip that comes in; the clip before it on the same track must end
exactly where it starts. Kinds: `dissolve`; `dip` through `color` (default
`"#000000"`); `wipe`, `slide` (the new picture over the old) and `push` (both
move), each with `direction` `left` (default, comes in from the right),
`right`, `up` or `down`. For fast montage cuts (0.2–0.5 s), three camera
moves blurred by their own motion:

- `zoom`: the first picture zooms in ever faster (3× by the cut), the second
  takes over mid-zoom (at ⅓) and slows to rest. `"zoom": "out"` the other
  way.
- `whip`: a whip pan in `direction` (default `left`); each picture travels
  1.5 frame widths (heights, `up`/`down`).
- `spin`: both turn about the center by `angle` degrees in all (default 360;
  negative is counter-clockwise; -1440 to 1440, not 0), half by the cut.
- `shutter` (all three): how long the blur's shutter is open, as a fraction
  of a frame, 0 to 2, default 1.5 (the frames around the cut each see a
  little of the other picture); 0 is the bare move with a hard cut.
- The move eases in (`(2t)³`) and out the same way, fastest at the cut;
  first and last frames are nearly still. Streaks are smooth, never copies.
- Mirror images of each picture fill wherever it has left the frame: the
  background never shows. The two pictures move whole, the tracks below
  them included. `motion_blur` (project or clip) does not add to it: it
  blurs only what clips move themselves.

- Centred on the cut: the first clip plays on past its end for half the
  duration, the second starts that much early. The timeline keeps its
  length, but both need that much spare source; `describe --clip` shows it,
  and `validate` names what is missing (`transition_handles`) with the
  `trim` (`ripple: true`) that makes room. Text, shapes, images and freeze
  frames never run out.
- No `fade_in` on a clip with a transition, no `fade_out` on the clip before
  it (`transition_and_fade`).
- Each clip looks as it would alone (opacity, crop, key, grade, effects,
  rotation, shadow, blend mode, over the tracks below); before its start
  its animation time is negative and the first key's value holds. In a
  `slide` the incoming clip is drawn over the outgoing one, so a blend mode
  blends with both.
- Every kind is a crossfade on an `audio` track.
- The sound crosses over too: linear within one file, equal power between
  files, through silence for `dip`.
- `remove_clip`, `move_clip`, `trim` without `ripple` and `cut` drop a
  transition when they leave a gap before its clip; `split` leaves a plain
  cut between the halves.

## Compositions

A composition is a block of clips with its own timeline, defined once and
played by clips as one unit. Use one to reuse a design (a lower third, an
intro, an end card) or to move, fade or filter several clips together.

```json
"compositions": {
  "lower_third": {
    "params": {"name": "Name", "role": ""},
    "tracks": [
      {"id": "lt_band", "kind": "video", "clips": [
        {"id": "lt_box", "shape": {"size": [0.5, 0.16], "color": "#101418", "radius": 0.03},
         "start": 0, "duration": 4, "position": [-0.42, 0.7], "opacity": 0.85}]},
      {"id": "lt_words", "kind": "video", "clips": [
        {"id": "lt_name", "text": {"content": "${name}\n${role}", "size": 0.05, "align": "left"},
         "start": 0.3, "duration": 3.7, "position": [-0.42, 0.7], "fade_in": 0.2}]}]}
}
```

```json
{"id": "ana", "composition": "lower_third", "params": {"name": "Ana Ruiz", "role": "Product lead"},
 "start": 2, "duration": 4, "fade_out": 0.3}
```

- Times inside start at `0`; the composition lasts until its last clip
  ends. A clip plays `duration` seconds of it from `in`, and no more than it
  holds (`source_overrun` otherwise).
- It is as large as the output and transparent where its clips draw
  nothing, so positions inside mean what they mean in the project.
- Scaled up (or cropped larger), it is drawn on a canvas as much larger
  as it is shown, at most twice the output each way and shared with
  compositions inside it, so what it holds stays sharp up to about
  `scale` 3; past that it is enlarged, and `check` reports `upscaled`.
- The playing clip's `scale`, `position`, `rotation`, `opacity`, `crop`,
  `radius`, `shadow`, `grade`, `effects`, `chroma_key`, `blend`, fades and
  `transition` apply to the whole as one picture; `gain_db`, `mute` and
  `audio` to all its sound. Fading a group does not let its lower clips show through
  its upper ones. Blend modes and adjustment clips inside see only the
  composition's own clips.
- `params` declares names with default words. `text.content`,
  `text.highlight` and `word.text` inside show one with `${name}`; each playing clip sets its
  own with `params`. An undeclared `${name}` is an error (`unknown_param`).
- Clip and track ids are unique across the project and every composition.
- A composition can play another one and pass a param on
  (`"params": {"name": "${name}"}`), never itself (`composition_cycle`).
- Not available: `speed` on the playing clip, and `duck` on tracks inside
  (`audio` on them works).
- `dukcut describe` lists each composition once, after the tracks, in its
  own time; `describe --at` shows what plays inside at that moment.
- A composition can have `markers` of its own (in its seconds) and a
  `note`.

## Animation

`scale`, `position`, `anchor`, `opacity`, `rotation`, `crop`, `radius`, `speed`,
`gain_db`, `audio.pan`, `text.color`, `shape.color`, `shape.fill_opacity`,
`shape.size`, `shape.radius`, `shape.outline`, `shape.width`, `shape.trim_start`,
`shape.trim_end`, `shape.trim_offset`, `shape.morph`, `plane.depth`, `plane.tilt`,
`plane.camera.position`, `plane.camera.depth`, `plane.camera.tilt`, `plane.camera.fov`, a shape's
`gradient.angle` and its stops' `color` and `opacity`, the `size`,
`position`, `radius` and `feather` of a `mask`, every value of `grade` (`grade.lut.intensity`
included, the points of `grade.curves` not) and `effects` (every number of
`rgb_split`, `glow` and the blurs, their `center` included), the
`tolerance`, `softness` and `spill` of a `chroma_key`, the `threshold` and
`softness` of a `luma_key`, and the `amount`,
`rotation` and `scale` of a `shake` take either one value or a list of keyframes:

```json
"position": [{"t": 0, "v": [-1.3, 0], "ease": "out_cubic"}, {"t": 0.8, "v": [0, 0]}],
"opacity": [{"t": 0, "v": 0}, {"t": 0.5, "v": 1}]
```

- `t` is seconds from the start of the clip, in increasing order. Keys may
  lie before 0 or after the clip's end.
- `ease` shapes the move from that key to the next (the last key's ease is
  unused):

  | `ease` | Move |
  |---|---|
  | `linear` | Constant speed (default) |
  | `in`, `out`, `in_out` | Starts slowly / ends slowly / both; the same as `in_cubic`, `out_cubic`, `in_out_cubic` |
  | `hold` | Stays, then jumps at the next key |
  | `in_X`, `out_X`, `in_out_X` with X = `sine`, `quad`, `cubic`, `quart`, `quint`, `expo`, `circ` | Gentlest (`sine`) to sharpest (`expo`, `circ`). `out_X` is the usual choice for something arriving, `in_X` for leaving |
  | `in_back`, `out_back`, `in_out_back` | Goes about 10% past the next key and settles back (or pulls back first). Overshoots |
  | `in_elastic`, `out_elastic`, `in_out_elastic` | Rings past the next key several times. Overshoots |
  | `in_bounce`, `out_bounce`, `in_out_bounce` | Bounces on the next key like a dropped ball, never past it |
  | `[x1, y1, x2, y2]` | CSS `cubic-bezier`: `[0.25, 0.1, 0.25, 1]` is CSS `ease`, `[0.42, 0, 0.58, 1]` `ease-in-out`. x1, x2 in 0..1; y outside 0..1 overshoots |
  | `{"kind": "spring", "bounce": 0.3}` | Damped spring that lands exactly on the next key at its time. `bounce` 0 (no overshoot) to 0.9; default 0.3 |
  | `{"kind": "steps", "count": 4}` | Stop-motion: 4 equal jumps, the last landing on the next key |

- Overshoot: a value pushed past its keys is held inside its field's range
  (opacity, radius, crop, pan, grade except hue, effects except the
  `angle` of `rgb_split` and `directional_blur`, chroma key, LUT
  intensity, mask values, gradient stop opacity, each color channel; scale
  at or below 0 shows nothing, or on an adjustment clip only the background). `position`, `rotation`, `gain_db`, `hue`
  and gradient `angle` overshoot freely.
- `speed` refuses overshooting eases (back, elastic, spring with bounce,
  bezier with y outside 0..1); `out_bounce`, `{"kind": "spring", "bounce": 0}`,
  the cubic family and the rest are fine.
- Before the first key and after the last, the value holds.
- `dukcut describe project.json --clip ID` lists the keys and eases.
- Colors move channel by channel: `"color": [{"t": 0, "v": "#ffffff"}, {"t": 0.3, "v": "#ffd400"}]`.
- An animated `crop` moves in steps of two pixels of the asset; for a slow,
  smooth push-in animate `scale` and `position` instead.
- Keys on `speed` make a speed ramp (see Speed).
- Edits shift keyframes, and a caption's word times, to keep them in place.

### Shake

```json
"shake": {"amount": [{"t": 0, "v": 0.02, "ease": "out"}, {"t": 0.3, "v": 0}], "frequency": 12, "rotation": 1, "scale": 0, "seed": 0}
```

Smooth noise that jitters the clip's picture (on an adjustment clip,
everything beneath it), the same for the same moment of the clip however
it is rendered. It adds to `position` and `rotation` and multiplies
`scale`.

| Field | Meaning |
|---|---|
| `amount` | Peak move each way, across and down, as a fraction of the canvas height (`0.02` ≈ 22 px at 1080p; about a third of it on average). `0` to `0.5`, default `0.02`. Animatable |
| `frequency` | About how many times a second it changes direction: `3` handheld, `12` shake, `25` rattle. `0.1` to `60`, default `12`. Not animatable |
| `rotation` | Peak turn each way, degrees. `0` to `45`, default `0`. Animatable |
| `scale` | Peak zoom each way, a fraction of the size (`0.05`: 0.95 to 1.05 times). `0` to `0.5`, default `0`. Animatable |
| `seed` | Integer; another gives another shake of the same character. Default `0` |
| `phase` | Seconds into the shake at the clip's start. Set by trims and splits so the shake stays in place; leave it alone |

- Time is seconds from the clip's start, like keys; `speed` does not
  change it. Split halves and trimmed clips shake exactly as before.
- A shaken picture bares its edges (the background shows): give a
  full-frame clip a `scale` of at least `1 + 2 × amount`, plus about `0.03`
  per degree of shake `rotation` and the shake's own `scale`
  (`"scale": 1.06` for an `amount` of `0.02`). Nothing is scaled for you.
- Peaks all `0`, keys included, is no shake: no cost, nothing changes.
- A shaking clip is never stream-copied. `check` judges shaking text where
  the shake can take it.

### Motion blur

```json
"motion_blur": {"shutter": 0.5, "footage": true}
```

Blurs what moves during each frame along its way, as a camera's open
shutter would. `{}` is both kinds at film's half-frame shutter.

| Field | Meaning |
|---|---|
| `shutter` | Fraction of the time between frames the shutter is open, centred on the frame: `0` (none) to `2`. `0.5` default (180°); `1` streaks the whole way between frames; above `1` exaggerates. Animatable |
| `footage` | Also blur what moves inside a video, by optical flow. Default `true`; `false` for real camera footage that has its own blur |

- What the clip moves (`scale`, `position`, `rotation`, `shake`; on an
  adjustment clip everything beneath it): drawn at moments of the exposure
  and averaged, one about every pixel the farthest corner travels, at most
  32 (beyond 32 px a frame the copies are more than a pixel apart). A clip
  that does not move during a frame is drawn once, exactly as without it.
  Before a clip's start and after its end its animation holds. Opacity,
  fades, grade and effects are taken once per frame. Text, shapes, images
  and compositions (the composition's picture as a whole) all streak.
- Footage: each picture smeared along the motion found to the next source
  frame, by `shutter` × the source frames one output frame covers (at
  `0.25` speed a quarter as far, at `4` four times). Still things over a
  pan (HUD, score) stay sharp; what moves in front streaks past its
  outline. Nothing is smeared on a freeze frame, an image, a source with
  transparency, across a cut inside the source, or where the motion is
  under a pixel. With `blend`/`flow` faster than 1.5× the average of
  frames already blurs and is kept as it is; in slow motion each frame
  (`blend`) or the moment between them (`flow`) is smeared.
- `output.motion_blur` applies it to every video clip without its own; a
  clip's own replaces it whole.
- Cost: each moment of a moving clip is a full draw (a full-frame pan of 40
  px a frame: 20 draws, ~0.4 s per 1080p frame on one core); footage blur
  is a motion estimate per source frame plus the smear (~0.9 s per 1080p
  frame on one core). Renders use every core. A clip with motion blur is
  never stream-copied while its footage is blurred.

For a plain fade use `fade_in` / `fade_out` rather than opacity keyframes:
they also fade the sound and are kept correct by edits.

## Markers and notes

A marker names a moment (or, with `duration`, a stretch) so that edits,
looks and renders can refer to it as `@id` instead of seconds that change
with every ripple edit. A note is free text where it applies. Neither
changes anything rendered: no pixel, no sample, no cached piece.

```json
"note": "Rough cut; TODO replace the music",
"markers": [
  {"id": "hook_end", "at": 4.2, "note": "hook ends"},
  {"id": "b_roll", "at": 10, "duration": 6, "note": "needs b-roll"}
]
```

| Field | Meaning |
|---|---|
| `id` | Unique among all markers (project, compositions, clips). Letters, digits and `_` |
| `at` | Seconds of the timeline it is on; on a clip, seconds of the clip's source. Not snapped: used as that many seconds would be |
| `duration` | Seconds it spans; `0` (default) is a moment |
| `note` | Free text |
| `chapter` | Title of a chapter of the rendered file starting here; markers without one are not chapters |

- Chapters: each runs from its marker (snapped to its frame) to the next
  chapter or the end. When none starts at 0, one titled `Intro` is added
  there (a marker at 0 with a `chapter` names it). Written into
  MP4/MOV/M4V/M4A and MKV/WebM (MP4 to the millisecond), left out of GIF
  and WAV; `--range` keeps those of the stretch, from its start; a variant
  keeps them. Changing one re-encodes nothing. `dukcut markers --chapters`
  prints them for a video description; `dukcut probe` reads them back.
- Where: `markers` of the project, of a composition (its own seconds), or
  of a clip. `note` also goes on the project, a track, a clip and a
  composition.
- A clip's markers are in seconds of its source, the same seconds as its
  `in`: they stay on that moment of the recording when the clip is moved,
  trimmed (a trimmed-away marker is kept, hidden, and comes back when the
  clip is lengthened), split (each half keeps what it shows; the second
  half from the split on), sped up, ramped or reversed. Add them with
  `add_marker` and `clip`, in timeline seconds; dukcut converts.
- The project's markers follow `cut` and `cut_ranges`: later ones move
  earlier, one inside the removed range moves to the cut, a stretch across
  it loses what was inside. Ripple `trim` and ripple `remove_clip` do the
  same to the markers of their timeline (they move every later clip on all
  of its tracks). Nothing else moves a timeline marker.
- A marker may lie past the end; one at exactly the end names it.
- `@id` (start), `@id.end`, `@id+0.5`, `@id.end-1` are times; `@a:@b` and
  `@id` (a marker with a duration) are ranges. See `commands.md`.
- From the project's timeline, a marker inside a composition is where a
  clip first plays it.
- Problems: `invalid_marker` (an id with other characters),
  `duplicate_id`, `invalid_time` (`at` or `duration` below 0).

## Transcripts

A transcript is a JSON file of what is said in one media file, in that
file's own seconds. `dukcut transcribe` writes it; an asset names it with
`transcript`. `dukcut schema --transcript` prints its JSON Schema.

```json
{"version": 1, "language": "en", "origin": "whisper.cpp ggml-base.en.bin",
 "segments": [{"start": 0.0, "end": 7.96, "text": "And so my fellow Americans",
   "words": [{"text": "And", "start": 0.33, "end": 0.76, "probability": 0.667},
             {"text": "so", "start": 0.76, "end": 1.06, "probability": 0.972}]}]}
```

| Field | Meaning |
|---|---|
| `version` | Always `1` |
| `language`, `origin` | The language as the recognizer names it, and what made the file; both optional |
| `segments` | Stretches of speech in order, each with `start`, `end`, `text` and `words` |
| `word.text` | The word with the punctuation after it (`Americans,`) |
| `word.start`, `word.end` | Seconds in the media file |
| `word.probability` | How sure the recognizer was, 0 to 1, when known |
| `word.estimated` | `true` when the times were guessed from the segment's (subtitles have no word times; `--translate` output) |
| `speakers` | Optional, by id: `name` (shown in captions and dialogues), `color` (`#rrggbb`), `style` (a project text style for their captions) |
| `segment.speaker`, `segment.speaker_unsure` | Who says it (an id), and `true` when that is a guess; a segment never holds two speakers |

A transcript that cannot be read is `transcript_unreadable`, one that is
not valid `invalid_transcript`, both at `/assets/<id>/transcript`.

## 3D scenes

Use a video clip with `"scene":{"objects":[{"kind":"sphere","size":[0.7,0.7,0.7],"wire":0.5}]}`.
One scene shares a depth buffer and an optional `camera` as for planes.
Use 1–128 objects. Each has positive XYZ size, animated XY position and
depth in canvas heights, tilt [pitch,yaw], rotation in degrees, color,
opacity, wire strength (0–1), wire_color, optional double_sided and PNG
texture. Kinds are sphere, box, plane, mesh (supply mesh with vertices,
triangles, optional normals and uv) or glb (supply glb path to one
triangle primitive with an embedded buffer and optional PNG). Positive Z
points away. The camera starts at Z = -1.

Set object `material: {}` for lighting. Animate roughness and metallic
(0–1), emission and rim (0–16) and rim_color. At scene level `lighting`
takes a fixed direction toward the light, shadows (boolean), animated
color, sky, ground, intensity, ambient and bloom. A material shader is an
ordered list of at most 32 nodes with an `op`. Use uv, texture, time,
fresnel, value or color sources, sin or noise with input, add or multiply
with a and b, and mix with a, b and a scalar amount. References are indices
of earlier nodes starting at zero. Noise needs a vector. The final result
sets the base color. Example: `"shader":[{"op":"uv"},{"op":"noise","input":0}]`.

Use kind `water` in XZ with animated wave normals, material and
double_sided. For `particles` set size to the spawn volume and supply
`"emitter":{"seed":1,"rate":80,"life":3,"radius":0.01,"velocity":[0,-0.1,0],"gravity":[0,0,0]}`.
Keep rate × life at most 4096. Optional scene fog takes animated color,
density and rays (0–16). Scene time_offset shifts procedural seconds.

Parent an object to an earlier zero-based object index with `parent`.
It inherits position and rotation. Aim the camera with scene
`"follow":{"target":0,"limit":45}` (tracking angles capped at 0–89°).
Motion blur samples the whole scene four times unless footage is false.
GLB accepts a hierarchy, one skin, four weights per vertex and LINEAR
or STEP translation, rotation and scale tracks. Set object
`"action":{"index":0,"speed":-1,"repeat":true}` to loop backwards.
Optional start and end trim source seconds. Use blend_with and animate
blend from 0 to 1 for a second action. Omit action for the rest pose.
