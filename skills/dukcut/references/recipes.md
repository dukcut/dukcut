# Recipes

## Remove the silences from a recording

```sh
dukcut edit project.json '{"op":"cut_silences","track":"voice"}' --dry-run
# note  cut 14 silences, 9.840s
dukcut edit project.json '{"op":"cut_silences","track":"voice"}'
dukcut check project.json
dukcut sheet project.json -o cuts.png --cuts
```

`cut_silences` finds where the voice's file is silent (below `-35` dB),
follows it through each clip's `in` and `speed` to the timeline and cuts
every silence of `min` 0.5 s or more, leaving `keep` 0.15 s at each side.
Dead air at the very start or end goes whole. Without `track`, every
track that does not `duck` is listened to. Time with no voice clip (a gap,
b-roll alone) is never cut, nor are words of the asset's transcript.
Speed ramps and compositions with sound are not cut into; the notes name
them. Read the dry run's note, then apply. Nothing to cut fails with a
hint: lower `min`, or raise `threshold_db` (`-30`). Pass `range` to work
on one stretch (`"range": [10, 60]` or a marker).

For um and uh, the companion is
`dukcut edit project.json "$(dukcut words project.json --fillers --cut)"`.

The cut removes the time from every track, music and overlays included. Do
the cutting first and add music, titles and logos afterwards.

## Camera and recorder: sync, mute the camera, then cut both

```sh
dukcut sync media/recorder.wav media/cam.mp4
# media/cam.mp4  starts 2.2101 s after media/recorder.wav (confidence 0.91, 612.0 s shared)
dukcut edit project.json '{"op":"sync","clips":["cam","recorder"],"reference":"recorder","mute":"others"}'
dukcut edit project.json '{"op":"cut_silences","track":"sound"}' --dry-run
```

Put the camera clip on a video track and the recorder's on an audio track
(`sound`), both whole files. `sync` moves the camera so the same moment
plays at once (to the sample: the rest of a frame goes into `in`) and
mutes its sound; the recorder stays. Then cut: `cut_silences` listens to
the `sound` track, and every cut removes the time from every track, so
picture and sound stay together. For several cameras list them all with
the recorder (`"clips": ["recorder","cam_a","cam_b"]`, each on its own
track). If the camera was cut already, `{"op":"sync","asset":"cam","with":
"recorder","track":"sound","mute":"reference"}` gives each of its pieces
its stretch of the recorder. A refusal means the confidence was low:
check both recorded the same take; music that loops can match at the
wrong repeat. Over long recordings read the drift in the notes:
`"drift": true` corrects it with a tiny `speed`.

## Two-mic podcast: sync, transcribe each mic, merge, captions per speaker

```sh
dukcut sync media/ana.wav media/ben.wav
# media/ben.wav  starts 0.8350 s before media/ana.wav (confidence 0.87, 640.3 s shared)
dukcut transcribe media/ana.wav && dukcut transcribe media/ben.wav
dukcut transcripts merge media/ana.wav media/ben.wav --speaker ana --speaker ben \
  --offset ben=-0.835 -o media/both.transcript.json
dukcut correct media/both.transcript.json --name 'ana=Ana Ruiz' --name 'ben=Ben Ortiz'
dukcut edit project.json '{"op":"set_asset","id":"ana","fields":{"transcript":"media/both.transcript.json"}}'
dukcut words project.json --dialogue                  # read it; fix a turn with correct --speaker ID --range S:E
dukcut edit project.json '[{"op":"add_style","id":"host","fields":{"color":"#ffd166","outline":0.1}},
                           {"op":"add_style","id":"guest","fields":{"color":"#8ecae6","outline":0.1}}]'
dukcut subtitles project.json --use-speaker ana=host --use-speaker ben=guest
dukcut subtitles project.json --export out/podcast.vtt  # <v Ana Ruiz> voice tags
```

Line the files up first (the `sync` edit, as in the recipe above, with
both mics on audio tracks), so that the merged transcript, in the first
file's seconds, matches the clip that plays it: link it to the asset of
the first file (`ana`), whose clip starts where the timeline's time is that
file's. The offset is what `sync` prints for the second file, with its
sign. Read the `bleed` lines: each is a word the other mic picked up,
kept once by recognition's confidence, which is a heuristic. Two people
talking at once stay two cues: a cue never holds two speakers. With both
people on one stereo file (a lav on each channel), skip the merge:
`dukcut correct media/lavs.wav --by-channel ana,ben`, then look at the
`unsure` stretches. With one mixed mic, label by hand: `--speaker S1` for
all, then `--speaker S2 --range 12.5:40` or `--find "phrase"` for the other
person, and `--rename`.

## Subtitles in Spanish, translated by you

```sh
dukcut subtitles project.json --export out/cues.json          # English cues with ids
# write out/cues.es.json: the same JSON, "language": "es", each "text" translated
dukcut subtitles project.json out/cues.es.json --check --against out/cues.json
dukcut subtitles project.json out/cues.es.json --export out/video.es.vtt
dukcut subtitles project.json --export out/video.en.vtt
```

Translate every cue and only its `text`: keep each `id`, `start`, `end`
and `speaker`, invent no cue and merge none. Keep numbers in digits. Say
it in about as many characters as the original, since the cue lasts as
long: `cue_too_fast` means a viewer cannot read it in its time, so say it
shorter rather than re-timing it. `--check` exits 2 on errors (a cue
missing, invented, doubled or empty) and lists warnings (`cue_digits`,
`cue_too_fast`, `cue_too_long`, `cue_retimed`, `cue_speaker`): fix and
check again until it is clean. To burn the Spanish captions in, add them
as a track (`dukcut subtitles project.json out/cues.es.json --against
out/cues.json --track subs_es`) and render one language per video with a
variant per language whose `ops` remove the other caption track
(`{"op":"remove_track","id":"subs"}`). In a script the caption font lacks
(Japanese, Arabic), `dukcut check` says which font draws it
(`font_fallback`).

## Know what is said

```sh
dukcut transcribe media/talk.mp4                 # writes media/talk.mp4.transcript.json
dukcut transcribe media/talk.mp4 --import talk.srt   # or from a transcript you were given
dukcut edit project.json '{"op":"set_asset","id":"talk","fields":{"transcript":"media/talk.mp4.transcript.json"}}'
dukcut words project.json
#     0.500  c1  Hello everyone, um welcome to the show.
#     4.100  c2  Today we talk about pricing.
```

Speech recognition needs a build with the `whisper` feature and a model
(`--model ggml-base.en.bin` or `DUKCUT_WHISPER_MODEL`); if `transcribe`
says it was built without it, ask for a transcript or subtitles and use
`--import` (whisper.cpp or OpenAI Whisper JSON, `.srt`, `.vtt`). Words
from subtitles have estimated times. Every time `words` prints is a
timeline time, after the cuts, speeds and compositions already made.

## Fix words recognition got wrong

Pass the names said in the recording to `transcribe --prompt` first.
Correct what is still wrong before adding captions, since captions keep
the words they were made with:

```sh
dukcut correct media/talk.mp4 --unsure                 # doubtful words, with their context
dukcut correct media/talk.mp4 --replace 'de grefg=TheGrefg' --replace 'maljugada=mala jugada' --dry-run
dukcut correct media/talk.mp4 --replace 'de grefg=TheGrefg' --replace 'maljugada=mala jugada'
#     12.340  de Grefg, -> TheGrefg,
#     48.020  maljugada. -> mala jugada.
# corrected  media/talk.mp4.transcript.json  2 replacements
```

FROM matches as `words --find` does (case and punctuation aside); TO is
written as given. `not found` means a rule matched nothing: check the
spelling with `dukcut words project.json --find`. Captions added before
the correction keep the old spelling: remove their track
(`{"op":"remove_track","id":"subs"}`) and run `dukcut subtitles` again.

## Cut by what is said

To remove "the part where she talks about pricing", find where it starts
and ends, then look before cutting:

```sh
dukcut words project.json --find "pricing" --json    # every mention, with timeline times and clips
dukcut words project.json --range 40:75              # read around it to find the sentence edges
dukcut edit project.json '{"op":"cut","start":41.2,"end":68.9}' --preview cut.png
```

Cut from the start of the first word to the start of the word after the
last one (its `next_start` in `--find --json`), so the pause that follows
goes too and the next sentence starts cleanly. To find the best quote,
read `dukcut words` (lines are phrases with their start time) and keep
the clip with `trim` or `split`.

## Punch in on the key phrases

A push in on the words that matter is the camera work of a talking head.
Find the phrases, then one `punch_in` per phrase, all in one edit:

```sh
dukcut words project.json --find "never again" --find "half the price" --json
# say 41.20-42.10 and 77.85-79.00
dukcut edit project.json '[{"op":"punch_in","track":"v1","range":[41.2,42.1]},
  {"op":"punch_in","track":"v1","range":[77.85,79],"scale":1.25,"ramp":0}]'
dukcut sheet project.json -o punches.png --range 40:44 --count 12
dukcut frame project.json --at 41.5 -o in.png
```

`range` is the stretch held pushed in: from the first word's start to the
last one's end, so the picture is already in when the phrase begins. It
moves in over `ramp` seconds (0.2) before it and back over `out` after.
On a talk cut into pieces by `cut_silences`, give the track: across a cut
the picture stays in. Mark the phrases first (`add_marker` with a
`duration`) and `"range": "@phrase"` keeps working after later cuts.
`"to": [0.3, -0.2]` pushes in on a point of the frame, such as a face off
the centre, which stays where it is.

Taste: 1.1 to 1.25 (`scale`, 1.15 by default); more enlarges the pixels of
footage the size of the output. A few per minute: a punch on every
sentence stops meaning anything. Alternate a smooth push with a hard punch
(`"ramp": 0`). A hard punch on a cut (`range` starting on the cut) hides a
jump cut: the change of size reads as a new camera angle. Look at the
result with `sheet` and `frame` before rendering. To redo them, `set`
`scale` (and `position`, if you used `to`) back to `null` on those clips
and apply the punches again.

## A label that follows a person

Read the point off a frame, follow it, look:

