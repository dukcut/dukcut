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

Read the generated `AGENTS.md` for setup. Shared preferences go in
`STYLE.md`, exceptions in `videos/NAME/NOTES.md`. Keep recordings out of
git unless you have agreed on storage and backup costs.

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

Use `--range` for motion or sound. Review `index.html` before choosing.

```bash
dukcut choose project.json ../../references/caption-font A
```
