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

Run `dukcut skills status` to see which copies of the
[agent skill](installation.md#agent-skill) are available. Use
`dukcut skills install` to install missing copies.

## Project context

When the installed version is unfamiliar, run `dukcut capabilities --json`
once. It lists command names, long flags by command (shared flags under
`options.global`), edit operation names and enabled build features. It
requires no project. Use `dukcut encoders` and `dukcut fonts` separately
to check the host.

Run `dukcut context videos/main/project.json --json` to start a session.
It returns the revision, output settings, track and clip counts, duration,
up to 50 top-level clips in project order, 10 validation problems and 20
decisions from notes on the project, markers, tracks and clips. Read
STYLE.md and NOTES.md separately for decisions kept outside the JSON.

A readable project can have missing media. Check `problems` even on success.
When validation fails, `duration` is null. If `truncated` is true, entries
were omitted or shortened. Verify IDs against the project before editing.
Use `describe --clip` for details and `validate` for the complete issue list.
[Focused schemas](commands.md#machine-readable-output) describe individual
operations, project sections and command answers.

If several agents edit the same video, have each one read the revision
from `context` or `describe` with `--json` before deciding on a change. See
[Concurrent edits and retries](editing.md#concurrent-edits-and-retries)
for how to reject stale edits and retry a request after a lost response.

## Optional MCP server

The CLI and skill work without a server. If a client needs structured tool
calls, have it launch `dukcut mcp /absolute/path/to/project.json` over
stdio. Neither `init` nor skill installation enables MCP. No network listener
or separate runtime is needed. To shut down, close stdin, keep reading
replies and wait for the server to exit before starting a read-only
replacement. EOF drains submitted requests. Edits run in the server
process, so terminating it stops unfinished work. An edit may already
have committed before its reply arrived. If you still want the edit,
retry with the original key, operations and revision. Otherwise inspect
the project without resubmitting the request.

For clients that accept a command and argument list, the read-only launch
settings look like this.

```json
{
  "command": "dukcut",
  "args": ["mcp", "/absolute/path/to/project.json"]
}
```

Use a trusted project. Tools are bound to its canonical path. The process
runs with the local user's permissions and can read media referenced by
the project, including files outside its directory. Reserve stdin and
stdout for JSON-RPC. Omit `--json` and `--progress`.

The server advertises three tools by default.

| Tool | When to call it |
|---|---|
| `dukcut_context` | Read the current revision, clips, problems and decisions. Takes no arguments. |
| `dukcut_capabilities` | Discover the underlying CLI's commands and build features when needed. Takes no arguments. |
| `dukcut_schema` | Request one schema, e.g. `{"kind":"op","name":"trim"}`. Other kinds are `section` and `command`. |

The catalog stays under 2 KiB in tests even with editing enabled. The
server sends one text block per tool result, with compact JSON on success.
Tool text is limited to 12 KiB. Large lists set `truncated` when shortened.
For a large schema request a JSON Pointer within the selected schema,
e.g. `{"kind":"section","name":"text","pointer":"/properties/content"}`.
Use the CLI when the full result matters. Calls run sequentially, with a
maximum request line of 8 MiB.

### Editing through MCP

Only add `--allow-edits` to the launch arguments when the client should
be able to change this project. This adds `dukcut_edit`. For example,
replace the revision below with the one read from `dukcut_context` and
use a fresh key for each intended edit.

```json
{
  "ops": [{"op": "trim", "clip": "placeholder", "tail": 0.5}],
  "revision": "<revision>",
  "key": "intro-trim-237",
  "apply": false
}
```

Omitting `apply` also previews the change. MCP previews may read existing
media analysis caches but never publish new entries. Applied edits can
cache analysis beside referenced media. To commit, send the same
arguments with `apply: true`. Keep the same key, revision and operations
if the reply is lost. A replay confirms the original commit. On
`revision_conflict`, read the latest context and reconsider the change.
Keep keys nonblank and at most 256 bytes. A tool failure sets `isError`.
CLI validation failures carry their JSON issues in the text block.

## The layout

```
my-channel/
├── AGENTS.md          how the agent works here
├── STYLE.md           how you want your videos edited; holds for every video
├── media/             what every video shares: logo, music, intro, fonts, LUTs
├── references/        what you were shown and chose, and what you gave to resemble
├── renders/           finished renders, if you chose a shared folder at the root
├── .gitignore         leaves out .dukcut/ (caches, history), out/, renders/ and renders beside a project
└── videos/
    └── main/          one video
        ├── project.json   its timeline
        ├── NOTES.md       what this video is, and what was decided for it
        ├── media/         its own material
        └── out/           stills, and renders when kept inside each video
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
`AGENTS.md` tells the agent to ask you before editing anything. It asks
first how far you want to go:

| Depth | What happens |
|---|---|
| Quick | It asks what the videos are, where they go and where to save renders, and picks defaults for the rest |
| Guided | The questions below, answered in words |
| In depth | The questions below, and for everything seen or heard (fonts, colors, captions, titles, the look, transitions, music level) it shows you [options to choose from](#options-to-choose-from) on your own material |

The depth is not final: ask for options on one thing at any time. The
questions come a few at a time:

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
| Where renders go | Inside each video's `out/`, or in a shared folder at the project root such as `renders/` (asked even in Quick mode) |
| Working together | Approve step by step, or get a finished cut and correct it. Either way the agent reviews the pictures and the sound itself when the model can |

You can decline; the agent then picks defaults and writes them down as
such. It writes the answers into `STYLE.md` as short rules, removes the
status line and sets the video's `output` to match. Last, it offers to
[keep the project in git](#keeping-versions-in-git).

## Keeping versions in git

At the end of the first session, if git is installed and the directory is
not already in a repository, the agent asks whether you want the project
kept in git: a version saved each time a piece of work is done, so any
earlier state can be brought back. If git is not installed it does not
bring it up. If you say yes, it asks what to keep, in plain words:

| What you are asked about | Directory | Suggested |
|---|---|---|
| The edit of each video, your style and the notes | `project.json`, `STYLE.md`, `NOTES.md`, `AGENTS.md` | Always kept, not asked |
| The options you were shown and chose, the examples you gave | `references/` | Kept |
| Your logo, music, fonts, intro and outro | `media/` | Kept, unless large |
| Your recordings and each video's own material | `videos/*/media/` | Left out |
| The finished videos and stills | `out/` and `renders/` (or your chosen renders folder) | Left out: made again from the edit |
| dukcut's caches and undo history | `.dukcut/` | Always left out, not asked |

Recordings are left out by default because git keeps every version of
every file for good, and online hosts refuse files over 100 MB. If you
want them in and Git LFS is installed, the agent keeps video and audio
with LFS.

The agent then runs `git init`, writes `.gitignore` to match, asks which
name and email to sign with if git has none (set for this repository
only), and makes a first commit. From then on it commits when a piece of
work is done (a cut delivered, a round of corrections, the end of a
session), with a short message saying what changed, and checks
`git status` so that only what you chose goes in. It never adds a remote
or pushes unless you ask. Your answer, yes or no, is written in
`STYLE.md`, so you are not asked again.

## Options to choose from

A choice of taste is made by looking, not from a description. `dukcut
options` renders the same moment of a video once per option, each a label
and the [edit operations](editing.md#edit-operations) that make it, and
lays them side by side. The project itself is not changed.

```bash
dukcut options project.json -o ../../references/caption-font --at 12.5 \
  --title "Which font for the captions?" \
  --try 'Inter={"op":"set_style","style":"captions","fields":{"font":"Inter Bold"}}' \
  --try 'Serif={"op":"set_style","style":"captions","fields":{"font":"Lora Bold"}}' \
  --try 'As it is=[]'
```

That writes a round into the directory:

| File | What it is |
|---|---|
| `a.png`, `b.png`… | The frame at `--at` of each option, in the order given |
| `a.mp4`, `b.mp4`… | With `--range START:END` instead of `--at`: that stretch of each option, with its sound. The picture is then the middle of the stretch |
| `sheet.png` | Every option in one picture, labelled with its letter and label |
| `index.html` | A page with the options side by side, clips playing in a loop; open it in a browser |
| `options.json` | The title, the moment, each option's label and operations, and `chosen` |

Every option is a real frame or clip of the video, drawn by the renderer,
so what you pick is what the render will show. Use `--range` for anything
that moves or is heard: how captions come in, a transition, a punch-in,
the music under a voice.

| Flag | |
|---|---|
| `--try 'LABEL=OPS'` | An option. OPS is one operation, an array, or a file that holds them; `[]` is the project as it is. Repeat it, up to 26 times |
| `--at TIME` or `--range START:END` | The frame, or the stretch, to show: seconds or [markers](markers-and-notes.md). Each option reads a marker on its own timeline |
| `--title TEXT` | The heading of the page. The page says nothing else in words, so it reads in any language |
| `--scale S` | The size of pictures and clips as a fraction of the video's (default `0.5`) |
| `--variant NAME` | Show a [variant](variants.md) of the project |

An option whose operations fail, or leave the project invalid, is reported
before anything is drawn. Clips are encoded through the render cache, so a
second round over the same stretch is quick.

You answer with a letter, and the agent applies it:

```bash
dukcut choose project.json ../../references/caption-font b
```

`choose` takes the option's letter or its label, applies its operations as
`dukcut edit` does (all or nothing, undone by `dukcut undo`), and marks it
in `options.json` and on the page. `--dry-run` reports the change without
saving or marking. A round can be applied to another project that has what
its operations name, which is how the second video gets the first one's
choices. If the edit succeeds but the record or page cannot be written,
`choose` returns `recorded: false` and explains the problem in `notes`.
After fixing the destination, repeat the same choice with `--record-only`
(or call `recordChoice` in the SDK) to update both files without applying
the edit again. Repair requires a matching receipt in the original project's
local history. Use the same round directory and option. Regenerating the
round or recording a later choice on any project invalidates the old repair.
If regeneration stops while replacing previews, rerun `options` successfully
before choosing or repairing that round. Choices made before receipts were
introduced cannot be repaired this way.

Rounds are kept in `references/`, which is not ignored by git. The agent
lists it at the start of every session and opens the pictures of the
rounds about what it is making, so it matches what you picked and does not
bring back what you turned down. Screenshots and clips of videos you want
yours to resemble go in `references/inspiration/`.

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
