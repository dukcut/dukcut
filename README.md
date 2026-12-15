# dukcut
Edit, check and render video from JSON with a CLI or TypeScript.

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
[`sdk/typescript`](sdk/typescript/README.md) for usage and examples.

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

[Documentation](docs/README.md) · [Contributing](CONTRIBUTING.md) · [Conduct](CODE_OF_CONDUCT.md) · [Security](SECURITY.md)

[Render the 30-second 3D showcase](docs/showcase.md) in horizontal, square or vertical format.

## Agent skill

[`skills/dukcut`](skills/dukcut/SKILL.md) teaches a coding agent (Claude Code, Codex,
OpenCode and others) to use dukcut:

```bash
dukcut skills install              # for your user, in every agent it knows
dukcut skills update               # after dukcut update, to match the new release
dukcut init my-channel             # a directory to edit videos in with the agent
```

`dukcut init` writes an `AGENTS.md` that has the agent ask how you want
your videos edited the first time, and keep your decisions in `STYLE.md`
and each video's `NOTES.md`: see [Working with an agent](docs/working-with-an-agent.md).

Use `dukcut capabilities --json` to discover the installed commands and edit
operations. An [optional local MCP server](docs/working-with-an-agent.md#optional-mcp-server)
exposes a small set of tools for one project. It starts only when requested.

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
