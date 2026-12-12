# dukcut
Blazing-fast, AI-native programmatic video rendering engine.

A video is a JSON file: tracks of clips that play footage, text, shapes and
sound. dukcut renders it, and gives you, or a coding agent, the commands to
edit it one operation at a time, look at single frames and check it for
mistakes without rendering it.

- **Made for agents.** Every command answers in `--json`, edits are
  validated, applied all or nothing and undoable, and `dukcut check`
  measures what is easy to miss: black frames, unreadable text, clicks,
  cuts in the middle of a word. An agent that can see or hear reviews the
  render itself.
- **Fast re-renders.** MP4 and MOV render in parallel, cached pieces, and
  untouched footage is copied rather than re-encoded, so after an edit only
  what changed is encoded again.
- **A full editor in a file.** Word-by-word captions, shapes, masks, color
  grading and LUTs, chroma key, blend modes, keyframes, transitions, speed
  ramps, reusable compositions, ducking and loudness, and visualizers
  (bars, waveform, a pulsing level) that follow the sound.
- **Knows speech and music.** Transcripts on the timeline to cut by words,
  and beat detection to cut on the beat.

## Install

On Linux or macOS:

```bash
curl -fsSL https://raw.githubusercontent.com/dukcut/dukcut/main/install.sh | sh
```

On Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/dukcut/dukcut/main/install.ps1 | iex
```

That puts the latest release in `~/.local/bin` (or `%LOCALAPPDATA%\dukcut\bin`
on Windows). `dukcut update` replaces it with the latest release later. Other
versions, supported systems and the agent skill are in
[Installation](docs/installation.md); for systems without a build, see
[Building from source](docs/building.md).

### TypeScript SDK

To build projects in code and drive `dukcut` from Node.js (>= 18) or Bun
(requires the `dukcut` binary above):

```bash
npm install dukcut
# or
bun add dukcut
```

See [TypeScript SDK](docs/templates-and-sdk.md#typescript-sdk) and
[`sdk/typescript`](sdk/typescript) for usage and examples.

## Quick start

```json
{
  "version": 1,
  "output": {"width": 1280, "height": 720, "fps": 30, "background": "#101018"},
  "assets": {"talk": {"path": "media/talk.mp4"}},
  "tracks": [
    {"id": "v1", "kind": "video", "clips": [
      {"id": "intro", "asset": "talk", "start": 0, "in": 12, "duration": 4}
    ]},
    {"id": "titles", "kind": "video", "clips": [
      {"id": "hello", "start": 0.5, "duration": 3, "fade_in": 0.4,
       "text": {"content": "Hello, dukcut", "size": 0.1, "outline": 0.08}}
    ]}
  ]
}
```

```bash
dukcut validate project.json                 # check it without rendering
dukcut frame project.json --at 2 -o f.png    # look at one frame
dukcut edit project.json '{"op":"trim","clip":"intro","tail":0.5}'
dukcut check project.json                    # likely mistakes, each with a fix
dukcut render project.json -o out.mp4
```

[Getting started](docs/getting-started.md) walks through it step by step.

## Documentation

**Start here**
- [Getting started](docs/getting-started.md): your first video in five minutes
- [Render a 30-second 3D spot](docs/showcase.md) with a generated soundtrack, animated models and alternate aspect ratios
- [Installation](docs/installation.md): install, update, supported systems, the agent skill
- [Working with an agent](docs/working-with-an-agent.md): `dukcut init`, a directory where the agent keeps how you want your videos edited

**The project file**
- [Project format](docs/project-format.md): the shape of a project and every field
- [Text and captions](docs/text-and-captions.md): titles, styled words, captions word by word
- [Images and shapes](docs/images-and-shapes.md): images, SVG, animated GIF/PNG/WebP, image sequences, shapes, arrows, gradients, sound visualizers
- [Color and effects](docs/color-and-effects.md): color correction, curves, LUTs, lens distortion, RGB split, glow, sharpen, vignette, and blurs (out of focus, directional, zoom, spin)
- [Compositing](docs/compositing.md): masks, shadows, chroma key, blend modes, adjustment clips, hiding a face or a plate
- [Animation](docs/animation.md): keyframes, eases, camera shake and motion blur
- [Transitions](docs/transitions.md): dissolve, dip, wipe, slide, push, zoom, whip, spin
- [Speed](docs/speed.md): slow and fast motion, freeze frames, reverse, speed ramps, motion blur of footage
- [Compositions](docs/compositions.md): reusable blocks of clips
- [Sound](docs/sound.md): ducking, loudness, limiter, filters, EQ, gate, compressor, denoise, delay, reverb, multichannel sources and audio streams, mono output

**Working on a project**
- [Editing a project](docs/editing.md): edit operations, undo, describe, frames and contact sheets
- [Checking](docs/checking.md): every rule `dukcut check` applies
- [Markers and notes](docs/markers-and-notes.md): named moments that survive edits
- [Media files](docs/media-files.md): assets downloaded from an address, files that moved found again

**Speech and music**
- [Transcripts](docs/transcripts.md): speech recognition, words on the timeline, cutting by words, who speaks, subtitles and their translation
- [Beats](docs/beats.md): tempo, beats and bars, cutting on the beat

**Output and automation**
- [Rendering](docs/rendering.md): formats and codecs, fast re-renders, previews and watching, stream copy, benchmarking, source color
- [Variants and presets](docs/variants.md): the same project at another aspect, reframed to follow its subject, and settings and limits for YouTube, Shorts, TikTok, Reels and X
- [Generating projects](docs/templates-and-sdk.md): templates and the TypeScript SDK
- [Commands](docs/commands.md): every command, `--json` answers and exit codes

**Contributing**
- [Contributing](CONTRIBUTING.md): how to contribute, run checks and open a pull request
- [Building from source](docs/building.md): build, run the checks, make a release

## Agent skill

[`skills/dukcut`](skills/dukcut) teaches a coding agent (Claude Code, Codex,
OpenCode and others) to use dukcut:

```bash
dukcut skills install              # for your user, in every agent it knows
dukcut skills update               # after dukcut update, to match the new release
dukcut init my-channel             # a directory to edit videos in with the agent
```

`dukcut init` writes an `AGENTS.md` that has the agent ask how you want
your videos edited the first time, and keep your decisions in `STYLE.md`
and each video's `NOTES.md`: see [Working with an agent](docs/working-with-an-agent.md).

More options are in [Installation](docs/installation.md#agent-skill).

## License

dukcut is open source under the **GNU Affero General Public License v3.0
(AGPL-3.0)**: see [LICENSE](LICENSE). You can freely use, modify and fork it
under those terms; derivative works and networked services that modify or
incorporate dukcut must share their source code under AGPL-3.0.

For commercial or proprietary use without AGPL-3.0 obligations, a commercial
license is available — contact Diego Sanchez (`diegodev18.contact@gmail.com`).

The released binaries statically link FFmpeg (GPLv3), x264 (GPLv2+), x265
(GPLv2+), libvpx (BSD-3-Clause), SVT-AV1 (BSD-3-Clause-Clear), Opus
(BSD-3-Clause), libogg/libvorbis (BSD-3-Clause) and LAME (LGPLv2+), so
they are distributed under the AGPLv3 and GPLv3 terms. Each release archive's
`licenses` folder holds dukcut's license, every linked library's license, and
the exact sources they were built from.
