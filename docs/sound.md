# Sound

dukcut adds up every track's sound, then can duck the music under a voice,
bring the whole mix to a target loudness and keep its peaks from clipping.
Each clip and each track can also have filters, EQ, a noise gate and a
compressor.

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

## Measuring and partial renders

`dukcut check` reports the integrated loudness and peak of the mix as it will
be rendered, and reports `clipping` only where the output would still clip.
`dukcut analyze` reports the loudness of a media file, and its tempo and
beats (see [Beats](beats.md)).

With ducking, the limiter, or any filter, EQ, gate or compressor in `audio`
(of a clip or a track, those inside compositions included), `render --range`
mixes the sound from the start of the timeline so that the range sounds
exactly as it does in a full render;
the loudness gain is always that of the whole timeline. Mixing sound is fast
next to encoding video, but a range near the end of a long timeline waits
for the mix to get there.

## Sound effects

Clips and tracks each take an `audio` object. A clip's processes its own
sound (for a clip that plays a composition, the composition's whole sound;
clips inside can have their own); a track's processes the sum of its clips.
Every part is off when omitted, so a project without `audio` sounds exactly
as it did before.

```json
{"id": "voice", "kind": "audio",
 "audio": {"compressor": {"threshold_db": -24, "ratio": 2}},
 "clips": [{"id": "talk", "asset": "interview", "start": 0, "duration": 30,
            "audio": {"channels": "left", "highpass": 80,
                      "eq": [{"kind": "peak", "freq": 3000, "gain_db": 2, "q": 1}],
                      "gate": {"threshold_db": -45}, "compressor": {},
                      "pan": -0.2}}]}
```

### Processing order

The order is fixed. For each clip: its source at its `speed` and `pitch` →
`channels` → `highpass` → `lowpass` → `eq` bands in order → `gate` →
`compressor` → `gain_db`, fades and the transition's crossfade → `pan`. Then,
on each track, the clips' sum → the track's `highpass` → `lowpass` → `eq` →
`gate` → `compressor` → ducking; then the tracks are added, brought to
`output.loudness` and limited. In a transition each clip goes through its
own chain before the two are crossfaded. A clip's chain starts from silence
where it is first heard; a track's at the start of the timeline (inside a
composition, where the clip that plays it starts).

### Settings

| Field | Meaning |
|---|---|
| `audio.channels` | Clips only. `stereo` (default) as recorded; `left` or `right` plays that channel on both sides (a microphone recorded on one channel); `mono` the average of both; `swap` exchanges them |
| `audio.pan` | Clips only. Balance from `-1` (left only) to `1` (right only), default `0`. The side panned toward stays as it is; the other is lowered along a quarter sine, 3 dB down at ±0.5 and silent at ±1. A stereo source loses the far channel at ±1; use `channels` first to keep both. Can be animated |
| `audio.highpass` | Cuts below this frequency in Hz (rumble, handling noise): a 12 dB/octave Butterworth, −3 dB at the cutoff |
| `audio.lowpass` | Cuts above this frequency in Hz (hiss), likewise |
| `audio.eq` | A list of bands, each `{"kind", "freq", "gain_db", "q"}`: `kind` is `peak` (default), `low_shelf` or `high_shelf`; `gain_db` −24 to 24; `q` 0.05 to 20, default 0.707 |
| `audio.gate` | A noise gate, see below |
| `audio.compressor` | A compressor, see below |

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

`dukcut check` and `output.loudness` measure the processed mix.

<!-- nav -->

---

[← Compositions](compositions.md) · [Contents](README.md) · [Editing a project →](editing.md)