```sh
dukcut frame project.json --at 4.2 -o at.png     # the person's head is at about [0.31, -0.18]
dukcut track project.json --clip interview --at 4.2 --point 0.31,-0.18
# 52 keys; lost forward at 9.300: it no longer looks like the patch it started as
dukcut edit project.json '{"op":"follow","clip":"name","target":"interview","at":4.2,"point":[0.31,-0.18],"offset":[0,-0.25]}'
dukcut sheet project.json -o follow.png --range 4:9.3 --count 12
```

`point` is in `position` units on the canvas at `at`; `offset` keeps the
label off the face (here an eighth of the canvas above it). Pick a point
with detail (an eye, a collar, a logo), not a plain cheek or wall. The
track stops where the patch is covered, turns away or leaves the frame,
and the label holds there: end the label (`trim`) at the time the notes
give, or follow again from after it with a `range` starting there.

## Censor a moving face

A masked adjustment clip blurs what is under its mask; `follow` with
`property: "mask"` moves the mask with the face:

```sh
dukcut edit project.json '[{"op":"add_track","id":"fx","kind":"video"},
  {"op":"add_clip","track":"fx","clip":{"id":"blur_face","adjustment":{},"start":3,"duration":6,
    "mask":{"kind":"ellipse","size":[0.16,0.3],"feather":0.02},"effects":{"blur":0.03}}},
  {"op":"follow","clip":"blur_face","target":"interview","at":3.5,"point":[0.12,-0.2],"property":"mask"}]'
```

Check every frame of it with `sheet` before rendering: where the notes say
the track was lost, the mask stops moving, so make it larger or end the
clip there and add another followed from the other side of the loss.

## Steady a handheld shot

```sh
dukcut edit project.json '{"op":"stabilize","clip":"walk","strength":0.7}' --dry-run
# note  stabilize: clip walk: 41 position, 12 scale and 30 rotation keys, zoomed in ×1.084; the picture moved 6.2 px a frame on average, now 0.9
dukcut edit project.json '{"op":"stabilize","clip":"walk","strength":0.7}'
```

`strength` 0.5 to 0.8 smooths a walk and keeps the turns of the camera;
1 locks a shot meant to be still (a tripod forgotten). The zoom is chosen
so no edge shows, up to ×1.3; past that the notes say where edges show:
lower `strength`, or give `"crop": 1.4`. It keeps the clip's own moves,
so push in (`punch_in`) first, then stabilize. To redo it, `set` the
clip's `position`, `scale` and `rotation` to `null` and apply it again.
Rolling-shutter wobble and lens distortion are not corrected.

## Mark the moments, then cut between them

Name a moment as soon as you find it, then work with the name: later cuts
and ripple edits keep it right, where a remembered number would not.

```sh
dukcut words project.json --find "pricing" --json          # say it starts at 41.2, the next topic at 68.9
dukcut edit project.json '[{"op":"add_marker","id":"pricing","at":41.2,"duration":27.7,"note":"cut? client unsure"},
  {"op":"add_marker","id":"best_quote","clip":"c4","at":80.3,"note":"use as the hook"}]'
dukcut sheet project.json -o marks.png --markers                 # look at exactly those moments
dukcut edit project.json '{"op":"cut_ranges","ranges":["@pricing"]}' --preview cut.png
dukcut markers project.json                                      # where everything is now
dukcut render project.json -o hook.mp4 --range @best_quote-1:@best_quote+4
```

`best_quote` is on clip `c4`, in seconds of its recording: trimming,
moving or splitting `c4` keeps it on the same words. The project's
markers after a cut move earlier with it; the cut's `notes` say when one
was inside the removed range (it moves to the cut).

## Leave notes for the next session

Write down intent where it applies, so the next session (or a person)
knows why things are the way they are and what is left to do:

```sh
dukcut edit project.json '[{"op":"set_project","fields":{"note":"v2 for the client; music is a placeholder"}},
  {"op":"set_track","track":"m","fields":{"note":"TODO: licensed track"}},
  {"op":"set","clip":"c3","fields":{"note":"client wants this shorter"}},
  {"op":"add_marker","id":"fix_audio","at":"@best_quote+2","note":"plosive here, try a highpass"}]'
dukcut describe project.json      # notes at the end of their lines, markers after the tracks
```

Start a session by reading `dukcut describe` and `dukcut markers`; take
off a note (`{"note": null}`, or `"note": ""` in `set_marker`) once it is
done.

## Remove filler words

List them first and read them:

```sh
dukcut words project.json --fillers                    # um, uh, eh, mm... by the transcript's language
dukcut words project.json --fillers --find "you know" --find "like" --json
```

