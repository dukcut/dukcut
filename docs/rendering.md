# Rendering

Rendering turns a project into a file. The output's extension picks the
format. For H.264 in MP4 or MOV, dukcut renders in cached, parallel pieces
and copies untouched footage from its source, so rendering again after an
edit is fast.

```bash
dukcut render project.json -o out.mp4                            # the whole video
dukcut render videos/main/project.json -o renders/               # into a directory (renders/main.mp4)
dukcut render project.json -o part.mp4 --range 2.5:10            # a stretch
dukcut render project.json -o hook.mp4 --range @start:@hook_end  # between two markers
dukcut render project.json -o out.mov --codec prores             # for an editor
dukcut render project.json -o mix.wav                            # the sound alone
dukcut render project.json -o clip.gif --width 400 --fps 12
dukcut render project.json -o out.mp4 --reencode                 # never copy source video
dukcut render project.json -o draft.mp4 --encoder auto           # the GPU's encoder, if any
dukcut render project.json --preview                             # half size, fast: project.preview.mp4
dukcut watch project.json                                        # a preview again after every change
```

`-o` takes either a file path or a directory path (an existing directory, a
path ending in `/`, or a path with no file extension). Missing directories
are created automatically. Given a directory, `render` (and `watch`) writes
`<name>[.<variant>][.preview].<ext>` inside it — using the video's folder
name when the project file is `project.json` (so `videos/main/project.json`
writes `renders/main.mp4`, and `videos/episode-2/project.json` writes
`renders/episode-2.mp4`) — with `.mov` for `--codec prores`, `.webm` for
`vp9`, `.gif` for `gif`, and `.mp4` otherwise. Without `-o`, it writes
`<project>.mp4` beside the project file.

