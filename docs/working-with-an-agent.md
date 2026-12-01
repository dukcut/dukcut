# Working with an agent

dukcut is built to be driven by a coding agent (Claude Code, Codex,
OpenCode and others). `dukcut init` lays out a directory for that: where
the videos and their material go, instructions for the agent, and files in
which the agent keeps how you want your videos edited, so you say it once.

```bash
dukcut init my-channel          # a new directory, with a first video
dukcut init                     # the same in the current directory
dukcut init --video episode-2   # another video, in a directory already set up
```

Then open the directory in your agent and say what `init` prints:

```
Read AGENTS.md and set this project up with me.
```

The agent needs the [agent skill](installation.md#agent-skill) to know
dukcut's commands: `dukcut skills install`.

## The layout

```
my-channel/
├── AGENTS.md          how the agent works here
├── STYLE.md           how you want your videos edited; holds for every video
├── media/             what every video shares: logo, music, intro, fonts, LUTs
├── .gitignore         leaves out .dukcut/ (caches, history) and out/
└── videos/
    └── main/          one video
        ├── project.json   its timeline
        ├── NOTES.md       what this video is, and what was decided for it
        ├── media/         its own material
        └── out/           renders and stills
```

The layout is the same for one video and for many: a second video is a
second directory in `videos/`, and nothing has to move. Asset paths are
relative to the project file, so a video's own material is
`media/take1.mp4` and shared material `../../media/logo.png`. A file
given by a link goes in as an asset's `url`, and `dukcut fetch` downloads
it into the video's `media/`; `dukcut relink` finds files that moved (see
[Media files](media-files.md)).

A new `project.json` holds a single placeholder title, since a project
needs at least one clip; the agent removes it with the first real clip.

`init` never replaces a file: one that is already there is listed as
`kept`. Running it again is safe, and adds a video only when `--video`
names one or the directory has none.

## The first session

`STYLE.md` starts with the line `Status: not set up`. While it is there,
`AGENTS.md` tells the agent to ask you before editing anything, a few
questions at a time:

| About | For example |
|---|---|
| The videos | Kind, audience, where they are published: that settles size, shape and frame rate |
| Cutting | Tight jump cuts or room to breathe, silences and filler words, cutting to music |
| Text | Captions and their style, titles, lower thirds, fonts |
| Color | Brand colors, backgrounds, the look of the footage |
| Effects and transitions | What to use, how much, what you dislike |
| Sound | Music, how loud under the voice, loudness target |
| Brand material | Logo, intro, outro, music files |
| References | Videos to resemble, things never to do |
| Working together | Approve step by step, or get a finished cut and correct it. Either way the agent reviews the pictures and the sound itself when the model can |

You can decline; the agent then picks defaults and writes them down as
such. It writes the answers into `STYLE.md` as short rules, removes the
status line and sets the video's `output` to match.

## Keeping decisions

From then on the agent reads `STYLE.md` and the video's `NOTES.md` at the
start of every session, and writes a preference or a correction down in
the turn you give it:

- in `STYLE.md` when it holds for every video ("no dissolves");
- in the video's `NOTES.md`, with the date, when it holds for that video
  only ("open on the product shot, not the logo").

The agent talks with you in your language, but writes these files in
English, as it does the markers and notes it leaves in a project; what the
video shows and says stays in the video's own language.

Both are plain Markdown: read them, edit them, or tell the agent to. What
belongs to a moment of the timeline is kept in the project instead, as
[markers and notes](markers-and-notes.md), which move with the edits.

`AGENTS.md` is yours too. Add what the agent should know about your setup;
`init` will not replace it.

## Reviewing the result

The agent reviews the video itself. When the model can read images, watch
video or hear audio, it opens the stills and the rendered file and checks
them — layout on a still, motion and caption sync by watching, the mix by
listening — and it does not ask you to validate what it can check. It still
runs `dukcut check`, which measures what a glance misses. While it
iterates it renders [previews](rendering.md#previews) (`--preview`, half
size, several times faster), and renders full size to deliver. It asks you when
a choice is about taste and is not already in `STYLE.md`.

A model that cannot watch or listen says so, and uses `check` and stills
for the sense it lacks. It does not claim to have seen or heard a file it
could not open.

<!-- nav -->

---

[← Installation](installation.md) · [Contents](README.md) · [Project format →](project-format.md)
