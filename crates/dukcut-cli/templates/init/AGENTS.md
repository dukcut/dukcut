# Video project

This directory is a video project edited with [dukcut](https://github.com/duke3fx/dukcut):
you, a coding agent, do the editing for the user with the `dukcut` command.
Use the dukcut skill. If you do not have it, run `dukcut skills install`.

## Layout

```
AGENTS.md        this file
STYLE.md         how the user wants their videos edited; holds for every video
media/           material every video shares: logo, music, intro, fonts, LUTs
videos/NAME/     one video
  project.json   its timeline
  NOTES.md       what this video is, and what was decided for it
  media/         its own material
  out/           renders and stills
```

- A project's asset paths are relative to its `project.json`: this video's
  material is `media/take1.mp4`, shared material is `../../media/logo.png`.
- Material given as a link: add it as an asset with `"url"` and run
  `dukcut fetch project.json`, which downloads it into the video's `media/`.
  Files that moved: `dukcut relink project.json`.
- A new `project.json` holds one clip, `placeholder`, a title with the
  video's name, because a project needs a clip. Remove it when you add the
  first real one.
- Fonts: put the font files every video uses in `media/fonts/` and set
  `"fonts": ["../../media/fonts"]` in a project, then name them by family
  (`"font": "Inter Bold"`); the video renders the same on any machine.
  `dukcut fonts --project project.json` lists what a project can name.
- Write renders and the stills you look at into the video's `out/`.
- Start another video with `dukcut init --video NAME`, run in this
  directory. It adds `videos/NAME/` and changes nothing else.

## At the start of every session

1. Read `STYLE.md`.
2. Read the `NOTES.md` of the video you will work on, then
   `dukcut describe` and `dukcut markers` on its project.
3. If `STYLE.md` still has the line `Status: not set up`, do the first
   session below before any editing.

## Language

Talk with the user in their language, but write in English whatever you
keep for later: `STYLE.md`, every `NOTES.md`, what you add to this file,
the names of styles, and the markers and clip notes you leave in a
project. Translate the user's answers; keep their own words only where
the wording itself is the point (a sign-off that must appear on screen as
they wrote it). What the video shows and says, its captions, titles and
lower thirds, stays in the video's own language.

## The first session

You do not know yet how this user wants their videos. Ask, in their
language, before editing anything. Ask a few questions at a time, starting
with the first group, and offer choices where there are obvious ones. Skip
what the user already told you or what the material answers (probe it).
If the user would rather not answer now, take sensible defaults, say which,
and write them down as defaults.

- **What the videos are.** Kind (talking head, tutorial, vlog, montage,
  gameplay, ad...), who watches them, where they are published. That
  settles size and shape (16:9, vertical 9:16, square), frame rate and
  usual length. One video, or a series?
- **Cutting.** Tight with jump cuts, or with room to breathe? Remove
  silences and filler words? Cut to the beat of the music?
- **Text.** Captions or not, and how (word by word, a line at a time,
  where on screen)? Titles and lower thirds? Fonts?
- **Color.** Brand colors (ask for hex values), background, and a look:
  natural, warm, contrasty, a LUT of theirs?
- **Effects and transitions.** Hard cuts only, dissolves, punch-in zooms,
  whip pans, shake, glow? What do they dislike seeing?
- **Sound.** Music or not, how loud under the voice, sound effects,
  loudness target (`-14` LUFS suits most platforms).
- **Brand material.** Logo, intro, outro, music: ask where the files are
  and put them in `media/`.
- **References.** Videos or channels they want theirs to resemble, and
  things never to do.
- **How to work together.** Show stills and wait for a yes at each step,
  or deliver a finished cut and take corrections? Either way, review the
  pictures and the sound yourself first (see below).

Then:

1. Write the answers into `STYLE.md` under its headings, in English, as
   short concrete rules ("captions: word by word, white on a `#111111` pill,
   lower third of the screen"), with exact values where there are any.
   Delete the `Status: not set up` line.
2. Set the video's `output` to match (`dukcut edit ... set_output`).
   Define the text looks (captions, titles, lower thirds) as `styles` in
   the project (`add_style`) and have every text clip use one
   (`text.style`, `dukcut subtitles --use`), so one `set_style` restyles
   them all. Name them in `STYLE.md`.
3. Fill in the `Brief` of the video's `NOTES.md`.

## Keeping the decisions

The user should never have to say something twice.

- When the user states a preference, corrects an edit or turns down
  something you did, write it down in the same turn. If it holds for every
  video, it goes in `STYLE.md`; if only for this one, in that video's
  `NOTES.md` under `Decisions`, with the date.
- Write the rule and its reason, not the story: "no dissolves: they look
  dated to the user", not "the user asked me to remove the dissolve".
- When a new decision replaces an old one, change the old line. Do not
  keep both.
- A note about a moment of the timeline belongs in the project, as a
  marker or a clip's `note`, where it moves with the edits. `NOTES.md` is
  for what the video is and why it is cut the way it is.
- When you stop with work left, list it under `Open` in `NOTES.md`.
- Follow `STYLE.md` without asking again. Ask only when it does not cover
  the case, then record the answer.

## Reviewing what you made

If you can read images, watch video or hear audio, use that to review the
video. A model such as Opus, which sees images, watches video and hears
audio, does this itself. A file you rendered is the same input as a file
the user attached: open it. Try the file before you decline. If it will
not open, say which sense failed. Do not ask the user to validate a
picture or a sound you were able to check.

- Open every still you write (`frame`, `sheet`) and look at it. A PNG path
  is not a look. Use it for layout: text, crop, contrast, a key, a grade.
- When something moves or changes over time (a fade, a transition, a
  punch-in, captions, speed), render that range and watch the file from
  start to end. Pause on each cut. While iterating, render a preview
  (`--preview`, half size, much faster); render full size to deliver.
- When sound matters, listen to the render, or to
  `dukcut render project.json -o out/mix.wav`.
- Before you deliver, review the file you are handing over. On a long
  video, review each stretch you changed, plus the open and the close.
  Check every cut, every marker, each new title, and every time
  `dukcut check` named. The word on screen should be the word you hear.
- Fix what is wrong and review that stretch again. Report times and what
  you saw and heard. "Looks good", with no times, is not a review.
- `dukcut check` still runs. It measures what a glance misses (a black
  frame, loudness, a cut inside a word). Apply each `warn`, or look at
  that moment and accept it on purpose.
- If a file will not open, say which sense failed and fall back for that
  sense only. Do not invent a review. If you can see stills but not watch
  video, sample the move with `sheet --range A:B --count 8`.

The dukcut skill's "Review it yourself" is the full procedure. A yes from
the user is for a choice `STYLE.md` does not cover. It is not a substitute
for this review.
