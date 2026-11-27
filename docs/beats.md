# Beats

Cut to the music: find a song's tempo, beats and bars, see them at their
times on the timeline, mark them, and move cuts onto them.

Cutting to the music means knowing where its beats are. `dukcut analyze`
finds the tempo, the beats, the bars when it can tell them apart, and the
onsets (every hit, note or clap) of a file's sound; `dukcut beats` places
them on the timeline where a clip plays the music; `mark_beats` turns them
into markers and `snap` moves cuts onto them.

## Analyzing a file

```
$ dukcut analyze music.mp3
duration  238.864s
loudness  -10.8 LUFS
tempo     149.9 BPM, confidence 0.49
bars      4 beats a bar, first downbeat 1.230
beats     576 from 0.432 to 230.438
          0.432 0.838 1.230 1.634 2.036 2.433 2.831 3.233 3.639 4.038 4.431 4.835 5.235 5.734 6.134 6.535 ... 560 more
accents   1  0.431
onsets    1644  (--json lists them with their strength)
silence   231.980-238.863  6.883s
```

`--all` lists every beat and accent; `--no-beats` skips the analysis. With
`--json`, `rhythm` has `tempo` (BPM, `null` when there is no steady pulse),
`confidence` (0–1), `tempo_range` (`[slowest, fastest]` when the tempo
drifts by more than 4%, else `null`), `meter` (beats in a bar, or `null`),
`beats` (each `time`, `strength` 0–1, and with bars `bar`, counted from 1
at the first downbeat, 0 before it, and `position` in the bar from 1) and
`onsets` (each `time`, `strength`, and `accent`). All in seconds of the
file.

- **Beats** follow the music: a tempo that drifts (a live drummer, a
  ritardando of a few percent) is followed rather than forced onto a grid.
  The tempo reported is the median spacing of the beats.
- **Bars** are reported only when one beat in every 4 (or 3) is clearly
  and consistently the strongest; otherwise `meter` is `null` rather than
  a guess. Many tracks with an even groove give no bars.
- **Accents** are onsets where the sound gets much louder and stays so,
  at least 4 dB over the next second compared with the two before: a drop,
  a new section, the music coming in. They are the places for the big
  cuts. The strongest onsets of a groove (the kick and snare) are
  `strength` near 1 instead.
- **No steady pulse** (silence, speech, ambient music, rubato) gives no
  tempo and no beats, with a confidence under 0.1; onsets are still listed.

## Beats on the timeline

```
$ dukcut beats project.json --clip song
song  music.mp3  tempo 149.9 BPM, confidence 0.49, 4 beats a bar
bar 19      0.031    0.436    0.830    1.247
bar 20      1.630    2.033    2.431    2.830
bar 21      3.230    3.631    4.030    4.428
bar 22      4.831    5.231    5.631    6.030
bar 23      6.430    6.830    7.228    7.629
bar 24      8.031    8.430    8.830    9.231
bar 25      9.632
25 beats, 75 onsets (--what onsets)
```

Here the clip plays the song from 30 s (`"in": 30`): its first beat on
the timeline, at 0.031, is the downbeat of bar 19 of the file. When there are bars, each
line is one bar; a bar the clip enters partway shows `-` for the beats it
does not play. An `accents` line lists the accents the clip plays.

