# dukcut
Blazing-fast, AI-native programmatic video rendering engine.

## Install

On Linux or macOS:

```bash
curl -fsSL https://raw.githubusercontent.com/duke3fx/dukcut/main/install.sh | sh
```

That puts the latest release in `~/.local/bin`. Pass `--version` for another
release and `--dir` for another place:

```bash
curl -fsSL https://raw.githubusercontent.com/duke3fx/dukcut/main/install.sh | sh -s -- --version v0.1.0 --dir /usr/local/bin
```

While the repository is private, both the script and the release need a
GitHub token. With the GitHub CLI signed in:

```bash
gh api -H 'Accept: application/vnd.github.raw' repos/duke3fx/dukcut/contents/install.sh |
  GITHUB_TOKEN=$(gh auth token) sh
```

The script picks the build for the system it runs on:

| System | Needs | Archive |
|---|---|---|
| Linux x86_64 | glibc 2.28 or newer (Debian 10, Ubuntu 20.04, RHEL 8 and newer) | `dukcut-x86_64-unknown-linux-gnu.tar.gz` |
| Linux arm64 (aarch64) | the same | `dukcut-aarch64-unknown-linux-gnu.tar.gz` |
| macOS on Apple silicon | macOS 11 or newer | `dukcut-aarch64-apple-darwin.tar.gz` |
| macOS on Intel | macOS 11 or newer | `dukcut-x86_64-apple-darwin.tar.gz` |

There are no builds for musl systems such as Alpine, for 32-bit systems or for
Windows (under WSL, the Linux build works); [build](#build) from source there.

The binary carries its own FFmpeg and needs nothing else, except a font for
text clips that don't name one (`fonts-dejavu-core` on Debian and Ubuntu;
macOS has one). To uninstall, delete `~/.local/bin/dukcut`.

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
says so and downloads nothing. While the repository is private it needs a
token, as the install does: `GITHUB_TOKEN=$(gh auth token) dukcut update`.
Running the install command again, with the same `--dir`, does the same.

Projects' `.dukcut/cache` can stay: a release that encodes pieces
differently does not reuse the old ones.