`--fillers` only has sounds that are never words (`Ummm,` and `uhh`
match too). Words that are filler only sometimes ("like", "so", "you
know", "o sea", "bueno", "este") you add with `--find`, after reading the
matches: each has its `text` and `words` (`probability`: a low one may be
a misheard word, not a filler), and `dukcut words project.json --range
40:45` reads the sentence around one. Then turn the same flags into the
edit and apply it:

```sh
dukcut words project.json --fillers --find "you know" --cut          # prints the op; how many seconds on stderr
dukcut edit project.json "$(dukcut words project.json --fillers --find 'you know' --cut --pad 0.03)"
dukcut words project.json --fillers          # "not found"
```

Each cut takes the words and the shorter pause around them, so the longer
one stays and the speech keeps its breathing; `--pad 0.03` keeps a little
air next to the words that stay, since word times are a few hundredths
off. The cut comes out of every track, music and captions too. When
nothing matches, `--cut` exits 1 and prints nothing, so the `edit` fails
instead of doing nothing. To keep some (fillers between sentences often
sound natural), take the ranges from `--cut --json` (`op.ranges`, or each
match's `cut`), leave those out and give the rest to `cut_ranges`.

Then check and listen:

```sh
dukcut check project.json                    # audio_cut_mid_word: a cut inside a word; jump_cut: the picture jumps
dukcut render project.json -o check.mp4 --range 38:46
dukcut sheet project.json -o cuts.png --cuts
```

Many short cuts make the picture jump; over a talking head, put a cutaway
or a slow zoom over them, or keep the fillers that sit between sentences.

## Subtitles

```sh
dukcut subtitles project.json --preview subs.png        # from the words on the timeline
dukcut subtitles project.json subs.srt --preview subs.png
```

Each subtitle becomes a text clip on the `subs` track, with a dark box
behind it. Move them with `--y`, resize with `--size`, shift their timing
with `--offset`. Run `dukcut check` afterwards: a long line at a large size
can reach the edge.

Without a file, the subtitles come from the transcripts the assets name,
where the clips play them, so they match the video after any cut: make
them after editing, not before (an `.srt` of the source no longer matches
a cut timeline). They break at pauses (`--pause 0.8`), after sentences and
at `--max-chars 42`. If they were added before the last cuts, remove the
`subs` track and run it again:

```sh
dukcut edit project.json '{"op":"remove_track","id":"subs"}'
dukcut subtitles project.json
```

Without a transcript or an `.srt` file, and without speech recognition in
this build, say so.

For a subtitle file to upload with the video instead (YouTube and the like),
export one once the edit is final; the project is left as it is:

```sh
dukcut subtitles project.json --export out/video.srt              # from the words on the timeline
dukcut subtitles project.json --export out/video.vtt --from subs  # the captions on track subs, as corrected
```

## Lower third

A band, and a name over it, on two tracks above the footage:

```json
{"id": "band", "kind": "video", "clips": [
  {"id": "band", "shape": {"size": [0.5, 0.16], "color": "#101418", "radius": 0.03},
   "start": 1, "duration": 4, "opacity": 0.85, "fade_out": 0.3,
   "position": [{"t": 0, "v": [-1.6, 0.7], "ease": "out"}, {"t": 0.4, "v": [-0.42, 0.7]}]}]},
{"id": "names", "kind": "video", "clips": [
  {"id": "name", "text": {"content": "Ana Ruiz\nProduct lead", "size": 0.05, "align": "left"},
   "start": 1.4, "duration": 3.6, "position": [-0.42, 0.7], "fade_in": 0.2, "fade_out": 0.3}]}
```

## Stat reveal, countdown, timer

One text clip counts; `{#}` is where the number goes:

```json
{"id": "stat", "start": 1, "duration": 3, "text": {"content": "{#} users", "size": 0.12,
 "number": {"value": [{"t": 0, "v": 0, "ease": "out_expo"}, {"t": 1.5, "v": 12500}], "separator": ","}}}
```

`"form": "compact", "decimals": 1` shows `1.2M`; a countdown is
`{"value": [{"t": 0, "v": 10}, {"t": 10, "v": 0}], "round": "up"}`; a timer
`{"value": [{"t": 0, "v": 0}, {"t": 90, "v": 90}], "form": "mm:ss", "round": "down"}`.
Set `"align": "left"` (or `right`) so the number grows from that edge.
Its digits are tabular by default, so while the count of digits holds the
text around it does not move.

## A price or a stat emphasised inside a sentence

One text, one paragraph: the part in a heavier face and an accent color,
wrapping and aligning with the rest. A word holding `{#}` styles a counting
number alone:

```json
"text": {"content": "Save {#}% today", "size": 0.08, "font": "Inter",
         "number": {"value": [{"t": 0, "v": 0, "ease": "out"}, {"t": 1, "v": 50}]},
         "words": [{"text": "{#}%", "font": "Inter Black", "color": "#ffd400", "size": 1.3}]}
```

Without a number, name the part itself: `{"content": "Only $19 a month",
"words": [{"text": "$19", "font": "Inter Black", "color": "#ffd400"}]}`. A
serif italic word in a sans title is the same with `"font": "DejaVu Serif
Italic"`. Change it later with `{"op": "set", "clip": "promo", "fields":
{"text.words.0.color": "#ff3b30"}}`.

## Typewriter title, words popping in, a lower third rising

One text clip each; units come in from where they end up:

```json
{"id": "title", "start": 0, "duration": 3, "text": {"content": "Day one", "size": 0.12,
 "animate": {"in": {"preset": "typewriter", "duration": 0.8}, "out": "fade"}}}
{"id": "hook", "start": 0, "duration": 2.5, "text": {"content": "Nobody tells you this", "size": 0.09,
 "outline": 0.12, "animate": {"in": {"preset": "pop", "duration": 0.9}}}}
{"id": "who", "start": 1, "duration": 4, "position": [-0.45, 0.7], "text": {"content": "Jane Doe\nDirector",
 "align": "left", "background": "#101418", "animate": {"in": {"preset": "rise", "by": "line", "duration": 0.6}, "out": "fade"}}}
```

`duration` is the whole entrance, however many letters; `"stagger": 1`
makes each unit appear at once (typewriter), `0` moves them all together.
Put `animate` in a style to give every title the same entrance.

## The same lower third for several people

Define it once as a composition with the words as params, then play it
with a clip per person. Each clip can also move or fade the whole block:

```json
"compositions": {"lower_third": {"params": {"name": "Name", "role": ""}, "tracks": [
  {"id": "lt_band", "kind": "video", "clips": [
    {"id": "lt_box", "shape": {"size": [0.5, 0.16], "color": "#101418", "radius": 0.03},
     "start": 0, "duration": 4, "position": [-0.42, 0.7], "opacity": 0.85}]},
  {"id": "lt_words", "kind": "video", "clips": [
    {"id": "lt_name", "text": {"content": "${name}\n${role}", "size": 0.05, "align": "left"},
     "start": 0.3, "duration": 3.7, "position": [-0.42, 0.7], "fade_in": 0.2}]}]}}
```

```json
{"id": "titles", "kind": "video", "clips": [
  {"id": "ana", "composition": "lower_third", "params": {"name": "Ana Ruiz", "role": "Product lead"},
   "start": 2, "duration": 4, "fade_out": 0.3,
   "position": [{"t": 0, "v": [-1.2, 0], "ease": "out"}, {"t": 0.4, "v": [0, 0]}]},
  {"id": "luis", "composition": "lower_third", "params": {"name": "Luis Vega", "role": "Engineer"},
   "start": 14, "duration": 4, "fade_out": 0.3}]}
```

Changing `lt_box` or `lt_name` changes every use. To turn clips that
already exist into such a block:

```sh
dukcut edit project.json '{"op": "group", "clips": ["band", "name"], "composition": "title"}'
dukcut edit project.json '{"op": "set", "clip": "title", "fields": {"fade_out": 0.3, "scale": 0.9}}'
```

## Logo in a corner

```json
{"id": "logo", "asset": "logo", "start": 0, "duration": 60, "scale": 0.12, "position": [0.85, -0.8], "opacity": 0.9}
```

`logo` is a PNG asset with transparency, on a track above the footage.
The image is first fitted to the canvas, then multiplied by `scale`, so
`0.12` makes it at most 12% of the canvas wide and high.

## Looping sticker GIF over footage

```json
"assets": {"party": {"path": "stickers/party.gif"}}
{"id": "party", "asset": "party", "start": 3, "duration": 5, "loop": true, "scale": 0.25, "position": [0.65, -0.6]}
```

On a track above the footage. The GIF's transparency is kept and its own
frame delays are followed; `loop` repeats it for the whole 5 s, silently.
The same works for an animated PNG or WebP.

## After Effects PNG sequence as an overlay

Export the composition from After Effects as a PNG sequence with alpha
(RGB + Alpha), then:

```json
"assets": {"title": {"path": "ae/title_%04d.png", "fps": 24}}
{"id": "title", "asset": "title", "start": 2, "duration": 3}
```

On a track above the footage; clear pixels show it. It plays from the
lowest-numbered file at 24 fps; `dukcut probe 'ae/title_%04d.png' --fps 24`
says how many frames and how long. Add `"loop": true` for a looping
animation.

## Tilted sticker over a card

A white card with a dark border, a slightly turned PNG sticker on top that
wobbles once, and soft shadows under both so they lift off the footage:

```json
{"id": "card", "shape": {"size": [0.8, 0.22], "color": "#ffffff", "radius": 0.02, "outline": 0.006, "outline_color": "#101418"},
 "start": 1, "duration": 4, "position": [0, 0.55], "shadow": {"opacity": 0.4, "offset": [0, 0.012], "blur": 0.03}}
{"id": "sticker", "asset": "badge", "start": 1.3, "duration": 3.7, "scale": 0.18, "position": [0.32, 0.42],
 "rotation": [{"t": 0, "v": -20, "ease": "out_back"}, {"t": 0.5, "v": -8}], "shadow": {}}
```

They go on two tracks, the sticker above. A caption gets the same lift from
`"shadow": {"blur": 0.005}` on its text clip. Turns are clockwise in
degrees; `check` judges turned text by the upright box around it.

## Pop in with a little bounce

A badge, sticker or word that grows from nothing, goes a little past its
size and settles, fading in as it starts:

```json
{"id": "badge", "asset": "badge", "start": 2, "duration": 3, "position": [0.6, -0.5], "fade_out": 0.3,
 "scale": [{"t": 0, "v": 0.01, "ease": {"kind": "spring", "bounce": 0.4}}, {"t": 0.6, "v": 0.2}],
 "opacity": [{"t": 0, "v": 0}, {"t": 0.15, "v": 1}]}
```

`bounce` sets how lively it is: `0.2` a single soft overshoot, `0.5` a
couple of wobbles; the spring always lands on the last key at its time.
`"ease": "out_back"` gives one clean overshoot of about 10% instead, and
`"out_elastic"` a springy ring. A scale that an ease takes below 0 shows
nothing, so start from a small positive value.

## Slide in and settle

A title or card that slides in from off the left edge, runs a little past
its place and eases back into it:

```json
{"id": "card", "shape": {"size": [0.6, 0.18], "color": "#101418", "radius": 0.03},
 "start": 1, "duration": 4, "fade_out": 0.3,
 "position": [{"t": 0, "v": [-1.6, 0.6], "ease": "out_back"}, {"t": 0.7, "v": [0, 0.6]}]}
```

For a slide that arrives without overshooting, `out_quart` or `out_expo`
decelerate hard and stop clean; a CSS curve works too:
`"ease": [0.22, 1, 0.36, 1]`. `{"kind": "spring", "bounce": 0.3}` settles
with a softer, longer wobble. `out_bounce` drops it in and bounces it on
its place, never past it.

## Webcam card from a stream recording

When the recording has the webcam inside the gameplay (a stream layout),
`crop` cuts each part out of the same file. Say the camera sits at
1826,246 (732×410) in a 2560×1440 recording: crop it to 4:3 around the face
and round its corners, over a white card one step larger:

```json
{"id": "ring", "shape": {"size": [0.5685, 0.2417], "color": "#ffffff", "radius": 0.0214}, "start": 0, "duration": 60, "position": [0, -0.6146]}
{"id": "cam", "asset": "stream", "start": 0, "duration": 60, "crop": [0.7234, 0.1806, 0.1891, 0.2528], "scale": 0.5556, "position": [0, -0.6146], "radius": 0.0319, "mute": true}
```

The gameplay below it is the same asset with `"crop"` on the game area and
`"fit": "cover"`, so the camera and any ads beside it are left out.

## Captions, TikTok style

Make them after editing, from the words on the timeline, a few words per
caption, each word timed. Define their look once as a style, so every
caption uses it and one edit restyles them all:

```sh
dukcut edit project.json '{"op":"add_style","id":"caption","fields":{"font":"fonts/Montserrat-Black.ttf","size":0.07,"outline":0.12,"karaoke":{"entrance":"pop","active_scale":1.1}}}'
dukcut subtitles project.json --words --use caption --max-words 3 --y 0.55 --upper
dukcut sheet project.json --range 10:14 --count 8 -o captions.png   # look at a few
```

Each clip comes out with its words and the style's name, and no look of
its own:

```json
{"id": "subs_4", "start": 8.53, "duration": 0.9, "position": [0, 0.55],
 "text": {"style": "caption",
          "words": [{"text": "TENGO", "start": 0, "end": 0.26}, {"text": "SEGURO", "start": 0.26, "end": 0.7}]}}
```

Without a style, `--style` picks a preset and the look goes on every clip:
`karaoke` (the line shown, the word being said in yellow), `pop` (words
pop in one by one as they are said), `pill` (a colored box behind the
word being said), `plain` (times only); `--active-color`, `--font`,
`--color`, `--outline`, `--outline-color` and `--size`. With `--use`, the
flags given land on the clips and win over the style; `--style` or
`--active-color` gives them a `karaoke` of their own that replaces the
style's.

Readable over busy footage: an outline plus a soft shadow, in the style
(`"outline": 0.1, "shadow": {"blur": 0.15, "opacity": 0.7}`); a wide
uppercase title also takes `"letter_spacing": 0.05`. A clip that should not
have the style's shadow says `"shadow": false`.

Restyle them all afterwards with one `set_style`: every clip that uses
the style changes, and only their frames are rendered again. Dotted names
change one field inside `karaoke`:

```sh
dukcut edit project.json '{"op":"set_style","style":"caption","fields":{"font":"fonts/Anton.ttf","karaoke":{"active_color":"#ffffff","active_background":"#7c3aed","active_scale":1.08}}}'
dukcut edit project.json '{"op":"set","track":"subs","fields":{"text.style":"caption"}}'   # captions made without --use take it
```

These karaoke looks go in the style's `karaoke` (or a clip's own):

- Pill: `"karaoke": {"active_color": "#ffffff", "active_background": "#7c3aed", "active_scale": 1.08}`.
- Karaoke fill: `{"active_color": "#ffd400", "spoken_color": "#ffd400", "unspoken_color": "#ffffff"}`.
- Build-up without animation: `{"unspoken_opacity": 0}`; dimmed words to come: `0.4`.
- A key word always in color: give it `"color"` in `words`; it turns to
  `active_color` while said. `"size": 1.3` makes it bigger, without moving the others.

The words keep their places whatever they look like; with `active_scale`
or `pop` the gaps are widened so the grown word never touches the next.
Run `dukcut check`:
it judges the edges with the words at their largest. If the transcript's
times were estimated (from an `.srt`), the answer says so: watch a few
captions before trusting the highlighting.

### A scrim under the captions

Over bright footage, a band that fades from clear to dark keeps white
captions legible without the hard edge of a box. Put it on a track between
the footage and the captions, over the lower part of the picture:

```json
{"id": "scrim", "kind": "video", "clips": [
  {"id": "scrim", "start": 0, "duration": 60, "position": [0, 0.6],
   "shape": {"size": [1, 0.4],
             "gradient": {"stops": [{"color": "#000000", "opacity": 0}, {"color": "#000000", "opacity": 0.75}]}}}]}
```

The default direction runs from top (`opacity` 0) to bottom (0.75). For
captions at the top, `"angle": 0` turns it round. A text box
(`--no-background` left out) is the other way to make captions readable.

A title with one part in another color still uses `highlight`:

```json
"text": {"content": "JEFE, TENGO SEGURO", "highlight": "TENGO SEGURO", "size": 0.0625, "font": "fonts/Anton-Regular.ttf", "outline": 0.045, "line_height": 1}
```

## Picture in picture

The small picture goes on a higher track:

```json
{"id": "cam", "asset": "webcam", "start": 0, "duration": 30, "scale": 0.25, "position": [0.7, 0.7], "mute": true}
```

Set `mute` on whichever clip's sound you do not want.

## Dissolve between two clips

On the second clip, which must start where the first ends on the same
track:

```sh
dukcut edit project.json '{"op":"set","clip":"b","fields":{"transition":{"kind":"dissolve","duration":0.6}}}'
```

The dissolve is centred on the cut, so both clips need 0.3 s of spare
source there. If not, the edit is refused with the `trim` that makes room
(`{"op":"trim","clip":"b","head":0.3,"ripple":true}` for instance), or use a
shorter dissolve. Sound crosses over with it. For a dip to black between
scenes use `"kind": "dip"`; to white add `"color": "#ffffff"`. `wipe`,
`slide` and `push` take a `direction`. For fast montage cuts see
[Montage cuts on the beat](#montage-cuts-on-the-beat-whip-zoom-and-spin).

The manual way still works when the overlap must be uneven: put the second
clip on a higher track overlapping the end of the first, give it `fade_in`,
and fade the first one's sound with `gain_db` keys
(`[{"t": 4, "v": 0}, {"t": 5, "v": -60}]`), not `fade_out`, which would
also darken its picture.

## Hide a click at a cut

A hard cut in the middle of a waveform clicks (`check` says `abrupt_audio`).
Cross the sound over for 20 ms and leave the picture cut:

```sh
dukcut edit project.json '{"op":"set","clip":"b","fields":{"audio.crossfade":0.02}}'
```

For every cut of a track at once (after `cut_silences`, for one), set it on
the track: `{"op":"set_track","track":"v1","fields":{"audio.crossfade":0.01}}`.
It is shortened where a clip has no spare source, and skipped at cuts with a
transition, a fade or speed changes.

## Change of scene with the sound leading

The next shot's sound starts under the current picture (a J-cut), crossing
over the room tone for 0.3 s:

```sh
dukcut edit project.json '{"op":"set","clip":"b","fields":{"audio.split":0.8,"audio.crossfade":0.3}}'
```

`b` needs 0.95 s of source before its `in` (`split` + half the crossfade).
A negative `split` is an L-cut: the first shot's sound goes on under the
second picture. Picture frames and cached pieces stay as they were.

## Fade music out naturally

A linear fade out sounds like it drops at the end; `exp` fades evenly in
decibels:

```sh
dukcut edit project.json '{"op":"set","clip":"song","fields":{"fade_out":4,"audio.curve":"exp"}}'
```

For a crossfade between two songs keep the default (`equal_power`), or use
`s_curve` for a gentler start and end.

## Slow motion

`speed` below `1` slows a clip down; `"frames": "blend"` makes the frames in
between by mixing the two source frames around each moment instead of
showing each one several times, which stutters (`"flow"` follows the motion
instead, below):

```sh
dukcut edit project.json '{"op":"set","clip":"jump","fields":{"speed":0.25,"frames":"blend","pitch":"shift"}}'
```

`duration` stays the clip's length on the timeline, so it now plays a
quarter as much source: `dukcut describe project.json --clip jump` shows the
stretch. Its sound is slowed with it; `pitch` `shift` turns it into a deep
rumble, `mute` silences it, and below `0.5` with the pitch kept `check`
warns that it sounds choppy. Blending is a cross-fade of whole frames, not
optical flow: something moving fast looks doubled between frames, so it
suits `0.5` to `0.25` best; footage shot at a high frame rate (60, 120 fps)
slowed by its own factor needs no blending at all. The same setting turns
24 fps footage on a 30 fps timeline, or 60 fps footage on a 30 fps one,
into smooth motion, and averages the frames a sped-up clip skips (a speed
ramp with `blend` gets motion blur in its fast part). A clip at speed `1`
from a source of the output's rate is unchanged by it and still copied.

## Smooth slow motion on a kill

For action (a headshot, a jump, a car crash) slowed far, `"frames": "flow"`
draws each in-between picture by following the motion, so the target falls
once instead of twice faded. Ramp into it and out again: split just before
the moment, then give the second half a speed ramp down to `0.25` and back.

```sh
dukcut edit project.json '{"op":"split","clip":"fight","at":12.0,"new_id":"kill"}'
dukcut edit project.json '{"op":"set","clip":"kill","fields":{"frames":"flow","pitch":"shift","speed":[{"t":0,"v":1,"ease":"in_out"},{"t":0.4,"v":0.25,"ease":"hold"},{"t":1.6,"v":0.25,"ease":"in_out"},{"t":2.2,"v":1}]}}'
dukcut sheet project.json --range 12-15 --count 12
```

Look at the sheet before rendering it all: where `flow` fails (a fast
object much smaller than the picture lost against the background, smoke,
water, a moving fence) the frame smears or the thing fades; set that clip
back to `"blend"`. A still HUD stays put; its edges may wobble by a pixel
over fast motion. `flow` costs about 0.2 s per pair of 1080p source frames
per core, so preview with `--range`.

## Play it backwards, or rewind

A negative `speed` plays a clip backwards. Flip the sign to reverse a clip
in place: it plays the same stretch of source, from its end down to `in`.

```sh
dukcut edit project.json '{"op":"set","clip":"jump","fields":{"speed":-1}}'
```

A rewind, the picture running back over what was just seen, is the
forward clip followed by the same stretch at a faster negative speed, here
3 s played back in 1 s, picking up speed, with the sound muted:

```json
{"id": "run", "asset": "skate", "start": 0, "in": 20, "duration": 3},
{"id": "rewind", "asset": "skate", "start": 3, "in": 20, "duration": 1, "mute": true,
 "speed": [{"t": 0, "v": -1.5}, {"t": 0.5, "v": -3.5}]}
```

The speeds must add up to the 3 s: check with
`dukcut describe project.json --clip rewind`, which shows the stretch and
`played backwards from … to …`. A ramp cannot change direction, so
"slow down, stop, rewind" is two clips: one ramping down to `0.1`, then one
ramping from `-0.1`. Reversed speech is unintelligible: `dukcut words`
lists the clip as `unheard`, and music under it usually works better than
its own sound.

## Music under speech

Music on an `audio` track, well below the voice, fading out at the end:

```json
{"id": "song", "asset": "music", "start": 0, "duration": 60, "gain_db": -18, "fade_in": 1, "fade_out": 3}
```

To lower it only while someone speaks, duck the music track under the
voice track:

```json
{"id": "music", "kind": "audio", "duck": {"under": ["voice"], "amount_db": -10}, "clips": [...]}
```

Then the music can sit at a comfortable level (`gain_db` around `-8`) and
drops by 10 dB whenever the voice has sound, going down just before it
starts. Raise `hold` if it comes back up between sentences, lower
`threshold_db` if a soft voice does not trigger it. On a project that
exists already:

```sh
dukcut edit project.json '{"op":"set_track","track":"music","fields":{"duck":{"under":["voice"]}}}'
```

For a dip at one moment that has nothing to do with speech, animate
`gain_db` instead:

```json
"gain_db": [{"t": 0, "v": -8}, {"t": 4.5, "v": -8}, {"t": 5, "v": -20}, {"t": 30, "v": -20}, {"t": 31, "v": -8}]
```

## Audiogram: a podcast clip for social media

A vertical clip of an episode: the cover, a waveform that fills as it
plays, a ring that pulses with the voice around the host's photo, and
captions from the transcript. Cut the stretch first (by words, see above),
then:

```json
{"version": 1, "output": {"width": 1080, "height": 1920, "fps": 30, "background": "#101418"},
 "assets": {"ep": {"path": "media/episode42.mp3", "transcript": "media/episode42.mp3.transcript.json"},
            "cover": {"path": "media/cover.png"}, "host": {"path": "media/host.png"}},
 "tracks": [
  {"id": "voice", "kind": "audio", "clips": [{"id": "talk", "asset": "ep", "in": 812, "start": 0, "duration": 45}]},
  {"id": "picture", "kind": "video", "clips": [
    {"id": "art", "asset": "cover", "start": 0, "duration": 45, "position": [0, -0.45], "scale": 0.8, "radius": 0.02}]},
  {"id": "sound", "kind": "video", "clips": [
    {"id": "ring", "start": 0, "duration": 45, "position": [0, 0.15],
     "visualizer": {"kind": "level", "size": [0.5, 0.28], "inner": 0.75, "color": "#7c3aed", "source": {"track": "voice"}}},
    {"id": "wave", "start": 0, "duration": 45, "position": [0, 0.5],
     "visualizer": {"kind": "waveform", "size": [0.85, 0.08], "count": 80, "played_color": "#ffd400", "source": {"track": "voice"}}}]},
  {"id": "face", "kind": "video", "clips": [
    {"id": "host", "asset": "host", "start": 0, "duration": 45, "position": [0, 0.15], "fit": "cover",
     "scale": 0.36, "mask": {"kind": "ellipse"}}]}]}
```

Then add the captions (`dukcut subtitles project.json --words --style pop
--max-words 3 --y 0.75`) and look at a few frames with `dukcut sheet`. The
ring is a disc that never shrinks below `inner`, drawn under the round
photo, so only its rim shows and grows with the voice. For spectrum bars
instead, `{"kind": "bars", "count": 24, "layout": "center"}`; for bars
around the photo, `"layout": "radial"`. A quiet recording fills them with
`"gain_db": 10`, or a `floor_db` of `-45`.

A background that drifts slowly keeps a still picture alive: give
`output.background` a gradient that turns and shifts color over the clip
(keys in seconds from the start), instead of `"#101418"`:

```json
"background": {"angle": [{"t": 0, "v": 160}, {"t": 45, "v": 250}],
               "stops": [{"color": [{"t": 0, "v": "#101418"}, {"t": 45, "v": "#1c1030"}]},
                         {"at": [{"t": 0, "v": 0.6}, {"t": 45, "v": 0.4}], "color": "#2b1d5c"},
                         "#101418"]}
```

It is drawn again on every frame it moves, so keep its moves slow; a
radial one can drift its `center` instead.

## Montage cut to the beat

Many short clips, each lasting one bar (or two beats) and each starting on
a beat. Put the music clip on its own audio track first, then find where
its bars fall on the timeline:

```sh
dukcut beats project.json --clip song --what bars
# song  media/song.mp3  tempo 124.0 BPM, confidence 0.55, 4 beats a bar
# bar 3      0.512    2.448    4.383    6.319    8.255   10.190   12.124   14.061
```

At 124 BPM a bar is 4 × 60 / 124 = 1.935 s. Lay the clips end to end at
roughly that length from the first downbeat, then let `snap` put every
cut on the real downbeat (the beats drift from a fixed grid; `snap`
follows them):

```sh
dukcut edit project.json '[
  {"op":"add_clip","track":"v1","clip":{"id":"m1","asset":"shots","in":3,"start":0.512,"duration":1.935}},
  {"op":"add_clip","track":"v1","clip":{"id":"m2","asset":"shots","in":17,"start":2.447,"duration":1.935}},
  {"op":"add_clip","track":"v1","clip":{"id":"m3","asset":"shots","in":42,"start":4.382,"duration":1.935}}]'
dukcut edit project.json '{"op":"snap","track":"v1","of":"song","to":"bars","within":0.5}' --dry-run
dukcut edit project.json '{"op":"snap","track":"v1","of":"song","to":"bars","within":0.5}'
dukcut sheet project.json -o cuts.png --cuts
```

- Two beats per clip: lay them at half a bar and snap with `"to": "beats"`
  (`"every": 2` keeps to every other beat of the song).
- No bars (`bars  not told apart`, `"to": "bars"` refuses): use
  `"to": "beats", "every": 4`, which lands every cut four beats apart,
  though not necessarily on the "one".
- The notes list any cut that stayed and why: usually a clip without
  enough footage before its `in` to start earlier. Give it a later `in`
  and snap again.
- With the SDK, build the clips straight from the bar times:

```ts
const { beats: bars } = await dukcut.beats(path, "song", { what: "bars" });
const ops = bars.slice(0, -1).map((bar, i) => ({
  op: "add_clip" as const, track: "v1",
  clip: { id: `m${i + 1}`, asset: "shots", in: 5 * i, start: bar.time, duration: bars[i + 1]!.time - bar.time },
}));
await dukcut.edit(path, ops);
```

Clip edges are rounded to frames when rendered; clips made from the same
bar times stay adjacent.

## Montage cuts on the beat: whip, zoom and spin

Gaming and sports montages hide most cuts in a fast camera move. Snap the
cuts to the beats first (above), then give each clip a transition of about
0.3 s, centred on the cut, so the move peaks on the beat:

```sh
dukcut edit project.json '[
  {"op":"set","clip":"m2","fields":{"transition":{"kind":"whip","duration":0.3,"direction":"left"}}},
  {"op":"set","clip":"m3","fields":{"transition":{"kind":"zoom","duration":0.3}}},
  {"op":"set","clip":"m4","fields":{"transition":{"kind":"spin","duration":0.3,"angle":-360}}},
  {"op":"set","clip":"m5","fields":{"transition":{"kind":"whip","duration":0.3,"direction":"right"}}}]'
dukcut sheet project.json -o m3.png --range 4.2:4.6 --count 12 --columns 4
```

- Each clip needs 0.15 s of footage beyond the cut on its side; a refused
  edit names the `trim` that makes room. Snap first, then add the
  transitions: a transition does not move with a later `snap` if that
  opens a gap.
- Vary the kind and the direction from cut to cut; alternate `left` and
  `right` whips so the motion does not always run one way.
- `"zoom": "out"` zooms away; a negative `angle` spins counter-clockwise;
  `angle` 180 is a gentler half turn.
- `"shutter": 1` blurs a little less, `2` the most; `0` gives the bare move
  with a hard cut, a stylised look.
- The moves already blur themselves: `motion_blur` on the project neither
  adds to nor takes from them.
- Edges are filled with mirror images of each picture, so nothing behind
  the track shows; a small clip moves together with what is under it.

## A big cut on the drop

Accents are where the music gets much louder: the drop, the chorus
coming in. Put the hero shot there:

```sh
dukcut beats project.json --clip song --what accents
# accent 1    0.512   15.983   46.940
dukcut edit project.json '{"op":"mark_beats","clip":"song","what":"accents"}'
dukcut edit project.json '{"op":"move_clip","clip":"hero","start":"@accent_2"}'
```

or, when the hero clip already follows another clip near the drop, roll
that cut onto it: `{"op":"snap","clips":["hero"],"of":"song","to":"accents","within":1}`.
The markers are on the music clip, so they stay on the drop when the song
is moved or trimmed; `mark_beats` again refreshes them.

## Finishing the sound

Set a loudness target, which also turns the limiter on:

```sh
dukcut edit project.json '{"op":"set_output","fields":{"loudness":-14}}'
dukcut check project.json --no-pictures    # audio  -14.0 LUFS, peak -1.0 dBFS
```

The whole mix gets one gain to reach `-14` LUFS and peaks are held at
`-1` dBFS, so there is no need to lower clips by hand when `check` reports
`clipping`. Without a target, `{"limiter": {}}` alone only stops clipping.

## Clean up a voice recording

Take out the steady noise (hiss, fan, hum), cut rumble, quiet the room
between sentences, even out the level, then bring the whole mix to a
loudness target:

```sh
dukcut edit project.json '[{"op":"set","clip":"talk","fields":{"audio":{"denoise":{},"highpass":80,"gate":{"threshold_db":-50,"range_db":-15},"compressor":{}}}},
  {"op":"set_output","fields":{"loudness":-14}}]'
dukcut check project.json --no-pictures
```

`denoise` goes first in the chain, so the gate and compressor work on clean
sound (a compressor raises noise in the pauses; denoise takes it down
again). The default `amount` 0.5 takes up to 20 dB off the noise and leaves
the voice's level alone; go up to 0.7 for a loud fan, and listen: above
that, speech starts to sound thin and watery. It measures the noise on the
quietest tenth of the source; for a recording without pauses, point it at a
stretch of noise alone: `"denoise": {"profile": [0.2, 1.5]}` (source
seconds; `dukcut analyze` lists the silences). Once denoised, the gate
needs a lower threshold and less `range_db`, or none at all. A hum that is
left: narrow cuts at its frequency and the next harmonics, e.g. for 50 Hz
mains `"eq": [{"freq": 50, "gain_db": -18, "q": 8}, {"freq": 100,
"gain_db": -12, "q": 8}, {"freq": 150, "gain_db": -9, "q": 8}]` (60, 120,
180 in the Americas), or `"highpass": 120` when the voice is not deep.

Set the gate's `threshold_db` between the noise floor and the quietest
words: `dukcut analyze` on the source lists its silences, and the level in
them is roughly the floor. Too high and it clips soft word endings; raise
`hold` if it closes between words. `range_db` of `-20` sounds more natural
than silence. The gate does nothing to noise under the words. For several
clips of one speaker, put the same `audio` on their track instead
(`set_track`), so one compressor works on all of them. A touch of presence:
`"eq": [{"kind": "peak", "freq": 3000, "gain_db": 2}]`; hiss: `"lowpass": 12000`.

## A voice in a room, a radio voice, a word that echoes

A subtle room on a dry voice, on its track (every clip shares the space, and
the tail of one runs under the next):

```sh
dukcut edit project.json '[{"op":"set_track","track":"voice","fields":{"audio":{"reverb":{}}}}]'
```

Bigger: `{"reverb": {"decay": 1.5, "mix": 0.25}}`; a dark hall `"damping": 0.8`.
A telephone or radio voice is a band and some grit: `{"highpass": 400,
"lowpass": 3400, "eq": [{"freq": 1500, "gain_db": 6, "q": 1}], "compressor":
{"threshold_db": -30, "ratio": 8}}` on the clip.

To echo one word out, split it off (`split`, twice) and move that clip to a track
of its own with a delay; the echoes ring on after it while the voice goes
on:

```sh
dukcut edit project.json '[{"op":"add_track","id":"echo","kind":"audio"},
  {"op":"set_track","track":"echo","fields":{"audio":{"delay":{"time":0.3,"feedback":0.45,"mix":0.4},"reverb":{"mix":0.2}}}},
  {"op":"move_clip","clip":"word","track":"echo"}]'
```

`"ping_pong": true` bounces the echoes between left and right. The sound
stops where the timeline ends: when the echoing word is near the end, let
the picture run on until the tail has died away (`check` says `tail_cut`).

## Microphone on one channel

A lavalier recorded only on the left channel plays on one side. Play that
channel on both:

```sh
dukcut edit project.json '{"op":"set","clip":"talk","fields":{"audio":{"channels":"left"}}}'
```

`right` does the same for the other side, `mono` averages two microphones,
`swap` fixes swapped cables. To place a sound to one side, `"pan": -0.5`
(left) to `0.5` (right); it can be animated to follow something across the
picture.

## The lavalier from a recorder file

A field recorder (Zoom, Sound Devices, Tascam) writes each microphone on a
channel of its own, often without naming a layout: `dukcut probe` says
`4 ch (channels not named)` and `check` says `unnamed_channels`, because by
default they are all mixed together. Ask the user which input the lavalier
and the boom were on, then play the lavalier alone:

```sh
dukcut edit project.json '{"op":"set","clip":"talk","fields":{"audio":{"channels":1}}}'
```

`[1, 2]` keeps two as left and right. To use both microphones, put the
asset on two audio tracks, one clip with `"channels": 1`, the other with
`2`, and balance them with `gain_db`. Just the dialogue of a 5.1 film clip:
`"channels": "center"`.

## Game sound and microphone from separate OBS streams

OBS can record the desktop and the microphone into separate audio streams
of one file. `probe` lists them (`stream 1 (main)`, `stream 2`); a clip
plays only the main one, so `check` says `unchosen_stream`. Play each on
its own track, so the game can duck under the voice:

```json
{"id": "game", "kind": "audio", "duck": {"under": ["mic"]},
 "clips": [{"id": "g", "asset": "rec", "start": 0, "duration": 120, "audio": {"stream": 1}}]},
{"id": "mic", "kind": "audio",
 "clips": [{"id": "m", "asset": "rec", "start": 0, "duration": 120, "audio": {"stream": 2, "denoise": {}}}]}
```

When the asset is also on a video track for its picture, mute that clip
(`"mute": true`) so its main stream is not heard twice.

## A mono podcast file

```sh
dukcut edit project.json '{"op":"set_output","fields":{"channels":"mono","loudness":-19}}'
dukcut render project.json -o episode.m4a
```

(`.mp3` where the build has LAME; the released binary has AAC, FLAC and WAV.)

The mix is summed to one channel before the loudness and the limiter, so
the level is measured on what is delivered: −19 LUFS mono is what podcast
platforms ask for where they ask −16 for stereo. A sound panned to one side
comes out 6 dB down.

## Vertical video from horizontal footage

To keep the horizontal edit and make a vertical one beside it, add a
variant rather than changing the project (see `project-format.md`,
Variants): the whole picture is cropped with `cover`, `focus` keeps the
subject in view, and the caption track is overlaid on the vertical canvas
and moved by the variant's own `ops`:

```json
"variants": {"vertical": {"width": 1080, "height": 1920, "focus": [0.45, 0.5], "overlay": ["subs"],
  "ops": [{"op": "set", "track": "subs", "fields": {"position": [0, 0.55], "text.size": 0.035}}]}}
```

```sh
dukcut sheet project.json --variant vertical -o vertical.png   # look at it
dukcut check project.json --variant vertical --for tiktok      # captions under the app's controls, limits
dukcut render project.json --variant vertical --for tiktok     # project.vertical.mp4
```

`cover` enlarges the project 1.78 times, so text and graphics that are not
overlaid come out a little soft (`check` reports `upscaled`). For the final
render, `DUKCUT_SHARP_VARIANTS=1 dukcut render ...` draws them for the size
they are shown at: sharp, about three times slower. Drafts don't need it.

A fixed `focus` crops the speaker as soon as they move. To follow them
(a 16:9 interview into a 9:16 short), let `reframe` write the focus as
keys, shot by shot, then check the shots it lists:

```sh
dukcut subtitles project.json                                      # captions on track subs (overlaid above)
dukcut reframe project.json --variant vertical --sheet plan.png    # the plan, drawn: white frame, yellow subject
dukcut edit project.json '{"op":"reframe","variant":"vertical"}'
# note  reframe: clip a 26.133-47.183: holds, with 3 pans; confidence 0.91, subject inside on 100% of frames
# note  reframe: look at 47.183-50.000 (low confidence): …
dukcut frame project.json --variant vertical --at 48 -o check.png
dukcut render project.json --variant vertical --for shorts
```

It has no face detector: it follows what moves against the camera, looks
like skin and stands out, where that persists. Check every shot it lists
and every shot marked `two subjects` (it follows the one that moves more,
not who speaks: use the transcript), and screen recordings (it follows
what changes on screen). Correct a shot by editing the variant's `focus`
keys by hand. A vertical project playing wide footage works the same
without `variant`: each clip's `position` keys move its picture.

To make the project itself vertical instead:

```sh
dukcut edit project.json '{"op":"set_output","fields":{"width":1080,"height":1920}}'
```

Then give each footage clip `"fit": "cover"` to fill the frame (the sides are
cropped), and move the crop with `position` if the subject is off-center.
Check with `dukcut sheet`. Text and shapes are sized relative to the canvas
and will need their sizes and positions revisited.

To show the whole picture instead, leave the clips as they are (`contain`)
and fill the bands above and below with a blurred, darker copy of the same
clip on a track underneath, with the same `start`, `in` and `duration`:

```json
{"id": "bg", "kind": "video", "clips": [
  {"id": "c1_bg", "asset": "talk", "start": 0, "in": 5, "duration": 4, "fit": "cover", "mute": true,
   "effects": {"blur": 0.04}, "grade": {"brightness": -0.15, "saturation": 0.8}}]},
{"id": "v1", "kind": "video", "clips": [
  {"id": "c1", "asset": "talk", "start": 0, "in": 5, "duration": 4}]}
```

## Color looks

`grade` on a clip, or on one adjustment clip over many (see the next
recipe):

| Look | `grade` |
|---|---|
| Black and white | `{"saturation": 0, "contrast": 1.15}` |
| Warmer, golden | `{"temperature": 0.25, "saturation": 1.1}` |
| Cooler, cinematic | `{"temperature": -0.2, "contrast": 1.15, "saturation": 0.85}` |
| Faded, washed-out | `{"contrast": 0.8, "brightness": 0.05, "saturation": 0.7}` |
| Punchy | `{"contrast": 1.2, "saturation": 1.3}` |
| Fix a dark shot | `{"gamma": 1.4}`, which lifts the mid tones but keeps black |
| Fix a blue cast | `{"temperature": 0.2}`; an orange one is `-0.2`, green is `tint` `0.2` |

```sh
dukcut edit project.json '[{"op":"set","clip":"c1","fields":{"grade":{"saturation":0}}},
                            {"op":"set","clip":"c2","fields":{"grade":{"saturation":0}}}]'
dukcut frame project.json --at 2 -o look.png
```

`set` replaces the whole `grade`, so send every value you want to keep.

A film look from a `.cube` file the user gives you, toned down, with an
S-curve for contrast that keeps black and white:

```json
"grade": {"curves": {"master": [[0, 0], [0.25, 0.2], [0.75, 0.82], [1, 1]]},
          "lut": {"path": "looks/film.cube", "intensity": 0.6}}
```

Compare `intensity` values with `dukcut frame` before rendering; curves
alone (no file) also lift shadows (`[[0, 0.06], [1, 1]]`) or cool the
highlights (`"b": [[0, 0], [0.7, 0.74], [1, 1]]`).

A look that fades in over two seconds: the curve's keys are whole curves
with the same points, the first straight, and the LUT's `intensity` rises
with it:

```json
"grade": {"curves": {"master": [
            {"t": 0, "v": [[0, 0], [0.25, 0.25], [0.75, 0.75], [1, 1]]},
            {"t": 2, "v": [[0, 0], [0.25, 0.2], [0.75, 0.82], [1, 1]], "ease": "in_out"}]},
          "lut": {"path": "looks/film.cube", "intensity": [{"t": 0, "v": 0}, {"t": 2, "v": 0.6}]}}
```

`"effects": {"vignette": 0.3}` darkens the corners to draw the eye in;
keyframes make a flashback fade to gray or a title come into focus:

```json
"grade": {"saturation": [{"t": 0, "v": 1}, {"t": 1.5, "v": 0}]},
"effects": {"blur": [{"t": 0, "v": 0.03, "ease": "out"}, {"t": 0.5, "v": 0}]}
```

## Film look, grain and VHS

Over clean phone footage, grain makes it read as film. Put it with the
grade on one adjustment clip over everything, so cuts do not reset it:

```json
{"id": "film", "adjustment": {}, "start": 0, "duration": 60,
 "grade": {"contrast": 1.1, "saturation": 0.9, "temperature": 0.08,
           "curves": {"master": [[0, 0.04], [0.25, 0.2], [0.75, 0.8], [1, 0.97]]}},
 "effects": {"vignette": 0.25, "grain": {"amount": 0.3}}}
```

`0.3` is fine grain that survives compression; `0.15` is barely there,
`0.6` heavy and gritty. `size` `0.003` gives coarser 16 mm grain. Grain
makes the file several times larger: render a long one with a higher
`--crf` (`26`). Check it on a still with `dukcut frame`, at full size: a
contact sheet scales the grain away.

A VHS tape: grain with color in it, a slight fringe, scan lines and a weak
glitch for the jitter:

```json
"grade": {"saturation": 0.8, "contrast": 0.9, "temperature": 0.05},
"effects": {"rgb_split": {"amount": 0.003}, "blur": 0.002, "scan_lines": 0.25,
            "glitch": {"amount": 0.08, "hold": 1, "split": 0.3, "blocks": 0},
            "grain": {"amount": 0.35, "size": 0.003, "chroma": 0.5, "response": 0.5}}
```

## A look over the whole video

One adjustment clip on a track above the footage grades everything
beneath it, cuts and all; titles on tracks above it stay as they are:

```json
{"id": "look", "kind": "video", "clips": [
  {"id": "film", "adjustment": {}, "start": 0, "duration": 60, "fade_in": 1,
   "grade": {"contrast": 1.1, "saturation": 0.85, "temperature": 0.1,
             "lut": {"path": "looks/film.cube", "intensity": 0.6}},
   "effects": {"vignette": 0.25}}]}
```

Make it as long as the timeline (`describe` shows the length), put the
track under the titles' tracks, and compare with `dukcut frame`. Change the
look in one place with `set` on `film`. Several adjustment clips one after
another give each scene its own look; a `dissolve` between two of them
crosses from one look to the next.

## Punch-in zoom over everything

An adjustment clip with `scale` zooms everything on the tracks beneath it
as one picture, cuts and all, while titles on tracks above it stay put: a
punch-in on a hit, or a slow push over several clips without making a
composition.

```json
{"id": "camera", "kind": "video", "clips": [
  {"id": "punch", "adjustment": {}, "start": 4.2, "duration": 0.8,
   "scale": [{"t": 0, "v": 1, "ease": "out_back"}, {"t": 0.15, "v": 1.25},
             {"t": 0.6, "v": 1.25, "ease": "in_out"}, {"t": 0.8, "v": 1}],
   "motion_blur": {}, "effects": {"vignette": 0.3}}]}
```

`motion_blur` streaks the picture outward while it zooms and back in when
it eases out, as a camera would, the middle staying sharp; it costs one
draw of the frame for every pixel the corners travel in a frame, so only
the frames that move cost more. Leave it out for a crisp cut-in.

It zooms about the middle of the frame; add `"position": [x, y]` (clip
units: `[0.5, 0]` is a quarter of the width to the right) to zoom toward a
spot, and `rotation` for a tilt. Below a `scale` of 1, or once moved or
turned, the bare part of the frame shows `output.background`. The vignette
stays on the frame while the picture zooms under it. Keep the zoom
moderate on footage the size of the output: it enlarges the pixels too.
Check the peak with `dukcut frame`.

## Zoom blur punch

A punch-in hits harder when the picture streaks outward for the first few
frames: on the same adjustment clip, a `zoom_blur` that peaks with the
zoom and is gone once it settles.

```json
{"id": "camera", "kind": "video", "clips": [
  {"id": "punch", "adjustment": {}, "start": 16, "duration": 0.6,
   "scale": [{"t": 0, "v": 1, "ease": "out_cubic"}, {"t": 0.12, "v": 1.3},
             {"t": 0.45, "v": 1.3, "ease": "in_out"}, {"t": 0.6, "v": 1}],
   "effects": {"zoom_blur": {"amount": [{"t": 0, "v": 0.35, "ease": "out_cubic"}, {"t": 0.2, "v": 0}]},
               "lens": [{"t": 0, "v": 0.25, "ease": "out_cubic"}, {"t": 0.2, "v": 0}]}}]}
```

`zoom_blur.center` moves the burst toward a spot (`[0.4, -0.2]`: right and
up); keep it where `position` zooms. The `lens` bulge is optional, a
fisheye kick. To land it on the drop, mark the accents and move it there:
`{"op":"move_clip","clip":"punch","start":"@accent_2"}` (see
[A big cut on the drop](#a-big-cut-on-the-drop)). Look at the first
frames with `dukcut sheet --range` before rendering: at `amount` above
about `0.4` the streaks swallow the picture.

## RGB split hit on the beat

A color fringe that snaps on at a beat and fades in a few frames: an
adjustment clip a few frames long on each hit, its `rgb_split.amount`
falling from a peak to `0`.

```json
{"id": "hits", "kind": "video", "clips": [
  {"id": "hit_1", "adjustment": {}, "start": 8.3, "duration": 0.2,
   "effects": {"rgb_split": {"amount": [{"t": 0, "v": 0.02, "ease": "out_quad"}, {"t": 0.2, "v": 0}], "angle": 10},
               "directional_blur": {"amount": [{"t": 0, "v": 0.04}, {"t": 0.1, "v": 0}]}}}]}
```

At 30 fps that is six frames: `0.02` (about 22 pixels at 1080p) on the
beat, nothing by the end. Put each hit on its beat with `mark_beats`
(`"what": "beats"`) and `{"op":"move_clip","clip":"hit_1","start":"@beat_9"}`;
`add_clip` the others the same way. `0.004` held for the whole clip is a
steady, subtle fringe instead. Vary `angle` from hit to hit so they do not
all look the same; the directional blur adds a shake-like smear.

## Glitch hit on a beat

Digital damage for a few frames on a hit: an adjustment clip 0.2 s long
whose `glitch.amount` drops from a peak to `0`.

```json
{"id": "hits", "kind": "video", "clips": [
  {"id": "glitch_1", "adjustment": {}, "start": 8.3, "duration": 0.2,
   "effects": {"glitch": {"amount": [{"t": 0, "v": 0.8}, {"t": 0.1, "v": 0.3}, {"t": 0.2, "v": 0}], "hold": 2, "seed": 1}}}]}
```

Find the beats (`dukcut beats project.json --clip song`), mark them
(`{"op":"mark_beats","clip":"song","what":"beats"}`) and move each hit
onto one: `{"op":"move_clip","clip":"glitch_1","start":"@beat_9"}`;
`add_clip` the others with another `seed` each so no two look alike.
`hold` `2` or `3` stutters like a real glitch, `1` boils. Pair it with an
[RGB split hit](#rgb-split-hit-on-the-beat) or a cut on the same beat. A
`censor` above still hides what it covers. Look at the frames with
`dukcut sheet project.json --range 8.3:8.5 --count 6`.

## Impact shake on a beat

The frame jolts on a hit and settles within a third of a second: an
adjustment clip on the beat whose `shake.amount` eases from a peak to `0`,
scaled up a little so the shaken frame never shows its bare edges.

```json
{"id": "hits", "kind": "video", "clips": [
  {"id": "shake_1", "adjustment": {}, "start": 8.3, "duration": 0.3, "scale": 1.06,
   "shake": {"amount": [{"t": 0, "v": 0.02, "ease": "out"}, {"t": 0.3, "v": 0}], "frequency": 14},
   "motion_blur": {"shutter": 1},
   "effects": {"rgb_split": {"amount": [{"t": 0, "v": 0.012, "ease": "out_quad"}, {"t": 0.15, "v": 0}]}}}]}
```

`motion_blur` smears each jolt along its path, which reads as a hit rather
than a jitter; once the amount reaches `0` the frames are exactly as
without it.

Mark the beats (`{"op":"mark_beats","clip":"song","what":"beats"}`) and
put the clip on one: `{"op":"move_clip","clip":"shake_1","start":"@beat_9"}`;
`add_clip` the others the same way, each with its own `seed` so no two
hits shake alike. `amount` is a fraction of the canvas height (`0.02` is
about 22 pixels at 1080p, the most it reaches; it averages a third of
that), and the `scale` must cover it: at least `1 + 2 × amount`, or the
background shows at the edges. `rgb_split` is optional. For a rougher hit
add `"rotation": [{"t": 0, "v": 1, "ease": "out"}, {"t": 0.3, "v": 0}]` to
the shake and about `0.03` to `scale` per degree; raise `frequency` (`20`) for a rattle,
lower it (`3`, held for the whole clip, small `amount`) for a handheld
look. A clip of its own can shake too (a title slammed on): put `shake`
on that clip instead. Look at the frames with
`dukcut sheet project.json --range 8.3:8.6 --count 9`.

## Motion blur on gameplay

Game capture is sharp on every frame, so fast turns and flicks strobe.
One line blurs everything that moves, in the footage and in what the edit
moves (punch-ins, shakes, flying titles):

```json
"output": {"width": 1920, "height": 1080, "fps": 60, "motion_blur": {}}
```

Each clip of gameplay is then smeared along the motion found between its
frames, as far as a half-frame (180°) shutter would see it go; the HUD,
which stays put while the view pans, stays sharp. Slow-motion replays
(`"speed": 0.25, "frames": "flow"`) streak a quarter as far, sped-up ones
four times as far at `4`; leave `frames` at `nearest` for sped-up clips,
since `blend`/`flow` already average their frames. For a heavier look set
`"shutter": 1` (or up to `2`) on the project or a clip. Turn it off where
it does not belong with `"motion_blur": {"shutter": 0}` on the clip, and
keep the blur of what the edit moves but not of the footage (real camera
footage, which has its own) with `{"footage": false}`.

It costs: finding the motion and smearing a 1080p frame takes about a
second on one core (renders use every core and the cache keeps finished
pieces). Look at a few frames first with `dukcut frame project.json --at
12.4 -o look.png`, or render a `--range`.

## Glow

Neon, sunsets, headlights and white titles bloom with a `glow`: what is
brighter than `threshold` spreads by `radius` and is screened back on, so
it never clips past white.

```json
"effects": {"glow": {"amount": 0.8, "radius": 0.04, "threshold": 0.65}}
```

On an adjustment clip it makes the whole frame bloom; on a title only the
title glows, and the light spreads past its letters onto what is beneath.
Lower `threshold` to make more of the picture glow (dark footage: `0.4`);
a small `radius` (`0.01`) is a tight halo, a large one (`0.1`) a haze.
Animate `amount` for a flash: `[{"t": 0, "v": 2}, {"t": 0.3, "v": 0.5}]`.

## Green screen

Put the background on a lower track and the keyed footage above it:

```json
{"id": "bg", "kind": "video", "clips": [
  {"id": "studio", "asset": "background", "start": 0, "duration": 12}]},
{"id": "fg", "kind": "video", "clips": [
  {"id": "host", "asset": "greenscreen", "start": 0, "duration": 12,
   "chroma_key": {"color": "#00b140", "tolerance": 0.15, "softness": 0.1, "spill": 0.6}}]}
```

Check with `dukcut frame`: patches of screen left over mean `tolerance` is
too low (or `color` is off: pick it from a frame of the footage), holes in
the subject mean it is too high; raise `softness` for hair and motion blur,
and `spill` if a green fringe remains. A `mask` trims away lights or
stands at the edge of the screen. Scale and place the host like any clip;
`"grade"` on it matches it to the background.

## Light leaks and overlays

Overlay footage shot on black (light leaks, flares, dust, film grain) goes
on a track above with `screen`, which drops its black and only lightens:

```json
{"id": "fx", "kind": "video", "clips": [
  {"id": "leak", "asset": "light_leak", "start": 3.5, "duration": 2, "blend": "screen",
   "opacity": 0.8, "fade_in": 0.3, "fade_out": 0.5, "mute": true}]}
```

Textures on white (paper, scratches) use `multiply`, which drops the white
and only darkens; `overlay` and `soft_light` add contrast from a gray
texture. Lower `opacity` to tone it down. A blended clip over nothing but
the background is reported by `check` as `nothing_beneath`.

## Smoke and sparks shot on black

`screen` lightens only; a `luma_key` gives the element real transparency,
so it can also sit over a light picture, be masked, matted or rendered
over a transparent background. `{"threshold": 0, "softness": 1}` turns
brightness into opacity, and `unmultiply` (on by default) keeps the glow's
color with no dark ring:

```json
{"id": "fx", "kind": "video", "clips": [
  {"id": "smoke", "asset": "smoke_on_black", "start": 2, "duration": 6, "mute": true,
   "luma_key": {"threshold": 0.03, "softness": 0.7}, "opacity": 0.9, "fade_in": 0.5}]}
```

Raise `threshold` if the black of the stock is noisy or lifted; lower
`softness` for a harder, denser element. `"keep": "dark"` knocks out a white
background instead (a scanned logo, a drawing).

## Video inside text

Put the footage on one track with a `matte` naming a track above it that
holds the text. The text is never drawn itself; the footage shows only
through its letters, soft edges included, and follows it as it animates:

```json
{"id": "footage", "kind": "video", "clips": [
  {"id": "city", "asset": "city", "start": 0, "duration": 4, "matte": {"track": "title"}}]},
{"id": "title", "kind": "video", "clips": [
  {"id": "word", "text": {"content": "TOKYO", "size": 0.4, "font": "Inter Black",
   "animate": {"in": {"preset": "rise", "by": "letter"}}},
   "start": 0, "duration": 4, "scale": [{"t": 0, "v": 1}, {"t": 4, "v": 1.15}]}]}
```

A background on a track below shows around the letters. `"invert": true`
cuts the letters out of the footage instead. For a reveal through a brush
stroke or an ink bleed, put the stroke video (white on black) on the matte
track and use `"from": "luma"`; for a picture in a moving shape, a `shape`
with keyframed `position` or `scale`. Where the matte's track draws
nothing the footage is hidden: `check` reports `empty_matte`.
## Hide a face, a plate or a screen

Find where it is with `dukcut frame`, then `censor` it. The region is a
mask on the canvas: a box `[x, y, w, h]` (fractions of the picture, from
the top left) is `"size": [w, h]` at `"position": [2x + w - 1, 2y + h - 1]`.
Make it a little larger than what it hides:

```bash
dukcut edit project.json '{"op":"censor","clip":"street","region":{"kind":"ellipse","size":[0.12,0.3],"position":[0.2,-0.1]}}'
```

That adds a track `censor` on top with an adjustment clip that pixelates
the region for as long as clip `street` shows (its transitions included).
`"how": "cover"` grays it out entirely (or put a shape clip over it, in any
color); `"how": "blur"` is the weakest. For a plate, `"kind": "rect"` with
`"radius": 0.01`; for a stretch rather than a clip, `"range": [12, 15.5]`.

When it moves, give the region keyframes, in seconds from the start of
the stretch; one every half second or so on a walking subject, more on a
fast one, then look at frames between them:

```bash
dukcut edit project.json '{"op":"censor","range":[12,15.5],"region":{"kind":"ellipse","size":[0.12,0.3],
  "position":[{"t":0,"v":[0.2,-0.1]},{"t":1.5,"v":[0.35,-0.08]},{"t":3.5,"v":[0.5,-0.05]}]}}'
dukcut sheet project.json -o hidden.png --range 12:15.5
```

Run `dukcut check`: `weak_censor` means the blocks are too small, the
blur too light, or the censor fades. Do not give it `fade_in`, `fade_out`,
a transition or an `opacity` below 1.

## Point at something, or spotlight it

An arrow goes from where there is room to what it points at, in canvas
coordinates (`[-1, -1]` top-left, `[1, 1]` bottom-right). A thin outline in
a contrasting color keeps it readable over any footage:

```json
{"id": "notes", "kind": "video", "clips": [
  {"id": "look", "start": 3, "duration": 2.5, "fade_in": 0.2, "fade_out": 0.2,
   "shape": {"kind": "arrow", "points": [[-0.1, 0.5], [0.35, 0.1]], "width": 0.014,
             "color": "#ffd400", "outline": 0.003, "outline_color": "#101418"}}]}
```

More than two points make a bent arrow; `"kind": "line"` with two points
underlines a word. For a spotlight, dim everything outside a soft ellipse
with an adjustment clip on a track above (its mask's `size` and `position`
are fractions of the canvas):

```json
{"id": "spot", "adjustment": {}, "start": 0, "duration": 4, "grade": {"brightness": -0.3},
 "mask": {"kind": "ellipse", "size": [0.3, 0.5], "position": [0.4, -0.2], "feather": 0.06, "invert": true}}
```

## Title card

A full-canvas shape with text over it; no footage needed:

```json
{"id": "cards", "kind": "video", "clips": [
  {"id": "card", "shape": {"size": [1, 1], "color": "#101418"}, "start": 0, "duration": 2.5, "fade_out": 0.4}]},
{"id": "titles", "kind": "video", "clips": [
  {"id": "title", "text": {"content": "Chapter one", "size": 0.1}, "start": 0.3, "duration": 2.2, "fade_in": 0.4, "fade_out": 0.4}]}
```

With a gradient behind it instead: on a shape, so it can fade out with the
card (or, for the whole video, `"output": {..., "background": {"angle":
135, "stops": ["#1e3c72", "#2a5298", "#b06ab3"]}}`, which shows wherever
nothing else does), and a star with a soft drop shadow:

```json
{"id": "cards", "kind": "video", "clips": [
  {"id": "card", "start": 0, "duration": 2.5, "fade_out": 0.4,
   "shape": {"size": [1, 1], "gradient": {"angle": 135, "stops": ["#1e3c72", "#2a5298", "#b06ab3"]}}}]},
{"id": "marks", "kind": "video", "clips": [
  {"id": "star", "start": 0.2, "duration": 2.3, "position": [0, -0.35], "fade_in": 0.3, "fade_out": 0.4,
   "shadow": {"opacity": 0.5, "blur": 0.015},
   "shape": {"kind": "star", "size": [0.15, 0.2], "outline": 0.004, "outline_color": "#ffffff",
             "gradient": {"kind": "radial", "stops": ["#fff3b0", "#ffb000", "#ff512f"]}}}]},
{"id": "titles", "kind": "video", "clips": [
  {"id": "title", "text": {"content": "Chapter one", "size": 0.1}, "start": 0.3, "duration": 2.2, "fade_in": 0.4, "fade_out": 0.4}]}
```

A gradient whose stop colors or `angle` move (keyframes, like any color)
makes a slowly shifting backdrop; it is drawn again for every frame, so keep
it to the shape, not the background, which cannot move.

## Many videos from one template

A template is a project file whose strings may hold `{{placeholders}}`:

```json
{
  "$vars": {"name": {"description": "Shown in the lower third"}, "role": {"default": "Guest"}, "hold": {"default": 3}},
  "version": 1,
  "output": {"width": 1280, "height": 720, "fps": 30},
  "assets": {"a": {"path": "a.mp4"}},
  "tracks": [
    {"id": "v", "kind": "video", "clips": [{"id": "main", "asset": "a", "start": 0, "duration": "{{hold}}"}]},
    {"id": "words", "kind": "video", "clips": [
      {"id": "name", "text": {"content": "{{name}}\n{{role}}"}, "start": 0.5, "duration": 2}]}
  ]
}
```

```sh
dukcut template card.json --list
dukcut template card.json --vars people.json -o '{{index}}-{{name}}.json'
for p in [0-9]*-*.json; do dukcut render "$p" -o "${p%.json}.mp4"; done
```

- `people.json` is a list of objects, one per video: `[{"name": "Ana", "role": "Host"}, {"name": "Luis"}]`.
- A string that is only a placeholder takes the value as it is, so
  `"{{hold}}"` becomes the number `3`. Inside longer text the value is
  written out. `{{person.name}}` and `{{rows.0}}` reach into objects and lists.
- `$vars` is optional. With it, an undeclared variable is an error and one
  without a `default` must be given.
- All projects are validated before any is written. Asset paths are relative
  to where each project is saved, so write them beside the template.

Templates only substitute. For a clip per row, or times computed from data,
build the project in code.

## Building a project in code

Any language can write the JSON. In TypeScript, the SDK in the dukcut
repository (`sdk/typescript`) has the types, a builder that lays clips end
to end, and a wrapper around the command:

```ts
import { Dukcut, project } from "dukcut";

const build = project({ width: 1280, height: 720, fps: 30 });
build.asset("a", "a.mp4");
const video = build.track("v");
const words = build.track("words");
for (const [index, line] of ["First", "Second", "Third"].entries()) {
  video.media("a", { in: index * 5, duration: 2 });        // follows the previous clip
  words.text(line, { start: index * 2 + 0.2, duration: 1.6, position: [0, 0.7] });
}
const path = await build.save("project.json");
const dukcut = new Dukcut();                                // $DUKCUT_BIN, or dukcut on the PATH
await dukcut.validate(path);                                // throws DukcutError with .issues
await dukcut.render(path, "out.mp4");
```

## Material from a link, and files that moved

```bash
# A stock clip and a track given as links: add them by url, then download.
dukcut edit project.json '[{"op":"add_asset","id":"broll","url":"https://cdn.example.com/city.mp4"},
  {"op":"add_asset","id":"music","url":"https://example.com/track.mp3"}]'
# (an asset no clip plays may wait unfetched: add its clips after fetch)
dukcut fetch project.json            # into media/, writes path + fingerprint
# Pin what was downloaded, so a changed file at the address is refused:
dukcut edit project.json '{"op":"set_asset","id":"music","fields":{"sha256":"<hex fetch printed>"}}'
dukcut fetch project.json --update   # later: re-download what the server says changed

# Before media moves (or the project goes to another machine):
dukcut relink project.json --remember
# After: find it again, check the plan, then write it.
dukcut relink project.json --search /Volumes/Footage --dry-run
dukcut relink project.json --search /Volumes/Footage
# A same-named file of unknown content is listed as name_only: check it, then
dukcut relink project.json --asset interview=/Volumes/Footage/day2/interview.mp4
```

A server on this machine or a private network is refused; `--allow-private`
only for a project you trust.
