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
dukcut context project.json --json          # revision, clips, problems and decisions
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

`edit` validates the result and writes any requested preview before saving
the project. A failed operation, validation, preview or history write leaves
the project unchanged. Its reply lists what changed.

```
~ c1 duration 4.0 -> 3.0
~ c2..c3 (2 clips) moved -1.000s
ok  3 tracks, 5 clips, 9.000s, 270 frames, 1920x1080 @ 30 fps
```

| Operation | Effect |
|---|---|
| `add_asset`, `remove_asset` | Register (with its `transcript`, and the `fps` of an image sequence, optionally) or drop a media file; `url` (and `sha256`) in place of `path` for a file [`dukcut fetch`](media-files.md#assets-from-an-address) downloads |
| `set_asset` | Set asset fields, such as `{"transcript": "talk.mp4.transcript.json"}`, `path`, `url`, `sha256`, `fingerprint`; `null` removes the transcript, `url`, `sha256` or `fingerprint` |
| `add_track`, `remove_track` | Add a track (on top, or at `index`; to a `composition` when named) or remove one with its clips; a track some clip's `matte` names is not removed until that `matte` is set to `null` |
| `add_clip` | Add a clip to a track; an id is assigned when omitted |
| `remove_clip` | Remove a clip; `ripple` closes the gap |
| `move_clip` | Change a clip's `start` and/or `track` |
| `trim` | Remove `head`/`tail` seconds from a clip (negative extends); `ripple` keeps what follows adjacent |
| `split` | Split a clip in two at a timeline time. The cut between the halves is a plain one: no transition, fade, audio `crossfade` or `split` |
| `set` | Set any fields of a `clip`, or of every clip of a `track`; `null` resets one to its default |
| `set_track` | Set track fields, such as `duck` or `audio` |
| `set_output` | Set output fields |
| `cut` | Delete a time range from every track of the project and close the gap |
| `cut_ranges` | Delete several `[start, end]` ranges, all given in times from before the edit; overlapping ones are joined and the latest is cut first. A clip cut in several places keeps its id on its first piece, and the others are named in timeline order (`main_2`, `main_3`, …, skipping ids already taken) (see [Transcripts](transcripts.md)) |
| `cut_silences` | Cut the silences inside what a `track` (or `clips`; by default every track that does not duck) plays, leaving `keep` seconds of each at either side, as `cut_ranges` would (see [Transcripts](transcripts.md#removing-silences)) |
| `sync` | Line up `clips` that recorded the same moment by their sound: all but the `reference` move (`adjust: "in"` changes what they play instead), to the frame with the rest in `in`; `mute: "others"` silences them; refused below `min_confidence` (0.4) unless `force`; `drift: true` also corrects clock drift with a `speed`. Or `asset`, `with` and `track`: every clip of `asset` gets a clip of `with` on `track` (see [Syncing recordings](sound.md#syncing-recordings)) |
| `add_composition`, `remove_composition`, `set_composition` | Add an empty composition, remove one no clip plays, set its `params` |
| `add_style`, `set_style`, `remove_style` | Define a look for text clips, set its fields (every clip using it changes), remove one no clip uses (see [Styles](text-and-captions.md#styles)) |
| `group` | Move clips into a new composition and leave one clip playing it (see [Compositions](compositions.md)). Refuses adjustment clips and clips with a `blend` mode, which inside it would only see its own clips |
| `add_marker`, `remove_marker`, `set_marker` | Mark a moment or a stretch under an id, with a `note` and a `chapter` title, on the project, a `composition` or a `clip`; move, lengthen, rename, re-note or re-title one (`""` removes a note or title) (see [Markers and notes](markers-and-notes.md)) |
| `mark_beats` | Mark the bars (or beats, accents, onsets) of a music clip as markers on it: `bar_3`, `beat_12` (see [Beats](beats.md)) |
| `snap` | Move the cuts of a track onto the nearest beats of a music clip, as rolling edits (see [Beats](beats.md)) |
| `punch_in` | Push the picture of the clips of a `track` (or one `clip`) in on a `range`, hold it and bring it back, as `scale` keyframes (see [Animation](animation.md#punch-ins)) |
| `censor` | Hide a `region` of the picture (a mask on the canvas, its keyframes following what it hides) for a `range` or as long as a `clip` shows: an adjustment clip on a new track on top (or `track`) that pixelates it (`how`: `pixelate`, `blur`, `cover`; `amount`), with its feather added outside (see [Hiding part of the picture](compositing.md#hiding-part-of-the-picture)) |
| `follow` | Glue a `clip` (or an adjustment clip's mask) to a `point` of the footage of clip `target` at `at`: the point is followed through the footage and written as `position` keys; the notes say where it was lost (see [Following a point](animation.md#following-a-point)) |
| `stabilize` | Take the shake out of a clip's footage by `strength` (0 to 1, 0.7 by default), as `position`, `rotation` and `scale` keys combined with the clip's own, zoomed in to keep the frame covered (`crop`: `"auto"` or a zoom) (see [Stabilizing](animation.md#stabilizing)) |
| `reframe` | Keep the subject in the frame of `variant` (its `focus` keys), or without one in the project's canvas (each clip's `position` keys, a `contain` clip made `cover`), shot by shot: held while it stays, panned when it walks, cut when it jumps; `clips` or `track`, `smooth` (0 to 1, 0.5). The notes give each shot's behaviour and confidence and the shots to look at (see [Reframing automatically](variants.md#reframing-automatically)) |
| `set_project` | Set the project's `note`, `check`, `fonts` or `metadata` |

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

## Concurrent edits and retries

When several callers edit one project, each edit waits for the previous
writer and reads the latest saved file. A single batch has one undo step.
A reader sees either the complete old file or the complete new one.

Use `--if-revision` when an edit depends on what you saw in `context` or `describe`.
The check coordinates dukcut writers that share the project lock. An
external editor can still save between the final check and replacement.
Use `--idempotency-key` when a timeout or lost reply might lead you to
submit an operation twice. Both flags are optional.

```bash
revision=$(dukcut describe project.json --json | jq -r .revision)
dukcut edit project.json '{"op":"trim","clip":"c3","tail":0.4}' \
  --if-revision "$revision" --idempotency-key cut-237 --json
```

* `revision` is the lowercase SHA-256 of the project file bytes. Reformatting
  JSON changes it. `edit --json` reports the saved revision, or the original
  revision for a dry run. A stale revision gives `revision_conflict` (exit 2).
  Read the project again and reconsider the edit before resubmitting it.
* Give each intended edit its own nonempty key. On a retry, send the same
  key and operations, even if the original `--if-revision` is now stale.
  A matching receipt takes precedence over the revision check. The reply
  has `replayed: true`, `saved: false`, no changes or new preview, and the
  current revision and the original request digest in `receipt`. If the
  current timeline cannot resolve, the reply includes `issues` and omits
  `summary`. Whitespace and JSON field order are ignored.
  Reusing a key with different operations gives `idempotency_conflict` (exit 2).
* Rejected edits and dry runs leave keys available. A successful request
  that makes no change still records its key. Receipts survive undo and redo.
  Deleting the project's history also deletes its receipts. Dukcut tracks
  the project file across its own saves. Replacing the file externally
  (including an editor's save by rename) can invalidate receipts even if
  the replacement has identical contents. Check the project before retrying.

## Undo, history and schemas

`dukcut schema` prints the JSON Schema of the project format and
`dukcut schema --ops` that of the operations. Undo history lives in `.dukcut/`
next to the project and also captures changes made to the file by hand.
`edit`, `undo`, `redo`, `subtitles`, `choose`, `templates add`, `fetch` and
`relink` share a per-project file lock. Other programs editing the JSON by
hand do not participate in this lock. Preview images and downloaded media
are separate files and can remain on disk if a subsequent save fails.

On Unix, replacement requires write access to both the file and its
directory. The new file copies the original mode bits. Its owner is the
saving user, and its group and ACL follow the directory's creation rules.
Set directory inheritance appropriately for shared projects.

On Unix, dukcut syncs the history and project directories during a save.
If it reports a sync failure after replacement, the edit may already be
visible. Retry with the same idempotency key or inspect the project before
reapplying an unkeyed edit.

The first history write copies older snapshots into a separate `v2`
directory beside the canonical project. If you used a file symlink with
the old CLI, use that same path for the first write to import its history.
Older binaries keep their own history and cannot update these
receipts. After switching back, dukcut treats changes made by the older
binary like manual edits. If a save is interrupted, preserve any hidden
`.dukcut-*.tmp` files beside the project. The journal uses the staged
file's presence to tell whether the project rename completed. Older
journals only have revisions. If neither matches, back up the intervening
edit and history before restoring a known before or after revision.

### When legacy history cannot be imported

An unreadable or invalid legacy `head` or a missing snapshot can prevent
the first write. Stop all writers and back up the project and its entire
`.dukcut/history/<project filename>/` directory. If there is no `v2/head`,
restore the legacy files from a good backup, or move the whole per-project
directory to a safe location outside `.dukcut/history/`. Validate the project
and resume editing. Moving the directory starts fresh history, so prior undo
steps and retry receipts remain only in the backup. Check the current edit
before resubmitting any earlier requests. If `v2/head` exists, keep it in
place and investigate the current journal instead.

## Before and after pictures

Pictures carry their own labels (time and topmost clip), and `--preview` /
`--image` put the state before an edit on the top row and after it below.

<!-- nav -->

---

[← Sound](sound.md) · [Contents](README.md) · [Checking →](checking.md)
