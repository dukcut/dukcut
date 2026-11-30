# Sound

dukcut adds up every track's sound, then can duck the music under a voice,
bring the whole mix to a target loudness and keep its peaks from clipping.
Each clip and each track can also have filters, EQ, a noise gate and a
compressor; a clip can have its background noise taken out, and a track
can have echoes and a reverb.

The tracks' sound is added together, then shaped in three steps.

```json
"output": {"width": 1080, "height": 1920, "fps": 30, "loudness": -14, "limiter": {"ceiling_db": -1}},
"tracks": [
  {"id": "voice", "kind": "audio", "clips": [...]},
  {"id": "music", "kind": "audio", "duck": {"under": ["voice"], "amount_db": -12}, "clips": [...]}
]
```

## Ducking

A track with `duck` is lowered by `amount_db` while the tracks
in `under` play louder than `threshold_db`. It follows their actual level, so
the music also comes back up in a long pause inside a voice clip.

| Field | Meaning |
|---|---|
| `duck.under` | Ids of the tracks whose sound lowers this one |
| `duck.amount_db` | How much lower, default `-12` |
| `duck.threshold_db` | RMS level in dBFS (over about 10 ms) above which they count as playing, default `-40` |
| `duck.attack` | Seconds to go down, default `0.1`. It starts this early, so it is fully down when they begin |
| `duck.hold` | Seconds it stays down after they fall below the threshold, default `0.25` |
| `duck.release` | Seconds to come back up after that, default `0.5` |

Triggers are heard before their own ducking, so two tracks may duck under
each other.

## Loudness

`output.loudness` is a target in LUFS (ITU-R BS.1770, EBU
R128 gating), for example `-14` for online video or `-23` for broadcast. The
whole mix is measured first, ducking included, and one gain applied to all
of it, so quiet and loud parts keep their difference. It also turns the
limiter on, so the gain cannot clip. What the limiter takes off the peaks
takes some loudness with it, so the mix is measured again as it will be
rendered, limiter included, and the gain raised to make up for it (two or
three more passes over the mix): the result lands within about 0.05 LU of
the target, and no sample goes past the ceiling. The gain goes at most 3 dB
past plain normalization; material whose peaks stand far above the rest
(clicks, hits over quiet speech) would need more, so it stays under the
target, and `check` says so with a `loudness` note.

