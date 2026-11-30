# Transcripts

Edit speech like text: write down what is said, find a quote or every "um"
at its time on the edited timeline, cut it out, and caption the result.

A transcript is what is said in one media file, word by word, in that
file's own time. dukcut keeps it in a JSON file of its own beside the
media, and an asset names it with `transcript`. Then `dukcut words` reads
what is said *on the timeline*, through every cut, `in`, speed, ramp and
composition, so an agent can find a quote, cut a topic or drop filler words
by their timeline times, and `dukcut subtitles` can caption the edited
video.

```bash
dukcut transcribe media/talk.mp4                        # speech recognition (needs the whisper feature)
dukcut transcribe media/talk.mp4 --import talk.srt      # or convert one made elsewhere
dukcut correct media/talk.mp4 --replace 'de grefg=TheGrefg'   # fix a word recognition got wrong
dukcut edit project.json '{"op":"set_asset","id":"talk","fields":{"transcript":"media/talk.mp4.transcript.json"}}'
dukcut words project.json                               # what is said, line by line, at timeline times
dukcut words project.json --find "pricing" --find "um"  # where, with the clip that says it
dukcut edit project.json "$(dukcut words project.json --fillers --cut)"   # cut every um and uh
dukcut subtitles project.json                           # captions from the words on the timeline
dukcut subtitles project.json --export out/talk.srt     # or a subtitle file of them, to upload beside the video
```

## Making a transcript

`transcribe` writes `<media>.transcript.json` next to the media (`-o` for
another place):

```
$ dukcut transcribe jfk.wav --model ggml-tiny.en.bin
transcript  jfk.wav.transcript.json  2 segments, 22 words to 10.740s, language en
origin      whisper.cpp ggml-tiny.en.bin
     0.000  And so my fellow Americans ask not what your country can do for you
     7.960  ask what you can do for your country.
```

