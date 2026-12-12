# Editing a project

You rarely need to rewrite a project by hand. These commands let you (or an
agent) change it one operation at a time, read only the part that matters
and look at frames, without re-reading the project or rendering it.

## The commands at a glance

```bash
# Edit: one operation or an array, applied all or nothing
dukcut edit project.json '{"op":"trim","clip":"c3","tail":0.4,"ripple":true}'
dukcut edit project.json '[{"op":"cut","start":12,"end":14.5}]' --preview cut.png
dukcut undo project.json
dukcut redo project.json

# Read only the part that matters
dukcut describe project.json                # whole timeline, compact
dukcut describe project.json --at 12.5      # what plays at an instant
dukcut describe project.json --at @hook_end # ... at a marker
dukcut describe project.json --clip c3      # one clip, with its spare source
dukcut describe project.json --range 10:20
dukcut markers project.json                 # named moments, their notes, what plays there
dukcut diff old.json new.json --image cmp.png

# Look
dukcut frame project.json --at 12.5 -o f.png --width 640
dukcut sheet project.json -o sheet.png --count 12       # frames spread evenly
dukcut sheet project.json -o cuts.png --cuts            # before/after each cut
dukcut sheet project.json -o marks.png --markers        # one frame per marker

# Choose: the same moment with different edits, side by side (working-with-an-agent.md)
dukcut options project.json -o round --at 12.5 --try 'As it is=[]' --try 'Warm={"op":"set","clip":"c1","fields":{"grade.temperature":0.3}}'
dukcut choose project.json round b

# Lint: gaps, black pictures, flashes, soft footage, text that is too small,
# brief, faint or near the edge, clipping, clicks, cuts inside words, music
# over speech and more (see checking.md); also prints the loudness and
# peak of the mix as it will be rendered
dukcut check project.json
```

## Edit operations

```sh
dukcut schema --ops
dukcut edit --help
```

### Setting fields

`set`, `set_track`, `set_output`, `set_asset`, `set_composition`,
`set_style` and `set_project` take `fields`. A field's value replaces what was there whole,
an object as much as a number: `{"transition": {"kind": "whip", "duration":
0.3}}` is the whole new transition, nothing of the old one is kept. `null`
resets a field to its default. A dotted name reaches inside an object and
sets just that field, keeping the others:

```bash
dukcut edit project.json '{"op":"set","clip":"subs_1","fields":{"text.font":"fonts/Anton.ttf","text.outline":0.12}}'
dukcut edit project.json '{"op":"set","track":"subs","fields":{"text.karaoke.active_color":"#ff3366"}}'   # every caption
dukcut edit project.json '{"op":"set","clip":"c1","fields":{"grade.saturation":0,"text.font":null}}'
```

Objects on the way are made when missing (`"audio.highpass": 80` on a clip
with no `audio` yet), and `null` at the end removes only that field. A
number in the path picks an item of a list that is there, counted from 0:
`"text.words.1.font": "Inter Black"` restyles the second styled part of a
text and leaves the others, and `"text.words.1": {...}` replaces that item
whole. An item cannot be added or removed this way (`null` on it is
refused), nor one past the end: set the list whole for that, as with
keyframes. To change the kind of a tagged
object, such as a transition from `zoom` to `whip`, set it whole, since its
other fields belong to the old kind. With `"track"` instead of `"clip"`,
`set` applies the same fields to every clip of that track: one operation
restyles all its captions.

### Times can be markers

Every time an operation takes (`cut`'s `start` and `end`, `cut_ranges`,
`mark_beats`', `cut_silences`', `punch_in`'s and `censor`'s `range`,
`split`'s `at`, `move_clip`'s `start`, `add_marker`/`set_marker`'s `at`) can
be a marker reference instead of a number, such as `"@hook_end"` (see
[Markers and notes](markers-and-notes.md)). Times inside clips (`start`,
`duration`, keyframes) stay numbers.

## Undo, history and schemas

`dukcut schema` prints the JSON Schema of the project format and
`dukcut schema --ops` that of the operations. Undo history lives in `.dukcut/`
next to the project and also captures changes made to the file by hand.

## Before and after pictures

Pictures carry their own labels (time and topmost clip), and `--preview` /
`--image` put the state before an edit on the top row and after it below.

<!-- nav -->

---

[← Sound](sound.md) · [Contents](README.md) · [Checking →](checking.md)