`render --for PRESET` (and `check --for`) brings the mix to -14 LUFS, with
the limiter, when the project sets no `output.loudness`; a target the
project sets wins (see [Export presets](variants.md#export-presets)).

## Limiter

`output.limiter` keeps every sample at or below `ceiling_db`
(default `-1`), with both channels lowered alike. It looks 5 ms ahead so the
gain goes down smoothly before a peak, and recovers over `release` seconds
(default `0.1`). It is off by default, so a project without it sounds as it
did before; `"limiter": {}` turns it on with the defaults.

## Fades and crossfades

A clip's `fade_in` and `fade_out` fade its picture and its sound together.
A transition crosses both over at a cut. To cross only the sound, leaving a
hard picture cut, or to move where the sound cuts, use the clip's
`audio.crossfade` and `audio.split`. Like `transition`, they belong to the
clip that starts where another ends on the same track, and describe that
cut.

```json
{"id": "b", "asset": "interview", "start": 4, "in": 12, "duration": 6,
 "audio": {"crossfade": 0.02}}
```

| Field | Meaning |
|---|---|
| `audio.crossfade` | Clips: seconds over which the sound crosses from the clip before to this one, centred on where the sound cuts, whatever the picture does. 0 (default) to 10. Tracks: the same at every hard cut between its clips, see below |
| `audio.split` | Clips only. Seconds by which this clip's sound starts before its picture (a J-cut): the clip before stops being heard that much earlier. Negative, the clip before goes on being heard under this one's picture (an L-cut). −30 to 30, default 0 |
| `audio.curve` | Clips only. The shape of the sound's `fade_in` and `fade_out`, and of the crossfade into this clip (its `crossfade`, or its transition's): `linear`, `equal_power`, `s_curve`, `exp` or `log` |

The sound cuts at the picture's cut moved back by `split`, and crosses over
around that moment: half of the crossfade before it, half after. Each clip
plays on into its source past its edge for as long as it is heard there, so
the clip that comes in needs `split` plus half the crossfade of source
before its `in`, and the one going out needs half the crossfade minus
`split` after its end; when it is missing, the error says how much and
gives the `trim` that makes room. The crossing must lie inside both clips,
and both must play at speed 1. A fade on either side of that cut is
refused: the crossfade already brings the sound in and out. Times are
exact to the sample, so a crossfade can be shorter than a frame.

The picture is not touched: every frame, and every piece in the render
cache, stays as it was; only the sound is mixed again. With a transition
on the same clip, the transition makes the picture and `crossfade` and
`split` the sound.

**Curves.** `x` is how far through the fade is, from 0 to 1; a fade out is
the same curve backwards, and in a crossfade the sound going out fades out
as the one coming in fades in.

| `curve` | Gain | Use |
|---|---|---|
| `linear` | `x` | Two parts of one recording, which add up in phase. Unrelated sounds dip 3 dB in the middle of a crossfade |
| `equal_power` | `sin(x·π/2)` | Unrelated sounds: their powers add up to 1, so the level holds through a crossfade |
| `s_curve` | `(1 − cos(x·π))/2` | Slow at both ends; gains add up to 1 like `linear` |
| `exp` | `(1000^x − 1)/999` | Even in decibels over 60 dB: a fade out drops quickly and lingers. The natural fade out of music |
| `log` | `1 − exp(1 − x)` | A fade in that rises quickly; a fade out that holds, then drops |

Without `curve`, fades are linear and a crossfade (a transition's too) is
linear between two parts of one recording and equal power otherwise, as
they always were.

**Every cut of a track.** A cut in the middle of a waveform clicks. A
track's `audio.crossfade` crosses the sound over at every hard cut between
two of its clips: no transition there, no fade, no `crossfade` or `split`
of the clip's own. Where a clip lacks the spare source it is shorter, and
none where either clip plays at another speed. `0.01` hides the click
without being heard:

```json
{"id": "v", "kind": "video", "audio": {"crossfade": 0.01}, "clips": [...]}
```

`cut_silences` and `cut_ranges` cut inside speech, where clicks come from:
on a track with this setting every cut they make is crossed over. Between
the two halves of a clip they cut through, and the halves the `split` op
makes, the cut is a plain one; a clip left with no clip before it loses its
`crossfade` and `split`, as it loses its transition.

## Measuring and partial renders

`dukcut check` reports the integrated loudness and peak of the mix as it will
be rendered, and reports `clipping` only where the output would still clip.
`dukcut analyze` reports the loudness of a media file, and its tempo and
beats (see [Beats](beats.md)).

With ducking, the limiter, or any denoise, filter, EQ, gate, compressor,
delay or reverb in `audio` (of a clip or a track, those inside compositions
included), `render --range`
mixes the sound from the start of the timeline so that the range sounds
exactly as it does in a full render;
the loudness gain is always that of the whole timeline. Mixing sound is fast
next to encoding video, but a range near the end of a long timeline waits
for the mix to get there.

## Channels and streams

The mix is stereo, and so is the file, unless `output.channels` is `mono`.
Each clip's sound is made stereo as it is read.

### Sources with more than two channels

`dukcut probe` lists each audio stream with its channel count, and for a
file that names its layout, the layout and each channel as FFmpeg names
them (`FL FR FC LFE BL BR` for 5.1). What a clip plays of it by default:

| Source | Plays as |
|---|---|
| Mono | On both sides, 3 dB down on each (as FFmpeg's resampler places it) |
| Stereo | As recorded |
| 5.1, 7.1 (a named layout) | Mixed down to stereo per ITU-R BS.775: left = front left + 0.707 × centre + 0.707 × left surround, the right likewise; the LFE is left out. Nothing is scaled down, so a loud mix can go over full scale: set `output.limiter` or `output.loudness` |
| More than two channels, layout unnamed | As if they were the usual layout for that many (4 as `4.0`, 6 as `5.1`, 8 as `7.1`), so every channel is in the mix. `check` warns with `unnamed_channels`: a field recorder writes a microphone on each channel, and they are meant to be picked |

The downmix of a named layout follows the standard so that a clip from a
camera, a film or a game capture keeps its dialogue in the middle at the
level it was mixed at, and `check` says nothing about it.

### Picking channels

`audio.channels` also picks channels of the source, as they are, by number
from 1 or by name where the file names its layout:

| `channels` | Plays |
|---|---|
| `3` | Channel 3 on both sides, at its level: the lavalier on channel 3 of a recorder |
| `"center"` | The centre channel on both sides: the dialogue of a 5.1 mix |
| `[1, 2]` | Channel 1 on the left, channel 2 on the right; `[2, 1]` swaps them |
| `["surround_left", "surround_right"]` | Those two, as left and right |

Names: `front_left`, `front_right`, `center`, `lfe`, `surround_left`,
`surround_right` (the side channels where the layout has them, as in
`5.1(side)` and `7.1`, otherwise the back ones), `back_left`, `back_right`.
A number or name the source does not have is refused (`unknown_channel`),
with the channels it has. `stereo`, `left`, `right`, `mono` and `swap` keep
their meaning: they work on the source's stereo, a mixdown for a source of
more channels.

```json
{"id": "lav", "asset": "recorder", "start": 0, "duration": 30,
 "audio": {"channels": 1}}
```

### Audio streams

A file can hold several audio streams: a second language, a commentary, or
the microphone a screen recorder (OBS, for one) keeps apart from the desktop
sound. A clip plays the main one (the one FFmpeg picks, usually the first or
the one marked default) unless `audio.stream` names another by its number
from 1, as `probe` lists them; `channels` then picks channels of that
stream. To hear two streams, put the asset on two audio tracks, each clip
with its own `stream`. A stream the file does not have is refused
(`unknown_stream`); a clip of a file with several that does not say which
gets an `unchosen_stream` warning.

```json
{"id": "game", "kind": "audio", "clips": [{"id": "g", "asset": "obs", "start": 0, "duration": 60, "audio": {"stream": 1}}]},
{"id": "mic", "kind": "audio", "clips": [{"id": "m", "asset": "obs", "start": 0, "duration": 60, "audio": {"stream": 2}}]}
```

### Mono output

`"output": {..., "channels": "mono"}` delivers the sound in one channel,
as podcasts and voice notes often are. The mix is made as always (pan,
ducking, every track's processing), then each sample is half the sum of
its left and right, and only then brought to `output.loudness` and limited,
so the loudness is measured on what is delivered and the limiter holds on
the summed sound. Half the sum keeps a sound in the middle (the same on
both sides) at its level; a sound on one side only comes out 6 dB down; a
mono source, which plays 3 dB down on each side, comes out 3 dB down. With
a loudness target that does not matter. A mono file is measured as one
channel, so the same target sounds about 3 dB quieter played on two
speakers than a stereo mix: podcast guidelines ask for −16 LUFS stereo
and −19 LUFS mono for that reason.

Every output that has sound writes one channel: AAC in MP4 and MOV, WAV,
FLAC, MP3, Opus and Vorbis. `check` leaves out `mono_side` (a one-sided
source is not missing on one side once both are summed), and an audio
visualizer shows the summed sound.

### Surround output

There is none yet: the mix, ducking, the limiter, the loudness meter and
every effect work on two channels. A 5.1 delivery would need clips and
tracks placed in the six channels (dialogue in the centre, an LFE send),
loudness weighted per BS.1770 over five channels, and a limiter linked
across six; copying the stereo mix into six channels would not be one.

## Sound effects

Clips and tracks each take an `audio` object. A clip's processes its own
sound (for a clip that plays a composition, the composition's whole sound;
clips inside can have their own); a track's processes the sum of its clips.
Every part is off when omitted, so a project without `audio` sounds exactly
as it did before.

```json
{"id": "voice", "kind": "audio",
 "audio": {"compressor": {"threshold_db": -24, "ratio": 2}, "reverb": {}},
 "clips": [{"id": "talk", "asset": "interview", "start": 0, "duration": 30,
            "audio": {"denoise": {}, "channels": "left", "highpass": 80,
                      "eq": [{"kind": "peak", "freq": 3000, "gain_db": 2, "q": 1}],
                      "gate": {"threshold_db": -45}, "compressor": {},
                      "pan": -0.2}}]}
```

### Processing order

The order is fixed. For each clip: its source (the `stream` and channels
it picks, made stereo) at its `speed` and `pitch` →
`denoise` → `channels` → `highpass` → `lowpass` → `eq` bands in order →
`gate` → `compressor` → `gain_db`, fades and the crossfade (the
transition's or the clip's own, see [Fades and crossfades](#fades-and-crossfades))
and a `split` → `pan`. Then, on each track, the clips' sum → the track's
`highpass` → `lowpass` → `eq` → `gate` → `compressor` → `delay` → `reverb`
→ ducking; then the tracks are added, summed to mono for a mono output,
brought to `output.loudness` and limited. In a transition or a crossfade each clip goes through its own
chain, denoiser included, before the two are crossfaded; a clip heard past
the edges of its picture (the half of a crossfade outside it, or a J- or
L-cut) goes through it there too. A clip's chain starts from silence where
it is first heard (its denoiser from the source just before, see
[Denoise](#denoise)); a track's at the start of the timeline (inside a
composition, where the clip that plays it starts).

Denoise comes first so the gate, EQ and compressor work on clean sound
(a compressor raises the noise in the pauses; a gate opens on it). Delay
and reverb come last, after the dynamics, so echoes and the room are not
squashed by the compressor, and before ducking, so music ducked under a
voice takes its reverb down with it. They are on tracks only: one space
for all the clips of a track, whose tails overlap as they would in a
room, and they hear the clips already crossed over, so a crossfade or a
split edit sounds in the same room as the rest. To echo a single word, put
that clip on a track of its own.

### Settings

| Field | Meaning |
|---|---|
| `audio.denoise` | Clips that play an asset only. Lowers a steady background noise, see below |
| `audio.channels` | Clips only. `stereo` (default) as recorded; `left` or `right` plays that channel on both sides (a microphone recorded on one channel); `mono` the average of both; `swap` exchanges them. Or channels of the source by number or name, see [Picking channels](#picking-channels) |
| `audio.stream` | Clips that play an asset only. Which audio stream of the file plays, from 1; the main one when omitted, see [Audio streams](#audio-streams) |
| `audio.pan` | Clips only. Balance from `-1` (left only) to `1` (right only), default `0`. The side panned toward stays as it is; the other is lowered along a quarter sine, 3 dB down at ±0.5 and silent at ±1. A stereo source loses the far channel at ±1; use `channels` first to keep both. Can be animated |
| `audio.highpass` | Cuts below this frequency in Hz (rumble, handling noise): a 12 dB/octave Butterworth, −3 dB at the cutoff |
| `audio.lowpass` | Cuts above this frequency in Hz (hiss), likewise |
| `audio.eq` | A list of bands, each `{"kind", "freq", "gain_db", "q"}`: `kind` is `peak` (default), `low_shelf` or `high_shelf`; `gain_db` −24 to 24; `q` 0.05 to 20, default 0.707 |
| `audio.gate` | A noise gate, see below |
| `audio.compressor` | A compressor, see below |
| `audio.delay` | Tracks only. Echoes, see below |
| `audio.reverb` | Tracks only. A reverb, see below |

Frequencies must be above 0 and below half of `output.sample_rate`; filters
are standard biquads (RBJ Audio EQ Cookbook) computed at that rate.

### Gate

While the peak level stays below `threshold_db` (default `-50`)
for longer than `hold` seconds (default `0.1`), the sound is lowered by
`range_db` (default `-40`; `-100` is silence) over `release` seconds
(default `0.15`); it opens again over `attack` seconds (default `0.002`) as
soon as the level rises above. Both channels get the same gain. It is a
gate, not a denoiser: it quiets the noise in pauses between words, and
leaves the noise under the words as it was.

### Compressor

Lowers the sound by how far its peak level is above
`threshold_db` (default `-20`): each dB above comes out as `1 / ratio` dB
(default `3`), with a soft knee `knee_db` wide (default `6`; `0` is hard).
It reacts over `attack` (default `0.01`) and recovers over `release`
(default `0.15`) seconds, then adds `makeup_db` (default `0`; `output.loudness`
usually does that job). Stereo-linked, so the image does not move. `{}` suits
speech.

### Denoise

Takes a steady background noise out of a recording: room hiss, a fan, air
conditioning, hum, the hiss of a cheap microphone. The gate only quiets the
pauses; denoise also cleans what is under the words.

| Field | Meaning |
|---|---|
| `denoise.amount` | From `0` (off) to `1`, default `0.5`. The noise comes down by up to `amount` × 40 dB: 20 dB at the default |
| `denoise.profile` | `[start, end]`, a stretch of the source in its own seconds that holds only the noise (at least 0.05 s). When omitted the noise is measured on the quietest tenth of the source |

It is a spectral denoiser: the sound is cut into 21 ms frames overlapping
by 75% (Hann windows; 1024 samples at 48 kHz), each frame's frequencies get
a gain, and the frames are added back. The gain of each frequency is a
Wiener gain from a decision-directed estimate of its signal-to-noise ratio
(Ephraim–Malah): what the previous frame kept counts for 98%, so a lone
noise peak does not pop out as a chirp ("musical noise"). The noise is
over-estimated by `1 + amount`, the gains are smoothed across neighbouring
frequencies, and no gain goes below the floor `amount` sets, so what is
left of the noise is a quieter, even hiss rather than a gurgle. Both
channels get the same gains, so the stereo image stays put.

The noise is measured once per source file, as heard at
`output.sample_rate`, and kept in `.dukcut/analysis` next to the file
(like [`cut_silences`](editing.md)). It belongs to the source, not to the
clip: a clip sounds the same in a full render and a `--range` render, and
after it is moved or trimmed. Without `profile` it is the mean spectrum of
the quietest tenth of the source's frames (digital silence left out),
which is the noise when the recording has pauses. In a recording with
none (music, a voice over a constant bed), the quietest tenth holds sound
too, and it would be taken for noise: name a stretch with `profile`.

The denoiser's output is a frame late; the clip reads that far ahead in
its source and the delay is taken back, so the sound stays where it was to
the sample, with the picture and the other tracks. It starts on the 85 ms
of source before the clip is first heard, so a cut between two clips of
the same recording sounds as one piece (on silence when the clip plays its
source at another speed or backwards). A clip heard past its picture's
edges, in a crossfade or a split edit (see
[Fades and crossfades](#fades-and-crossfades)), is denoised there too,
from where its sound starts. `amount` `0` leaves the sound exactly as it
was.

At the default, a voice with a steady hiss loses about 18–20 dB of it in
the pauses and keeps its level within 0.1 dB. Above about `0.7`, speech
starts to sound thin and watery, more so the louder the noise was next to
it; the floor at `1` (40 dB) is for noise far below the voice. Hum is
taken down like any steady noise; when only hum is left, narrow `eq` cuts
at its frequency and harmonics finish the job (see the recipe in the
skill). Denoise cannot take out what changes: traffic, voices in the
background, music.

### Delay

Echoes: the sound comes back after `time` seconds, and again every `time`
seconds, each echo `feedback` times as loud as the one before.

| Field | Meaning |
|---|---|
| `delay.time` | Seconds between echoes, from `0.01` to `5`, default `0.25` |
| `delay.feedback` | Each echo's level next to the one before, from `0` (a single echo) to `0.95`, default `0.35` |
| `delay.mix` | From `0` (only the dry sound) to `1` (only the echoes), default `0.3`: the dry sound plays at `1 - mix`, the first echo at `mix` |
| `delay.ping_pong` | `true`: both channels together echo left, then right, then left. Default `false`: each channel echoes on its own side |

### Reverb

Puts the track in a room: an algorithmic reverb, eight damped comb filters
and four all-passes per side (after Freeverb), the right side's slightly
longer than the left's, so it is stereo. Each comb's feedback is set from
its length so the reverb dies away by 60 dB in `decay` seconds. Nothing in
it is random or modulated: the same sound gives the same samples. `{}` is a
small room, subtle on a voice.

| Field | Meaning |
|---|---|
| `reverb.mix` | From `0` (only the dry sound) to `1` (only the reverb), default `0.15`: the dry sound plays at `1 - mix` |
| `reverb.decay` | Seconds to die away by 60 dB (RT60), from `0.1` to `10`, default `0.6`: `0.3` a small room, `1` a hall, `3` a cathedral |
| `reverb.damping` | From `0` (a bright, hard space) to `1` (a dark, soft one), default `0.5`: how much faster the highs die away |
| `reverb.pre_delay` | Seconds between the dry sound and the start of the reverb, from `0` to `0.5`, default `0.01`; `0.02`–`0.03` keeps a voice in front of its room |

### Tails

A delay's echoes and a reverb ring on after the sound that made them, past
the end of the clip, across gaps and under the next clip of the track,
until they die away: they are part of the track's sound like any other, so
ducking hears them, `output.loudness` and `check` measure them, and a
visualizer of the track shows them. A `--range` render mixes from the
start of the timeline (see above), so a range in a tail sounds exactly as
it does in a full render.

The sound stops where the timeline does, and the timeline ends with its
last clip: a tail after the last sound is cut off. `dukcut check` says so
with `tail_cut` when less than half the tail fits; let the picture run on
(a longer last clip, or a still) for the rest. Inside a composition, a
track's tail stops where the clip that plays the composition ends.

`dukcut check` and `output.loudness` measure the processed mix.

## Syncing recordings

Two recordings of the same moment start at different times: a camera with a
poor built-in mic and a separate recorder or lavalier with the good sound,
two or three cameras filming one interview, a screen recording and a webcam
recorded by different programs. dukcut lines them up by their sound, to the
sample, and writes the result into the project as ordinary `start` and `in`
values.

```bash
dukcut sync recorder.wav cam_a.mp4 cam_b.mp4
# cam_a.mp4  starts 2.2101 s after recorder.wav (confidence 0.91, 612.0 s shared)
# cam_b.mp4  starts 0.8350 s before recorder.wav (confidence 0.87, drift +14.2 ppm, 640.3 s shared)
```

`dukcut sync FILE_A FILE_B [FILE_C …]` measures when each file after the
first starts against the first (negative: it started earlier), with a
confidence from 0 to 1. Below 0.4 the files share no sound, and the answer
says "no match" rather than an offset (`--json` still gives the best guess,
with `matched: false`). A short clip is found inside a long recording; the
files may have any sample rate and channels, and one with no audio stream is
refused (exit 2, `no_sound`).

The `sync` edit does the same on clips and moves them:

```bash
# Dual-system sound: the recorder stays, the camera moves, its sound is muted.
dukcut edit project.json '{"op": "sync", "clips": ["cam", "recorder"], "reference": "recorder", "mute": "others"}'
# Multicam: every camera, each on its own track, lined up to one master sound.
dukcut edit project.json '{"op": "sync", "clips": ["recorder", "cam_a", "cam_b", "cam_c"], "mute": "others"}'
```

| Field | Default | What it does |
|---|---|---|
| `clips` | | The clips to line up, all on one timeline, each playing a media file forwards at a fixed speed |
| `reference` | the first of `clips` | The clip that stays where it is |
| `adjust` | `"start"` | `"start"` moves each other clip on the timeline and keeps what it plays; `"in"` keeps it where it is and changes what it plays. Either way a clip that would begin before its file does, or run past its end, is shortened to what both cover |
| `mute` | `"none"` | `"others"` mutes every clip but the reference, `"reference"` the reference |
| `min_confidence` | `0.4` | Below this the edit is refused (exit 2), with the confidence it found |
| `force` | `false` | Takes the best match however unsure |
| `drift` | `false` | Also takes out the drift between the clocks (see below) |

Clip `start`s fall on frames; what is left over, up to half a frame, goes into
the moved clip's `in`, which is not rounded, so its sound lines up to the
sample and its picture to the frame. The notes give each clip's offset,
confidence and drift, and what it changed.

**Clips already cut into pieces.** `{"op": "sync", "asset": "cam", "with":
"recorder", "track": "sound"}` gives every clip that plays the asset `cam` (the
pieces left by `cut_ranges` or `cut_silences`) a clip of `recorder` on the
track `sound`, at the same place and length, playing the same moment. Each is
called `<clip>_recorder`. `"mute": "reference"` mutes the camera's pieces.

The usual order is the other way round: sync first, then cut. Cuts
(`cut`, `cut_ranges`, `cut_silences`) remove a stretch of time from every
track at once, so clips lined up on separate tracks stay lined up through
them:

```bash
dukcut edit project.json '{"op": "sync", "clips": ["cam", "recorder"], "reference": "recorder", "mute": "others"}'
dukcut edit project.json '{"op": "cut_silences", "track": "sound"}'    # listens to the recorder, cuts both
```

### How it is found

Each file's sound is mixed to one channel at 8 kHz and reduced to how its
loudness rises (the onsets of syllables, steps, claps) in four frequency
bands, 200 times a second: that is the same in a far camera mic with room
echo and noise as in a close mic, whatever their gain. This is kept in
`.dukcut/analysis` beside the file, so syncing it again does not decode it
again. The two files' onsets are cross-correlated over every possible offset
at once with an FFT; the best offset is the match, and how far it stands
above the next best one (at least a tenth of a second away), and above the
correlation's spread, is its confidence. The offset is then refined on the
sound itself at 16 kHz, on up to 10 seconds around it, with GCC-PHAT (a
cross-correlation whitened so the room's colouring drops out), to a fraction
of a sample.

Syncing two 10-minute files takes a few seconds the first time, mostly to
decode them; two 60-minute files about half a minute (about 12 seconds once their analysis is kept).

### Limits

- **Drift.** Two devices at a nominal 48 kHz differ by tens of millionths
  (ppm): over an hour that is several frames. Where the files share at least
  20 seconds, the offset is measured near the start and near the end of what
  they share, and the difference is reported as `drift_ppm`. Without `drift`,
  a moved clip is lined up exactly at its middle and the notes say how many
  frames apart its ends drift. With `"drift": true` the clip also gets a
  `speed` such as `1.000014` and `pitch: "shift"`, which resamples its sound
  (no stretching artefacts) to keep it lined up all along. A clip with a
  speed other than 1 is never stream-copied, so leave it off for short
  recordings where the drift is under a frame.
- **No shared sound.** Files that recorded different moments, or one that
  is silent, are reported as no match and the edit refuses them. A file
  whose sound is mostly a steady noise matches poorly.
- **Repeating sound.** Music that loops, a metronome or a repeated jingle
  sound the same at each repeat, so a match at the wrong repeat is as good
  as the right one. The confidence then comes out low; trim the clips to a
  stretch with speech or other sound that does not repeat, or give the
  offset by hand.
- **Clips that cannot be followed.** Clips with a speed ramp, a freeze or
  played backwards, compositions, and clips on different timelines are
  refused.
- Each file's times are those its sound is played at everywhere else in
  dukcut: from the first sample of its audio stream.

<!-- nav -->

---

[← Compositions](compositions.md) · [Contents](README.md) · [Editing a project →](editing.md)