Times are seconds of the timeline the clip is on (a composition's own,
for a clip inside one), through the clip's `start`, `in`, `speed` (or
speed ramp) and direction: a clip at speed 2 has twice as many beats a
second (`timeline_tempo` in `--json`), one played backwards has them in
reverse, and only the beats the clip plays are listed. `--what bars`,
`accents` or `onsets` lists those instead, `--every 4` every 4th (counted
in the file: beats 1, 5, 9 …), `--range START:END` (seconds or markers)
narrows it. With `--json`: `tempo`, `timeline_tempo`, `confidence`,
`tempo_range`, `meter`, `cached`, `beats` and `onsets`, each with `time`
(timeline), `source` (file), `number` (in the file: the beat's, or the
bar's for bars), `strength`, and `bar`/`position` or `accent`.

The analysis of each media file is kept in `.dukcut/beats/` next to the
project, under a name made of the file's full path, size and modification
time: the first `beats`, `mark_beats` or `snap` on a file analyzes it
(about 2 s for a 4-minute song), later ones read the answer
(`(kept from before)`, `"cached": true`). Changing the file analyzes it
again; deleting the folder is safe. `analyze` itself always analyzes.

## Markers on the beats

```bash
dukcut edit project.json '{"op": "mark_beats", "clip": "song"}'
# + markers bar_19..bar_25 (7 markers) on clip song 0.031-9.632
dukcut edit project.json '{"op": "move_clip", "clip": "c4", "start": "@bar_21"}'
```

`mark_beats` puts markers on the music clip itself, so they stay on the
music's beats when the clip is moved or trimmed. By default it marks the
bars (`bar_N`, numbered as in the file) when they were told apart, and
otherwise every 4th beat (`beat_N`). `"what"` takes `beats`, `bars`,
`accents` or `onsets`; `"every": 2` every 2nd; `"range"` (a `[start, end]`
pair or `"@id"`, as in `cut_ranges`) limits it to a stretch; `"prefix"`
renames them (`"prefix": "song_bar"` makes `song_bar_3`), which a second
music clip needs since ids are unique. Running it again replaces the
clip's markers with that prefix, so it refreshes them after an edit. A
3-minute song has about 90 bars and 360 beats: mark bars, or every 4th
beat, or a range. `describe` lists a series of such markers as one line
(`bar_19..bar_25  7 markers 0.031-9.632 on clip song`) and edits report
them as one change; `dukcut markers` still lists each one.

## Cutting on the beat

```bash
dukcut edit project.json '{"op": "snap", "track": "v1", "of": "song"}' --dry-run
# ~ b duration 1.7 -> 1.6, in 8.0 -> 7.933333, start 2.1 -> 2.033333
# note  cut a|b at 2.100 -> 2.033 (-0.067s), the beat at 2.033
# note  cut c|d at 5.800: stays, moving it -0.167s to the beat at 5.631: clip d has only 0.000s of source before its start
# note  snap: 2 cuts moved, 1 stayed
```

`snap` moves each cut on `track` (where one clip ends and the next
begins) to the output frame nearest the closest beat of clip `of`, if one
is within `within` seconds (default `0.25`). `"clips": ["c2", "c3"]`
instead moves only the cuts at either edge of those clips; `"to"` takes
`bars`, `accents` or `onsets`, and `"every"` as above. Each move is a
rolling edit: the clip before the cut gets longer or shorter at its tail,
the clip after it at its head, and nothing else on the timeline moves.
With `speed`, the source each clip gains or loses follows its speed (or
ramp); a clip played backwards grows at the top of its stretch at its head
and moves its `in` at its tail. A cut stays where it is when the move would
need source a clip does not have, leave a clip shorter than a frame, or
stop a transition from fitting (it needs source on both sides of the cut);
the answer's notes say why, cut by cut. Text, shapes and adjustment clips
have no source and can always grow. Times come from the beats where the
music clip plays them, so `of` must be on the same timeline as the cuts.

`snap` is the quick way; the same by hand is `dukcut beats` for the
times, then `trim` on both clips of a cut (`{"op":"trim","clip":"a","tail":-0.067}`
and `{"op":"trim","clip":"b","head":-0.067}` with `move_clip` for b's
start), or `move_clip` to `@bar_N` markers for clips laid out one by one.

## Accuracy

The analysis is made for music with a clear pulse: drums, a bass line,
anything with regular attacks. On 10 Creative Commons tracks with
published tempos (rock, electronic, dub, a waltz, metal; 77 to 150 BPM),
9 came within 0.5 BPM of the published tempo with confidence 0.32 to 0.58,
and 91–100% of their beats fell within 50 ms of an onset; the ambient
one, without a beat, was off (80 for 60 BPM) at confidence 0.31. Bars
were told apart in 2 of the 10 (one of them the waltz, as 3/4). Click
tracks are found within 20 ms of every beat. Things to know:

- Confidence under about 0.3 means the pulse is weak: listen, or check a
  few beats with `dukcut frame`/`sheet` at their times, before cutting on
  them. Speech, ambient and rubato music give low confidence or no beats.
- Tempo is looked for between 40 and 240 BPM with a preference around
  120, so a very fast or very slow piece may be reported at double or
  half its tempo (174 BPM drum and bass as 87); the beats are then every
  other one, or twice as many, but still on the music.
- Beats may land on the off-beat ("and") of syncopated music. Bars are
  4/4 or 3/4 only, and assume no beat is missing: music with a break
  inside it can number bars wrongly after the break.
- Beat times are within about 10 ms on clean attacks; a cut is placed on
  the nearest frame (33 ms at 30 fps).

### How it works

The sound, mixed to mono at 22.05 kHz, gives a spectral
flux envelope (how much a quarter-octave spectrum grows, every 5.8 ms).
Its peaks are the onsets. Its autocorrelation over 8 s windows, scored
with a 120 BPM prior and against octave errors, gives the tempo and how it
changes. Dynamic programming (Ellis 2007) then finds the chain of onsets
spaced closest to that tempo. It runs in one thread with fixed sizes, so
the same file gives the same beats on every run, using bounded memory
(about 8 bytes per 5.8 ms of sound); a 4-minute song takes about 2 s,
a third of it decoding.

<!-- nav -->

---

[← Transcripts](transcripts.md) · [Contents](README.md) · [Rendering →](rendering.md)