## Output formats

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
`standard` or `hq` (default), all 4:2:2 10-bit, or `4444` (4:4:4 10-bit).
A project with a transparent background is written as ProRes 4444 with
its alpha (see [Transparent output](#transparent-output)). Pictures are tagged BT.709,
limited range, and sources are converted to that (see
[Source color](#source-color)).

A GIF uses one 255-color palette chosen from pictures across the whole
animation, with ordered dithering. `--width` (default 480, or the project's
width if smaller) and `--fps` (default 15) keep it small; each GIF picture
shows the frame on screen at its time.

An audio file holds exactly the mix a video render would: clip and track
`audio` processing, ducking, loudness and limiter included, and `--range` works the same. Nothing is drawn or
decoded for pictures.

Sound is written in two channels, or in one with `output.channels: "mono"`,
in every format above (see [Mono output](sound.md#mono-output)).

HEVC, VP9, AV1, MP3, Opus and Vorbis use external codec libraries
(libx265, libvpx, SVT-AV1 or libaom, LAME, libopus, libvorbis). The
released binaries statically link them all — H.264, HEVC, VP9, AV1
(SVT-AV1), ProRes, GIF, AAC, MP3, Opus, Vorbis, FLAC and PCM — so every
format in the table above works out of the box. A build from source
against the system's FFmpeg has whichever of them that FFmpeg was built
with; asking for a missing codec fails before rendering, naming what the
build can write.

H.264 in `.mp4`/`.mov`/`.m4v`, HEVC in `.mp4`/`.mov` and AV1 (from SVT-AV1)
in `.mp4` are encoded in parallel pieces and cached in `.dukcut/cache` (see
[Fast re-renders](#fast-re-renders)); the codec, its encoder and every
encoder setting are part of a piece's cache key, so a piece of one codec is
never used for another. Only H.264 is also [stream-copied](#stream-copy) from
sources. Everything else is encoded in one pass: `.mkv` and `.webm` outputs,
ProRes, VP9, AV1 from libaom (used when SVT-AV1 is missing), a
[transparent](#transparent-output) render, and any video a
[hardware encoder](#hardware-encoders) writes.

## Fast re-renders

Rendering H.264, HEVC or AV1 to `.mp4`, `.mov` or `.m4v` (as
[Output formats](#output-formats) lists) works in pieces of at most two
seconds, each starting at a keyframe. Pieces are encoded in parallel
and kept in `.dukcut/cache` next to the project. Each piece's encoder
runs on a fixed number of threads, so the same project makes the same bytes
on any machine with the same FFmpeg build.

The pieces are joined by copying their packets into one stream, which works
because every piece encoded with the same settings starts with a keyframe
(x264 and x265 with closed GOPs, SVT-AV1 with a key frame) and has the same
header: H.264 and HEVC parameter sets, AV1 sequence header. The render
compares each piece's header with the output's byte for byte and stops with
an error rather than join one that differs.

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

The sound is mixed and encoded once, alongside the pictures, into a file of
its own in `.dukcut/cache`, and copied into the output from there. It is
identified by everything that is heard: the media files played (their size
and modification time), every clip's timing, speed, gain, fades and `audio`
settings, the tracks' `audio` and `duck`, the loudness target, the limiter,
the sample rate, `output.channels`, the range rendered and the audio bitrate. Ids, notes,
markers, chapters, metadata, captions, text, shapes and how clips look are not heard, so an edit
of those copies the sound kept from the render before (a 2-minute video
re-renders in under 2 s instead of 15 s); anything heard encodes it again. A
kept sound that cannot be read, or is not as long as the render, is encoded
again.

The cache is trimmed to 2 GB after each render, least recently used first.
`--no-cache` renders without reading or keeping it, and `--workers N` limits
how many pieces are encoded at once.

### Reuse a 3D background after editing a title

In a piece-based render, each native scene also gets a lossless cache
entry per sampled time and canvas size. The key includes the scene,
loaded resource digests and shutter exposure. Entries store the YUV
planes and alpha before clip placement, effects, transitions and overlay
tracks. Keep the title and the scene on separate tracks. Editing the title
will then redraw only the composite over the cached scene. Objects within
one scene still share depth, lighting and shadows, so changing one object
invalidates that scene. Identical GLB references with matching overrides
share decoded geometry and textures within the project load.

`dukcut render project.json --json` reports `scene_cache_hits` for scene
layers restored inside changed pieces. A fully cached piece skips this
step, so `cached_frames` can be high while `scene_cache_hits` is zero.
The renderer checks the uncompressed size and checksum before using a
layer. Missing or damaged entries are redrawn. New layer writes per run
are limited to half the cache budget and share the existing eviction policy.
`--no-cache` bypasses both levels. Direct, single-pass encoding bypasses
this scene cache as well.

The CPU rasterizer skips off-screen unit primitives when shadows are disabled.
It groups visible triangles into 16-row bands, retaining a fallback for heavy
overlap. Scene renders default to at most half the logical cores, rounded
up, since each scene also parallelizes across bands. The worker estimate
uses half of available Linux memory (a 2 GiB availability estimate elsewhere),
128 MiB overhead per worker and 128 bytes per canvas pixel. It is a scheduling
estimate, not a memory limit. Use `--workers 1` for large scenes on small machines.

## Previews

Use `--progressive` to review a long job while it is rendering. The CLI
writes separate drafts at 360, 540 and 720 pixels on the short side,
skipping sizes at or above the final canvas. The usual even-size rounding
applies. At 1080p, the command below produces `film.draft-360.mp4`,
`film.draft-540.mp4`, `film.draft-720.mp4` and finally `film.mp4`.

```sh
dukcut render project.json --progressive -o film.mp4
```

Each draft is a separate render and costs extra time. Completed drafts
and cached pieces survive cancellation. Run the same command again to
reuse them. Drafts reduce tessellation on solid spheres and preserve
wireframes. The final pass uses full geometry. For a single preview use
`--preview` or `--scale` instead. In TypeScript pass `{ progressive: true }`
to `render`. The JSON render summary describes the final pass.

From the repository root, run
`python3 scripts/check-scene-cache.py target/release/dukcut target/scene-check`
with a fresh output directory to compare a title edit with an uncached
render byte for byte.


`--scale S` renders the same video at `S` of its size, `0 < S ≤ 1`, to look
at while working on it; `--preview` is `--scale 0.5`. Without `-o` it goes
to `<project>.preview.mp4` (`<project>.<variant>.preview.mp4` with
`--variant`), so it never writes over the real render.

```bash
dukcut render project.json --preview                  # 960x540 of a 1080p project
dukcut render project.json --scale 0.25 --range 20:30 # 480x270, ten seconds
```

Every length in a project is a fraction of the canvas, so the smaller canvas
draws the same picture: the same layout, timing and sound, text broken into
the same lines. The size keeps the project's aspect exactly whenever an even
size within 5% of the one asked for has it (1920x1080 has one every 32x18
pixels), and is the nearest even size otherwise. Sources are read at the
same fraction of their own size, their pixels averaged, so a source keeps
as many pixels per canvas pixel as at full size. Letters are drawn at the
size they are shown, so their edges differ slightly from the full render
shrunk; so do effects measured in whole pixels (`pixelate` blocks, the
rounding of shadow offsets and grain).

A preview is made for speed: x264's `ultrafast` preset unless `--preset`
names another, and nothing is copied from sources, whose pictures are full
size. Its pieces are cached like any others, apart from those of the full
render (the size is part of what identifies them), so a preview and the
real render each re-render only what changed, and neither evicts the
other's pieces but by the size limit. The sound is the same, and is shared:
whichever of the two renders second encodes no sound. `--for` sets the
encoder settings as for the real render; its size limits are those of the
real render, which `check --for` checks.

On a 30 s 1080p project of two H.264 sources with a dissolve and a title
over them (a debug build, four workers, on a shared machine):

| | first render | after an edit to the last 11 s |
|---|---|---|
| full size | 27.8 s | 14.2 s |
| `--scale 0.5` | 5.0 s | 4.7 s |
| `--scale 0.25` | 4.4 s | 3.5 s |

`frame --width` and the cells of `sheet` read their sources the same way,
at the size they are drawn.

## Watching

`watch` renders a preview, and renders it again each time the project file
or a file it uses (media, fonts, LUTs, transcripts, images) changes. It
takes the flags of `render`; `--scale` is `0.5` unless given, and
`--scale 1` watches the full render.

```bash
dukcut watch project.json                       # project.preview.mp4, until Ctrl-C
dukcut watch project.json --changed             # and each changed stretch on its own
dukcut watch project.json -o out.mp4 --scale 1  # the full render
```

The files are looked at ten times a second (size, modification time, and
what a small file holds), and a render starts once they have held still
for 0.1 s, so an editor's or `dukcut edit`'s write is rendered once, whole.
Only the pieces that changed are encoded. Each render prints a line,
saying which stretch looks or sounds different from the render before:

```
watching  project.json (3 files) -> project.preview.mp4 at scale 0.5; Ctrl-C stops
rendered  project.preview.mp4  960x540, 30.000s, 900 frames in 5.01s
rendered  project.preview.mp4  960x540, 30.000s, 900 frames (555 from cache) in 2.10s, changed 18.500s to 30.000s
```

With `--changed`, that stretch, with a second on each side, is also
rendered first to `<output>.changed.mp4`, so an edit can be looked at in
seconds rather than minutes; the whole preview follows, mostly from the
pieces just made.

A project that does not load (a mistake, a file half written) is reported
as `validate` reports it, the last video stays, and the watch goes on: the
next change is rendered. Each video, the changed stretch's too, is written
as `render` writes one, under a hidden name renamed when complete (see
[Progress and stopping](#progress-and-stopping)), so stopping a watch at any
moment never leaves a half-written video or a hidden file. Ctrl-C or SIGTERM
stops it at once when it waits, or at the next frame when it renders, the
pieces it finished kept; it exits with 130 or 143, as `render` does.

With `--json`, each event is one JSON object on a line of its own, written
as it happens:

```json
{"event":"watching","project":"project.json","output":"project.preview.mp4","scale":0.5,"files":3}
{"event":"rendered","output":"project.preview.mp4","width":960,"height":540,"frames":900,"encoded_frames":345,"cached_frames":555,"duration":30.0,"changed":[18.5,30.0],"changed_output":null,"elapsed":2.1}
{"event":"invalid","issues":[{"code":"invalid_json","path":"","message":"EOF while parsing a value at line 2 column 0"}]}
{"event":"failed","error":"cannot read clip.mp4"}
```

With `--json --progress`, each render's progress comes between them, as
`render --progress` reports it, and every line has `t`, the seconds since
the watch started ([Progress](commands.md#progress) says how the two
streams fit):

```json
{"command":"watch","event":"started","t":0.0}
{"event":"watching","project":"project.json","output":"project.preview.mp4","scale":0.5,"files":3,"t":0.001}
{"event":"stage","stage":"preparing","t":0.11}
{"event":"plan","frames":900,"encode_frames":345,"cached_frames":555,…,"t":0.15}
{"event":"progress","stage":"pieces","done":700.0,"total":900.0,"fraction":0.7777,…,"t":1.4}
{"event":"progress","stage":"assembling","done":900.0,"total":900.0,"fraction":1.0,…,"t":2.2}
{"event":"rendered","output":"project.preview.mp4",…,"elapsed":2.1,"t":2.2}
{"event":"cancelled","ok":false,"exit":143,"signal":"SIGTERM","stage":"watching","done":null,"t":95.3}
```

An agent that cannot keep a program in the foreground starts it in the
background with its output to a file (stderr apart, so every line of the
file is JSON), reads the lines added after each edit, and stops it at the
end; `--progress` tells it how far a long re-render is. The video to
deliver is then rendered in full, with `--progress` to see it go:

```bash
dukcut watch project.json --json --progress > watch.jsonl 2> watch.log &
# … edit, then read the lines of watch.jsonl after the last `rendered` …
kill %1                                      # exits 143, nothing half-written
dukcut --json --progress render project.json -o final.mp4
```

It reads nothing from its input, which may be closed, and ends when what
reads its output goes away.

## Progress and stopping

A render shows how far it is on a terminal. `--json --progress` reports it
as JSON lines on stdout instead, the answer last
([Progress](commands.md#progress) has every event, and how `watch` reports
each of its renders). A preview counts its own frames and pieces, those
of the smaller video:

```bash
dukcut --json --progress render project.json -o out.mp4
{"command":"render","event":"started","t":0.0}
{"event":"plan","frames":3600,"encode_frames":600,"cached_frames":3000,"copied_frames":0,"pieces":10,"cached_pieces":50,"workers":6,"one_pass":false,"sound":"cached","t":0.04}
{"event":"progress","stage":"pieces","done":3180.0,"total":3600.0,"unit":"frames","fraction":0.8833,"rate":160.2,"eta":2.6,"t":1.31}
…
{"event":"done","ok":true,"output":"out.mp4","frames":3600,"encoded_frames":600,"cached_frames":3000,…,"t":4.2}
```

Every render writes its file under a hidden name beside the output
(`.out.<pid>.partial.mp4`) and renames it when it is complete, so a render
that fails or is stopped never leaves part of a file under the output's
name, and an earlier file there stays until the new one replaces it. This
holds for previews and for every video `watch` writes, which render the
same way. Ctrl-C or SIGTERM stops a render at the next frame: the pieces it
finished stay in the cache and the next render starts from them. The exit
statuses are in [Machine-readable output](commands.md#machine-readable-output).

## Metadata

The project's `metadata` is written into the file as its tags, the way
players, file browsers and upload pages show them:

```json
"metadata": {"title": "Spring launch", "artist": "Studio North", "comment": "Cut 3", "date": "2026", "copyright": "© 2026 Studio North"}
```

| Field | Tag |
|---|---|
| `title` | `title` |
| `artist` | `artist` |
| `comment` | `comment`, which most players show as the description |
| `date` | `date`, written as given (`"2026"`, `"2026-11-29"`) |
| `copyright` | `copyright` |

Every field is optional, and only what is set is written: dukcut adds no
date, path or name of its own, so renders stay the same bytes from one run
to the next. The only tags a file has besides these are those FFmpeg always
writes (`encoder`, and an MP4's brands). A project without `metadata` and
without [chapters](markers-and-notes.md#chapters) renders exactly the file
it did before they existed. Like chapters, the tags are written into any
container FFmpeg keeps them in (not a GIF), when the file is put together,
so changing them re-encodes no piece and no sound. `dukcut probe` lists a
file's tags and chapters; set them with `{"op": "set_project", "fields":
{"metadata": {"title": "Spring launch"}}}` (`null` removes them).

## Stream copy

When rendering H.264 to `.mp4`, `.mov` or `.m4v`, stretches of the timeline that
would show a source's frames unchanged are copied instead of re-encoded. HEVC
and AV1 outputs encode every frame (in pieces): another encoder's parameter
sets could not share a stream with theirs. A
stretch qualifies when a single clip fills the canvas at full opacity, with
no crop, rounding, turn, shadow, color correction, effect, chroma key, blend
mode other than `normal`, change of speed (including playing backwards) or transition in progress, and
with `"frames": "blend"` only where each output frame asks for a source frame's own time (within 1.4 µs; one
that falls between two frames would be mixed), and
nothing drawn over it nor an adjustment clip above it, and its source is 8-bit 4:2:0 H.264 in an MP4/MOV file
with the same size and frame rate as the output, in the output's
color: BT.709, limited range, SDR (see [Source color](#source-color)),
and not stored on its side (see [Source orientation](#source-orientation)).
Every copied frame must fall on an output frame by its own timestamp, so of
a source with a variable frame rate only the groups of pictures that do are
copied (see [Variable frame rate](#variable-frame-rate)). A clip with
`loop` is never copied (see [Looping](speed.md#looping)).
Untagged HD video counts as that, since it is decoded as BT.709 anyway, so
copied and re-encoded stretches look the same; untagged SD video is BT.601
and full-range video is full range, so neither is copied.

Cuts stay frame-accurate: only whole groups of pictures are copied, and the
frames between a cut and the nearest keyframe are re-encoded, as are fades and transitions. Audio is always
mixed and encoded. Copied video keeps the source's quality, so `--crf` and
`--preset` only affect the re-encoded parts. `render` reports how many frames
were copied; `--reencode` turns copying off.

## Hardware encoders

`--encoder` encodes the video with the machine's hardware encoder instead
of the software one. It is off unless asked for: every render uses the
software encoders, whose output is the same on every machine.

```bash
dukcut render project.json -o draft.mp4 --encoder auto      # hardware if there is any, else software
dukcut render project.json -o out.mp4 --encoder nvenc       # NVIDIA, or an error
dukcut encoders                                             # what this machine has
```

| `--encoder` | Encoders | Needs |
|---|---|---|
| `software` (default) | libx264, libx265, prores_ks, libvpx-vp9, libsvtav1 or libaom-av1 | nothing |
| `auto` | the first of the three below that works here, else software | |
| `videotoolbox` | h264_videotoolbox, hevc_videotoolbox, prores_videotoolbox | a Mac; Apple silicon for H.264 and HEVC |
| `nvenc` | h264_nvenc, hevc_nvenc, av1_nvenc | an NVIDIA GPU and its driver |
| `qsv` | h264_qsv, hevc_qsv, av1_qsv | an Intel GPU with Quick Sync and its oneVPL runtime |

An encoder built into FFmpeg does not mean its hardware is there, so before
a render dukcut encodes one frame at the output's size with it, and
remembers the answer for the rest of the run. `auto` takes the first family
that works for the codec, or falls back to software and says why, on
stderr and in `--json`'s `encoder_note`; the answer's `encoder` names the
encoder that wrote the video. A family named outright that does not work
here is an error naming what the machine has instead (exit status 1); one
that has no encoder for the codec at all, such as `--encoder qsv` with
`--codec prores`, or any family for a file of sound alone, is an invalid
argument (exit status 2). GIF and VP9 have no hardware encoder; `auto`
writes them in software.

`--crf` and `--preset` keep their meaning, mapped onto each family's own
controls: `--crf` (scaled to 0–51 for AV1) is NVENC's `cq` in VBR mode, Quick
Sync's `global_quality` (ICQ) and, for VideoToolbox, a `-q:v` of
100 − 1.5 × CRF (CRF 23 is 66). `--preset` picks NVENC's `p1`…`p7` and Quick
Sync's own preset names; VideoToolbox has none. ProRes keeps its `--profile`.
FFmpeg's VideoToolbox encoders take a constant quality only on Apple
silicon, so on an Intel Mac H.264 and HEVC do not open (`auto` falls back
to software) and only ProRes is encoded in hardware.
Pictures go to the encoder as NV12.

What it costs:

- **Larger files.** At the same quality setting a hardware encoder makes a
  bigger file than x264 or x265, often by half or more. Use it for drafts
  and long exports on your own machine; keep software for the final upload
  when size matters.
- **Not reproducible.** The bytes depend on the GPU, its driver and the
  operating system, so two machines make different files.
- **One pass, no cache, no copy.** A hardware encoder's parameter sets
  cannot be given an id of their own, so its pictures could not share a
  stream with copied source packets or with pieces encoded elsewhere. The
  whole output is encoded in one pass, by one encoder session (consumer
  NVIDIA cards allow only a few at once), with nothing read from or kept in
  `.dukcut/cache`, and nothing stream-copied. A software render afterwards
  finds its pieces in the cache as before.

The released binaries have VideoToolbox (macOS) and NVENC (Linux and Windows); NVENC
loads NVIDIA's driver when the binary runs, so it needs driver 530 or
later and nothing else installed. They have no Quick Sync, which needs
Intel's libvpl linked in; a build against a system FFmpeg that has it can
use `qsv`. VAAPI (Linux's AMD and Intel GPUs) is not supported: its
encoders need pictures uploaded to a device dukcut does not open.

## Benchmarking

`bench` measures how fast a project renders on this machine, and where the
time goes. It renders the project as `render` does, but without the cache
and to a file it throws away, so every piece is encoded:

```bash
dukcut bench project.json                 # this project
dukcut bench project.json --range 10:20   # a stretch of it
dukcut bench                              # the standard project
dukcut bench --codec prores               # with another codec
```

```
bench  standard project (footage made in 8.13s)
  1920x1080 @ 30 fps, 10.000s, 300 frames, h264 veryfast
  rendered in 10.56s: 28.4 frames/s, 0.95x realtime (6 workers on 6 cores)
  stage      ms/frame  share
  prepare        0.00     0%
  decode        18.44    14%
  compose       32.83    25%
  encode        73.96    57%
  audio          3.05     2%
  assemble       1.58     1%
  clip           ms/frame  frames  share
  graded (main)     52.49     165    56%
  push_in (main)    39.68     165    43%
  box (overlay)      0.70     240     1%
```

| Stage | Time spent |
|---|---|
| `prepare` | Working out what to copy from the sources and what to encode |
| `decode` | Opening, seeking and decoding sources, and converting them to the working space (see [Source color](#source-color)) |
| `compose` | Drawing the frames: placing the clips, color correction, effects, text, transitions |
| `encode` | Encoding the pictures |
| `audio` | Mixing, measuring and encoding the sound |
| `assemble` | Putting the file together from the pieces and the stretches copied from sources |

Pieces are encoded side by side, one worker per core, and each stage's
time is added up over the workers: it says how much work a frame takes,
not how long you wait for it. With 6 workers, the render takes at least
a sixth of the stages' sum, more where the workers wait on each other or
on the steps that run alone (`prepare`, `assemble`). Formats encoded in one pass (see
[Output formats](#output-formats)) have no workers, as `in one pass`
says: their drawing uses every core, and they have no `prepare` or
`assemble`.

The clips are those that took longest to draw, decoding their sources
included: the time per frame they were drawn on, how many frames that
was, and their part of all decoding and drawing. During a transition both
clips are drawn, and its time is shared between them. The `background`
row is filling the canvas under the clips, on the frames where none
covers it first; no clip's time includes it. A gradient background that
moves is drawn again on every frame, so its row can be the largest.
`--json` lists every clip, and the background apart as `background`
(`frames`, `seconds`, `share`; null when no frame showed it).

Without a project, `bench` renders a standard one, the same work on every
machine, so its numbers compare machines and versions of dukcut: 10
seconds of 1080p at 30 fps, two clips of generated footage, the first
color corrected and vignetted, the second slowly pushed in, dissolving
into each other under a rounded box with transparency, and a tone brought
to -14 LUFS. Its footage and sound are made first, in a few seconds that
are not part of the render.

`--codec`, `--preset`, `--crf`, `--reencode`, `--workers` and `--encoder` are those of
`render`; `--encoder auto` shows what the machine's hardware encoder gains. The file is an `.mp4`, or a `.mov` for `prores`, a `.webm` for
`vp9` and a `.gif` for `gif`. Without the cache, every frame that is not
copied is encoded: after a small edit, `render` encodes only what changed
(see [Fast re-renders](#fast-re-renders)).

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

## Transparent output

A project with `"background": "transparent"` renders overlays (lower
thirds, animated titles, logos) to put over other video in another editor
or in another dukcut project. Where no clip covers the canvas the output is
clear, and text, shapes and pictures keep their soft edges and opacity.
Only some formats hold transparency:

| Output | What it writes |
|---|---|
| `.mov`, `.mkv` | ProRes 4444 with alpha, picked for the transparency (no `--codec` needed) |
| `.webm` | VP9 with alpha |
| `dukcut frame -o still.png` | A PNG with alpha |

```
dukcut render overlay.json -o overlay.mov
```

Rendering it into anything else (H.264 or HEVC in `.mp4`, a GIF) fails
before any work, naming the formats that can hold it; `--profile` other
than `4444` fails the same way. Colours are written straight (not
premultiplied by alpha), as ProRes 4444 and VP9 expect, and the colour
of a clear pixel is black. Such a project is encoded in one pass, never
in cached pieces. Contact sheets, `dukcut options` and `dukcut check` draw it over
black.

Audio-only outputs (`.wav`, `.m4a`, ...) work as for any project.

## Sources with transparency

Video and images with an alpha channel show the tracks beneath them where
they are clear: ProRes 4444, PNG and QuickTime Animation (`qtrle`) in
`.mov`, GIF, and VP8 or VP9 with alpha in `.webm`. Their colour is taken as
straight alpha, which is what these formats store; a file written
premultiplied (some exports from motion graphics tools) shows dark edges.
Masks, blend modes, opacity, color correction and effects, chroma key,
transitions and compositions treat that transparency as they treat an
image's. Where the picture is scaled, its edges mix only its own colours
with what is beneath, whatever colour the clear pixels hold in the file.

`dukcut probe` says so:

```
alpha     transparent where the picture is clear: the tracks beneath show through
```

With `--json`, `alpha` is `true`. VP8 and VP9 keep their transparency in
a side stream that only libvpx's decoders read (included in the released
binaries). In a custom build against an FFmpeg without libvpx, such a
file is drawn opaque, black where it should be clear: `probe` says so,
`alpha_undecodable` is `true`, and `dukcut check` reports each clip of
it as `undecodable_alpha`, with the command that converts the file to
ProRes 4444, which keeps it:

```
ffmpeg -c:v libvpx-vp9 -i in.webm -c:v prores_ks -profile:v 4444 -pix_fmt yuva444p10le out.mov
```

A source with transparency is never stream copied, and pieces cached by
a version of dukcut that drew such sources differently are not reused.
HEVC with alpha (from Apple devices) is drawn opaque.

## Source orientation

Phones store portrait video as landscape pictures with a display matrix
(older files: a `rotate` tag) that tells players to turn them. dukcut
turns them the same way when it reads them, so a source is always upright:
its `width` and `height` in `dukcut probe` are those of the picture shown
(1080x1920 for a portrait phone clip stored as 1920x1080), and frames,
contact sheets, `analyze` and renders all see it upright. `probe` says
how the file is stored:

```
rotation  turned 90° clockwise to be shown upright, as the file asks
```

With `--json`, `rotation` is the turn in degrees clockwise (0, 90, 180 or
270) and `mirrored` whether the picture is also flipped left to right
first, as a matrix can ask. A matrix that asks for anything else (a tilt
of 45°, say) is not applied: the picture is drawn as stored,
`rotation_ignored` is `true`, and `dukcut check` reports each clip of it
as `ignored_rotation`.

A turned source is never stream copied (its packets would lose the
matrix), so its stretches are re-encoded. Pieces cached by a version of
dukcut that drew such a source as stored are not reused.

## Variable frame rate

Screen recorders and phones often write frames at irregular times: many
while something moves, few or none while nothing does, or fewer when the
phone is busy. Their frame rate is only an average. dukcut shows each
source frame from its own timestamp until the next one starts: at any
moment of the source, the picture is the last frame that started at or
before it. Picture and sound stay in sync over the whole recording, and
playing it backwards, slowed down or with `"frames": "blend"` goes by the
same times. To fit the output's constant rate, frames are shown more than
once where they are sparse and skipped where they are dense, which can look
uneven in motion.

`dukcut probe` says so:

```
rate      variable: frames at irregular times, 29.871 fps on average; each is shown from its own time (dukcut check reports it)
```

With `--json`, `variable_frame_rate` is `true` and `fps` is the average.
The rule looks at the times between frames: every frame's in MP4 and MOV
(their index lists them, so it costs nothing), the first 300 in other
containers. A gap is irregular when it is off the median gap by more than a
tenth of it and by more than one tick of the file's time base, so 29.97 fps
rounded to milliseconds is not variable. Leaving out the gaps after the
first frame and before the last (they often differ), the stream is
variable when at least 2 gaps, and 1% of them, are irregular; a single
dropped frame does not make it variable.

Animated GIF, PNG and WebP give each frame its own delay by design, and
are shown the same way, frame by frame by their times, without being
called variable.

`dukcut check` reports each clip that plays such a source as
`variable_frame_rate` (info), except a freeze frame, which shows only one
frame. When exact frame cadence matters, make a constant-rate copy at the
output's rate and use it instead:

```
ffmpeg -i in.mp4 -fps_mode cfr -r 30 out.mp4
```

Stream copy only takes groups of pictures whose every frame falls on an
output frame by its timestamp, so the regular stretches of such a source
may be copied and the irregular ones are re-encoded.

<!-- nav -->

---

[← Beats](beats.md) · [Contents](README.md) · [Variants and presets →](variants.md)
