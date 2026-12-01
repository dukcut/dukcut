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
dukcut transcripts merge ana.wav ben.wav --speaker ana --speaker ben -o both.json   # one mic per person: who says what
dukcut words project.json --dialogue                    # read it as a dialogue
dukcut subtitles project.json --export cues.json        # cues to translate, then check and add the translation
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
`--threads N` (up to 8 by default), `--translate` (write English instead;
see below),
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

`--translate` makes whisper write the speech down in English, whatever
language is spoken; it can translate into English only. The words are
English placed on speech in another language, so their times say where
the sentence is, not where each word is: every word is marked
`"estimated": true`, `language` is `en`, and `origin` says it was
translated. Captions from it are fine by the sentence (`--max-chars`),
not word by word. For any other language, see
[Translating subtitles](#translating-subtitles).

A tinydiarize model (its file name has `tdrz` in it, such as `ggml-small.en-tdrz.bin`;
English only) also marks where the speaker changes. dukcut then gives the
segments the speakers `S1` and `S2`, changing at each turn, all marked
`speaker_unsure`: the turns are heard, but that the next speaker is the
other of two is a guess. Check them with `dukcut words PROJECT --dialogue`
and fix them as in [Speakers](#speakers).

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

## Speakers

A transcript can say who speaks: each segment has a `speaker` (an id such
as `ana`), and `speakers` gives an id the name captions show and, if
wanted, a color or style for their captions (see
[Captions per speaker](text-and-captions.md#captions-per-speaker)). A
segment never holds two speakers. With speakers, `dukcut words` names them,
`--speaker ID` keeps one person's words (for `--find`, `--fillers` and
`--cut` too: cut only the host's "um"s), `--dialogue` prints what is said
turn by turn, and subtitles break where the speaker changes and name them
in subtitle files.

There are three ways to get them, from the most reliable:

**One recording per person** (each with their own mic, the usual podcast
and remote interview): transcribe each file, then merge.

```bash
dukcut sync ana.wav ben.wav                  # ben.wav starts 2.2101 s after ana.wav
dukcut transcribe ana.wav && dukcut transcribe ben.wav
dukcut transcripts merge ana.wav ben.wav --speaker ana --speaker ben --offset ben=2.2101 -o both.json
```

```
speaker  ana  812 words
speaker  ben  944 words
  bleed     14.020  "right." from ana's mic is ben's, dropped
merged  both.json  231 segments
```

`transcripts merge FILE FILE… -o OUT` takes transcripts (or the media files
they are beside), at least two, and one `--speaker ID` per file in their
order. `--offset ID=SECONDS` adds SECONDS to that transcript's times to put
them on the first one's clock: what `dukcut sync FIRST OTHER` says of
OTHER, with its sign ("starts 2.21 s after" is `2.21`, "before" is
negative). Words that would land before 0 are left out and counted. Every
segment gets its file's speaker, and the words are interleaved by time:
a segment is a run of one person's words. Each mic also picks up the other
person, faintly; recognition often writes that down too. When the same
word (case and punctuation aside) is in two transcripts with its middle
within 0.3 s of the other's, it is said once, and it is kept from the
transcript recognition was surer of it in (a word with no `probability`
counts as least sure). This is a heuristic on recognition's confidence,
not a measurement of which mic was louder: read the `bleed` list. The
language is kept when all name the same one. `--dry-run` writes nothing.
The `--json` answer has `output`, `saved`, `segments`, `words` (by
speaker), `bleed` (each with `start`, `end`, `text`, `kept`, `dropped`),
`before_start` and `notes`.

**One file with a person on each channel** (two lavalier mics recorded
left and right, a call recorded as dual mono):

```bash
dukcut correct interview.wav --by-channel ana,ben          # ana on the left
```

Each word goes to the speaker of the channel that is louder while it is
said: the mean level of each channel over the word's time, measured on a
10 ms grid (once, kept in `.dukcut/analysis` beside the file). When one is
not louder by `--margin` dB (6 by default), or both are silent there, the
word still goes to the louder but its segment is marked `"speaker_unsure":
true` and listed in the answer: two people talking at once, or a mic that
hears both about as well. This is a measurement, and it is as good as the
separation of the mics; a mono file has the same sound on both channels,
which the answer's notes point out. TRANSCRIPT must then be the media file
(its transcript is beside it), or give the recording with `--media FILE`.

**One mixed recording** (one mic, or a mixed-down file): telling voices
apart needs a speaker model, which dukcut does not have (beyond the
tinydiarize turns above). Label it by hand, which is quick from a
dialogue:

```bash
dukcut correct talk.mp4 --speaker S1                      # everything, to start
dukcut correct talk.mp4 --speaker S2 --range 12.5:40      # the words said in 12.5-40 s
dukcut correct talk.mp4 --speaker S2 --find "thanks for having me"
dukcut correct talk.mp4 --rename S1=ana --rename S2=ben --name 'ana=Ana Ruiz' --name 'ben=Ben Ortiz'
```

`--speaker ID` gives ID to every word, or to the words whose middle is
within `--range START:END` (seconds of the media file), or to those of
`--find PHRASE` (repeatable, matched as `words --find` matches); with both,
the words found within the range. A segment that now holds two speakers is
split where it changes. `--rename OLD=NEW` renames a speaker everywhere
(NEW must not be taken); `--name ID=NAME` sets the name subtitles and
dialogues show. All of them can be combined with `--dry-run` and `-o`, as
the rest of `correct`; they cannot be combined with `--replace`. Their
`--json` answer has `file`, `output`, `saved`, `labelled`, `relabelled`
(words that had another speaker), `renamed` (segments), `segments`,
`speakers` (by id: `name`, `words`, `unsure`), `unsure` (segments whose
speaker is a guess, each with `start`, `end`, `speaker`, `text`) and
`notes`.

```
$ dukcut words project.json --dialogue
Ana Ruiz 0:00  So, are you ready?

Ben Ortiz 0:02  Sure. Let's go.
```

`--dialogue` prints a paragraph per turn, led by the speaker's name (or
`(unknown)`) and the time; it is also the form to hand to a language
model to label or summarise. Its `--json` answer adds `turns`, each with
`speaker`, `name`, `start`, `end` and `text`.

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
| `speakers` | Optional: by id, `name` (what captions show), `color` (`#rrggbb`, of their captions) and `style` (a project text style for their captions) |
| `segments` | Stretches of speech in order: `start`, `end` (seconds in the media file), `text` and `words` |
| `segment.speaker` | Who says it: an id, in `speakers` or not; optional |
| `segment.speaker_unsure` | `true` when the speaker is a guess |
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

`--range START:END`, `--clip ID` and `--speaker ID` (an id or a name;
repeatable) narrow it; `--find PHRASE`
(repeatable) matches words in a row, ignoring case and punctuation, even
across a cut. `--fillers` adds the hesitation sounds of the transcript's
language (see [Cutting by words](#cutting-by-words)). `--json` gives every
word with its timeline `start`/`end`, `clip`, `track`, `asset`,
`source_start`/`source_end`, `probability`, `estimated`, `partial` and
`speaker`, grouped `lines` (with their `speaker`; a line breaks where the
speaker changes, and the text form names them), and `unheard` clips; with `--find` or `--fillers`,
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
the format: `.srt` (SubRip), `.vtt` (WebVTT) or `.json` (a cue file, to
translate: see [Translating subtitles](#translating-subtitles)). The
project is not changed and no history step is made.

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
latest; times are written to the millisecond. A line longer than 42
characters (16 in Chinese, Japanese and Korean) is broken in two, evenly,
at a space where it has one, since players show lines as they are given.

A cue said by someone, when the transcripts say who speaks, starts with
the speaker's name in capitals in SubRip (`ANA RUIZ: Hello`) and with a
voice tag in WebVTT (`<v Ana Ruiz>Hello`). Read back by `subtitles` or
`transcribe --import`, both give the cue its speaker again; in SubRip a
line counts as named only when the name is in capitals (`OK: fine` would
too). Without speakers, files are written as before. `--from TRACK` exports
text clips, which do not keep a speaker.

With a FILE, `--export` converts its cues (a cue file, a subtitle file or a
transcript) instead of the timeline's, for one subtitle file per language
(see below). Flags that style or place clips (`--font`, `--color`,
`--size`, `--words`, `--track`, `--offset`, `--dry-run`, ...) cannot be
given with `--export`. The `--json` answer has `output`, `format`, `cues`,
`end` (where the last cue ends, in seconds), `language` (the track's, the
file's or the transcripts', when known) and `notes`.

## Translating subtitles

Subtitles in other languages reach more people. Speech recognition
translates into English only (`transcribe --translate`); for any other
language the translator is the agent running dukcut (or a person, or a
service). dukcut gives it the cues with stable ids and times, checks what
comes back, and puts it on the timeline or in subtitle files:

```bash
dukcut subtitles project.json --export cues.json            # 1. cues with ids, times and speakers
# 2. translate each cue's "text" into cues.es.json, keeping everything else; set "language": "es"
dukcut subtitles project.json cues.es.json --check --against cues.json   # 3. check it
dukcut subtitles project.json cues.es.json --against cues.json --track subs_es   # 4a. captions on a track
dukcut subtitles project.json cues.es.json --export out/talk.es.vtt      # 4b. or a subtitle file
```

```json
{"language": "en", "cues": [
  {"id": 1, "start": 0.5, "end": 1.8, "speaker": "ana", "text": "We sold 1,500 units."},
  {"id": 2, "start": 3.0, "end": 3.9, "speaker": "ben", "text": "That is a lot."}]}
```

A cue file is JSON rather than SubRip because it survives a pass through a
language model: each cue is an object, its `id` says which source cue it
translates (numbered from 1; a string of digits reads too), and lines are
`\n` in `text`. A bare list of cues reads as well, and fields a
translator adds are ignored. `--export cues.json` takes the same flags as
any export (`--from TRACK`, `--range`, `--max-chars`, ...).

A cue file given as FILE is checked before anything is added, alone or,
with `--against SOURCE`, as the translation of SOURCE. Errors refuse it
(exit 2, `invalid`, each issue at `/cues/<id>` with a hint); warnings come
back as notes. `--check` checks and adds nothing: its `--json` answer has
`file`, `against`, `cues`, `errors`, `warnings` and `findings` (each with
`code`, `severity`, `id`, `message`, `hint`).

| Code | Severity | Found when |
|---|---|---|
| `cue_missing` | error | A cue of the source has no translation |
| `cue_unknown` | error | A cue's id is not in the source (an invented cue) |
| `cue_duplicate` | error | Two cues have one id |
| `cue_empty` | error | A cue has no text |
| `cue_times` | error | A cue ends before it starts, or starts before 0 |
| `cue_retimed` | warning | Its times differ from the source's by more than a millisecond (fine when deliberate) |
| `cue_speaker` | warning | Its speaker is not the source's |
| `cue_too_fast` | warning | It needs more than 20 characters a second to read (10 in Chinese, Japanese and Korean) |
| `cue_too_long` | warning | It takes more than two lines of 42 characters (16 in Chinese, Japanese and Korean) |
| `cue_digits` | warning | A number written in digits in the source cue is not in it (`1,500` and `1.500` are the same number) |

These are heuristics for a translation that a person would also check:
they catch what goes wrong mechanically (a cue dropped, merged or made up,
a price lost, a line too long to read in its time), not a bad translation.
The reading speeds and line lengths are the usual broadcast guidelines.

Added to a track, the cues keep their times exactly, and the track keeps
the file's `language` (or `--language LANG`) as its `language` field,
which changes nothing rendered; `--use STYLE`, `--use-speaker` and
`--names` work as for any captions, the speakers' names coming from the
project's transcripts. Every caption track is drawn: to render one
language per video, give each language a [variant](variants.md) whose
`ops` remove the other caption tracks; the answer notes when another
language's captions are on the timeline. Captions in a script the caption
font lacks are drawn with a fallback font, which `dukcut check` reports
(`font_fallback`, or `missing_glyph` when no font has them; see
[Fonts](text-and-captions.md#fonts)).

dukcut does not write subtitle streams into the video file; ship the
`.srt`/`.vtt` files beside it, one per language (`talk.es.vtt`), as video
platforms take them.

<!-- nav -->

---

[← Markers and notes](markers-and-notes.md) · [Contents](README.md) · [Beats →](beats.md)
