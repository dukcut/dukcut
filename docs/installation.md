# Installation

dukcut is a single binary with FFmpeg built in. Install it with one
command, keep it current with `dukcut update`, and add the agent skill so
your coding agent knows how to drive it.

## Install

On Linux or macOS:

```bash
curl -fsSL https://raw.githubusercontent.com/dukcut/dukcut/main/install.sh | sh
```

That puts the latest release in `~/.local/bin`. Pass `--version` for another
release and `--dir` for another place:

```bash
curl -fsSL https://raw.githubusercontent.com/dukcut/dukcut/main/install.sh | sh -s -- --version v0.1.0 --dir /usr/local/bin
```

On Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/dukcut/dukcut/main/install.ps1 | iex
```

That puts `dukcut.exe` in `%LOCALAPPDATA%\dukcut\bin`. Pass `-Version` or
`-Dir` when running `install.ps1` directly, or set `DUKCUT_VERSION` /
`DUKCUT_INSTALL_DIR`.

The scripts pick the build for the system they run on:

| System | Needs | Archive |
|---|---|---|
| Linux x86_64 | glibc 2.28 or newer (Debian 10, Ubuntu 20.04, RHEL 8 and newer) | `dukcut-x86_64-unknown-linux-gnu.tar.gz` |
| Linux arm64 (aarch64) | the same | `dukcut-aarch64-unknown-linux-gnu.tar.gz` |
| macOS on Apple silicon | macOS 11 or newer | `dukcut-aarch64-apple-darwin.tar.gz` |
| macOS on Intel | macOS 11 or newer | `dukcut-x86_64-apple-darwin.tar.gz` |
| Windows x86_64 | 64-bit Windows 10 or newer | `dukcut-x86_64-pc-windows-gnu.zip` |

There are no builds for musl systems such as Alpine, for 32-bit systems or for
Windows ARM64; [build](building.md#build) from source there.

The binary carries its own FFmpeg and needs nothing else, except a font for
text clips that don't name one (`fonts-dejavu-core` on Debian and Ubuntu;
macOS and Windows have one). To uninstall, delete `~/.local/bin/dukcut` (or
`%LOCALAPPDATA%\dukcut\bin\dukcut.exe` on Windows).

The macOS builds are not signed with a developer ID or notarized. That does
not matter when `install.sh` installs them, because files downloaded with
`curl` are not quarantined. An archive downloaded with a browser is, and if
the `dukcut` unpacked from it carries the mark too, macOS refuses to run it
until the mark is removed with `xattr -d com.apple.quarantine dukcut`.

## Update

```bash
dukcut update                               # the latest release
dukcut update v0.1.0                        # another one, older too
```

It downloads the build for this system, checks it and puts it in place of
the `dukcut` that runs it, wherever that is. A render already running keeps
the binary it started with. When the version asked for is already there, it
says so and downloads nothing. Running the install command again, with the
same `--dir`, does the same.

Projects' `.dukcut/cache` can stay: a release that encodes pieces
differently does not reuse the old ones.

The [agent skill](#agent-skill) documents the commands of the release it came
with, so update it too, with the new `dukcut`:

```bash
dukcut update && dukcut skills update
```

One added with `npx skills add dukcut/dukcut` is updated by running that
again.

`dukcut update` replaces a build from source with a release, which has no
`whisper` feature; update one with `git pull` and the same `cargo build`
instead.

## Agent skill

[`skills/dukcut`](../skills/dukcut) teaches a coding agent to use dukcut: a
short `SKILL.md` with the workflow, and three reference files the agent
reads only when it needs them (project format, commands, recipes). Every
`dukcut` carries the skill of its own version and installs it:

```bash
dukcut skills install              # Claude Code, Codex and OpenCode, for your user
dukcut skills install claude       # only one of them
dukcut skills install --project    # into the project in the current directory
dukcut skills update               # replace the copies installed with this dukcut's
```

| Agent | For your user | In a project |
|---|---|---|
| Claude Code | `~/.claude/skills/dukcut` | `.claude/skills/dukcut` |
| Codex | `~/.agents/skills/dukcut` | `.agents/skills/dukcut` |
| OpenCode | `~/.config/opencode/skills/dukcut` | `.opencode/skills/dukcut` |

`install` replaces any copy already there; `install agents` puts it in
the shared `.agents/skills` directory that several other agents read too.
`update` looks in each of those places, for your user and in the project in
the current directory, and replaces every copy found that is not this
version's. Both list each copy and whether it was `installed`, was already
`current`, or is a link, which is left as it is (`linked`).

Any other agent that follows the Agent Skills format works by copying the
`skills/dukcut` folder into its skills directory, or with
`npx skills add dukcut/dukcut`. The skill needs `dukcut` on the `PATH`.

To work on the skill in a checkout, `skills/install.sh --link` links those
places to it instead, so an edit shows at once; it takes the same agents and
`--project`.

<!-- nav -->

---

[← Getting started](getting-started.md) · [Contents](README.md) · [Working with an agent →](working-with-an-agent.md)