The [agent skill](#agent-skill) documents the commands of the release it came
with, so update it too. The copy `skills/install.sh` makes does not follow the
checkout: pull, then run the script again with the same arguments (a skill
installed with `--link` only needs the pull). One added with
`npx skills add duke3fx/dukcut` is updated by running that again.

```bash
git pull && skills/install.sh
```

`dukcut update` replaces a build from source with a release, which has no
`whisper` feature; update one with `git pull` and the same `cargo build`
instead.

## Build

Requires Rust (stable) and, on Debian/Ubuntu:

```bash
apt-get install -y pkg-config clang libclang-dev nasm mesa-vulkan-drivers \
  libavcodec-dev libavformat-dev libavutil-dev libswscale-dev libswresample-dev
```

```bash
cargo build --release
cargo test
```

Speech recognition for `dukcut transcribe` is an optional feature: it
builds [whisper.cpp](https://github.com/ggml-org/whisper.cpp) from source
through the `whisper-rs` crate, which needs `cmake` and a C++ compiler
(`apt-get install -y cmake g++`). Without it, `transcribe` still converts
transcripts made elsewhere (see [Transcripts](#transcripts)).

```bash
cargo build --release --features whisper
```

A build that does not depend on the system's FFmpeg, like the released one:

```bash
scripts/build-ffmpeg.sh ~/ffmpeg-static     # static FFmpeg and x264
PKG_CONFIG_PATH=~/ffmpeg-static/lib/pkgconfig \
  cargo build --release -p dukcut-cli --features static-ffmpeg
```

On macOS, `brew install pkgconf nasm` provides the tools that script needs
(nasm only on Intel). The static link there also needs
`RUSTFLAGS='-C link-arg=-Wl,-dead_strip_dylibs'`, so the binary does not ask
for the frameworks `ffmpeg-sys-next` names but nothing uses, such as QTKit,
which recent macOS no longer has. If the link stops at a framework the SDK
lacks, see the "Set up linking" step of the release workflow.

## Releases

Set the new `version` in `Cargo.toml` (`[workspace.package]`), merge it to
`main`, then tag that commit:

```bash
git tag v0.1.0 && git push origin v0.1.0
```

The [Release workflow](.github/workflows/release.yml) builds dukcut against
static FFmpeg and x264 for each system in the [table above](#install): on
Linux in a glibc 2.28 (manylinux_2_28) container, on GitHub's x86_64 and arm64
runners; on macOS on an Apple silicon and an Intel runner, for macOS 11
(`MACOSX_DEPLOYMENT_TARGET=11.0`), checking that the binary links nothing
outside macOS itself. It renders a test project with each binary on several
distributions and macOS versions, then publishes the release with the four
archives and their checksums, and installs it with `install.sh` on each kind
of runner as a last check. If any build or check fails, nothing is published.
A tag with a suffix (`v0.2.0-rc.1`) makes a prerelease, which `install.sh`
only takes when named. Running the workflow by hand from the Actions tab
builds and checks without publishing. It builds with the `dist` profile,
which is `release` without line tables or symbols.

The released binaries are GPL, unlike the source: see [License](#license).
They are built without the `whisper` feature, so their `transcribe` only
converts transcripts (`--import`); build from source with `--features
whisper` for speech recognition.

## Usage

```bash
dukcut probe clip.mp4                       # duration and stream properties
dukcut analyze clip.mp4                     # loudness, silences, shot changes, tempo and beats
dukcut beats project.json --clip song       # the music's beats at timeline times (see Beats)
dukcut transcribe talk.mp4                  # what is said, word by word (see Transcripts)
dukcut words project.json --find "um"       # where it is said on the timeline
dukcut validate project.json                # check a project without rendering
dukcut render project.json -o out.mp4       # render it
dukcut render project.json -o part.mp4 --range 2.5:10
dukcut render project.json -o hook.mp4 --range @start:@hook_end   # between two markers
dukcut render project.json -o out.mp4 --reencode   # never copy source video
dukcut render project.json -o out.mov --codec prores   # for an editor
dukcut render project.json -o mix.wav       # the sound alone
dukcut render project.json -o clip.gif --width 400 --fps 12
dukcut update                               # the latest release (see Update)
```

### Output formats

The output's extension picks the format; `--codec` picks another video codec
the container takes.

| Extension | Video codecs (first is the default) | Sound |
|---|---|---|
| `.mp4` | `h264`, `hevc`, `av1` | AAC |
| `.mov` | `h264`, `hevc`, `prores` | AAC; 24-bit PCM with ProRes |
| `.mkv` | `h264`, `hevc`, `prores`, `vp9`, `av1` | AAC |
| `.webm` | `vp9`, `av1` | Opus, or Vorbis |
| `.gif` | `gif` | none |
| `.wav`, `.flac` | none | 24-bit PCM, FLAC |
| `.m4a`, `.mp3`, `.opus`, `.ogg` | none | AAC, MP3, Opus, Vorbis |

Other extensions get H.264 and AAC in whatever container FFmpeg makes of
them. `--crf` is on each codec's own scale (default 23 for `h264`, 28 for
`hevc`, 33 for `vp9`, 35 for `av1`). `--preset` takes the x264 names,
`ultrafast` … `veryslow` (default `veryfast`), mapped onto each encoder's
speed setting. ProRes takes neither; `--profile` picks `proxy`, `lt`,
`standard` or `hq` (default), all 4:2:2 10-bit. Pictures are tagged BT.709,
limited range, and sources are converted to that (see
[Source color](#source-color)).

A GIF uses one 255-color palette chosen from pictures across the whole
animation, with ordered dithering. `--width` (default 480, or the project's
width if smaller) and `--fps` (default 15) keep it small; each GIF picture
shows the frame on screen at its time.

An audio file holds exactly the mix a video render would: clip and track
`audio` processing, ducking, loudness and limiter included, and `--range` works the same. Nothing is drawn or
decoded for pictures.

HEVC, VP9, AV1, MP3, Opus and Vorbis need encoders that depend on how FFmpeg
was built (libx265, libvpx, SVT-AV1 or libaom, LAME, libopus, libvorbis). The
released binary has only x264 and FFmpeg's own encoders: H.264, ProRes, GIF,
AAC, FLAC and PCM. Asking for anything else fails before rendering, naming
what the build can write. A build against the system's FFmpeg usually has
them all.

Only H.264 in `.mp4`/`.mov`/`.m4v` is encoded in parallel pieces, cached in
`.dukcut/cache` and stream-copied from sources; the codec and every encoder
setting are part of a piece's cache key. Everything else is encoded in one
pass.

Add `--json` to any command for machine-readable output. Exit status is `0` on
success, `2` when the project or an edit is invalid (each problem is printed
with a stable code, a JSON pointer to the offending value and a suggested fix)
and `1` for any other failure. `dukcut schema --answers` prints the JSON
Schema of every command's answer, keyed by command, and of the two failures.

## Agent skill

[`skills/dukcut`](skills/dukcut) teaches a coding agent to use dukcut: a
short `SKILL.md` with the workflow, and three reference files the agent
reads only when it needs them (project format, commands, recipes).

```bash
skills/install.sh                  # Claude Code, Codex and OpenCode, for your user
skills/install.sh claude           # only one of them
skills/install.sh --project        # into the project in the current directory
skills/install.sh --link           # link to this checkout, so updates follow it
```

| Agent | For your user | In a project |
|---|---|---|
| Claude Code | `~/.claude/skills/dukcut` | `.claude/skills/dukcut` |
| Codex | `~/.agents/skills/dukcut` | `.agents/skills/dukcut` |
| OpenCode | `~/.config/opencode/skills/dukcut` | `.opencode/skills/dukcut` |

Any other agent that follows the Agent Skills format works by copying the
`skills/dukcut` folder into its skills directory, or with
`npx skills add duke3fx/dukcut`. The skill needs `dukcut` on the `PATH`.

## Iterating on a project

These commands let an agent edit, look and correct without re-reading the
project or rendering it.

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

# Lint: gaps, black pictures, flashes, soft footage, text that is too small,
# brief, faint or near the edge, clipping, clicks, cuts inside words, music
# over speech and more (see Checking below); also prints the loudness and
# peak of the mix as it will be rendered
dukcut check project.json
```

`edit` validates the result before saving; if anything is wrong, nothing is
written. Its reply lists only what changed:

```
~ c1 duration 4.0 -> 3.0
~ c2..c3 (2 clips) moved -1.000s
ok  3 tracks, 5 clips, 9.000s, 270 frames, 1920x1080 @ 30 fps
```

| Operation | Effect |
|---|---|
| `add_asset`, `remove_asset` | Register (with its `transcript`, optionally) or drop a media file |
| `set_asset` | Set asset fields, such as `{"transcript": "talk.mp4.transcript.json"}`; `null` removes the transcript |
| `add_track`, `remove_track` | Add a track (on top, or at `index`; to a `composition` when named) or remove one with its clips |
| `add_clip` | Add a clip to a track; an id is assigned when omitted |
| `remove_clip` | Remove a clip; `ripple` closes the gap |
| `move_clip` | Change a clip's `start` and/or `track` |
| `trim` | Remove `head`/`tail` seconds from a clip (negative extends); `ripple` keeps what follows adjacent |
| `split` | Split a clip in two at a timeline time |
| `set` | Set any clip fields; `null` resets one to its default |
| `set_track` | Set track fields, such as `duck` or `audio` |
| `set_output` | Set output fields |
| `cut` | Delete a time range from every track of the project and close the gap |
| `cut_ranges` | Delete several `[start, end]` ranges, all given in times from before the edit; overlapping ones are joined and the latest is cut first (see [Transcripts](#transcripts)) |
| `add_composition`, `remove_composition`, `set_composition` | Add an empty composition, remove one no clip plays, set its `params` |
| `group` | Move clips into a new composition and leave one clip playing it (see [Compositions](#compositions)). Refuses adjustment clips and clips with a `blend` mode, which inside it would only see its own clips |
| `add_marker`, `remove_marker`, `set_marker` | Mark a moment or a stretch under an id, with a `note`, on the project, a `composition` or a `clip`; move, lengthen, rename or re-note one (see [Markers and notes](#markers-and-notes)) |
| `mark_beats` | Mark the bars (or beats, accents, onsets) of a music clip as markers on it: `bar_3`, `beat_12` (see [Beats](#beats)) |
| `snap` | Move the cuts of a track onto the nearest beats of a music clip, as rolling edits (see [Beats](#beats)) |
| `set_project` | Set the project's `note` or `check` |

Every time an operation takes (`cut`'s `start` and `end`, `cut_ranges`,
`mark_beats`' `range`,
`split`'s `at`, `move_clip`'s `start`, `add_marker`/`set_marker`'s `at`) can
be a marker reference instead of a number, such as `"@hook_end"` (see
[Markers and notes](#markers-and-notes)). Times inside clips (`start`,
`duration`, keyframes) stay numbers.

`dukcut schema` prints the JSON Schema of the project format and
`dukcut schema --ops` that of the operations. Undo history lives in `.dukcut/`
next to the project and also captures changes made to the file by hand.

Pictures carry their own labels (time and topmost clip), and `--preview` /
`--image` put the state before an edit on the top row and after it below.

### Checking

`dukcut check` is how an agent that cannot watch or listen finds out what
an edit got wrong. It prints one finding per line, earliest first, with the
measured numbers and a fix (often the exact edit), then the loudness of the
mix (an excerpt):

```
warn  upscaled  0.000-3.700  clip c1 is drawn 2.00× larger than its source (960x540), so it looks soft
      fix: use a source of at least 1268x713 pixels, or lower scale to 0.75 or less
warn  audio_cut_mid_word  3.450-3.700  clip c1 ends in the middle of the word "pricing," (11.750-12.200 in talk, cut at 12.000): it sounds chopped
      fix: move the cut to the word's edge: {"op":"trim","clip":"c1","tail":-0.2,"ripple":true}
note  jump_cut  3.700-3.700  clips c1 and c2 show one recording with 0.120s of it left out: the picture jumps
      fix: fine if intended (a removed word); to smooth it, a short dissolve ({"op":"set","clip":"c2","fields":{"transition":{"kind":"dissolve","duration":0.1}}}) or a punch-in (scale 1.1 on c2)
warn  abrupt_audio  3.700-3.710  the sound changes at the cut c1|c2 without a fade (the cut jumps by 0.14 in one sample within one recording): it may click
      fix: cross the sound over with a 2-frame dissolve: {"op":"set","clip":"c2","fields":{"transition":{"kind":"dissolve","duration":0.067}}} (or move the sound to an audio track and fade it over 0.03 s)
audio  -14.0 LUFS, peak -11.7 dBFS (-21.9 LUFS before normalization)
```

`warn` is probably a mistake; `note` (level `info`) is often intended and
only worth knowing. Neither changes the exit status, which is `0` for any
valid project. More than three findings of one code on one track are
listed as the first two and one line for the rest (`--all` lists every
one). `--json` gives `findings` (each `code`, `start`, `end`, `message`,
`hint`, `level`, and `clip` (`outer/inner` inside a composition) and `track`
when it is about one), `audio` and `ignored`.

| Code | Level | What it means | Threshold | Usual fix |
|---|---|---|---|---|
| `gap` | warning | No clip shows a picture; only the background is visible | any frame | Extend a clip, or `cut` the range |
| `black` | warning | The picture is black (one frame a second; dips to black and pictures fading in or out are left out) | average luma ≤ 22 | Check the clip's `in`, or trim it |
| `short_clip` | warning | Footage (media or a composition) seen for a flash, or a sliver of gap between two pieces of footage on an upper track | under 5 frames | `remove_clip` with `ripple`, or lengthen it |
| `upscaled` | warning | Media drawn larger than its source after `crop`, `fit` and its largest `scale`, compositions included; not SVG images or blurred clips | under 0.66 source pixels per output pixel (720p on 1080p passes) | A larger source, or less `scale` |
| `jump_cut` | info | Two adjacent clips of one recording, framed alike, without a transition, with a little of it left out between them | 1.5 frames to 0.3 s left out | Intended (a removed word)? Otherwise a short dissolve or a punch-in |
| `repeated_frames` | warning | The second of two adjacent clips of one recording plays again what the first just played | 1.5 frames to 0.5 s, and under half of the second clip (more is a replay on purpose) | `trim` its `head` with `ripple` |
| `nothing_beneath` | warning | A `blend` mode or adjustment clip with only the background beneath it | any frame | Move it above the clips it should work on |
| `text_clipped` | warning | Text extends past the edge of the picture | outside it | Move it in, or lower `size`/`max_width` |
| `text_near_edge` | warning | Text closer to an edge than screens reliably show | under 2.5% | Move it in |
| `unsafe_area` | warning | Text inside the title-safe margin, or on a vertical video (height ≥ 1.7 × width) under the top or bottom controls of TikTok, Reels and Shorts | 5% on every side; vertical: 7% top, 15% bottom | The `position` it gives |
| `text_too_small` | warning | Letters too small to read on a phone, at the scale held for most of the clip | `size` × `scale` under 0.022 (24 px at 1080p) | Raise `text.size` |
| `text_too_brief` | warning | Text not on screen long enough to read; captions with word times follow the voice and are left out | shorter than 0.3 s + 1 s per 25 characters | Lengthen it, or say less |
| `low_contrast_text` | warning | Letters too close in brightness to the picture right around them (or inside their box), on most of the frames looked at; an `outline` of at least 0.05 that contrasts with the letters counts as readable | WCAG contrast under 3:1 on half the frames | An `outline`, a `background` box or another color |
| `clipping` | warning | The mix exceeds full scale after the limiter | above 0 dBFS | Lower `gain_db`, or set `output.limiter` |
| `silence` | warning | No sound at all | under −60 dBFS for 1 s | Add sound, or cut the range |
| `stretched_audio` | warning | A clip keeps its pitch at a speed below 0.5 or above 2 (either way) | outside 0.5–2 | `pitch: shift`, or `mute` |
| `loudness` | warning | Without `output.loudness`, the whole mix is far from what other videos play at (whole timeline only) | under −24 or over −10 LUFS | `set_output` `loudness: -14` |
| `abrupt_audio` | warning | Sound that starts or stops at a hard cut (no fade, no transition, not continuing the same recording): a click or pop. Not where the video starts or ends | louder side ≥ −30 dBFS over 10 ms, and a level change of 20 dB or a one-sample jump over 0.05 and 4 × the waveform's step (within one recording: over 0.1 and 8 ×) | `fade_in`/`fade_out` 0.03, or a 2-frame dissolve between pictures |
| `audio_cut_mid_word` | warning | A hard cut inside a word of the asset's transcript (words with estimated times are skipped) | more than 0.03 s inside the word | The `trim` it gives, to the nearer edge of the word |
| `music_over_voice` | warning | While words of a transcript are said (stretches of 1 s or more), another track that does not duck under the speaking track is nearly as loud | under 10 dB below the speech; tracks under −50 dBFS are left out | `duck` it under the voice, or lower it |
| `mono_side` | warning | A clip whose source has sound on one channel only, with `channels` as recorded and no `pan` | the other channel 40 dB lower | `audio.channels` `left` or `right` |
| `offbeat_cut` | info | With beat markers from `mark_beats`, a cut that just misses a beat on a track whose other cuts (at least 2) are on them | 0.04 s to a quarter of the beat spacing, at most 0.25 s | `snap` |
| `unused_asset` | info | An asset no clip plays (whole timeline only) | | `remove_asset` |
| `unused_composition` | info | A composition no clip plays (whole timeline only) | | `remove_composition` |
| `marker_past_end` | info | A marker after the end of the timeline (whole timeline only) | | `set_marker` or `remove_marker` |
| `hidden_marker` | info | Markers of a clip trimmed out of view, or of the part of a composition that is not played (whole timeline only) | | Keep them, or `remove_marker` |

Rules that look at clips follow compositions down. `black` and
`low_contrast_text` look at small pictures of sampled frames (`--no-pictures`
skips them, the slowest part); the sound rules measure the mix as it is
rendered (`--no-audio` skips them). Everything else reads the project.
`--range START:END` checks a stretch.

To pick rules, `--only upscaled,short_clip` and `--skip jump_cut`. To stop
being told about something looked at and accepted, the project says so:

```json
"check": {"ignore": ["jump_cut", "upscaled:logo", "music_over_voice:m"]}
```

An entry is a code, for every finding of it, or a code and a clip or track
id, for those about it (a clip that plays a composition covers the clips
inside). `{"op": "set_project", "fields": {"check": {"ignore": [...]}}}` sets
it. The answer counts what it left out (`ok  (2 ignored by check.ignore)`,
`"ignored"` in `--json`). An unknown code is an `invalid_value`. It changes
nothing rendered and no cached piece.

## Project format

A project is a JSON file. Times are decimal seconds; asset paths are relative
to the project file. Unknown fields are rejected.

```json
{
  "version": 1,
  "output": {"width": 1920, "height": 1080, "fps": 30, "background": "#101018"},
  "assets": {
    "interview": {"path": "media/interview.mp4"},
    "music": {"path": "media/music.mp3"}
  },
  "tracks": [
    {"id": "v1", "kind": "video", "clips": [
      {"id": "c1", "asset": "interview", "start": 0, "in": 5, "duration": 4},
      {"id": "c2", "asset": "interview", "start": 4, "in": 15, "duration": 3}
    ]},
    {"id": "m", "kind": "audio", "clips": [
      {"id": "song", "asset": "music", "start": 0, "duration": 7, "gain_db": -12}
    ]}
  ]
}
```

| Field | Meaning |
|---|---|
| `output.fps` | A number (`30`, `29.97`) or an exact fraction (`"30000/1001"`) |
| `output.sample_rate` | Audio sample rate, default `48000` |
| `output.background` | `"#rrggbb"` or a [gradient](#gradients) shown where no clip covers the canvas, default black. A background gradient cannot be animated |
| `output.loudness` | Integrated loudness to bring the mix to, in LUFS (see [Sound](#sound)) |
| `output.limiter` | A peak limiter on the mix, off by default (see [Sound](#sound)) |
| `tracks` | Bottom to top: later video tracks draw over earlier ones. Clips on one track cannot overlap |
| `track.kind` | `video` clips show their picture and play their own audio; `audio` clips only contribute sound |
| `track.duck` | Lowers the track while other tracks have sound (see [Sound](#sound)) |
| `track.audio` | Filters, EQ, noise gate and compressor on the track's summed sound (see [Sound effects](#sound-effects)) |
| `assets` | Media files by id: `{"talk": {"path": "media/talk.mp4"}}`. `transcript` names a transcript of what is said in it (see [Transcripts](#transcripts)) |
| `compositions` | Reusable blocks of clips by id, played with `clip.composition` (see [Compositions](#compositions)) |
| `markers` | Named moments and stretches of the timeline, with notes, that edits keep in place (see [Markers and notes](#markers-and-notes)). Also on compositions and clips |
| `note` | Free text on the project, a track, a clip or a composition: intent, a to-do. Changes nothing rendered |
| `check` | What `dukcut check` leaves out: `{"ignore": ["jump_cut", "upscaled:logo"]}` (see [Checking](#checking)). Changes nothing rendered |
| `clip.asset` / `clip.text` / `clip.shape` / `clip.composition` / `clip.adjustment` | What the clip plays: an asset id, text, a shape, a composition id, or `{}` for an [adjustment clip](#adjustment-clips) that changes what is beneath it. Exactly one of the five |
| `clip.start` | Where the clip begins on the timeline |
| `clip.in` | Offset into the asset or composition where playback begins, default `0`. A clip played backwards ends on it |
| `clip.duration` | How long the clip plays |
| `clip.speed` | `2` plays the asset twice as fast, `0.5` at half speed, `0` freezes the frame at `in`, `-1` plays it backwards (see [Speed](#speed)). Can be animated for a speed ramp |
| `clip.pitch` | Whether sped-up sound keeps its pitch (`keep`, default) or follows the speed (`shift`) |
| `clip.frames` | How pictures are made where source and output frames do not line up: `nearest` (default) repeats or skips source frames, `blend` mixes them (see [Speed](#speed)) |
| `clip.crop` | Part of the asset's picture to show, `[x, y, width, height]` as fractions of it: `[0.5, 0, 0.5, 1]` is its right half. Can be animated |
| `clip.fit` | `contain` (default), `cover` or `stretch` |
| `clip.mask` | Shows only the part of the clip inside a shape (see [Masks](#masks)) |
| `clip.radius` | Rounds the picture's corners, as a fraction of the canvas height at scale `1`; a large value makes a square picture round. Can be animated |
| `clip.scale` | Size multiplier applied after `fit`, default `1`. Can be animated |
| `clip.position` | Center offset from the canvas center; `[1, 1]` is the bottom-right corner. Can be animated |
| `clip.opacity` | `0` to `1`, default `1`. Can be animated |
| `clip.rotation` | Turns the picture about its own center, in degrees clockwise, default `0`. Can be animated |
| `clip.shadow` | A soft shadow under the clip (see below) |
| `clip.grade` | Color correction: brightness, contrast, gamma, saturation, hue, white balance, curves and a `.cube` LUT (see [Color and effects](#color-and-effects)) |
| `clip.effects` | Sharpen, vignette and blur (see [Color and effects](#color-and-effects)) |
| `clip.chroma_key` | Makes a color of the picture transparent: a green or blue screen (see [Chroma key](#chroma-key)) |
| `clip.blend` | How the picture combines with what is beneath it: `normal` (default), `multiply`, `screen`, `overlay`, `soft_light`, `darken`, `lighten`, `add`, `difference` (see [Blend modes](#blend-modes)) |
| `clip.fade_in`, `clip.fade_out` | Seconds over which picture and sound fade at the clip's edges |
| `clip.transition` | How the clip comes in from the one that ends where it starts (see [Transitions](#transitions)) |
| `clip.gain_db` | Volume change in decibels, default `0`. Can be animated |
| `clip.mute` | Silence the clip's own audio |
| `clip.audio` | Which channels of the source play, filters, EQ, noise gate, compressor and pan of the clip's sound (see [Sound effects](#sound-effects)). `audio.pan` can be animated |

Clip edges snap to the nearest output frame. The output's format is chosen
when rendering, not in the project (see [Output formats](#output-formats)).

### Markers and notes

Seconds change with every ripple edit, and a project has nowhere else to
say why something is the way it is. Markers give moments and stretches
names that stay right as the timeline changes; notes keep intent where it
applies. Neither changes a pixel, a sample, a cached piece or what is
stream-copied.

```json
{
  "note": "Rough cut for the client; music is a placeholder",
  "markers": [
    {"id": "hook_end", "at": 4.2, "note": "hook ends"},
    {"id": "b_roll", "at": 10, "duration": 6, "note": "needs b-roll"}
  ],
  "tracks": [
    {"id": "v1", "kind": "video", "note": "camera A", "clips": [
      {"id": "c1", "asset": "interview", "start": 0, "in": 5, "duration": 14,
       "note": "client wants this shorter",
       "markers": [{"id": "laugh", "at": 12.5, "note": "she laughs"}]}
    ]}
  ]
}
```

| Field | Meaning |
|---|---|
| `id` | Unique among all markers, those of compositions and clips included. Letters, digits and `_` |
| `at` | Seconds on the timeline it belongs to; on a clip, seconds of the clip's source (see below). Kept as written, not snapped: wherever it is used, it counts as that many seconds would, so `--at @m` shows the frame on screen at `at` |
| `duration` | Seconds it spans; `0` (the default) marks a moment |
| `note` | Free text |

Markers live on the project's timeline (`markers`), on a composition's
(`compositions.<id>.markers`, in its own seconds) or on a clip
(`clip.markers`). A marker may lie past the end of the timeline (`dukcut
markers` says so); one at exactly the end is a fine way to name it.

**A clip's markers are anchored in its source**, in the same seconds as its
`in`: seconds of the asset, or of the composition it plays. So "the moment
she laughs" stays on that moment of the recording whatever happens to the
clip: it moves with the clip, survives trimming its head (which changes
`in` and where the clip starts), and follows `speed`, speed ramps and
playing backwards, since dukcut maps source time to the timeline the same
way it plays the clip. Trimmed out of view it is kept, hidden, and shows
again when the clip is lengthened. `split` gives each half the markers it
shows, the second half those from the split point on; a `cut` through a
clip does the same, the markers inside the cut staying with the first part,
hidden. Clip-local seconds would move with trims of the head and say the
wrong moment, which is why they are not used. A freeze frame (`speed` 0)
counts its markers from `in` at speed 1. `add_marker` and `set_marker` take
timeline seconds for a clip's marker too, and store their source seconds.

**Timeline markers follow the edits that shift the timeline.** `cut` and
`cut_ranges` move the project's later markers earlier; a moment inside a
removed range moves to where the cut is, and a stretch loses what was inside
it (inside entirely, it becomes a moment at the cut). The edit's `notes` say
when that happens. Ripple `trim` and ripple `remove_clip` move every later
clip on all tracks of their timeline, so they move that timeline's markers
the same way, as if the stretch they take out (or, lengthening, open) had
been cut. `move_clip`, `split`, `set` and edits without `ripple` move no
timeline marker. Edits change the markers of the timeline they act on: the
project's for `cut`, a composition's for a ripple edit inside it. Undo and
redo restore them like everything else.

**A marker reference stands for a time** wherever one is taken:

| Reference | Means |
|---|---|
| `@hook_end` | Where the marker starts |
| `@b_roll.end` | Where it ends (`.start` is accepted too) |
| `@hook_end+0.5`, `@b_roll.end-1` | Seconds after or before it |
| `@intro:@outro`, `@a:12`, `3:@a+1` | A range, each side a number or a reference |
| `@b_roll` as a range | The stretch a marker spans |

The command line takes them in `--at` (`frame`, `describe`) and `--range`
(`render`, `describe`, `words`, `sheet`, `check`); edit operations take them
as strings where a time goes: `{"op": "cut", "start": "@hook_end", "end":
"@b_roll.end"}`, `{"op": "cut_ranges", "ranges": ["@b_roll", [12, "@outro"]]}`.
A reference is read on the timeline the time is for (a composition's for
`split` of a clip inside one) as it is before the edit. From the project's
timeline, a marker inside a composition is where a clip first shows it. An
unknown id, or a marker that is trimmed away, is an error naming the
markers there are.

```bash
dukcut markers project.json
# hook_end  4.200  frame 126, plays c1 note "hook ends"
# laugh  7.500  frame 225, plays c1 on clip c1 (source 12.500) note "she laughs"
# b_roll  10.000-16.000  frames 300-480, plays c1 note "needs b-roll"
dukcut sheet project.json -o marks.png --markers   # one picture per marker, labelled with its id
dukcut edit project.json '{"op": "add_marker", "id": "outro", "at": 58}'
dukcut edit project.json '{"op": "add_marker", "id": "sigh", "clip": "c1", "at": 9.1}'   # timeline seconds; stored as source 14.1
dukcut edit project.json '{"op": "set_marker", "id": "hook_end", "at": "@hook_end+0.3", "note": "after the beat"}'
dukcut edit project.json '{"op": "set", "clip": "c1", "fields": {"note": "client wants this shorter"}}'
dukcut edit project.json '{"op": "set_project", "fields": {"note": "TODO: replace music"}}'
```

`dukcut describe` lists the markers in time order under the tracks, notes
after what they belong to, the markers at an instant under `--at`, and a
clip's own markers and note under `--clip`. `dukcut markers --json` gives,
for each marker, `start`/`end` in timeline seconds, `frame` (and `frames`
for a stretch), `note`, the `clip` and `source` seconds of a clip's marker,
`visible`, `hidden` (why it is not on the timeline), `past_end` and the
clips `playing` there. Edits and `diff` report marker changes like clip
changes: `+ marker hook_end 4.200`, `~ markers a..c (3 markers) moved
-2.000s`, `~ marker laugh trimmed away from clip c1`.

### Speed

```json
{"id": "rush", "asset": "interview", "start": 4, "in": 20, "duration": 3, "speed": 2}
```

`speed` plays the asset faster or slower: `2` twice as fast, `0.5` at half
speed, anything from `0.1` to `10`. `duration` stays the clip's length on
the timeline, so this clip plays 6 seconds of the asset, from 20 to 26, and
`in + duration × speed` cannot run past its end.

Output frame `n` of a clip shows the source frame on screen at
`in + n / fps × speed` seconds. Slow motion repeats frames and fast motion
skips them, unless the clip blends them:

```json
{"id": "drop", "asset": "skate", "start": 10, "in": 4, "duration": 4, "speed": 0.25, "frames": "blend"}
```

`"frames": "blend"` makes each picture from the source frames around the
moment it shows, in the working color space, on every plane including
transparency:

- A moment between two source frames shows both, weighted by how close
  each is: at `0.25` the pictures are 100/0, 75/25, 50/50 and 25/75 mixes of
  each frame and the next. A moment on a source frame (within 1.4 µs)
  shows it untouched, so a clip at speed `1` from a source of the output's
  frame rate, starting on one of its frames, is exactly what it is without
  blending.
- A frame that spans several source frames, faster than `1` or from a
  source with more frames per second than the output, is their average: it
  looks at as many evenly spaced moments across the source it covers (from
  what it shows up to what the next frame shows) as that holds source
  frames, rounded, at most 8, each mixed as above. At `2`, or 60 fps footage
  on a 30 fps timeline, each picture is the mean of two frames; at `10`,
  eight moments spread over ten frames. Up to 1.5 frames per frame it is a
  single mix, so 30 fps footage on a 24 fps timeline gets no averaging.
- The same goes for ramps, clips played backwards (whose frame covers the
  source from what it shows up to what the frame before it showed) and
  frame-rate conversion at any speed: 24 fps footage on a 30 fps timeline
  is mixed on four frames out of five.

With transparency, colors are weighted by opacity, so a clear pixel lends
no color. `frames` applies to clips that play video; it changes nothing on
images and freeze frames, and a composition's clips set it for
themselves. Everything else that applies to the clip's picture (crop,
grade, effects, chroma key, mask, blend mode, transitions) applies to the
mixed picture. A blended picture depends only on the clip and the frame,
never on what was decoded before, so ranges and pieces render it the same.
Blending reads the frames it needs as it plays on (backwards, from the
frames kept for reading backwards), so it decodes no more than `nearest`
does. Mixing two 1080p frames takes about 2 ms on one core, averaging
several about 10 ms, and both several times that for a source with
transparency; 10 s of 1080p at `0.25` rendered in about 3.2 s instead of
2.8 s on six cores.

Blending is a cross-fade of whole frames, not motion-compensated
interpolation: something that moves far between two frames shows twice,
faded, rather than halfway. That is the smoother choice for slow motion down
to about `0.25` and for frame-rate conversion, but there is no optical-flow
mode; for smooth slow motion of fast action, shoot at a higher frame rate.

`"speed": 0` is a freeze frame: the frame at `in` for the whole clip, with
no sound.

A negative speed plays the asset backwards, from `-0.1` to `-10`:

```json
{"id": "rewind", "asset": "interview", "start": 7, "in": 20, "duration": 3, "speed": -2}
```

The clip plays the same stretch of the asset as it would at `2`, from `in`
to `in + duration × |speed|` (20 to 26 here), but from its end down: it
starts on 26 and ends on `in`. So flipping the sign of `speed` reverses a
clip without touching `in`, and at `-1` its frames are those of the clip at
`1` in reverse order: output frame `n` of a clip of `N` frames shows the
source frame at `in + (N − 1 − n) / fps × |speed|`. The sound plays
backwards too, through `pitch`, effects, fades and transitions like any
other. `in + duration × |speed|` cannot run past the asset's end; `dukcut
describe project.json --clip rewind` shows the stretch and that it plays
backwards.

A rewind, the picture running back over what was just seen, is two clips of
the same asset: the forward one, then one at a negative speed whose stretch
ends where the first one stops.

```json
{"id": "run", "asset": "interview", "start": 0, "in": 20, "duration": 3},
{"id": "back", "asset": "interview", "start": 3, "in": 20, "duration": 1, "speed": -3}
```

Keyframes make a speed ramp (see [Animation](#animation)):

```json
{"id": "punch", "asset": "interview", "start": 7, "in": 26, "duration": 3,
 "speed": [{"t": 0, "v": 1, "ease": "in_out"}, {"t": 1, "v": 4, "ease": "hold"}, {"t": 2, "v": 4, "ease": "in_out"}, {"t": 3, "v": 1}]}
```

This clip eases from normal speed up to 4× over its first second, holds it
for a second and eases back. It plays as much of the asset as its speeds add
up to (the area under the curve, here 9 seconds), and that cannot run past
the asset's end; `dukcut describe project.json --clip punch` shows the
source range it reads. Every keyframe must be between `0.1` and `10`, or
every one between `-10` and `-0.1` for a ramp played backwards: a ramp
cannot change direction, so a slow-down that turns into a rewind is two
clips, one ramping down to `0.1`, then one ramping from `-0.1` on. To end
a ramp on a still picture, follow the clip with one at speed `0`. Before the
first key and after the last the speed holds, as for any animation. A
ramp's eases must stay between its keys, so `back`, `elastic`, a spring
with bounce and a bezier that overshoots are refused on `speed`; every
other ease is followed exactly, its area worked out in closed form or, for
a spring, by a fixed Gauss–Legendre sum accurate to about 1e-12.

The sound follows the speed. With `"pitch": "keep"` (the default) it is
stretched in time and keeps its pitch, which sounds natural between speeds
`0.5` and `2` and grows choppy or echoing beyond them (`dukcut check`
reports `stretched_audio` there). `"pitch": "shift"` resamples it instead,
so the pitch rises and falls with the speed, like a tape. Either way it
lasts exactly as long as the clip, and follows a ramp sample by sample.
Played backwards, `|speed|` is what counts: at `-1` the samples are those
of the stretch in reverse order, exactly.

Edits work in timeline seconds: trimming `head` from a clip at speed `2`
moves its `in` by twice that, and splitting it starts the second half where
the first one's source ends; a ramp stays where it was on the timeline, each
half keeping its share. Played backwards it is the other way round, since
the clip ends on its `in`: trimming `head` keeps `in`, trimming `tail` moves
it up by the source the tail played, and of the two halves of a `split` the
second keeps `in` and the first starts where the second ends (`in` 20,
`duration` 3, `speed` -2 split at 1 s: the first half has `in` 24, the
second `in` 20). Either way each half shows the frames it showed before.
In a transition a clip played backwards plays on into the source above its
stretch before its start, and below its `in` after its end. Animation keys
are in timeline seconds too and are not affected by `speed`. A clip with a
speed other than `1` is never copied from its source, and one with
`"frames": "blend"` only where its frames fall exactly on the source's (see
[Stream copy](#stream-copy)).

Reading backwards, each decoder keeps up to 256 MB of decoded frames (about
80 of 1080p, 20 of 4K), decoded forward from the keyframe before them; a
source with keyframes further apart is decoded again for each such window,
so a clip played backwards renders a few times slower than forwards. Its
sound is decoded in chunks of 65 536 samples.

### Images

An asset can be an image (PNG, JPEG, …). It shows for as long as the clip
lasts, and transparency in the image is kept, so a PNG logo can sit over
footage.

An `.svg` file is an image too, with everything it holds: strokes,
gradients, groups, text (in fonts this machine has). It is drawn once, at
the size that covers the canvas, and kept under `.dukcut/svg` next to the
project, so it stays sharp at any `fit` up to scale `1`; a larger `scale`
enlarges that picture. Its size is the `width` and `height` of the SVG (or
its `viewBox`).

### Text

```json
{"id": "title", "start": 1, "duration": 3, "position": [0, -0.1], "fade_in": 0.5,
 "text": {"content": "Hello", "size": 0.12, "color": "#ffe066"}}
```

| Field | Meaning |
|---|---|
| `text.content` | The words. Line breaks are kept; long lines wrap. May be left out when `words` is given |
| `text.size` | Letter height as a fraction of the canvas height, default `0.06` |
| `text.color` | `"#rrggbb"`, default white. Can be animated |
| `text.font` | A `.ttf`/`.otf` file relative to the project; a system sans-serif font when omitted |
| `text.align` | `left`, `center` (default) or `right` |
| `text.max_width` | Widest a line may be, as a fraction of the canvas width, default `0.9` |
| `text.background` | Color of a box behind the text |
| `text.background_opacity` | How opaque that box is, default `0.6` |
| `text.outline` | Width of a contour around the letters, as a fraction of `size` (`0.1` is thick) |
| `text.outline_color` | Color of the contour, default black |
| `text.highlight` | A part of `content` drawn in `text.highlight_color` (default `#ffd400`), e.g. the key word of a title |
| `text.line_height` | Distance between lines as a multiple of `size`, like CSS `line-height`; the font's own when omitted |
| `text.words` | Parts of the text with a style of their own and, for captions, the time each is said; see below |
| `text.karaoke` | How timed `words` look as they are said; see [Captions word by word](#captions-word-by-word) |

Text is centered on the clip's `position` and takes `scale`, `opacity`, fades
and animation like any other clip. `dukcut subtitles project.json subs.srt`
turns an `.srt` file into one text clip per subtitle on its own track;
without a file it makes them from the transcripts of the project's assets,
where the clips play them (see [Transcripts](#transcripts)).

`words` styles parts of a text, each found in `content` after the one
before it, matched exactly:

```json
"text": {"content": "This is BIG news", "size": 0.07,
         "words": [{"text": "BIG", "color": "#ff3b30", "size": 1.4, "background": "#000000"}]}
```

| Field | Meaning |
|---|---|
| `word.text` | The part, as written in `content` |
| `word.color` | Its letters' color |
| `word.size` | Its letter height as a multiple of the text's `size`, `0.25` to `4`, default `1` |
| `word.background` | Color of a rounded box behind just this part |
| `word.start`, `word.end` | Seconds from the start of the clip when it is said (captions, below) |

Without `content` the text is the words one after the other, a space
between two; a word whose text ends with a line break (`"world\n"`) ends
its line. Parts of `content` between the words keep the text's own style.
The whole text is laid out once, so a larger word or a box never moves the
others out of place. `highlight` stays the simple way to color one part;
it cannot be combined with `words` (give that word a `color` instead).
One font per clip: a word cannot have its own `font`.

#### Captions word by word

With times on its words and `karaoke`, a text clip follows the voice: the
word being said, the words said and the words still to come each look
their own way.

```json
{"id": "cap3", "start": 4.2, "duration": 1.6, "position": [0, 0.55],
 "text": {"size": 0.06, "outline": 0.12,
          "words": [{"text": "this", "start": 0.0, "end": 0.32},
                    {"text": "changes", "start": 0.32, "end": 0.8},
                    {"text": "everything", "start": 0.8, "end": 1.6}],
          "karaoke": {"active_color": "#ffffff", "active_background": "#7c3aed", "active_scale": 1.1}}}
```

| Field | Meaning |
|---|---|
| `karaoke.active_color` | Letters of the word being said, over any `color` of its own, default `#ffd400` |
| `karaoke.active_background` | Color of a rounded box behind the word being said (the "pill") |
| `karaoke.active_scale` | Size of the word being said, `0.5` to `2`, default `1`; it grows about its middle |
| `karaoke.spoken_color` | Letters of the words already said; the text's `color` when omitted |
| `karaoke.unspoken_color` | Letters of the words still to come; the text's `color` when omitted |
| `karaoke.unspoken_opacity` | Opacity of the words still to come, default `1`; `0` builds the line up word by word |
| `karaoke.entrance` | `none` (default), `pop` (grows from half its size with a little overshoot) or `fade`: how each word comes in when it starts; words with an entrance are hidden until then |
| `karaoke.entrance_duration` | Seconds the entrance takes, default `0.15` |

`"karaoke": {}` draws the word being said in yellow and the rest in the
text's color. Build-up captions: `{"unspoken_opacity": 0}`, or `{"entrance":
"pop"}` for words that pop in as they are said. Word times are seconds from
the clip's start, like animation keys, each rounded to the nearest frame;
a word is being said from its `start` until its `end` (between two words
none is). Every word has both times or none does; words come in the order
of the text and do not overlap (`words_out_of_order`); a word may end after
the clip (as after a trim) but not lie wholly outside it
(`word_outside_clip`); a word not found in `content` is `words_mismatch`;
`karaoke` without times is `missing_word_times`. Times without `karaoke`
change nothing on screen and are kept for later.

Every word keeps its place on every frame: the line is laid out once, for
all its words, and a word that grows or gets a box is drawn over its
neighbours without moving them. The picture of the clip is as large as its
words get, so `dukcut check` judges `text_clipped` with them at their
largest. Words are found in the text as written, so captions in languages
written without spaces work when `content` is given and each word is a
part of it; letters are placed one by one, left to right, without the
shaping that joined or right-to-left scripts need, as for any text.

Edits keep the words in place like keyframes: `trim` and `split` shift
them, and each part keeps the words whose middle it has (`content` is cut to
match). A split that leaves one half without any word is refused; a `cut`
removes a caption it leaves without words. `speed` does not apply to text.
`dukcut subtitles --words` writes such captions from a transcript (see
[Words on the timeline](#words-on-the-timeline)). Inside a composition,
`${name}` params work in `word.text` too, so one caption composition can show
other words at the same times; for other times, generate the clips (a
template can fill a whole `words` list from `{{words}}`).

### Shapes

```json
{"id": "band", "start": 1, "duration": 3, "position": [0, 0.7], "opacity": 0.85,
 "shape": {"size": [0.5, 0.16], "color": "#101418", "radius": 0.03}}
```

| Field | Meaning |
|---|---|
| `shape.kind` | `rect` (default), `ellipse`, `polygon`, `star`, `line`, `arrow` or `path` |
| `shape.size` | Width and height as fractions of the canvas width and height. For `rect`, `ellipse`, `polygon`, `star` and `path` |
| `shape.color` | `"#rrggbb"`, default white. Can be animated |
| `shape.gradient` | Fills the shape with a [gradient](#gradients) instead of `color` (not both) |
| `shape.radius` | Corner rounding of a rectangle, a polygon or a star, as a fraction of the canvas height |
| `shape.outline` | Width of a border, as a fraction of the canvas height |
| `shape.outline_color` | Color of the border, default black |
| `shape.points` | The points a `line` or an `arrow` goes through, two or more, in the coordinates of `position`: `[-1, -1]` is the top-left corner of the canvas, `[1, 1]` the bottom-right one |
| `shape.width` | Thickness of a `line` or an `arrow`, as a fraction of the canvas height, default `0.01` |
| `shape.path` | What a `path` draws: SVG path data, the `d` of a `<path>` |
| `shape.view` | The part of the path's own coordinates that `size` holds, `[x, y, width, height]`, like an SVG `viewBox`. The box around the path when omitted |
| `shape.fill_rule` | `nonzero` (default) or `evenodd`, as in SVG |
| `shape.sides` | Sides of a `polygon` (default `6`) or points of a `star` (default `5`), `3` to `100` |
| `shape.inner` | How far a `star`'s inner corners are from its middle, as a fraction of its points' distance, above `0` and below `1`, default `0.4`: smaller is spikier |

A shape is one color or a gradient: a band behind a caption, a full-canvas
card, a dot, a badge. Like text it is centered on `position` and takes `scale`, `opacity`,
fades and animation. A clip has exactly one of `asset`, `text`, `shape`,
`composition` and `adjustment`.
The border is drawn inside the shape's edge, so it does not change the
shape's size, and follows rounded corners and ellipses.

```json
{"id": "pointer", "start": 2, "duration": 3,
 "shape": {"kind": "arrow", "points": [[-0.5, 0.4], [0.2, -0.1]], "width": 0.012, "color": "#ffd400"}}
{"id": "star", "start": 2, "duration": 3, "position": [0.7, -0.6],
 "shape": {"kind": "path", "size": [0.2, 0.2], "color": "#ffd400",
           "path": "M12 2l3.1 6.3 6.9 1-5 4.9 1.2 6.8L12 17.8 5.8 21l1.2-6.8-5-4.9 6.9-1z"}}
```

A `line` is a stroke through its `points`, with round ends and corners; an
`arrow` is a line with a head at its last point. They are placed by their
points rather than by `size`: `position` moves them from there, and `scale`
and `rotation` work about their middle. A `path` fills SVG path data (every
command, curves and arcs included), so the `d` of an icon or a logo can be
pasted in. It keeps its proportions and is as large as fits in `size`. To
build a drawing from several paths of one SVG, give each its own clip with
the same `size`, `position` and `view` (the SVG's `viewBox`), so they line
up. `outline` works on all of them. Only fills are drawn: for strokes or a
whole drawing, use the `.svg` file as an asset.

```json
{"id": "badge", "start": 0, "duration": 3, "position": [0.6, 0],
 "shape": {"kind": "star", "size": [0.25, 0.4], "sides": 5, "inner": 0.45, "radius": 0.005,
           "outline": 0.006, "outline_color": "#ffffff", "gradient": {"stops": ["#ffe066", "#ff8a00"]}}}
```

A `polygon` is regular, with a corner at the top: `"sides": 3` is a
triangle pointing up, `6` a hexagon with flat sides left and right. A
`star` has `sides` points, one at the top. Both keep their proportions and
are as large as fits in `size` (centered in it), so they stay regular on any
canvas; `radius` rounds every corner, the inner ones of a star included, and
`outline`, masks, shadows and the rest work as on any shape.

#### Gradients

```json
"gradient": {"stops": ["#ff512f", "#dd2476"]}
"gradient": {"angle": 90, "stops": ["#ff512f", {"at": 0.3, "color": "#f09819"}, "#dd2476"]}
"gradient": {"kind": "radial", "center": [0.5, 0.4], "stops": ["#ffffff", "#1e1e2e"]}
"gradient": {"stops": [{"color": "#000000", "opacity": 0}, {"color": "#000000", "opacity": 0.8}]}
```

| Field | Meaning |
|---|---|
| `gradient.kind` | `linear` (default) or `radial` |
| `gradient.stops` | Two or more colors from the start of the gradient to its end: `"#rrggbb"`, or `{"at": 0.3, "color": "#rrggbb", "opacity": 0.5}`. Stops without `at` are spread evenly between their neighbours (the first at `0`, the last at `1`), as in CSS; two at one place make a hard edge |
| `stop.at` | Where the stop lies, `0` to `1`, in order |
| `stop.color` | `"#rrggbb"`. Can be animated |
| `stop.opacity` | `0` (clear) to `1` (default). Can be animated |
| `gradient.angle` | Direction of a `linear` gradient in degrees, as CSS `linear-gradient` reads it: the way the gradient goes, clockwise from up. `180` (default) runs from the top (first stop) to the bottom (last), `90` from left to right, `0` from bottom to top, `135` from the top-left corner to the bottom-right one. Can be animated |
| `gradient.center` | Center of a `radial` gradient as fractions of the box, `[0, 0]` its top-left corner, default `[0.5, 0.5]` |
| `gradient.radius` | How far from `center` a `radial` gradient reaches its last stop, as a fraction of the box (`0.5` reaches the middle of the sides from the middle); the farthest corner when omitted. The circle is stretched with the box: an ellipse in a box that is not square |

A gradient is laid over the box of what it fills: the shape's (the box
`size` gives, or the one a polygon, a star or a path fits in; the box
around a line's points), or the whole canvas for `output.background`. As in
CSS, a linear gradient is as long as it takes for the box's corners to
reach the first and last stops, and colors are mixed in R'G'B' as written
(`#rrggbb`, gamma-encoded) with opacity premultiplied, so a color fading to
clear keeps its hue rather than passing through grey. The gradient turns,
scales and moves with its shape; the `outline` keeps its own solid color.
A shape fades where its stops are not opaque, and so does its shadow: over
footage, a black stop at opacity `0` going to one at `0.8` is the scrim
that keeps captions legible.

Gradients are dithered (an 8×8 ordered pattern, the same on every render)
when drawn, so slow ones show no bands in 8-bit video. `color` and
`gradient` together are `color_and_gradient`; fewer than two stops, stops
out of order or outside `0`–`1` are `invalid_gradient`. A background
gradient cannot be animated (use a full-canvas shape for that), and stops
that are not opaque show black through them.

### Masks

```json
{"id": "face", "asset": "interview", "start": 0, "duration": 8,
 "mask": {"kind": "ellipse", "size": [0.5, 0.9], "feather": 0.05}}
```

| Field | Meaning |
|---|---|
| `mask.kind` | `rect` (default), `ellipse` or `path` |
| `mask.size` | Width and height as fractions of the clip's picture, default `[1, 1]`. Can be animated |
| `mask.position` | Center offset from the picture's center: `[1, 1]` is its bottom-right corner. Can be animated |
| `mask.radius` | Corner rounding of a `rect`, as a fraction of the picture's height. Can be animated |
| `mask.feather` | Width of a soft edge, as a fraction of the picture's height. Sharp when `0`. Can be animated |
| `mask.path`, `mask.view`, `mask.fill_rule` | The outline of a `path` mask, as for a [shape](#shapes). It keeps its proportions inside `size` |
| `mask.invert` | `true` shows what is outside the shape instead: the shape cuts a hole |

A mask shows only the part of what a clip draws that lies inside a shape.
It is set in the picture's own proportions (after `crop`), so it moves,
scales and turns with the clip, and it works on text and shapes too. The
soft edge is centered on the shape's edge. The clip's `shadow` follows the
mask, and `grade` and `effects` apply to what is left. `size`, `position`,
`radius` and `feather` can be animated: an iris that opens, a spotlight
that follows someone. A masked clip is never copied from its source.

### Shadows

```json
{"id": "sticker", "asset": "badge", "start": 0, "duration": 4, "scale": 0.3, "rotation": -8,
 "shadow": {"color": "#000000", "opacity": 0.5, "offset": [0, 0.01], "blur": 0.01}}
```

| Field | Meaning |
|---|---|
| `shadow.color` | `"#rrggbb"`, default black |
| `shadow.opacity` | `0` to `1`, default `0.5` |
| `shadow.offset` | `[right, down]` as fractions of the canvas height, default `[0, 0.01]` |
| `shadow.blur` | How soft its edge is, as a fraction of the canvas height, like the blur radius of a CSS shadow. Default `0.01`; `0` is sharp |

Any clip can cast a shadow. Its shape is what the clip draws: the letters
of text (and their box or contour), a shape, a picture with its rounded
corners and transparency. `{}` gives the defaults. The offset and blur
grow with `scale`, like `radius`, and the shadow fades with the clip's
opacity. It turns with the clip but keeps falling in the same direction,
as if lit from one side.

### Color and effects

```json
{"id": "c1", "asset": "interview", "start": 0, "duration": 4,
 "grade": {"contrast": 1.1, "saturation": 1.2, "temperature": 0.15},
 "effects": {"vignette": 0.3}}
```

`grade` corrects the color of whatever the clip draws: footage, images,
text or shapes. Its settings are defined on R'G'B' and apply in this order,
the basic corrections first, then the curves, then the LUT:

| Field | Meaning |
|---|---|
| `grade.brightness` | Added to every component, `-1` to `1`, default `0`: `0.1` lightens everything by a tenth of the way from black to white |
| `grade.contrast` | Spreads the components away from mid gray (above `1`) or draws them in, `0` to `4`, default `1`; `0` is flat gray |
| `grade.gamma` | Lightens the mid tones (above `1`) or darkens them, keeping black and white, `0.1` to `10`, default `1`. Changes brightness only |
| `grade.saturation` | `0` is black and white, `2` twice as vivid, up to `4`; default `1`. Brightness stays |
| `grade.hue` | Turns every color around the color wheel, in degrees: `120` takes red toward green and green toward blue. Default `0` |
| `grade.temperature` | White balance, `-1` (cooler, toward blue) to `1` (warmer, toward orange), default `0`. Black stays black, the shift grows toward white, and brightness is kept |
| `grade.tint` | White balance on the other axis, `-1` (toward green) to `1` (toward magenta), default `0` |
| `grade.curves` | Tone curves: `master` on R', G' and B' alike, then `r`, `g` and `b` on each (see below) |
| `grade.lut.path` | A `.cube` LUT file, relative to the project file, applied last (see below) |
| `grade.lut.intensity` | How much of the LUT's change to apply, `0` to `1`, default `1`. Can be animated |

#### Curves and LUTs

```json
"grade": {"contrast": 1.05,
          "curves": {"master": [[0, 0], [0.25, 0.2], [0.75, 0.82], [1, 1]], "b": [[0, 0.04], [1, 0.96]]},
          "lut": {"path": "looks/teal-orange.cube", "intensity": 0.7}}
```

A curve is a list of `[input, output]` points, each from `0` to `1`, with
inputs rising and at least two points. Between points it is a smooth
monotone cubic (Fritsch–Carlson), so it passes through every point and
never overshoots them: between two points the output stays between theirs.
Before the first point and after the last the curve stays level, so
`[[0, 0.1], [1, 0.9]]` lifts black and lowers white. `master` applies to all
three components first, then each component's own curve; a curve left out
or empty changes nothing, and so does one whose points all lie on the
diagonal from `[0, 0]` to `[1, 1]`. Points cannot be animated.

`lut` reads an Adobe/Resolve `.cube` file: a 3D LUT (`LUT_3D_SIZE` from `2`
to `256`, interpolated tetrahedrally) or a 1D one (`LUT_1D_SIZE`, one curve
per component, interpolated linearly), with optional `TITLE`, `DOMAIN_MIN`,
`DOMAIN_MAX` (or `LUT_3D_INPUT_RANGE` / `LUT_1D_INPUT_RANGE`) and `#`
comments. Inputs outside the domain are held at its edge. The LUT works on
full-range R'G'B' in the working space, BT.709 SDR, so a LUT made for log
footage or another color space needs footage in that space. `intensity`
mixes its result with what went in: `0.5` goes halfway. A file with both a
1D and a 3D table (a shaper LUT) or other keywords is not accepted.

The file is read when the project is checked: a missing file is a
`lut_unreadable` issue and a malformed one `invalid_lut`, at
`/…/grade/lut/path`, with the line at fault in the message. Pieces in the
render cache are keyed by what the file holds, so editing a `.cube` file
re-renders what uses it.

Curves and the LUT go through R'G'B' one 2×2 block of pixels at a time:
each pixel keeps its own brightness and the block shares the mean of their
colors, as 4:2:0 pictures do.

`effects` filter the picture after `grade`, in this order:

| Field | Meaning |
|---|---|
| `effects.sharpen` | Crisper fine detail, `0` to `4`: `0.5` is gentle, `1` strong. Works on the source's own pixels, before scaling |
| `effects.vignette` | Darkens the picture toward its corners, `0` to `1`: `1` turns them black |
| `effects.blur` | Softens like a lens out of focus, `0` to `0.5`, as a fraction of the canvas height at scale `1`: the units of `shadow.blur`, so `0.01` is slight and `0.05` heavy. It grows with `scale` |

Every value can be animated, so a clip can fade to black and white or come
into focus:

```json
"grade": {"saturation": [{"t": 0, "v": 1}, {"t": 2, "v": 0}]},
"effects": {"blur": [{"t": 0, "v": 0.04, "ease": "out"}, {"t": 0.6, "v": 0}]}
```

A blurred picture without transparency keeps its edges: its edge pixels
are repeated outward, so full-frame footage does not darken at the borders.
Text, shapes, images with transparency and pictures with rounded corners
blur their outline too, which spreads past where it was; their shadow
follows the softened outline. `{}` and the defaults change nothing (as do a LUT at
`intensity` `0` and curves on the diagonal), and a clip whose `grade` or
`effects` change its picture is never copied from its source (see
[Stream copy](#stream-copy)). To treat part of the picture, or everything
the tracks below show at once, use an [adjustment clip](#adjustment-clips)
with a mask.

### Chroma key

```json
{"id": "host", "asset": "greenscreen", "start": 0, "duration": 12,
 "chroma_key": {"color": "#00b140", "tolerance": 0.15, "softness": 0.1, "spill": 0.5}}
```

| Field | Meaning |
|---|---|
| `chroma_key.color` | The screen's color, `"#rrggbb"`. Default `#00b140`, chroma key green; `#0047bb` is a usual blue |
| `chroma_key.tolerance` | How far a color's chroma may be from the key's and still be removed entirely, `0` to `1`, default `0.15`. Can be animated |
| `chroma_key.softness` | How much farther colors fade from transparent back to opaque: the soft edge of the matte, `0` (hard) to `1`, default `0.1`. Can be animated |
| `chroma_key.spill` | How much of the screen's color cast to take out of what is kept, `0` (none) to `1`, default `0.5`. Can be animated |

A chroma key makes the parts of a clip's picture whose color is close to
`color` transparent, so a person filmed in front of a green screen stands
over whatever the tracks below show. Closeness is the distance between
chroma (Cb and Cr, each spanning `1` from one end of its range to the
other), which leaves brightness out: the screen's shadows and bright spots
go with it, while gray, black and white are far from any screen color.
Each pixel's chroma is read between the half-size chroma samples, so the
matte is as sharp as the luma and its edge is smooth. `spill` then removes
the part of each kept color that leans toward the key's: the green a
screen casts on hair and skin. Colors that lean away from it, such as
skin tones, are untouched, and so is brightness.

The key applies first, to the picture after `crop`: `mask`, rounded
corners, `grade`, `effects`, the shadow and the `blend` mode all follow
the outline it leaves. It works on clips that play an asset or a
composition (a composition keyed as one picture); on text, shapes and
adjustment clips it is an `invalid_value`, and a gray `color`, which no
chroma tells apart, is one too. `{}` gives the defaults. A keyed clip is
never copied from its source.

### Blend modes

```json
{"id": "leak", "asset": "light_leak", "start": 0, "duration": 5, "blend": "screen", "opacity": 0.8}
```

`blend` says how a clip's picture combines with what is beneath it. Each
mode works on full-range R'G'B' from `0` to `1`, component by component,
with the picture as the source `s` and what is beneath as the backdrop `b`,
as in the W3C compositing spec and most editors:

| `blend` | Result | Use |
|---|---|---|
| `normal` | `s` | The picture covers what is beneath it (default) |
| `multiply` | `s × b` | Darkens: white disappears, shadows and textures stay |
| `screen` | `1 − (1 − s)(1 − b)` | Lightens: black disappears; light leaks, flares, glows |
| `overlay` | `2sb` where `b ≤ 0.5`, else `1 − 2(1 − s)(1 − b)` | More contrast, the backdrop's lights and darks kept |
| `soft_light` | The W3C soft light | A gentler overlay |
| `darken` / `lighten` | `min(s, b)` / `max(s, b)` | |
| `add` | `min(1, s + b)` | Linear dodge: brighter than `screen` |
| `difference` | `abs(s − b)` | |

The result is then mixed in by the picture's own transparency (a key, a
mask, rounded corners, text's letters) times `opacity` and fades, so
`"opacity": 0.5` goes halfway from what was beneath to the blended
result. The clip's shadow is drawn as usual, beneath it; only the picture
itself blends. The compositor works on 4:2:0 Y'CbCr, so each 2×2 block of
pixels goes to R'G'B' and back with its shared chroma: every pixel keeps
its own brightness and the block gets the mean of their colors.

A clip that plays a composition can blend the whole of it. Inside a
composition a clip blends only with the composition's own clips, and
where none is beneath it, it shows as it is; the composition is then
always drawn by itself. Over nothing but `output.background`, `check`
reports `nothing_beneath`. Text and shapes can blend too. A blended clip is
never copied from its source, nor is a clip beneath one while it plays.

### Adjustment clips

```json
{"id": "look", "adjustment": {}, "start": 0, "duration": 60,
 "grade": {"contrast": 1.1, "saturation": 0.85, "lut": {"path": "looks/film.cube", "intensity": 0.6}},
 "effects": {"vignette": 0.25}}
```

An adjustment clip draws nothing of its own: its `grade` and `effects`
(curves and LUTs included) apply to everything the tracks beneath it show,
for as long as it lasts, as one picture: a look over the whole video, a
blurred background behind a title, a graded corner. Clips on tracks above
it are left alone. `{}` is all there is to `adjustment`; the other fields
say what it does:

- `mask` limits it to a shape, in the proportions of the canvas: a
  `position` of `[-0.5, 0]` and a `size` of `[0.5, 1]` is the left half.
  It can be animated and feathered like any mask.
- `opacity`, `fade_in` and `fade_out` mix the changed picture with the
  unchanged one, so a look can fade in.
- `effects.blur` is measured on the canvas, and a picture with no
  transparency keeps its edges, so a blurred adjustment does not darken
  the frame's borders.

It has no picture to place, so `scale`, `position`, `rotation`, `crop`,
`radius`, `shadow`, `speed`, `chroma_key` and `blend` are `invalid_value`,
as are `asset`, `text`, `shape` or `composition` beside it
(`invalid_clip`); on an `audio` track it is a `missing_stream`. It can come
in or go out with a `dissolve`, `dip` or `wipe`, which work on the picture
it changes, but not with a `slide` or `push`. Inside a composition it
changes only that composition's picture, and the colors of what its clips
drew there, not how much of the canvas they cover; the composition is then
always drawn by itself. An adjustment clip that changes nothing (a neutral
`grade` and no `effects`) costs nothing. While one plays, nothing beneath
it is copied from its source.

### Animation

`scale`, `position`, `opacity`, `rotation`, `crop`, `radius`, `speed`,
`gain_db`, `audio.pan`, `text.color`, `shape.color`, a shape's `gradient.angle` and the
`color` and `opacity` of its stops, the `size`, `position`, `radius` and
`feather` of a `mask`, every value of `grade` and `effects` (`grade.lut.intensity`
included, the points of `grade.curves` not) and the `tolerance`, `softness`
and `spill` of a `chroma_key` accept keyframes instead of a single value. `t` is in seconds from
the start of the clip; a key's `ease` shapes the move from it to the next
key (the default is `linear`).

```json
"position": [{"t": 0, "v": [-1.3, 0], "ease": "out_back"}, {"t": 0.8, "v": [0, 0]}],
"opacity": [{"t": 0, "v": 0}, {"t": 0.5, "v": 1}],
"crop": [{"t": 0, "v": [0, 0, 1, 1], "ease": "in_out"}, {"t": 4, "v": [0.25, 0.25, 0.5, 0.5]}],
"scale": [{"t": 0, "v": 0.6, "ease": {"kind": "spring", "bounce": 0.4}}, {"t": 0.6, "v": 1}]
```

| `ease` | Move from the key to the next |
|---|---|
| `linear` | Constant speed (the default) |
| `in`, `out`, `in_out` | Starts slowly, ends slowly, both: the same as `in_cubic`, `out_cubic`, `in_out_cubic` |
| `hold` | Stays, then jumps at the next key |
| `in_sine`, `in_quad`, `in_cubic`, `in_quart`, `in_quint`, `in_expo`, `in_circ` | Starts slowly, from gentlest (`sine`) to sharpest (`expo`, `circ`); each also as `out_…` and `in_out_…` |
| `in_back`, `out_back`, `in_out_back` | Pulls back before it starts, or goes about 10% past the next key and comes back: overshoots |
| `in_elastic`, `out_elastic`, `in_out_elastic` | Winds up, or springs past the next key and rings into it: overshoots |
| `in_bounce`, `out_bounce`, `in_out_bounce` | Bounces on the next key (or off this one), never past it |
| `[x1, y1, x2, y2]` | A cubic bezier, as CSS `cubic-bezier()`: `[0.25, 0.1, 0.25, 1]` is CSS `ease`. `x1` and `x2` from 0 to 1; `y1` or `y2` outside 0 to 1 overshoots |
| `{"kind": "spring", "bounce": 0.3}` | A damped spring that lands on the next key at its time. `bounce` from 0 (glides in, never past) to 0.9 (rings many times), 0.3 when left out; above 0 it overshoots |
| `{"kind": "steps", "count": 4}` | `count` equal jumps, as CSS `steps()`: holds this key's value for a quarter of the time, then jumps a quarter of the way, and so on |

The named curves are the usual ones (easings.net, Robert Penner's). A
spring cannot run freely, since the next key fixes when it arrives: it is
stiff enough that its motion dies down by a factor of 1000 over the
segment, whatever the bounce, and the little that is left is spread evenly
over the segment so it lands exactly.

An ease that overshoots takes the value past its keys. Where a setting has
a range, the value is held inside it (opacity, radius, crop, `pan`, the
values of `grade` but `hue`, of `effects` and of `chroma_key`,
`lut.intensity`, a mask's values, a gradient stop's opacity, each channel
of a color; a `scale` at 0 or below shows nothing); `position`, `rotation`,
`gain_db`, `grade.hue` and a gradient's `angle` move freely. A `speed` ramp takes only eases that stay
between its keys (`validate` names the others): back, elastic, a spring
with bounce and a bezier with `y1` or `y2` outside 0 to 1 are refused there.

Colors move channel by channel between their `"#rrggbb"` values. A shape
whose gradient moves is drawn again on every frame, as one whose color
moves is; a fixed gradient is drawn once. An animated
`crop` moves in steps of two pixels of the asset, since its edges fall on
even pixels: for a slow, smooth push-in animate `scale` and `position`
instead. Keyframes on `speed` make a [speed ramp](#speed).

Edits keep animations in place on the timeline: trimming or splitting a
clip shifts its keyframes to match, and the times of a caption's `words`
with them. Keys may lie before a clip's start or after its end, so a split
inside an eased move keeps both keys in each half and each half shows
exactly the values it showed before, whatever the ease. `dukcut describe
project.json --clip ID` lists each animated setting's keys and eases.

A caption's timed `words` are not keyframes but change the picture over
time too: rendering, the cache and `diff` follow how far its words have
got frame by frame (see [Captions word by word](#captions-word-by-word)).

### Transitions

```json
{"id": "c1", "asset": "interview", "start": 0, "in": 5, "duration": 4},
{"id": "c2", "asset": "interview", "start": 4, "in": 15, "duration": 3,
 "transition": {"kind": "dissolve", "duration": 0.5}}
```

A clip's `transition` says how it takes over from the clip on the same
track that ends where it starts. The transition is centred on the cut: for
`duration / 2` before it the first clip plays on past its end, and for as
long after it the second has already begun, so the timeline keeps its
length. Both clips need that much spare source (`describe --clip` shows
it); `validate` says how much is missing and which `trim` makes room. Text,
shapes, images and freeze frames never run out.

| `kind` | Effect |
|---|---|
| `dissolve` | The pictures blend into each other |
| `dip` | The first fades to `color` (default `"#000000"`), then the second fades in from it |
| `wipe` | A straight edge moving in `direction` uncovers the second |
| `slide` | The second slides in over the first, moving in `direction` |
| `push` | The second pushes the first out |

`direction` is `left` (default: the new picture comes in from the right),
`right`, `up` or `down`.

Each clip is drawn as it would be on its own, crop, key, color, effects,
rotation, shadow, opacity and blend mode included, over what the tracks below show; the transition then
combines those two pictures. A blended clip therefore blends with the
tracks below, not with the other clip, except in a `slide`, where the
incoming clip is drawn over the outgoing one and blends with both. An
adjustment clip in a `dissolve`, `dip` or `wipe` changes what the tracks
below show as it would on its own; it cannot `slide` or `push`. Animations keep their own clock: before a
clip's start its time is negative, and a value holds before the first key
and after the last. A clip with a transition cannot also have a `fade_in`,
nor can the clip before it have a `fade_out`.

The sound crosses over in the same time: linearly between two parts of the
same file, so the level neither dips nor rises; at equal power between
different files; through silence for `dip`. A muted clip or one without
sound simply lets the other fade. On an `audio` track every kind is a
crossfade.

Edits keep a transition while a clip still ends where its clip starts:
`remove_clip`, `move_clip`, `trim` without `ripple` or `cut` that open a
gap before it drop it, and the edit's reply lists that change. The second
half of a `split` meets the first with a plain cut. An edit that leaves a
transition without enough spare source is refused like any other invalid
edit.

The old way, two overlapping clips on different tracks with the upper one
fading in, still works and allows uneven overlaps.

### Compositions

A composition is a block of clips with a timeline of its own: a lower
third, an intro, a few clips that should move together. It is defined once
under `compositions` and played by any number of clips with `composition`:

```json
"compositions": {
  "lower_third": {
    "params": {"name": "Name", "role": ""},
    "tracks": [
      {"id": "lt_band", "kind": "video", "clips": [
        {"id": "lt_box", "shape": {"size": [0.5, 0.16], "color": "#101418", "radius": 0.03},
         "start": 0, "duration": 4, "position": [-0.42, 0.7], "opacity": 0.85}]},
      {"id": "lt_words", "kind": "video", "clips": [
        {"id": "lt_name", "text": {"content": "${name}\n${role}", "size": 0.05, "align": "left"},
         "start": 0.3, "duration": 3.7, "position": [-0.42, 0.7], "fade_in": 0.2}]}
    ]
  }
},
"tracks": [
  {"id": "v1", "kind": "video", "clips": [{"id": "talk", "asset": "talk", "start": 0, "duration": 30}]},
  {"id": "titles", "kind": "video", "clips": [
    {"id": "ana", "composition": "lower_third", "params": {"name": "Ana Ruiz", "role": "Product lead"},
     "start": 2, "duration": 4, "fade_out": 0.3,
     "position": [{"t": 0, "v": [-1.2, 0], "ease": "out"}, {"t": 0.4, "v": [0, 0]}]},
    {"id": "luis", "composition": "lower_third", "params": {"name": "Luis Vega"}, "start": 14, "duration": 4}
  ]}
]
```

| Field | Meaning |
|---|---|
| `compositions.<id>.tracks` | Its tracks, bottom to top, written like the project's. Times start at `0`; it lasts until its last clip ends |
| `compositions.<id>.params` | Words that change from one use to the next, each with its default. `text.content` and `text.highlight` inside show one with `${name}` |
| `clip.composition` | Id of the composition the clip plays |
| `clip.params` | Values for its params; the rest keep their defaults |
| `clip.in` | Offset into the composition where playback begins, default `0` |

A composition is as large as the output and transparent wherever its clips
draw nothing. The clip that plays it treats all of it as one picture and one
sound: `scale`, `position`, `rotation`, `opacity`, `crop`, `radius`, `shadow`,
`grade`, `effects`, fades and its `transition` apply to the whole, and
`gain_db`, `mute` and `audio` to everything it plays. A group at half opacity is half
of the finished picture: clips inside that cover each other do not show
through. Clips inside with a `blend` mode and adjustment clips inside see
only the composition's own clips, never what is under it. On an `audio`
track the clip only contributes the composition's sound.

Rules: clip and track ids are unique across the project and all its
compositions, so edits reach a clip inside a composition by its id.
A composition can play other compositions, and pass a param on
(`"params": {"name": "${name}"}`), but not itself. A clip can play at most as much as the
composition holds (`in` + `duration`), and a transition needs the composition
to go on past the clip's edge like any source. `speed` does not apply to a
clip that plays a composition, and tracks inside one cannot `duck` (they can
have `audio`). `${`
followed by a name that is not a param is an error.

The `group` edit turns existing clips into a composition
(`{"op": "group", "clips": ["band", "name"], "composition": "title"}`) and
leaves one clip playing it in their place, on the topmost of their tracks.
It refuses adjustment clips and clips with a `blend` mode: inside the
composition they would see only its clips, and the picture would change.
Templates fill a whole project file before it exists; compositions are part
of the project, so both can be used together.

### Sound

The tracks' sound is added together, then shaped in three steps.

```json
"output": {"width": 1080, "height": 1920, "fps": 30, "loudness": -14, "limiter": {"ceiling_db": -1}},
"tracks": [
  {"id": "voice", "kind": "audio", "clips": [...]},
  {"id": "music", "kind": "audio", "duck": {"under": ["voice"], "amount_db": -12}, "clips": [...]}
]
```

**Ducking.** A track with `duck` is lowered by `amount_db` while the tracks
in `under` play louder than `threshold_db`. It follows their actual level, so
the music also comes back up in a long pause inside a voice clip.

| Field | Meaning |
|---|---|
| `duck.under` | Ids of the tracks whose sound lowers this one |
| `duck.amount_db` | How much lower, default `-12` |
| `duck.threshold_db` | RMS level in dBFS (over about 10 ms) above which they count as playing, default `-40` |
| `duck.attack` | Seconds to go down, default `0.1`. It starts this early, so it is fully down when they begin |
| `duck.hold` | Seconds it stays down after they fall below the threshold, default `0.25` |
| `duck.release` | Seconds to come back up after that, default `0.5` |

Triggers are heard before their own ducking, so two tracks may duck under
each other.

**Loudness.** `output.loudness` is a target in LUFS (ITU-R BS.1770, EBU
R128 gating), for example `-14` for online video or `-23` for broadcast. The
whole mix is measured first, ducking included, and one gain applied to all
of it, so quiet and loud parts keep their difference. It also turns the
limiter on, so the gain cannot clip; when the limiter has to work hard the
result can end slightly under the target.

**Limiter.** `output.limiter` keeps every sample at or below `ceiling_db`
(default `-1`), with both channels lowered alike. It looks 5 ms ahead so the
gain goes down smoothly before a peak, and recovers over `release` seconds
(default `0.1`). It is off by default, so a project without it sounds as it
did before; `"limiter": {}` turns it on with the defaults.

`dukcut check` reports the integrated loudness and peak of the mix as it will
be rendered, and reports `clipping` only where the output would still clip.
`dukcut analyze` reports the loudness of a media file, and its tempo and
beats (see [Beats](#beats)).

With ducking, the limiter, or any filter, EQ, gate or compressor in `audio`
(of a clip or a track, those inside compositions included), `render --range`
mixes the sound from the start of the timeline so that the range sounds
exactly as it does in a full render;
the loudness gain is always that of the whole timeline. Mixing sound is fast
next to encoding video, but a range near the end of a long timeline waits
for the mix to get there.

### Sound effects

Clips and tracks each take an `audio` object. A clip's processes its own
sound (for a clip that plays a composition, the composition's whole sound;
clips inside can have their own); a track's processes the sum of its clips.
Every part is off when omitted, so a project without `audio` sounds exactly
as it did before.

```json
{"id": "voice", "kind": "audio",
 "audio": {"compressor": {"threshold_db": -24, "ratio": 2}},
 "clips": [{"id": "talk", "asset": "interview", "start": 0, "duration": 30,
            "audio": {"channels": "left", "highpass": 80,
                      "eq": [{"kind": "peak", "freq": 3000, "gain_db": 2, "q": 1}],
                      "gate": {"threshold_db": -45}, "compressor": {},
                      "pan": -0.2}}]}
```

The order is fixed. For each clip: its source at its `speed` and `pitch` →
`channels` → `highpass` → `lowpass` → `eq` bands in order → `gate` →
`compressor` → `gain_db`, fades and the transition's crossfade → `pan`. Then,
on each track, the clips' sum → the track's `highpass` → `lowpass` → `eq` →
`gate` → `compressor` → ducking; then the tracks are added, brought to
`output.loudness` and limited. In a transition each clip goes through its
own chain before the two are crossfaded. A clip's chain starts from silence
where it is first heard; a track's at the start of the timeline (inside a
composition, where the clip that plays it starts).

| Field | Meaning |
|---|---|
| `audio.channels` | Clips only. `stereo` (default) as recorded; `left` or `right` plays that channel on both sides (a microphone recorded on one channel); `mono` the average of both; `swap` exchanges them |
| `audio.pan` | Clips only. Balance from `-1` (left only) to `1` (right only), default `0`. The side panned toward stays as it is; the other is lowered along a quarter sine, 3 dB down at ±0.5 and silent at ±1. A stereo source loses the far channel at ±1; use `channels` first to keep both. Can be animated |
| `audio.highpass` | Cuts below this frequency in Hz (rumble, handling noise): a 12 dB/octave Butterworth, −3 dB at the cutoff |
| `audio.lowpass` | Cuts above this frequency in Hz (hiss), likewise |
| `audio.eq` | A list of bands, each `{"kind", "freq", "gain_db", "q"}`: `kind` is `peak` (default), `low_shelf` or `high_shelf`; `gain_db` −24 to 24; `q` 0.05 to 20, default 0.707 |
| `audio.gate` | A noise gate, see below |
| `audio.compressor` | A compressor, see below |

Frequencies must be above 0 and below half of `output.sample_rate`; filters
are standard biquads (RBJ Audio EQ Cookbook) computed at that rate.

**Gate.** While the peak level stays below `threshold_db` (default `-50`)
for longer than `hold` seconds (default `0.1`), the sound is lowered by
`range_db` (default `-40`; `-100` is silence) over `release` seconds
(default `0.15`); it opens again over `attack` seconds (default `0.002`) as
soon as the level rises above. Both channels get the same gain. It is a
gate, not a denoiser: it quiets the noise in pauses between words, and
leaves the noise under the words as it was.

**Compressor.** Lowers the sound by how far its peak level is above
`threshold_db` (default `-20`): each dB above comes out as `1 / ratio` dB
(default `3`), with a soft knee `knee_db` wide (default `6`; `0` is hard).
It reacts over `attack` (default `0.01`) and recovers over `release`
(default `0.15`) seconds, then adds `makeup_db` (default `0`; `output.loudness`
usually does that job). Stereo-linked, so the image does not move. `{}` suits
speech.

`dukcut check` and `output.loudness` measure the processed mix.

## Transcripts

A transcript is what is said in one media file, word by word, in that
file's own time. dukcut keeps it in a JSON file of its own beside the
media, and an asset names it with `transcript`. Then `dukcut words` reads
what is said *on the timeline*, through every cut, `in`, speed, ramp and
composition, so an agent can find a quote, cut a topic or drop filler words
by their timeline times, and `dukcut subtitles` can caption the edited
video.

```bash
dukcut transcribe media/talk.mp4                        # speech recognition (needs the whisper feature)
dukcut transcribe media/talk.mp4 --import talk.srt      # or convert one made elsewhere
dukcut edit project.json '{"op":"set_asset","id":"talk","fields":{"transcript":"media/talk.mp4.transcript.json"}}'
dukcut words project.json                               # what is said, line by line, at timeline times
dukcut words project.json --find "pricing" --find "um"  # where, with the clip that says it
dukcut subtitles project.json                           # captions from the words on the timeline
```

`transcribe` writes `<media>.transcript.json` next to the media (`-o` for
another place):

```
$ dukcut transcribe jfk.wav --model ggml-tiny.en.bin
transcript  jfk.wav.transcript.json  2 segments, 22 words to 10.740s, language en
origin      whisper.cpp ggml-tiny.en.bin
     0.000  And so my fellow Americans ask not what your country can do for you
     7.960  ask what you can do for your country.
```

With `--import FILE` it converts instead of listening: whisper.cpp's JSON
(`whisper-cli -oj`, or `-ojf` for word times, whose sub-word tokens are
joined into words), OpenAI Whisper's JSON (the API's `verbose_json` with
word timestamps, or the `whisper` command's `--word_timestamps True
--output_format json`; faster-whisper and WhisperX write the same shape),
`.srt` and `.vtt`. Subtitles and segment-only JSON have no word times, so
their words are **estimated**: each gets a share of its cue as long as its
text, is marked `"estimated": true`, and the answer says how many. Cutting
on an estimated word is a guess; look at the result.

#### Speech recognition

A build with the `whisper` feature (see [Build](#build)) recognizes speech
itself with whisper.cpp. dukcut does not download models; get one from
[huggingface.co/ggerganov/whisper.cpp](https://huggingface.co/ggerganov/whisper.cpp):

```bash
curl -LO https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin   # English, 148 MB
dukcut transcribe talk.mp4 --model ggml-base.en.bin     # or set DUKCUT_WHISPER_MODEL
```

`ggml-tiny.en.bin` (75 MB) is faster and rougher; `ggml-base.bin`,
`ggml-small.bin` and up understand other languages too. Options:
`--language es` (detected by default; English for `.en` models),
`--threads N` (up to 8 by default), `--translate` (write English instead).
The sound is decoded to 16 kHz mono with dukcut's own reader, so any file
it can play works. Word times come from whisper's token alignment (DTW
for the official model files, recognized by name), then each word's edges
are pulled out of the silence around it; they are good to a few
hundredths of a second on clear speech, coarser with noise or music
underneath. Leave a little air when cutting.

#### The format

```json
{
  "version": 1,
  "language": "en",
  "origin": "whisper.cpp ggml-tiny.en.bin",
  "segments": [
    {"start": 0.0, "end": 7.96, "text": "And so my fellow Americans ask not",
     "words": [{"text": "And", "start": 0.33, "end": 0.76, "probability": 0.667},
               {"text": "so", "start": 0.76, "end": 1.06, "probability": 0.972}]}
  ]
}
```

| Field | Meaning |
|---|---|
| `version` | Always `1` |
| `language` | As the recognizer names it, usually a code such as `en`; optional |
| `origin` | What made it; optional |
| `segments` | Stretches of speech in order: `start`, `end` (seconds in the media file), `text` and `words` |
| `word.text` | The word with the punctuation that follows it (`Americans,`) |
| `word.start`, `word.end` | Seconds in the media file |
| `word.probability` | How sure the recognizer was, `0` to `1`, when it says |
| `word.estimated` | `true` when the times were guessed from the segment's |

`dukcut schema --transcript` prints its JSON Schema. A transcript an asset
names is read when the project is: a missing file is `transcript_unreadable`
and a malformed one `invalid_transcript`, each at
`/assets/<id>/transcript`. It never changes what is rendered, so it does not
affect the cache or stream copy.

#### Words on the timeline

```
$ dukcut words project.json
    0.500  c1  Hello everyone, um welcome to the show.
    4.100  c2  Today we talk about pricing.
    5.300  c2  Uh, pricing matters.
$ dukcut words project.json --find um --find pricing
    2.000-2.300  c1  um
    4.800-5.100  c2  pricing.
    5.500-5.700  c2  pricing
3 matches
```

Each line starts at its first word's timeline time and names the clip
saying it (`outer/inner` inside a composition); a line breaks at a pause,
at the end of a sentence and where the clip changes. A clip says the words
of its own source range, from `in` as far as its `speed` (or speed ramp)
takes it, between its first and last frame; a word cut by an edit belongs
to the clip that has its middle, with its times kept inside that clip, and
is marked `partial`. Frames a clip plays into a neighbour's transition add
nothing, so no word is listed twice. Muted clips, freeze frames
(`speed: 0`), clips of an asset without sound and clips playing a muted
composition are not heard, and the words of a clip played backwards
(negative `speed`) cannot be made out: their words are left out and listed
as `unheard`, with the reason `muted`, `frozen`, `no sound` or `reversed`. The picture and sound of one
recording on two tracks say each word once.

`--range START:END` and `--clip ID` narrow it; `--find PHRASE`
(repeatable) matches words in a row, ignoring case and punctuation, even
across a cut. `--json` gives every word with its timeline `start`/`end`,
`clip`, `track`, `asset`, `source_start`/`source_end`, `probability`,
`estimated` and `partial`, grouped `lines`, and `unheard` clips; with
`--find`, `matches` each with `start`, `end`, `clips`, `text`, its `words`,
and `previous_end`/`next_start`, the edges of the pauses around it.

#### Cutting by words

Timeline times from `words` go straight into edits. To remove many
stretches, such as every filler word, use one `cut_ranges`: every range is
given in times from before the edit, overlapping ranges are joined, and
the latest is cut first so the earlier ones stay where they were:

```bash
dukcut edit project.json '{"op":"cut_ranges","ranges":[[2.0,2.6],[5.3,5.5],[41.2,41.6]]}'
```

An array of `cut` operations does the same only when ordered from the
last range to the first; in any other order each cut moves the times of
those after it. Afterwards, `dukcut words` shows the new timeline;
`dukcut subtitles project.json` (no file) captions it from there, which an
`.srt` of the source no longer matches. Subtitles from a transcript break
at a pause of `--pause 0.8` seconds, after a sentence, and at
`--max-chars 42`; `--max-words 3` makes short captions.

`--words` gives each subtitle its words, with when each is said in
seconds from the clip's start, as [captions word by word](#captions-word-by-word),
styled by `--style`: `karaoke` (default; the word being said in yellow),
`pop` (words pop in one by one as they are said, the one being said a
little larger), `pill` (a box behind the word being said) or `plain`
(times only, to style by hand). `--active-color '#rrggbb'` sets the color
of the word being said. Short cues suit this: `--max-words 3`.

```bash
dukcut subtitles project.json --words --style pop --max-words 3 --no-background --size 0.07
```

```json
{"id": "subs_2", "start": 2.0, "duration": 1.1, "position": [0, 0.8],
 "text": {"size": 0.07, "words": [{"text": "welcome", "start": 0.0, "end": 0.5},
                                  {"text": "to", "start": 0.5, "end": 0.7},
                                  {"text": "the", "start": 0.7, "end": 0.8}],
          "karaoke": {"entrance": "pop", "active_scale": 1.1}}}
```

The words are the text, so `content` is left out. Words that overlap in the
transcript end where the next starts. Words with estimated times (imported
from `.srt` or segment-only JSON) still work; the answer notes how many there
are (`notes` in `--json`), since their highlighting is a guess. An `.srt` or
`.vtt` file given to `subtitles` has no word times, so `--words` needs a
transcript (`transcribe --import` estimates them) or the timeline.

## Beats

Cutting to the music means knowing where its beats are. `dukcut analyze`
finds the tempo, the beats, the bars when it can tell them apart, and the
onsets (every hit, note or clap) of a file's sound; `dukcut beats` places
them on the timeline where a clip plays the music; `mark_beats` turns them
into markers and `snap` moves cuts onto them.

```
$ dukcut analyze music.mp3
duration  238.864s
loudness  -10.8 LUFS
tempo     149.9 BPM, confidence 0.49
bars      4 beats a bar, first downbeat 1.230
beats     576 from 0.432 to 230.438
          0.432 0.838 1.230 1.634 2.036 2.433 2.831 3.233 3.639 4.038 4.431 4.835 5.235 5.734 6.134 6.535 ... 560 more
accents   1  0.431
onsets    1644  (--json lists them with their strength)
silence   231.980-238.863  6.883s
```

`--all` lists every beat and accent; `--no-beats` skips the analysis. With
`--json`, `rhythm` has `tempo` (BPM, `null` when there is no steady pulse),
`confidence` (0–1), `tempo_range` (`[slowest, fastest]` when the tempo
drifts by more than 4%, else `null`), `meter` (beats in a bar, or `null`),
`beats` (each `time`, `strength` 0–1, and with bars `bar`, counted from 1
at the first downbeat, 0 before it, and `position` in the bar from 1) and
`onsets` (each `time`, `strength`, and `accent`). All in seconds of the
file.

- **Beats** follow the music: a tempo that drifts (a live drummer, a
  ritardando of a few percent) is followed rather than forced onto a grid.
  The tempo reported is the median spacing of the beats.
- **Bars** are reported only when one beat in every 4 (or 3) is clearly
  and consistently the strongest; otherwise `meter` is `null` rather than
  a guess. Many tracks with an even groove give no bars.
- **Accents** are onsets where the sound gets much louder and stays so,
  at least 4 dB over the next second compared with the two before: a drop,
  a new section, the music coming in. They are the places for the big
  cuts. The strongest onsets of a groove (the kick and snare) are
  `strength` near 1 instead.
- **No steady pulse** (silence, speech, ambient music, rubato) gives no
  tempo and no beats, with a confidence under 0.1; onsets are still listed.

### Beats on the timeline

```
$ dukcut beats project.json --clip song
song  music.mp3  tempo 149.9 BPM, confidence 0.49, 4 beats a bar
bar 19      0.031    0.436    0.830    1.247
bar 20      1.630    2.033    2.431    2.830
bar 21      3.230    3.631    4.030    4.428
bar 22      4.831    5.231    5.631    6.030
bar 23      6.430    6.830    7.228    7.629
bar 24      8.031    8.430    8.830    9.231
bar 25      9.632
25 beats, 75 onsets (--what onsets)
```

Here the clip plays the song from 30 s (`"in": 30`): its first beat on
the timeline, at 0.031, is the downbeat of bar 19 of the file. When there are bars, each
line is one bar; a bar the clip enters partway shows `-` for the beats it
does not play. An `accents` line lists the accents the clip plays.

Times are seconds of the timeline the clip is on (a composition's own,
for a clip inside one), through the clip's `start`, `in`, `speed` (or
speed ramp) and direction: a clip at speed 2 has twice as many beats a
second (`timeline_tempo` in `--json`), one played backwards has them in
reverse, and only the beats the clip plays are listed. `--what bars`,
`accents` or `onsets` lists those instead, `--every 4` every 4th (counted
in the file: beats 1, 5, 9 …), `--range START:END` (seconds or markers)
narrows it. With `--json`: `tempo`, `timeline_tempo`, `confidence`,
`tempo_range`, `meter`, `cached`, `beats` and `onsets`, each with `time`
(timeline), `source` (file), `number` (in the file: the beat's, or the
bar's for bars), `strength`, and `bar`/`position` or `accent`.

The analysis of each media file is kept in `.dukcut/beats/` next to the
project, under a name made of the file's full path, size and modification
time: the first `beats`, `mark_beats` or `snap` on a file analyzes it
(about 2 s for a 4-minute song), later ones read the answer
(`(kept from before)`, `"cached": true`). Changing the file analyzes it
again; deleting the folder is safe. `analyze` itself always analyzes.

### Markers on the beats

```bash
dukcut edit project.json '{"op": "mark_beats", "clip": "song"}'
# + markers bar_19..bar_25 (7 markers) on clip song 0.031-9.632
dukcut edit project.json '{"op": "move_clip", "clip": "c4", "start": "@bar_21"}'
```

`mark_beats` puts markers on the music clip itself, so they stay on the
music's beats when the clip is moved or trimmed. By default it marks the
bars (`bar_N`, numbered as in the file) when they were told apart, and
otherwise every 4th beat (`beat_N`). `"what"` takes `beats`, `bars`,
`accents` or `onsets`; `"every": 2` every 2nd; `"range"` (a `[start, end]`
pair or `"@id"`, as in `cut_ranges`) limits it to a stretch; `"prefix"`
renames them (`"prefix": "song_bar"` makes `song_bar_3`), which a second
music clip needs since ids are unique. Running it again replaces the
clip's markers with that prefix, so it refreshes them after an edit. A
3-minute song has about 90 bars and 360 beats: mark bars, or every 4th
beat, or a range. `describe` lists a series of such markers as one line
(`bar_19..bar_25  7 markers 0.031-9.632 on clip song`) and edits report
them as one change; `dukcut markers` still lists each one.

### Cutting on the beat

```bash
dukcut edit project.json '{"op": "snap", "track": "v1", "of": "song"}' --dry-run
# ~ b duration 1.7 -> 1.6, in 8.0 -> 7.933333, start 2.1 -> 2.033333
# note  cut a|b at 2.100 -> 2.033 (-0.067s), the beat at 2.033
# note  cut c|d at 5.800: stays, moving it -0.167s to the beat at 5.631: clip d has only 0.000s of source before its start
# note  snap: 2 cuts moved, 1 stayed
```

`snap` moves each cut on `track` (where one clip ends and the next
begins) to the output frame nearest the closest beat of clip `of`, if one
is within `within` seconds (default `0.25`). `"clips": ["c2", "c3"]`
instead moves only the cuts at either edge of those clips; `"to"` takes
`bars`, `accents` or `onsets`, and `"every"` as above. Each move is a
rolling edit: the clip before the cut gets longer or shorter at its tail,
the clip after it at its head, and nothing else on the timeline moves.
With `speed`, the source each clip gains or loses follows its speed (or
ramp); a clip played backwards grows at the top of its stretch at its head
and moves its `in` at its tail. A cut stays where it is when the move would
need source a clip does not have, leave a clip shorter than a frame, or
stop a transition from fitting (it needs source on both sides of the cut);
the answer's notes say why, cut by cut. Text, shapes and adjustment clips
have no source and can always grow. Times come from the beats where the
music clip plays them, so `of` must be on the same timeline as the cuts.

`snap` is the quick way; the same by hand is `dukcut beats` for the
times, then `trim` on both clips of a cut (`{"op":"trim","clip":"a","tail":-0.067}`
and `{"op":"trim","clip":"b","head":-0.067}` with `move_clip` for b's
start), or `move_clip` to `@bar_N` markers for clips laid out one by one.

### Accuracy

The analysis is made for music with a clear pulse: drums, a bass line,
anything with regular attacks. On 10 Creative Commons tracks with
published tempos (rock, electronic, dub, a waltz, metal; 77 to 150 BPM),
9 came within 0.5 BPM of the published tempo with confidence 0.32 to 0.58,
and 91–100% of their beats fell within 50 ms of an onset; the ambient
one, without a beat, was off (80 for 60 BPM) at confidence 0.31. Bars
were told apart in 2 of the 10 (one of them the waltz, as 3/4). Click
tracks are found within 20 ms of every beat. Things to know:

- Confidence under about 0.3 means the pulse is weak: listen, or check a
  few beats with `dukcut frame`/`sheet` at their times, before cutting on
  them. Speech, ambient and rubato music give low confidence or no beats.
- Tempo is looked for between 40 and 240 BPM with a preference around
  120, so a very fast or very slow piece may be reported at double or
  half its tempo (174 BPM drum and bass as 87); the beats are then every
  other one, or twice as many, but still on the music.
- Beats may land on the off-beat ("and") of syncopated music. Bars are
  4/4 or 3/4 only, and assume no beat is missing: music with a break
  inside it can number bars wrongly after the break.
- Beat times are within about 10 ms on clean attacks; a cut is placed on
  the nearest frame (33 ms at 30 fps).

**How it works.** The sound, mixed to mono at 22.05 kHz, gives a spectral
flux envelope (how much a quarter-octave spectrum grows, every 5.8 ms).
Its peaks are the onsets. Its autocorrelation over 8 s windows, scored
with a 120 BPM prior and against octave errors, gives the tempo and how it
changes. Dynamic programming (Ellis 2007) then finds the chain of onsets
spaced closest to that tempo. It runs in one thread with fixed sizes, so
the same file gives the same beats on every run, using bounded memory
(about 8 bytes per 5.8 ms of sound); a 4-minute song takes about 2 s,
a third of it decoding.

## Generating projects

Two ways to make projects from data instead of writing each one out.

### Templates

A template is a project file whose strings may hold `{{placeholders}}`:

```json
{
  "$vars": {
    "name": {"description": "Shown in the lower third"},
    "role": {"default": "Guest"},
    "hold": {"default": 3}
  },
  "version": 1,
  "output": {"width": 1280, "height": 720, "fps": 30},
  "assets": {"a": {"path": "a.mp4"}},
  "tracks": [
    {"id": "v", "kind": "video", "clips": [
      {"id": "main", "asset": "a", "start": 0, "duration": "{{hold}}"}]},
    {"id": "words", "kind": "video", "clips": [
      {"id": "name", "text": {"content": "{{name}}\n{{role}}"}, "start": 0.5, "duration": 2}]}
  ]
}
```

```sh
dukcut template card.json --list                             # the variables it takes
dukcut template card.json --set name=Ana -o ana.json         # one project
dukcut template card.json --vars people.json -o '{{index}}-{{name}}.json'   # one per row
```

- A string that is only a placeholder takes the value as it is, so
  `"{{hold}}"` becomes the number `3`. Inside longer text the value is
  written out. `{{person.name}}` and `{{rows.0}}` reach into objects and lists.
- `$vars` is optional. With it, a variable that is not declared is an error,
  and one without a `default` must be given.
- `--vars` takes a JSON object, or a list of objects to make one project from
  each; `--set` values apply to all of them. `--output` may use the variables,
  plus `{{index}}` counting from 1.
- Every project is validated before any is written: all or nothing. Asset
  paths are relative to where each project is saved.

Templates only substitute. For anything that needs arithmetic or a loop (a
clip per row, each starting where the last one ended), use the SDK.

### TypeScript SDK

[`sdk/typescript`](sdk/typescript) has the types of the project format and
of the answers, a builder, and a wrapper that runs `dukcut --json` and
returns its answers.
It has no dependencies and runs under Bun or Node.

```ts
import { Dukcut, project } from "dukcut";

const build = project({ width: 1280, height: 720, fps: 30 });
build.asset("a", "a.mp4");
const video = build.track("v");
const words = build.track("words");
for (const [index, line] of ["First", "Second", "Third"].entries()) {
  video.media("a", { in: index * 5, duration: 2 });        // follows the previous clip
  words.text(line, { start: index * 2 + 0.2, duration: 1.6, position: [0, 0.7], fade_in: 0.2 });
}

// A block made once and played wherever it is needed.
const third = build.composition("lower_third", { name: "Name" });
third.track("lt_band").shape({ size: [0.5, 0.16], color: "#101418" }, { duration: 4, position: [-0.42, 0.7] });
third.track("lt_words").text("${name}", { duration: 4, position: [-0.42, 0.7], size: 0.05 });
build.track("titles").composition("lower_third", { start: 1, duration: 4, params: { name: "Ana Ruiz" }, fade_out: 0.3 });
// A look over everything below it.
build.track("look").adjustment({ start: 0, duration: 6, grade: { saturation: 0.8 }, effects: { vignette: 0.2 } });
// Markers and notes: names for moments, intent for later.
build.note("draft for review").marker("hook_end", 1.8, { note: "hook ends" });
video.note("camera A").mark("smile", 11);                  // on the last clip added, in its source seconds

const dukcut = new Dukcut();                                // $DUKCUT_BIN, or dukcut on the PATH
const path = await build.save("project.json");
await dukcut.validate(path);                                // throws DukcutError with .issues
await dukcut.edit(path, { op: "trim", clip: "c1", tail: 0.5, ripple: true });
await dukcut.render(path, "out.mp4");
await dukcut.render(path, "hook.mp4", { range: [0, "@hook_end"] });   // seconds or markers
const marks = await dukcut.markers(path);                   // where each marker is now
await dukcut.sheet(path, "marks.png", { markers: true });   // one frame per marker

// Transcripts: what is said on the timeline, cutting by it, subtitles.
await dukcut.transcribe("media/talk.mp4", { import: "talk.srt" });
const fillers = await dukcut.find(path, ["um", "uh"]);     // timeline times and clips
await dukcut.edit(path, { op: "cut_ranges", ranges: fillers.map((m) => [m.start, m.next_start ?? m.end] as [number, number]) });
await dukcut.subtitles(path);                               // from the words on the timeline

// Beats of a music clip "song": at timeline times, as markers, and cuts moved onto them.
const beats = await dukcut.beats(path, "song", { what: "bars" });
await dukcut.edit(path, [{ op: "mark_beats", clip: "song" }, { op: "snap", track: "v", of: "song" }]);
```

`cd sdk/typescript && bun install && bun test` runs its tests against
`target/release/dukcut`.

## Stream copy

When rendering to `.mp4`, `.mov` or `.m4v`, stretches of the timeline that
would show a source's frames unchanged are copied instead of re-encoded. A
stretch qualifies when a single clip fills the canvas at full opacity, with
no crop, rounding, turn, shadow, color correction, effect, chroma key, blend
mode other than `normal`, change of speed (including playing backwards) or transition in progress, and
with `"frames": "blend"` only where each output frame asks for a source frame's own time (within 1.4 µs; one
that falls between two frames would be mixed), and
nothing drawn over it nor an adjustment clip above it, and its source is 8-bit 4:2:0 H.264 in an MP4/MOV file
with the same size and constant frame rate as the output, in the output's
color: BT.709, limited range, SDR (see [Source color](#source-color)).
Untagged HD video counts as that, since it is decoded as BT.709 anyway, so
copied and re-encoded stretches look the same; untagged SD video is BT.601
and full-range video is full range, so neither is copied.

Cuts stay frame-accurate: only whole groups of pictures are copied, and the
frames between a cut and the nearest keyframe are re-encoded, as are fades and transitions. Audio is always
mixed and encoded. Copied video keeps the source's quality, so `--crf` and
`--preset` only affect the re-encoded parts. `render` reports how many frames
were copied; `--reencode` turns copying off.

## Source color

Everything is composited, and every output tagged, as BT.709, limited
range, 8-bit SDR. Each source is converted into that from what its frames
say it is, so the same color looks the same whether it comes from a PNG,
an SD or HD file, a phone's full-range video or a 10-bit one. `dukcut
probe` shows how a file's video will be read:

```
color     smpte170m limited, bt709 primaries, bt709 transfer, 8-bit (assumed: matrix, range, primaries, transfer)
```

What a file does not say is assumed the way players do:

- RGB, palette and gray pictures (PNG, most images) are full-range R'G'B'.
- `yuvj` pixel formats are full range; other untagged Y'CbCr is limited.
- Untagged Y'CbCr is BT.601 up to 576 lines high (SD) and BT.709 above.
- An untagged transfer is SDR; untagged primaries are BT.709, or BT.2020
  for HDR.

Pictures already in the working space are used as they are, at no cost.
RGB goes through swscale with BT.709 coefficients; other 8-bit Y'CbCr gets
its matrix and range changed in one table-driven pass; higher bit depths
are reduced by swscale first.

HDR video, PQ (SMPTE ST 2084) or HLG (ARIB STD-B67), usually from phones,
is tone mapped to SDR. Each pixel goes to linear display light (PQ as
absolute light, HLG through the BT.2100 OOTF for a 1000 cd/m² display), to
BT.709 primaries, then through Hable's curve applied to its brightest
component, normalized to the source's peak: its MaxCLL, else its mastering
display's peak, else 1000 cd/m² (always 1000 for HLG). SDR white is 100
cd/m². This is FFmpeg's
`zscale=t=linear:npl=100,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709`
and gives the same code values within 1 on PQ. On HLG FFmpeg's zimg applies
the OOTF to each component separately rather than to luminance, so
saturated HLG colors differ from it; dukcut's HLG matches its PQ for the
same light. BT.2020 SDR is converted to BT.709 primaries the same way,
without tone mapping.

Limits: colors outside BT.709 are clipped per component, not mapped into
the gamut; HDR highlights above the source's peak clip to white; an HDR
source loses any transparency; tone mapping is several times slower than
decoding (on six cores, about as fast as FFmpeg's filters above); other
primaries (BT.601's) and SDR transfer curves are not converted, as players
do not convert them either; and there is no HDR or wide-gamut output.

## Fast re-renders

Rendering to `.mp4`, `.mov` or `.m4v` works in pieces of at most two seconds,
each starting at a keyframe. Pieces are encoded in parallel, one per core, and
kept in `.dukcut/cache` next to the project.

A piece is identified by what it shows (sources, settings, encoder options),
not by where it sits on the timeline. After an edit, the next render encodes
only the pieces whose content changed; an edit that just shifts later clips
leaves their pieces valid. A caption with timed words is identified by how
far its words have got on each frame of the piece, not by their times:
moving one word encodes again only the piece it is said in, and the pieces
after its last word are the same wherever the words fall. `render` reports
where the frames came from:

```
rendered  out.mp4  10.000s, 300 frames (30 encoded, 270 from cache) in 2.78s
```

The cache is trimmed to 2 GB after each render, least recently used first.
`--no-cache` renders without reading or keeping it, and `--workers N` limits
how many pieces are encoded at once.

## Compositor benchmark

```bash
cargo run --release -p dukcut-render --example bench
```

## License

The source code is under the MIT license: see [LICENSE](LICENSE).

The released binaries link FFmpeg and x264 statically, which are GPL, so they
are distributed under the GPL. The archive's `licenses` folder holds dukcut's
own license, FFmpeg's and x264's, and says which sources they were built from.
