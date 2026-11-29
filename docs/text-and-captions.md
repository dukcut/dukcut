# Text and captions

Text clips draw titles, labels and captions straight from the project, no
image editor needed. Captions can follow the voice word by word, like the
ones on short-form video.

```json
{"id": "title", "start": 1, "duration": 3, "position": [0, -0.1], "fade_in": 0.5,
 "text": {"content": "Hello", "size": 0.12, "color": "#ffe066"}}
```

| Field | Meaning |
|---|---|
| `text.content` | The words. Line breaks are kept; long lines wrap. May be left out when `words` is given |
| `text.size` | Letter height as a fraction of the canvas height, default `0.06` |
| `text.color` | `"#rrggbb"`, default white. Can be animated |
| `text.font` | A `.ttf`/`.otf` file relative to the project; a system sans-serif font when omitted |
| `text.align` | `left`, `center` (default) or `right` |
| `text.max_width` | Widest a line may be, as a fraction of the canvas width, default `0.9` |
| `text.background` | Color of a box behind the text |
| `text.background_opacity` | How opaque that box is, default `0.6` |
| `text.outline` | Width of a contour around the letters, as a fraction of `size` (`0.1` is thick) |
| `text.outline_color` | Color of the contour, default black |
| `text.highlight` | A part of `content` drawn in `text.highlight_color` (default `#ffd400`), e.g. the key word of a title |
| `text.line_height` | Distance between lines as a multiple of `size`, like CSS `line-height`; the font's own when omitted |
| `text.words` | Parts of the text with a style of their own and, for captions, the time each is said; see below |
| `text.karaoke` | How timed `words` look as they are said; see [Captions word by word](#captions-word-by-word) |

Text is centered on the clip's `position` and takes `scale`, `opacity`, fades
and animation like any other clip. `dukcut subtitles project.json subs.srt`
turns an `.srt` file into one text clip per subtitle on its own track;
without a file it makes them from the transcripts of the project's assets,
where the clips play them (see [Transcripts](transcripts.md)). With
`--export out.srt` (or `.vtt`) it writes those subtitles, or with `--from
TRACK` the text clips of a track, to a file to upload beside the video
instead (see [Exporting a subtitle file](transcripts.md#exporting-a-subtitle-file)).

## Styling parts of a text

`words` styles parts of a text, each found in `content` after the one
before it, matched exactly:

```json
"text": {"content": "This is BIG news", "size": 0.07,
         "words": [{"text": "BIG", "color": "#ff3b30", "size": 1.4, "background": "#000000"}]}
```

| Field | Meaning |
|---|---|
| `word.text` | The part, as written in `content` |
| `word.color` | Its letters' color |
| `word.size` | Its letter height as a multiple of the text's `size`, `0.25` to `4`, default `1` |
| `word.background` | Color of a rounded box behind just this part |
| `word.start`, `word.end` | Seconds from the start of the clip when it is said (captions, below) |

Without `content` the text is the words one after the other, a space
between two; a word whose text ends with a line break (`"world\n"`) ends
its line. Parts of `content` between the words keep the text's own style.
The whole text is laid out once, so a larger word or a box never moves the
others out of place. `highlight` stays the simple way to color one part;
it cannot be combined with `words` (give that word a `color` instead).
One font per clip: a word cannot have its own `font`.

## Captions word by word

With times on its words and `karaoke`, a text clip follows the voice: the
word being said, the words said and the words still to come each look
their own way.

```json
{"id": "cap3", "start": 4.2, "duration": 1.6, "position": [0, 0.55],
 "text": {"size": 0.06, "outline": 0.12,
          "words": [{"text": "this", "start": 0.0, "end": 0.32},
                    {"text": "changes", "start": 0.32, "end": 0.8},
                    {"text": "everything", "start": 0.8, "end": 1.6}],
          "karaoke": {"active_color": "#ffffff", "active_background": "#7c3aed", "active_scale": 1.1}}}
```

| Field | Meaning |
|---|---|
| `karaoke.active_color` | Letters of the word being said, over any `color` of its own, default `#ffd400` |
| `karaoke.active_background` | Color of a rounded box behind the word being said (the "pill") |
| `karaoke.active_scale` | Size of the word being said, `0.5` to `2`, default `1`; it grows about its middle |
| `karaoke.spoken_color` | Letters of the words already said; the text's `color` when omitted |
| `karaoke.unspoken_color` | Letters of the words still to come; the text's `color` when omitted |
| `karaoke.unspoken_opacity` | Opacity of the words still to come, default `1`; `0` builds the line up word by word |
| `karaoke.entrance` | `none` (default), `pop` (grows from half its size with a little overshoot) or `fade`: how each word comes in when it starts; words with an entrance are hidden until then |
| `karaoke.entrance_duration` | Seconds the entrance takes, default `0.15` |

`"karaoke": {}` draws the word being said in yellow and the rest in the
text's color. Build-up captions: `{"unspoken_opacity": 0}`, or `{"entrance":
"pop"}` for words that pop in as they are said. Word times are seconds from
the clip's start, like animation keys, each rounded to the nearest frame;
a word is being said from its `start` until its `end` (between two words
none is). Every word has both times or none does; words come in the order
of the text and do not overlap (`words_out_of_order`); a word may end after
the clip (as after a trim) but not lie wholly outside it
(`word_outside_clip`); a word not found in `content` is `words_mismatch`;
`karaoke` without times is `missing_word_times`. Times without `karaoke`
change nothing on screen and are kept for later.

Every word keeps its place on every frame: the line is laid out once, for
all its words, and a word that grows or gets a box is drawn over its
neighbours without moving them. When words grow (`active_scale` above 1,
or the `pop` entrance's overshoot), the gaps between them are widened
once, for the whole clip, by what the growth needs, and lines break with
those gaps counted: a word at its largest keeps the gap it has at rest
and never touches the next, even in a condensed font. The picture of the clip is as large as its
words get, so `dukcut check` judges `text_clipped` with them at their
largest. Words are found in the text as written, so captions in languages
written without spaces work when `content` is given and each word is a
part of it; letters are placed one by one, left to right, without the
shaping that joined or right-to-left scripts need, as for any text.

Edits keep the words in place like keyframes: `trim` and `split` shift
them, and each part keeps the words whose middle it has (`content` is cut to
match). A split that leaves one half without any word is refused; a `cut`
removes a caption it leaves without words. `speed` does not apply to text.
`dukcut subtitles --words` (with `--font`, `--color`, `--outline`,
`--outline-color` and `--upper` for their look) writes such captions from
a transcript; `{"op": "set", "track": "subs", "fields": {"text.font":
"…"}}` restyles them all at once, keeping each one's words (see
[Words on the timeline](transcripts.md#words-on-the-timeline)). Inside a composition,
`${name}` params work in `word.text` too, so one caption composition can show
other words at the same times; for other times, generate the clips (a
template can fill a whole `words` list from `{{words}}`).

<!-- nav -->

---

[← Project format](project-format.md) · [Contents](README.md) · [Images and shapes →](images-and-shapes.md)
