# Video project

This directory is a video project edited with [dukcut](https://github.com/dukcut/dukcut):
you, a coding agent, do the editing for the user with the `dukcut` command.
Use the dukcut skill. If you do not have it, run `dukcut skills install`.

## Layout

```
AGENTS.md        this file
STYLE.md         how the user wants their videos edited; holds for every video
media/           material every video shares: logo, music, intro, fonts, LUTs
references/      what the user was shown and chose, and what they gave to resemble
renders/         finished renders, if the user chose a shared folder at the root
.gitignore       what git leaves out, if the project is kept in git
videos/NAME/     one video
  project.json   its timeline
  NOTES.md       what this video is, and what was decided for it
  media/         its own material
  out/           stills, and renders when kept inside each video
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
- Write renders where `STYLE.md` says: either inside each video's `out/`,
  or in a shared folder at the project root such as `renders/` (or another
  path the user chose). Pass that folder to `dukcut render` (`-o out/` or
  `-o ../../renders/`): given a directory, `render` creates it if missing
  and names the file after the video (`main.mp4`, `main.preview.mp4`).
  Working stills you look at (`frame`, `sheet`) go in the video's `out/`.
- `references/` is kept, unlike `out/` and `renders/`. Each round of options the user
  chose from is a directory there (`references/captions/`, see "Showing
  options"). What the user gives you to resemble (screenshots, clips of
  other videos) goes in `references/inspiration/`.
- Start another video with `dukcut init --video NAME`, run in this
  directory. It adds `videos/NAME/` and changes nothing else.
- Look for ready-made starting points or reusable blocks (intros, lower thirds,
  caption styles, looks, outros) with `dukcut templates find` and inspect them
  with `dukcut templates show ID` so you can recommend matching templates or
  combine them with `dukcut templates use` / `dukcut templates add`.

## At the start of every session

1. Read `STYLE.md`.
2. Read the `NOTES.md` of the video you will work on, then
   `dukcut describe` and `dukcut markers` on its project.
3. List `references/`. Each round's `options.json` holds what was
   offered, the edits of each option and which was `chosen`. Before you
   make a title, a caption or a look, open the pictures of the rounds
   about it, the chosen one first, so that what you make matches what
   the user picked and does not bring back what they turned down.
4. If `STYLE.md` still has the line `Status: not set up`, do the first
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
language, before editing anything.

Ask first how far they want to go in making the project theirs, and offer
these three:

- **Quick.** What the videos are, where they go and where to save renders,
  nothing more. You take sensible defaults for the rest, say which, and
  write them down as defaults.
- **Guided.** The questions below, answered in words.
- **In depth.** The questions below, and for everything that is seen or
  heard (fonts, colors, captions, titles, the look of the footage,
  transitions, music level) you show options on their own material and
  they pick (see "Showing options").

Write the answer in `STYLE.md` under `Working together`. It is not final:
when a user who chose quick starts having opinions, offer a round of
options for that one thing.

Then ask a few questions at a time, starting with the first group, and
offer choices where there are obvious ones. Skip what the user already
told you or what the material answers (probe it).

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
- **Where to save renders.** Inside each video's own folder
  (`videos/NAME/out/`), or in one shared folder at the project root (such
  as `renders/`, or another folder they prefer). Ask this even in **Quick**
  mode.
- **How to work together.** Show stills and wait for a yes at each step,
  or deliver a finished cut and take corrections? Either way, review the
  pictures and the sound yourself first (see below).

Then:

1. Write the answers into `STYLE.md` under its headings, in English, as
   short concrete rules ("captions: word by word, white on a `#111111` pill,
   lower third of the screen"; "renders: in `renders/` at the project
   root"), with exact values where there are any. Delete the
   `Status: not set up` line.
2. If they chose a shared renders folder (such as `renders/`), create it
   at the project root (and list it in `.gitignore` if its name is not
   `renders/`). From then on, pass that path to `dukcut render` (`-o
   ../../renders/` from a video's folder, or `-o renders/` from the root).
3. Set the video's `output` to match (`dukcut edit ... set_output`).
   Define the text looks (captions, titles, lower thirds) as `styles` in
   the project (`add_style`) and have every text clip use one
   (`text.style`, `dukcut subtitles --use`), so one `set_style` restyles
   them all. Name them in `STYLE.md`.
4. Fill in the `Brief` of the video's `NOTES.md`.
5. Offer to keep the project in git (see "Keeping versions in git").

## Showing options

A choice about how something looks or sounds is made by looking and
listening, not from a description. `dukcut options` renders the same
moment of the video once per option and lays them side by side:

```
dukcut options project.json -o ../../references/caption-font --at 12.5 \
  --title "Which font for the captions?" \
  --try 'Inter={"op":"set_style","style":"captions","fields":{"font":"Inter Bold"}}' \
  --try 'Serif={"op":"set_style","style":"captions","fields":{"font":"Lora Bold"}}' \
  --try 'As it is=[]'
```

- An option is a label and the edit operations that make it. They are
  applied in memory: the project does not change until the user chooses.
- Show it on the user's own material, at a moment where the thing is on
  screen. If the project is still empty, add a real clip first, and the
  styles the options will change (`add_style`).
- `--at` shows a frame. For anything that moves or is heard (how captions
  come in, a transition, a punch-in, music under the voice) use
  `--range START:END`, a few seconds: each option becomes a clip that
  plays in a loop on the page.
- Two to four options, different enough to tell apart at a glance, and
  one thing per round: fonts in one, colors in the next. Name them by
  what they are ("Warm", "Inter Bold"), write `--title` in the user's
  language, and give the round's directory a name that says what was
  decided (`references/caption-font`).
- Open `sheet.png` (and the clips, if you can watch video) before you
  show anything. Replace an option that is broken or looks like another.
- Give the user the path of `index.html` to open in a browser. Where
  they cannot open a file, send `sheet.png`. They answer with a letter.
- `dukcut choose project.json ../../references/caption-font b` applies
  option B and marks it as chosen in the round. If the user wants
  something between two options or none of them, run another round in
  a new directory (`caption-font-2`) and keep the first.
- Then write the decision in `STYLE.md` as a rule with its exact values,
  and name the round: "captions: Inter Bold, white, `#111111` pill
  (references/caption-font, B)".
- A round holds for the next video too: `dukcut choose` takes any
  project that has what the operations name.

Offer a round whenever a choice is about taste and `STYLE.md` does not
settle it, whatever depth the user chose at the start. Do not offer one
for what `STYLE.md` already decides.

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

## Keeping versions in git

At the end of the first session, unless `STYLE.md` already says what the
user decided about git:

- If `git --version` fails, git is not installed: say nothing about it.
- If `git rev-parse --show-toplevel` succeeds, the directory is already in
  a repository: do not make another. Write that in `STYLE.md`.
- Otherwise ask whether they want the project kept in git, in words for
  someone who has never used it: it saves a version of the project each
  time a piece of work is done, so any earlier state can be brought back,
  and it can be backed up online later.

If they say no, write that in `STYLE.md` under `Working together`, so it
is not asked again. If they say yes, ask what to keep in it. Name each
thing by what it is, never by its directory, and say which you suggest:

| Tell the user | It is | Suggest |
|---|---|---|
| The edit of each video, your style and the notes | `AGENTS.md`, `STYLE.md`, `.gitignore`, each video's `project.json` and `NOTES.md` | Always kept: it is what the history is for. Do not ask |
| The options you were shown and what you chose, and the examples you gave | `references/` | Keep |
| Your logo, music, fonts, intro and outro | `media/` | Keep, unless the files are large |
| Your recordings and each video's own material | `videos/*/media/` | Leave out |
| The finished videos and the stills to review them | `out/` and `renders/` (or the chosen renders folder) | Leave out: they can be made again from the edit at any time |
| dukcut's working files (caches, undo history) | `.dukcut/` | Always left out. Do not ask |

Tell them why recordings are left out by default: git keeps every version
of every file for good, so long videos make the history heavy and slow to
back up, and online hosts refuse files over 100 MB. What is left out stays
on disk; it just has no history and no backup. If they want recordings in
and `git lfs version` works, keep video and audio files with Git LFS
(`git lfs track "*.mp4" "*.mov" "*.wav"`).

Then:

1. `git init`, and make `.gitignore` leave out what they did not choose.
   It already leaves out `.dukcut/`, `out/`, `/renders/` and the renders
   written next to a project (`videos/*/project*.mp4`); add their renders
   folder if it has another name, or remove `out/` and `/renders/` if they
   want the finished videos kept. `/media/` is the shared material,
   `videos/*/media/` each video's own.
2. If `git config user.name` or `git config user.email` prints nothing,
   ask which name and email to sign the versions with, and set them for
   this repository only (`git config user.name "..."`, no `--global`).
3. Write the decision in `STYLE.md` under `Working together`, as a rule:
   "git: keeps the edits, references and brand material; leaves out
   recordings and renders".
4. Run `git status` and check that it lists only what they chose. Commit,
   with a message in English ("Set up the project").

While the project is in git:

- Commit when there is something the user would want to come back to: a
  cut delivered, a round of corrections done, the end of a session. One
  short message in English saying what changed ("Tighten the intro").
- Run `git status` before each commit and add only what the user chose to
  keep. A render that landed outside the chosen renders folder belongs in
  it.
- Do not add a remote or push unless the user asks.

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
