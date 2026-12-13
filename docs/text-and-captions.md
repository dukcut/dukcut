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
| `text.font` | A font by name, `"Inter Bold"`, or a `.ttf`/`.otf` file relative to the project; a system sans-serif font when omitted (see [Fonts](#fonts)). Characters it lacks come from other installed fonts, emoji from a color one; see [Scripts, fallback and emoji](#scripts-fallback-and-emoji) |
| `text.align` | `left`, `center` (default) or `right` |
| `text.max_width` | Widest a line may be, as a fraction of the canvas width, default `0.9` |
| `text.background` | Color of a box behind the text |
| `text.background_opacity` | How opaque that box is, default `0.6` |
| `text.outline` | Width of a contour around the letters, as a fraction of `size` (`0.1` is thick) |
| `text.outline_color` | Color of the contour, default black |
| `text.highlight` | A part of `content` drawn in `text.highlight_color` (default `#ffd400`), e.g. the key word of a title |
| `text.line_height` | Distance between lines as a multiple of `size`, like CSS `line-height`; the font's own when omitted |
| `text.letter_spacing` | Extra space between letters as a fraction of `size`: `0.05` adds 5%, negative tightens, `-0.5` to `1`, default `0`; see [Spacing, shadow and digits](#spacing-shadow-and-digits) |
| `text.shadow` | A shadow under the letters and their outline: `true` for a soft drop shadow, an object for its look, `false` for none |
| `text.digits` | `tabular` (every digit 0-9 as wide) or `proportional` (the font's own widths); tabular when the text has a `number`, proportional otherwise |
| `text.words` | Parts of the text with a style of their own and, for captions, the time each is said; see below |
| `text.karaoke` | How timed `words` look as they are said; see [Captions word by word](#captions-word-by-word) |
| `text.style` | Id of one of the project's `styles`, whose fields apply where the text leaves them out; see [Styles](#styles) |
| `text.number` | A number, fixed or animated, written where `content` says `{#}`: a counter, a percentage, a countdown, a timer; see [Numbers that count](#numbers-that-count) |
| `text.animate.cursor` | Draw a caret in the text color during a forward typewriter entrance, e.g. `{"in":"typewriter","cursor":true}` inside `animate` |
| `text.animate` | How its letters, words or lines come in and go out, one after another: `{"in": "typewriter"}`; see [Animating text](#animating-text) |

Text is centered on the clip's `position` and takes `scale`, `opacity`, fades
and animation like any other clip. It is drawn for the size it is shown at,
so text scaled up stays as sharp as text written that large. `dukcut subtitles project.json subs.srt`
turns an `.srt` file into one text clip per subtitle on its own track;
without a file it makes them from the transcripts of the project's assets,
where the clips play them (see [Transcripts](transcripts.md)). With
`--export out.srt` (or `.vtt`) it writes those subtitles, or with `--from
TRACK` the text clips of a track, to a file to upload beside the video
instead (see [Exporting a subtitle file](transcripts.md#exporting-a-subtitle-file)).

## Styles

A style is a look defined once, in the project's `styles`, and used by any
text clip with `text.style`. Captions, titles and lower thirds then share
it, and changing the style changes every clip that uses it.

```json
"styles": {
  "caption": {"font": "fonts/Anton.ttf", "size": 0.07, "outline": 0.14,
              "karaoke": {"entrance": "pop", "active_color": "#ffd400"}},
  "title":   {"font": "fonts/Inter-Black.ttf", "size": 0.12, "color": "#ffe066"}
},
"tracks": [{"id": "subs", "kind": "video", "clips": [
  {"id": "s1", "start": 0, "duration": 2, "position": [0, 0.8],
   "text": {"style": "caption", "words": [{"text": "Hello", "start": 0, "end": 0.5}]}},
  {"id": "t1", "start": 2, "duration": 3,
   "text": {"style": "title", "content": "Hello", "color": "#ffffff"}}]}]
```

A style holds any of the fields of `text` that say how it looks: `size`,
`color`, `font`, `align`, `max_width`, `background`, `background_opacity`,
`outline`, `outline_color`, `highlight_color`, `line_height`,
`letter_spacing`, `shadow`, `digits`, `karaoke` and `animate`. What a clip says stays on the clip: `content`, `words` and
`highlight`. Any other field is refused, as everywhere in the format.

A field the clip's `text` sets itself wins over the style's, even when it
is set to its default value: `"outline": 0` on a clip turns off the
style's outline, and `"shadow": false` its shadow. A field left out, or set to `null`, takes the style's.
`karaoke` is one field: a clip's own `karaoke` replaces the style's whole,
nothing of it is merged, and a style's `karaoke` only applies to clips
whose words have times, so a caption style also serves plain titles.
`animate` is one field too, taken by clips without `words` or `number`;
`"animate": {}` on a clip turns off the style's. An
animated `color` in a style is allowed; its keyframe times are seconds of
each clip that uses it. A font path in a style is relative to the project
file, like `text.font`. Styles are project-wide: clips inside
`compositions` use the same `styles`. A style cannot be based on another.

What is drawn, and the render cache, only see the merged text: a clip that
uses a style renders, and reuses cached pieces, exactly like the same clip
with the style's fields written out. Changing a style encodes again only
the pieces that show its clips. A style that does not exist is
`unknown_style` at the clip's `text/style`; a wrong value in a style is
reported once, at `/styles/<id>/<field>`, with the code it has on a clip.
`dukcut check` notes a style no clip uses (`unused_style`).

| Operation | Effect |
|---|---|
| `add_style` | Define a style: `{"op": "add_style", "id": "caption", "fields": {"size": 0.07, "outline": 0.14}}` |
| `set_style` | Set its fields as `set` does: a field replaces its value whole, `null` removes it, a dotted name reaches inside (`"karaoke.active_color"`) |
| `remove_style` | Remove a style no clip uses; it names the clips that still use it |

Restyling every caption is one edit of the style:

```bash
dukcut edit project.json '{"op":"set_style","style":"caption","fields":{"font":"fonts/Bebas.ttf","karaoke.active_color":"#ff3366"}}'
dukcut edit project.json '{"op":"set","track":"subs","fields":{"text.style":"caption"}}'   # a track takes a style
```

`dukcut subtitles --use caption` writes captions that use the style and
carry only the look flags given on the command line (see [Word-by-word
captions](transcripts.md#word-by-word-captions)). `describe` shows a
clip's style after its text (`text "Hello" style caption`), and `diff`
lists a changed style with the number of clips using it.

## Fonts

`text.font` (and the `font` of a style, and `subtitles --font`) names a
font by its family, weight and style, the way people write them, or by
file:

```json
"font": "Inter"
"font": "Inter Bold"
"font": "Inter 600 Italic"
"font": "Montserrat Extra Bold"
"font": "DejaVu Sans Mono"
"font": "Inter-SemiBold"
"font": "fonts/Anton-Regular.ttf"
```

A value that ends in `.ttf`, `.otf`, `.ttc` or `.otc`, has a `/` or `\`
in it, or is the name of a file beside the project, is a file, relative to
the project file (the first face of a collection). Anything else is a
name. Upper and lower case do not matter.

A name is read as the longest family name there is, then the words after
it: a weight (`Thin`, `Extra Light`, `Light`, `Regular`, `Medium`,
`Semi Bold`, `Bold`, `Extra Bold`, `Black`, or a number from 1 to 1000),
`Italic` or `Oblique`, and a width (`Condensed`, `Expanded`, `Semi
Condensed` …). So `DejaVu Sans Mono` is that family, not DejaVu Sans in
some "Mono" style. A PostScript name such as `Inter-Bold` names one face.
When the family has no face of that weight or style, the nearest is drawn,
chosen as CSS chooses (a missing 600 takes 700 before 500).

Fonts are looked for, in order:

1. in a `fonts` folder beside the project file (and its subfolders);
2. in the folders and files of the project's `fonts` list, relative to
   the project file: `"fonts": ["../../media/fonts"]`;
3. among the fonts installed on the machine.

A family found in 1 or 2 is matched among the project's faces alone, so
its weights come from the files the project carries, never half from the
machine. **For the same text on every machine, put the font files in the
project's `fonts` folder** (or a folder in its `fonts` list) and name them
by family, or name the files themselves.

A name no font has is drawn with the default font, and a missing weight or
style with its nearest neighbour; neither stops a render, since the
machine that renders may have the font. `dukcut check` reports both:
`font_not_found` (with the closest family names, so a typo shows) and
`font_substituted` (with the face drawn and its file). `dukcut fonts`
lists every family with its weights, styles and files, the project's first
with `--project`; `dukcut fonts "Inter Semi Bold" --project project.json`
shows which face a name finds.

A variable font is drawn at its default instance: its axes are not set,
so `"Inter 650"` with a variable Inter draws its default weight, and
`check` says so (`font_substituted`). Use the static file of that weight
for another. Renders keep text by the font file drawn, not by its name:
installing or replacing a font draws the text again.

## Scripts, fallback and emoji

Text is shaped the way browsers do it (HarfBuzz rules): letters are
kerned and joined into ligatures where the font says so, Arabic letters
join, Indic letters form their clusters, and accents sit over the letter
before them. Each line is put in order by the Unicode bidirectional
algorithm, so Arabic and Hebrew read right to left, with numbers and
Latin words inside them left to right. `align` keeps its meaning on the
canvas: `right` puts a right-to-left line against the right edge, as it
puts any line. Lines break where Unicode allows (between words, and
between Chinese or Japanese characters); a word longer than a line is
broken between its letters.

A character the text's font does not have is drawn from another font
installed on the machine: the first, in a fixed order, that has it
(common sans-serif families first, then Noto Sans fonts, then the rest,
catch-all bitmap fonts like Unifont last). The same machine always picks
the same font, but another machine may have other fonts, so the picture
can differ where the video is rendered. Emoji are drawn in their own
colors from an installed color emoji font (Noto Color Emoji, Apple Color
Emoji, Segoe UI Emoji): sequences such as families, skin tones, flags and
keycaps are one emoji. The text's `color`, its `outline` color and the
color a caption gives the word being said do not tint them; opacity and
fades still apply, and an outline goes around them.

`dukcut check` names every character drawn from another font, and the
font, as `font_fallback` (info), and characters no installed font has,
which show as empty boxes, as `missing_glyph`. For the same picture on
every machine, set `text.font` to a font kept with the project (see
[Fonts](#fonts)) that has every character the text uses; emoji always come from the machine's
emoji font.

## Spacing, shadow and digits

```json
"text": {"content": "BREAKING", "size": 0.1, "letter_spacing": 0.08,
         "outline": 0.08, "shadow": {"offset": [0.04, 0.06], "blur": 0.15, "opacity": 0.7}}
```

`letter_spacing` adds space between letters, as a fraction of `size` (so
it scales with the text and with a word's own `size`): `0.05` adds 5% of
the letter height after each letter, a negative value tightens. It goes
between clusters, never inside one: a letter with its accents, an Indic
cluster and an emoji sequence stay whole. Nothing is added after the last
letter of a line, so centered text stays centered. Letters of Arabic and
the other scripts whose letters join (Syriac, N'Ko, Mongolian, Adlam and
the like) are not spaced from each other, which would break their joins;
the spaces between their words are. While it is not `0`, optional
ligatures (`fi`, `fl`) are turned off, as CSS does, so their letters are
spaced too. Wrapping, alignment, the background box, the outline and a
caption's word boxes all follow the spaced letters. It cannot be animated.

`shadow` draws a shadow under the letters and their outline (emoji
included), from their shape together, in one pass:

| Field | Meaning |
|---|---|
| `shadow.color` | `"#rrggbb"`, default black |
| `shadow.opacity` | `0` to `1`, default `0.6` |
| `shadow.offset` | `[right, down]` as fractions of `size`, each `-1` to `1`, rounded to whole pixels, default `[0.05, 0.05]` |
| `shadow.blur` | How far its edge fades, as a fraction of `size`, like the blur radius of a CSS shadow, `0` (a hard, exact copy) to `1`, default `0.1` |

`"shadow": true` (or `{}`) is that soft drop shadow; `false` turns off a
style's. With `offset` `[0, 0]` it is a glow: `{"color": "#00e5ff",
"offset": [0, 0], "blur": 0.4, "opacity": 0.9}`. It falls over the
`background` box but under the letters, and the text keeps its place:
the picture grows on every side by the shadow's reach. `dukcut check`
measures the letters, not the shadow, for `text_near_edge` and
`text_clipped`. A caption has one shadow for the whole text as it looks on
each frame, so a word being said, grown or in its box, casts its shadow
with the others and never a second one over its neighbours; a word's box
covers the shadow under it. The clip's own [`shadow`](compositing.md#shadows)
is a different thing: it is cast by the whole picture, box included, in
fractions of the canvas, and turns with the clip; `text.shadow` is
measured on the letters and can be part of a style.

`digits: "tabular"` gives every digit 0-9 the same width: the font's own
tabular digits (OpenType `tnum`) when it has them, otherwise each digit
is centered in the width of the widest. The picture is then as wide as
the text's advances rather than only its ink, so a number that changes
while keeping its count of digits leaves the rest of the text exactly
where it was. A text with a `number` is tabular unless it says
`"digits": "proportional"`; other text keeps the font's widths unless it
says `"tabular"`.

Text that sets none of these is drawn, and cached, exactly as before they
existed. Readable captions over busy footage: an `outline` around the
letters and a soft `shadow` under them.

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
| `word.font` | Its own font, named like `text.font`: `"Inter Black"`, `"DejaVu Serif Italic"`, or a file; the text's font when omitted. See [Mixing fonts, colors and sizes](#mixing-fonts-colors-and-sizes) |
| `word.start`, `word.end` | Seconds from the start of the clip when it is said (captions, below) |

Without `content` the text is the words one after the other, a space
between two; a word whose text ends with a line break (`"world\n"`) ends
its line. Parts of `content` between the words keep the text's own style.
The whole text is laid out once, so a larger word or a box never moves the
others out of place. `highlight` stays the simple way to color one part;
it cannot be combined with `words` (give that word a `color` instead).

### Mixing fonts, colors and sizes

A word can also have its own `font`, so one text mixes faces: a price in
a heavier weight, an italic serif word in a sans title, one emphasised
word of a caption.

```json
"text": {"content": "Save {#}% today", "size": 0.08, "font": "Inter",
         "number": {"value": 50},
         "words": [{"text": "{#}%", "font": "Inter Black", "color": "#ffd400", "size": 1.3}]}
```

`word.font` is found exactly as `text.font` is: a family name with its
weight and style among the project's fonts first, then the installed ones,
or a font file relative to the project file. A weight or italic comes with
the name (`"Inter Bold Italic"`); there are no separate bold or italic
flags. Characters the word's font lacks still come from other installed
fonts.

The text stays one paragraph. Its parts are shaped each with its own font
(so letters on either side of a part's edge never form a ligature), but
Unicode orders the scripts and breaks the lines over the whole text: a
line breaks between a part and its neighbours where there is a space, and
inside a part only when it is wider than a line. All parts of a line sit
on one baseline, and a line is as tall as its tallest part: the distance
between lines is each part's font's own at its size, the largest on the
line, and `line_height` multiplies it as it does the text's. `align`,
`max_width`, the `background` box, `outline`, `shadow`, `letter_spacing`
and tabular `digits` apply to the whole text, every part included; a part
cannot set its own outline color, opacity or spacing.

A word is found after the one before it, so to style the second of two
equal parts, list the first too, with nothing set: `"words": [{"text":
"50%"}, {"text": "50%", "color": "#ff0000"}]`. A word that is not found is
`words_mismatch`. A font file that is not there is `font_unreadable` at
`text/words/N/font`; a name no font has is drawn with the text's font, and
`dukcut check` reports it, like `font_fallback` and `missing_glyph`, for
that word (`text t word 1 "50%": ...`). A word smaller than the text
(`size` under 1) is judged by its own size for `text_too_small`.

A part's font is not part of a style: a style is the look of a whole text.
To restyle one part across a track, `set` it by its place in the list:
`{"op": "set", "track": "titles", "fields": {"text.words.0.font": "Inter Black"}}`
(see [Editing](editing.md)). `describe` lists each part with what it sets
(`styled "{#}%" font "Inter Black" color #ffd400 size 1.3`), and the render
cache keys a text by its parts' settings and the font files they use, so
a changed font is drawn again; text whose words set no font keeps its
pixels and cache keys.

## Numbers that count

`text.number` writes a number into `content` where it says `{#}`, as it is
on each frame. Its `value` is fixed or moves through keyframes with eases,
like any [animated](animation.md) property, so a stat reveal, a countdown
or a running timer is one clip:

```json
"text": {"content": "{#} users", "size": 0.12,
         "number": {"value": [{"t": 0, "v": 0, "ease": "out_expo"}, {"t": 1.5, "v": 12500}], "separator": ","}}
```

| Example | `content` | `number` | Shows |
|---|---|---|---|
| Stat reveal | `"{#} users"` | `{"value": [{"t": 0, "v": 0, "ease": "out"}, {"t": 1.5, "v": 12500}], "separator": ","}` | `0 users` … `12,500 users` |
| Money, short | `"${#}"` | `{"value": [{"t": 0, "v": 0}, {"t": 2, "v": 1200000}], "form": "compact", "decimals": 1}` | `$0` … `$1.2M` |
| Percentage | `"{#}%"` | `{"value": [{"t": 0, "v": 0, "ease": "out"}, {"t": 1, "v": 73}]}` | `0%` … `73%` |
| Countdown | left out | `{"value": [{"t": 0, "v": 10}, {"t": 10, "v": 0}], "round": "up"}` | `10` … `1`, then `0` |
| Timer | left out | `{"value": [{"t": 0, "v": 0}, {"t": 90, "v": 90}], "form": "mm:ss", "round": "down"}` | `00:00` … `01:30` |
| European | `"{#} €"` | `{"value": 12500.5, "separator": ".", "decimal_mark": ",", "decimals": 2}` | `12.500,50 €` |

| Field | Meaning |
|---|---|
| `value` | The number: fixed, or keyframes with eases. Seconds with a time `form` |
| `decimals` | Digits after the decimal mark, all written (`2` shows `3.50`), default `0`, at most `6`. In `compact`, those of the shortened value; in a time form, of the seconds |
| `separator` | Between groups of three digits: `","` for `12,500`, `"."` for `12.500`, `" "` for `12 500`. None by default |
| `decimal_mark` | Before the decimals, default `"."` |
| `pad` | The fewest digits of the whole part, zeros in front: `3` shows `007`. In a time form, of its first field |
| `sign` | `auto` (default): a minus below zero; `always`: a plus above zero too. Zero has no sign |
| `form` | `plain` (default); `compact`: `K`, `M`, `B`, `T` from a thousand on (`1.2K`), the whole value below; `mm:ss` (minutes not cut at an hour) or `h:mm:ss`, the value being seconds |
| `round` | `nearest` (default, halves away from zero), `down` or `up` |

The value is brought to the digits shown by `round`, and between two keys
whose ease does not overshoot it never shows past them: a count easing to
100 shows `100` from its last key on, never `101` on the way. An ease that
overshoots (`out_back`, a spring with bounce) goes past on purpose.

Only `{#}` is replaced; every other brace is written as it is, so `{#}`
does not clash with `{{placeholders}}` of templates or `${param}` of
compositions, and both work in the same text. Without `content` the
number is shown alone. `content` without `{#}` is refused.

A word of `words` (without times) can hold the `{#}`, to give the number
alone its own font, color or size: `"words": [{"text": "{#}%", "font":
"Inter Black", "color": "#ffd400"}]` styles `50%` and leaves the rest of
the text as it is. The word must hold the whole `{#}`. A number with
words that have times (a caption) is `number_with_words`: put the number
in a text clip of its own.

Everything else about the text applies to the text with its number:
styles, outline, background box, wrapping, `highlight` of another part.
Each frame draws the text exactly as the same text written out would be.
With `align` `left` or `right`, the text grows from that edge, placed as
wide as it ever gets, so changing digits do not shift it; centered, it
grows both ways about its middle. Its digits are tabular (see [Spacing,
shadow and digits](#spacing-shadow-and-digits)), so while the number keeps
its count of digits, the text around it stays still even with a font
whose digits differ in width; `"digits": "proportional"` keeps the font's
widths.

Only the text is drawn again when what it shows changes, and the render
cache keys a piece by what it shows on each frame: once the count holds,
pieces are reused like those of any still text. `describe` shows
`text "{#} users" number "0 users".."12,500 users" 0.000-1.500`, `diff` the
same for a changed number, and `dukcut check` measures the text at its
widest, so a count that only runs off the edge at its end is reported.

## Animating text

`text.animate` brings a text in letter by letter, word by word or line by
line at the start of its clip (`in`), and takes it away the same way at the
end (`out`): a typewriter, words popping in for a hook, a lower third
rising line by line. Each is a preset, or an object with its fields:

```json
"text": {"content": "Hello world", "animate": {"in": "typewriter"}}
"text": {"content": "Stop scrolling", "animate": {"in": "pop", "out": "fade"}}
"text": {"content": "Jane Doe\nDirector", "background": "#000000",
         "animate": {"in": {"preset": "rise", "by": "line", "duration": 0.6}, "out": "fade"}}
"text": {"content": "Spin", "animate": {"in": {"by": "letter", "duration": 1.2, "stagger": 0.7,
         "order": "center", "ease": "out_back", "opacity": 0, "scale": 0.3, "rotation": -90}}}
```

| Preset | Stands for |
|---|---|
| `typewriter` | `{"by": "letter", "duration": 1, "stagger": 1, "ease": "linear", "opacity": 0}`: each letter appears at once, in turn |
| `fade` | `{"by": "word", "duration": 0.8, "stagger": 0.5, "ease": "out_cubic", "opacity": 0}` |
| `rise` | `fade` with `"offset": [0, 0.5]`: each word rises half its size into place |
| `pop` | `fade` with `"duration": 0.6, "ease": "out_back", "scale": 0`: each word grows past its size and back |

| Field | Meaning |
|---|---|
| `preset` | The preset whose fields apply where the object leaves them out; `fade` when there is none |
| `by` | `letter`, `word` (what lies between spaces, punctuation included) or `line` |
| `duration` | Seconds the whole entrance (or exit) takes, from the first unit starting to move to the last in place |
| `stagger` | How much of `duration` goes to starting the units one after another, `0` to `1`. At `0` they all move together for the whole `duration`; at `1` each appears at once, in turn. Each unit moves for `duration × (1 − stagger)`, and the starts are spread evenly over the rest |
| `order` | Which unit moves first: `forward` (reading order), `backward`, `center` (from the middle out) or `random`. `forward` for `in`, `backward` for `out` |
| `seed` | Which `random` order, default `0`: the same seed gives the same order on every render |
| `ease` | How each unit moves over its time, any [ease](animation.md#eases); overshooting ones (`out_back`, `out_elastic`, a spring) go past the place and come back |
| `opacity` | The opacity a unit comes from, `0` to `1`; `1` keeps it opaque |
| `offset` | `[right, down]` a unit comes from, in multiples of `size`, each `-4` to `4` |
| `scale` | The size a unit grows from, as a multiple of its own, `0` to `4`, about its middle |
| `rotation` | Degrees clockwise a unit turns from, `-360` to `360`, about its middle |

The rule for timing is the whole entrance's `duration`, not a time per
unit, so a text takes as long whatever its length, and the clip's time is
known without counting letters. The exit ends on the clip's last frame and
runs the other way: `out` written like `in` (with its default `backward`
order) shows the entrance's frames in reverse. An entrance and an exit
longer together than the clip are refused (`animate_too_long`).

The text is laid out once, as it is without `animate`: its line breaks,
alignment, outline, shadow, spacing and box do not change, and each unit
moves from its own final place, its outline and shadow with it. The box is
there from the start, so a lower third's letters rise into a box already
in place (a box that grows with the text is not offered; animate the clip's
own `scale` or `crop` for that). Once every unit is in place, the frame is
exactly the same text without `animate`, and the render cache reuses its
pieces.

A `letter` is what the shaper draws as one: a letter with its accents, an
emoji with its skin tone or a flag, a ligature (`fi` in fonts that join
it, unless `letter_spacing` turns ligatures off). In Arabic and other
joined scripts a joined word stays whole, as its letters cannot be pulled
apart without breaking the joins. Reading order is the order of the text,
so right-to-left text starts from the right.

The clip's own `position`, `scale`, `opacity` keyframes and fades still
apply over the whole text. `animate` cannot be used with `words` (captions
come in word by word with [`karaoke.entrance`](#captions-word-by-word)) or
with `number` (bring a number in with the clip's own keyframes). A style
can carry `animate`. With `"cursor": true` alongside `"in": "typewriter"`, a caret
follows the last visible cluster in reading order, including on wrapped
lines and in right-to-left text. It disappears when the entrance ends. `describe` shows
`animate in typewriter, out rise by line 0.6s`; `dukcut check` counts the
time to read a text from when it is all in place to when it starts to go
out (`text_too_brief`).

### A travelling wave

`text.animate.wave` moves units between the entrance and exit. The layout
stays fixed. A positive delay sends the wave in reading order, a negative
one reverses it. With an entrance or exit the amplitude ramps at that
boundary over a quarter cycle or 0.15 seconds, whichever is shorter.

```json
{"content":"PULSO","animate":{"wave":{"by":"letter","period":1,
  "delay":0.115,"offset":[0,0.065],"rotation":3.5,"scale":0.045}}}
```

Choose `letter`, `word` (default) or `line`. The required `period` is
0.001–3600 seconds. The other fields default to zero. `delay` is seconds
per unit (−60 to 60), `offset` is a pair of peak displacements in em
(−4 to 4), `rotation` is degrees (−360 to 360) and `scale` is the swing
around 1 (0–1). A scale of 0.1 varies between 90% and 110%.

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
`--outline-color` and `--upper` for their look, or `--use STYLE` for a
[style](#styles)) writes such captions from a transcript; `set_style`, or
`{"op": "set", "track": "subs", "fields": {"text.font": "…"}}`, restyles
them all at once, keeping each one's words (see
[Words on the timeline](transcripts.md#words-on-the-timeline)). Inside a composition,
`${name}` params work in `word.text` too, so one caption composition can show
other words at the same times; for other times, generate the clips (a
template can fill a whole `words` list from `{{words}}`).

## Captions per speaker

When the transcripts say who speaks (see [Speakers](transcripts.md#speakers)),
`dukcut subtitles` never puts two people in one caption: a new speaker
starts a new one. Each speaker's captions can look their own way:

```bash
dukcut edit project.json '{"op":"add_style","id":"host","fields":{"color":"#ffd166","outline":0.1}}'
dukcut edit project.json '{"op":"add_style","id":"guest","fields":{"color":"#8ecae6","outline":0.1}}'
dukcut subtitles project.json --use-speaker ana=host --use-speaker ben=guest
dukcut subtitles project.json --names            # "ANA: So, ready?", as captions for the deaf do
```

`--use-speaker ID=STYLE` (repeatable; ID is the speaker's id or name, in
any case) gives that speaker's captions the project's style, as `--use`
does for all of them. Without it, the transcript's own `speakers` entry
decides: its `style`, or else its `color` on the letters. `--color` and the
other look flags still apply to every caption. `--names` starts each
caption with its speaker's name in capitals; it cannot be combined with
`--words`. A style that does not exist is `unknown_style`, before anything
is written.

<!-- nav -->

---

[← Project format](project-format.md) · [Contents](README.md) · [Images and shapes →](images-and-shapes.md)