With `--import FILE` it converts instead of listening: whisper.cpp's JSON
(`whisper-cli -oj`, or `-ojf` for word times, whose sub-word tokens are
joined into words), OpenAI Whisper's JSON (the API's `verbose_json` with
word timestamps, or the `whisper` command's `--word_timestamps True
--output_format json`; faster-whisper and WhisperX write the same shape),
`.srt` and `.vtt`. Subtitles and segment-only JSON have no word times, so
their words are **estimated**: each gets a share of its cue as long as its
text, is marked `"estimated": true`, and the answer says how many. Cutting
on an estimated word is a guess; look at the result.

## Speech recognition

A build with the `whisper` feature (see [Build](building.md#build)) recognizes speech
itself with whisper.cpp. dukcut does not download models; get one from
[huggingface.co/ggerganov/whisper.cpp](https://huggingface.co/ggerganov/whisper.cpp):

```bash
curl -LO https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin   # English, 148 MB
dukcut transcribe talk.mp4 --model ggml-base.en.bin     # or set DUKCUT_WHISPER_MODEL
```

`ggml-tiny.en.bin` (75 MB) is faster and rougher; `ggml-base.bin`,
`ggml-small.bin` and up understand other languages too. Options:
`--language es` (detected by default; English for `.en` models),
`--threads N` (up to 8 by default), `--translate` (write English instead),
`--prompt TEXT` (words to expect, spelled as they should be written).
Names are what recognition gets wrong most: put the proper names, brands
and jargon said in the recording in `--prompt` (`--prompt "TheGrefg,
Ibai, reto del agua"`), or a name comes out as whatever it sounds like
("De Grefuna"). It steers spelling only; it is not a script to follow.
What it misses, `dukcut correct` fixes afterwards (see
[Correcting a transcript](#correcting-a-transcript)).
Recognition takes a while (minutes for minutes of sound on a CPU, more
with the large models): it shows how far it has got and for how long on
stderr, rewritten in place every second on a terminal, otherwise a line
every tenth of the way and at least every half minute, and ends with the
real-time factor (seconds of work per second of sound). stdout, and so
`--json`, is untouched.
The sound is decoded to 16 kHz mono with dukcut's own reader, so any file
it can play works. Word times come from whisper's token alignment (DTW
for the official model files, recognized by name), then each word's edges
are pulled out of the silence around it: a word whose time holds a pause
of 0.18 s or more (often with the previous word's tail, a breath or a
click before it) starts after the last such pause, and ends before one it
trails into, while a shorter stop inside a word stays in it. They are good to a few
hundredths of a second on clear speech, coarser with noise or music
underneath. Leave a little air when cutting.

## Correcting a transcript

Recognition still gets some words wrong. `--prompt` is the first remedy,
since it fixes them as they are recognized. `correct` is the second: it
rewrites the words of a transcript already written.

```bash
dukcut correct talk.mp4 --unsure                        # the words recognition was least sure of
dukcut correct talk.mp4 --replace 'de grefg=TheGrefg' --replace 'maljugada=mala jugada' --dry-run
dukcut correct talk.mp4 --replace 'de grefg=TheGrefg' --replace 'maljugada=mala jugada'
dukcut correct talk.mp4 --replace 'um='                 # remove every "um"
```

```
$ dukcut correct talk.mp4 --replace 'de grefg=TheGrefg' --replace 'maljugada=mala jugada'
    12.340  de Grefg, -> TheGrefg,
    48.020  maljugada. -> mala jugada.
corrected  talk.mp4.transcript.json  2 replacements
note  captions added with `dukcut subtitles` before this keep the old spelling: ...
```

The first argument is the transcript, or the media file whose
`<media>.transcript.json` is beside it. Each `--replace 'FROM=TO'` is a
rule, applied in the order given, each to what the one before wrote.
FROM is one or more words said in a row, matched as `words --find`
matches them: case and punctuation do not matter, and a match may run
across segments. TO is written as given, so it is the authority on
spelling and capitals. The punctuation of the old words (`Grefg,`, `¿que?`)
stays around the new ones, unless TO has its own. An empty TO (`'um='`)
removes the words. Matches of one rule do not overlap.

The new words take the times of the old ones:

| Old → new | Times |
|---|---|
| As many words | Each keeps its own |
| One word (a merge: `de Grefg` → `TheGrefg`) | From the first old word's start to the last one's end |
| Any other number (a split: `maljugada` → `mala jugada`) | That stretch shared out by the length of the words, marked `"estimated": true` |

New words have no `probability`, since recognition did not give them. They
go into the segment of the first word they replace, and a segment's `text`
is rebuilt from its words. A segment left with no words is removed.

A rule that matches nothing is reported (`not found` on a line; `count`
`0` in `--json`) and is not an error: the exit status is 0 whenever the
rules can be read. A rule without `=`, or with no word in FROM, is
`invalid_argument` (exit 2), and nothing is written. The file is written
only when something was replaced (or with `-o`): to a file beside it,
read back as a transcript, then put in its place. `--dry-run` writes
nothing; `-o OUT` writes the corrected transcript to OUT and leaves the
original as it is.

`--json` answers `file`, `output`, `saved`, `replacements`, `rules` (each
with `from`, `to` and its `count`), `changes` (each with `rule`, its index
in `rules`, and `start`, `end` in seconds of the media file, `from`, `to`)
and `notes`.

`--unsure [P]` changes nothing. It lists the words recognized with a
probability under P (0.5 by default), each with its time, its probability
and up to three words before and after it, to know where to look. Put
TRANSCRIPT before it, or it is taken for P. Its `--json` answer has
`file`, `below`, `rated` (words with a probability at all; imported
subtitles have none) and `words`, each with `text`, `start`, `end`,
`probability`, `before` and `after`.

Captions already added with `dukcut subtitles` hold their own copy of the
words and keep the old spelling. To redo them, remove their track and add
them again:

```bash
dukcut edit project.json '{"op":"remove_track","id":"subs"}'
dukcut subtitles project.json
```

## The format

```json
{
  "version": 1,
  "language": "en",
  "origin": "whisper.cpp ggml-tiny.en.bin",
  "segments": [
    {"start": 0.0, "end": 7.96, "text": "And so my fellow Americans ask not",
     "words": [{"text": "And", "start": 0.33, "end": 0.76, "probability": 0.667},
               {"text": "so", "start": 0.76, "end": 1.06, "probability": 0.972}]}
  ]
}
```

| Field | Meaning |
|---|---|
| `version` | Always `1` |
| `language` | As the recognizer names it, usually a code such as `en`; optional |
| `origin` | What made it; optional |
| `segments` | Stretches of speech in order: `start`, `end` (seconds in the media file), `text` and `words` |
| `word.text` | The word with the punctuation that follows it (`Americans,`) |
| `word.start`, `word.end` | Seconds in the media file |
| `word.probability` | How sure the recognizer was, `0` to `1`, when it says |
| `word.estimated` | `true` when the times were guessed from the segment's |

`dukcut schema --transcript` prints its JSON Schema. A transcript an asset
names is read when the project is: a missing file is `transcript_unreadable`
and a malformed one `invalid_transcript`, each at
`/assets/<id>/transcript`. It never changes what is rendered, so it does not
affect the cache or stream copy.

## Words on the timeline

```
$ dukcut words project.json
    0.500  c1  Hello everyone, um welcome to the show.
    4.100  c2  Today we talk about pricing.
    5.300  c2  Uh, pricing matters.
$ dukcut words project.json --find um --find pricing
    2.000-2.300  c1  um
    4.800-5.100  c2  pricing.
    5.500-5.700  c2  pricing
3 matches
```

Each line starts at its first word's timeline time and names the clip
saying it (`outer/inner` inside a composition); a line breaks at a pause,
at the end of a sentence and where the clip changes. A clip says the words
of its own source range, from `in` as far as its `speed` (or speed ramp)
takes it, between its first and last frame; a word cut by an edit belongs
to the clip that has its middle, with its times kept inside that clip, and
is marked `partial`. Frames a clip plays into a neighbour's transition add
nothing, so no word is listed twice. Muted clips, freeze frames
(`speed: 0`), clips of an asset without sound and clips playing a muted
composition are not heard, and the words of a clip played backwards
(negative `speed`) cannot be made out: their words are left out and listed
as `unheard`, with the reason `muted`, `frozen`, `no sound` or `reversed`. The picture and sound of one
recording on two tracks say each word once.

`--range START:END` and `--clip ID` narrow it; `--find PHRASE`
(repeatable) matches words in a row, ignoring case and punctuation, even
across a cut. `--fillers` adds the hesitation sounds of the transcript's
language (see [Cutting by words](#cutting-by-words)). `--json` gives every
word with its timeline `start`/`end`, `clip`, `track`, `asset`,
`source_start`/`source_end`, `probability`, `estimated` and `partial`,
grouped `lines`, and `unheard` clips; with `--find` or `--fillers`,
`matches` each with `phrase`, `start`, `end`, `clips`, `text`, its `words`,
`previous_end`/`next_start` (where the words said just before and after it
end and start, also when `--range` or `--clip` leaves them out) and `cut`,
what `--cut` would take for it; then `op` and `removed`, null without
`--cut`, and `notes`.

## Cutting by words

`--cut` turns what `--find` and `--fillers` found into the edit that
removes it: one `cut_ranges` operation, printed alone on stdout so it goes
straight to `dukcut edit`. How many matches and how many seconds go, and
any notes, are on stderr.

```bash
dukcut words project.json --fillers                     # look at them first
dukcut edit project.json "$(dukcut words project.json --fillers --find 'you know' --cut)"
```

```
$ dukcut words project.json --find um --find uh --cut
{"op":"cut_ranges","ranges":[[2.0,2.6],[5.3,5.5]]}
cut  2 matches in 2 range(s), 0.800s out of every track
```

Each match is cut with the shorter of the two pauses around it, so the
longer one stays between the words on either side and the speech keeps
its breathing. When the pause before it (from where the word before ends
to its start) is shorter than the pause after it, or as long, the cut runs
from the end of the word before to the end of the match; otherwise from
the start of the match to the start of the word after. A side with no
word next to it (the start or end of the speech), or where the next word
is another clip's (a cut, or another voice on another track), has no pause
to take, so only the other one is taken, or none. A cut never reaches into
a word on either side. `--pad SECONDS` (0 by default) keeps at least that
much air between a cut and each word that stays, shrinking the cut, never
growing it; a cut it leaves nothing of is dropped and a note says where.
Matches whose cuts touch or overlap (`um uh`) become one range.

`--fillers` looks for hesitation sounds as if each were given with
`--find`, by the `language` of the transcript each word comes from:

| Language | Fillers |
|---|---|
| English (`en`, `en-US`, `english`) | um, uh, uhm, er, erm, hmm, mm |
| Spanish (`es`, `spanish`) | eh, em, ehm, mmm |
| Any other, or none | um, uh, eh, mm, hmm (a note says which transcripts) |

A filler matches however drawn out it is written (`Ummm,`, `uhh`,
`eeeh`): runs of one letter count once. The lists are short on purpose.
Words that are fillers only sometimes ("like", "so", "you know", "este",
"o sea", "bueno") are left out: read the matches, then add the ones that
are filler with `--find`. Without `--cut`, `--fillers` lists matches as
`--find` does.

The ranges are timeline times from before the edit, which is what
`cut_ranges` takes. It removes each stretch from **every track** (music,
b-roll, captions too) and closes the gap. Words whose times are a guess
(`estimated`, or `partial`: an edit cut into them) are cut too, and a note
counts them; listen to those cuts. When nothing is found (or `--pad`
leaves nothing), `--cut` prints no operation and exits with status 1, so
`dukcut edit` is not run with an empty one. With `--json` the answer is
the `--find` one with `op` and `removed` (seconds) filled in. Afterwards,
`dukcut check` warns of a cut that lands inside a word
(`audio_cut_mid_word`) and notes where the picture of one recording jumps
(`jump_cut`).

Timeline times from `words` also go into edits by hand. To remove many
stretches, use one `cut_ranges`: every range is given in times from before
the edit, overlapping ranges are joined, and the latest is cut first so
the earlier ones stay where they were:

```bash
dukcut edit project.json '{"op":"cut_ranges","ranges":[[2.0,2.6],[5.3,5.5],[41.2,41.6]]}'
```

An array of `cut` operations does the same only when ordered from the
last range to the first; in any other order each cut moves the times of
those after it. Afterwards, `dukcut words` shows the new timeline;
`dukcut subtitles project.json` (no file) captions it from there, which an
`.srt` of the source no longer matches. Subtitles from a transcript break
at a pause of `--pause 0.8` seconds, after a sentence, and at
`--max-chars 42`; `--max-words 3` makes short captions. A caption stays
on screen 0.8 s at least, but never past where the timeline ended before
the captions were added: the last ones are cut short to end with it (one
that would start after it is left out), and the answer's notes say so, so
adding subtitles never lengthens the video.

## Removing silences

`cut_silences` cuts the pauses of what is said in one operation. It reads
where the sound of each clip's file is silent, follows that through the
clip's `in` and `speed` to the timeline, and cuts what it finds as
`cut_ranges` would: from every track, closing the gap.

```bash
dukcut edit project.json '{"op":"cut_silences","track":"voice"}' --dry-run   # what would go
dukcut edit project.json '{"op":"cut_silences","track":"voice"}'
dukcut check project.json
```

```
note  cut 14 silences, 9.840s
```

| Field | Default | |
|---|---|---|
| `track` or `clips` | every track that does not `duck` | Whose sound decides. With several tracks, a stretch is silent only where every one of their clips playing there is |
| `min` | `0.5` | Shortest silence cut, in timeline seconds |
| `keep` | `0.15` | Seconds of each silence left at either side, so a cut pause lasts `2 × keep` |
| `threshold_db` | `-35` | Sound below this level (dB relative to full scale) is silence, as for `dukcut analyze` |
| `range` | the whole timeline | Only the silences within `[start, end]`, which can be markers |

Only silence inside a clip counts: time where no clip of those tracks
plays (a gap, b-roll on its own) is left alone. A silence that starts or
ends the timeline is cut to its edge, with `keep` left on its inner side
only. A word of the asset's transcript is sound however quiet it is, so
no cut reaches into one (words whose times are `estimated` do not count).
Cuts land on frames, leaving at least `keep`; a silence that leaves less
than a frame to cut stays.

A ducked track is music or ambience under the voice: it is never
listened to unless named. Muted clips, freeze frames, pictures, text and
files without sound play nothing, so they decide nothing. Clips whose
sound cannot be followed exactly, a speed ramp or a composition with
sound in it, are not cut into, and the notes name them. A constant speed,
forwards or backwards, is followed exactly. Where a file is silent is
found once and kept in `.dukcut/analysis/` next to it.

When there is nothing to cut, the edit fails with a hint and nothing is
written: lower `min`, or raise `threshold_db` (`-30`) so that quieter
sound counts as silence. For filler sounds (um, uh), use
`dukcut words project.json --fillers --cut` (see
[Cutting by words](#cutting-by-words)).

### Word-by-word captions

`--words` gives each subtitle its words, with when each is said in
seconds from the clip's start, as [captions word by word](text-and-captions.md#captions-word-by-word),
styled by `--style`: `karaoke` (default; the word being said in yellow),
`pop` (words pop in one by one as they are said, the one being said a
little larger), `pill` (a box behind the word being said) or `plain`
(times only, to style by hand). `--active-color '#rrggbb'` sets the color
of the word being said. Short cues suit this: `--max-words 3`.

Every caption takes the same look from `--font` (a family such as
`"Inter Bold"`, or a file relative to the project file; see
[Fonts](text-and-captions.md#fonts)), `--color '#rrggbb'`, `--outline 0.12` (a contour, as a
fraction of the letter height) with `--outline-color`, and `--upper`
(the words in capitals). To restyle captions already there, set one field
of every clip of their track in one edit:

```bash
dukcut subtitles project.json --words --style pop --max-words 3 --no-background \
  --font fonts/Anton.ttf --outline 0.12 --upper
dukcut edit project.json '{"op":"set","track":"subs","fields":{"text.font":"fonts/Inter-Black.ttf","text.karaoke.active_scale":1.15}}'
```

```bash
dukcut subtitles project.json --words --style pop --max-words 3 --no-background --size 0.07
```

With `--use STYLE`, the captions use the project's [style](text-and-captions.md#styles)
of that id (`"text": {"style": "caption", "words": [...]}`) and carry no look
of their own, so the style stays the one place to change it. Only the flags
given on the command line land on the clips, as fields that win over the
style's: `--size`, `--font`, `--color`, `--outline`, `--outline-color`.
`--size` then has no default and no box is added (the style says whether
there is one; `--no-background` cannot be combined with `--use`). With
`--words`, the style's `karaoke` applies, unless `--style` or
`--active-color` is given: then the clips get a `karaoke` of their own
from that preset, which replaces the style's whole. A style that does not
exist is an error (`unknown_style`) before anything is written.

```bash
dukcut edit project.json '{"op":"add_style","id":"caption","fields":{"font":"fonts/Anton.ttf","size":0.07,"outline":0.12,"karaoke":{"entrance":"pop"}}}'
dukcut subtitles project.json --words --max-words 3 --use caption
dukcut edit project.json '{"op":"set_style","style":"caption","fields":{"karaoke.active_color":"#ff3366"}}'   # restyles them all
```

```json
{"id": "subs_2", "start": 2.0, "duration": 1.1, "position": [0, 0.8],
 "text": {"size": 0.07, "words": [{"text": "welcome", "start": 0.0, "end": 0.5},
                                  {"text": "to", "start": 0.5, "end": 0.7},
                                  {"text": "the", "start": 0.7, "end": 0.8}],
          "karaoke": {"entrance": "pop", "active_scale": 1.1}}}
```

The words are the text, so `content` is left out. Words that overlap in the
transcript end where the next starts. Words with estimated times (imported
from `.srt` or segment-only JSON) still work; the answer notes how many there
are (`notes` in `--json`), since their highlighting is a guess. An `.srt` or
`.vtt` file given to `subtitles` has no word times, so `--words` needs a
transcript (`transcribe --import` estimates them) or the timeline.

## Exporting a subtitle file

`--export FILE` writes the subtitles of the edited timeline to a file to
upload beside the video, instead of adding text clips. The extension picks
the format: `.srt` (SubRip) or `.vtt` (WebVTT). The project is not changed
and no history step is made.

```bash
dukcut subtitles project.json --export out/talk.srt               # from the words on the timeline
dukcut subtitles project.json --export out/talk.vtt --from subs   # the text clips of track subs, as shown
dukcut subtitles project.json --export out/hook.srt --range @hook  # one stretch, its times from 0
```

```
$ dukcut subtitles project.json --export out/talk.srt
subtitles  out/talk.srt  42 cues to 183.400s
```

Without `--from`, the cues are made from the words on the timeline exactly
as `dukcut subtitles project.json` makes its captions: the same `--pause`,
`--max-chars` and `--max-words`, the same 0.8 s on screen at least, and
none past the end of the timeline. A file and the captions made with the
same flags have the same cues. `--from TRACK` takes the text clips of a
track instead, each clip's `content` (or its `words` joined) for as long
as the clip is on the timeline, so captions corrected by hand export as
they are shown. `--upper` writes the text in capitals. `--range START:END`
keeps what shows within it, with times from its start, to match a video
made with `render --range`. A cue ends where the next begins at the
latest; times are written to the millisecond.

Flags that style or place clips (`--font`, `--color`, `--size`, `--words`,
`--track`, `--offset`, `--dry-run`, ...) and a subtitle FILE cannot be
given with `--export`. The `--json` answer has `output`, `format`, `cues`,
`end` (where the last cue ends, in seconds) and `notes`.

<!-- nav -->

---

[← Markers and notes](markers-and-notes.md) · [Contents](README.md) · [Beats →](beats.md)
