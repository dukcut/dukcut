# dukcut documentation

dukcut renders video from a JSON project file, and gives you (or a coding
agent) the commands to edit it, look at it and check it without rendering
it. If you are new, start with [Getting started](getting-started.md).

Field queries use [jq](https://jqlang.org/). Without it, search the output of `dukcut schema` for the named definition.

## Start here

| Page | What you'll find |
|---|---|
| [Getting started](getting-started.md) | Your first video in five minutes: write, render, look, edit, check |
| [Native 3D showcase](showcase.md) | Build and verify a 30-second spot with six chapters and three aspect ratios |
| [Installation](installation.md) | Install, update, supported systems, the agent skill |
| [Working with an agent](working-with-an-agent.md) | `dukcut init`: a directory for one video or many, where the agent keeps how you want them edited |

## The project file

| Page | What you'll find |
|---|---|
| [Project format](project-format.md) | Clip sources and JSON Schema |
| [Text and captions](text-and-captions.md) | Titles, styled words, captions that follow the voice word by word |
| [Images and shapes](images-and-shapes.md) | Still images and SVG, animated GIF/PNG/WebP, image sequences, shapes, arrows, icons, gradients, sound visualizers (bars, waveform, level) |
| [Color and effects](color-and-effects.md) | Color correction, curves, LUTs, lens distortion, RGB split, glow, sharpen, vignette, and blurs (out of focus, directional, zoom, spin) |
| [Compositing](compositing.md) | Masks, shadows, chroma key, blend modes, adjustment clips, hiding part of the picture |
| [3D scenes](scenes.md) | Camera, meshes, GLB, textures, wireframes and depth |
| [Animation](animation.md) | Keyframes, eases, camera shake and motion blur |
| [Transitions](transitions.md) | Dissolves, dips, wipes, slides and pushes; zooms, whip pans and spins |
| [Speed](speed.md) | Slow motion, fast motion, freeze frames, reverse, speed ramps, loops, motion blur of footage |
| [Compositions](compositions.md) | Reusable blocks of clips, such as a lower third |
| [Sound](sound.md) | Ducking, loudness, limiter, filters, EQ, gate, compressor, denoise, delay, reverb, fades and crossfades, multichannel sources and audio streams, mono output, syncing recordings by their sound |

## Working on a project

| Page | What you'll find |
|---|---|
| [Editing a project](editing.md) | Edit operations, undo, reading the timeline, looking at frames |
| [Checking](checking.md) | What `dukcut check` finds, and how to fix or accept it |
| [Markers and notes](markers-and-notes.md) | Names for moments that survive edits, and notes on intent |
| [Media files](media-files.md) | Assets downloaded from an address with `dukcut fetch`, and files that moved found again with `dukcut relink` |

## Speech and music

| Page | What you'll find |
|---|---|
| [Transcripts](transcripts.md) | Speech recognition, finding words on the timeline, cutting by words, who speaks, subtitles and translating them |
| [Beats](beats.md) | Tempo, beats and bars, beat markers, snapping cuts to the beat |

## Output and automation

| Page | What you'll find |
|---|---|
| [Rendering](rendering.md) | Output formats and codecs, fast re-renders, previews and watching, stream copy, benchmarking, source color |
| [Variants and presets](variants.md) | The same project at another aspect (vertical, square), reframed automatically to follow its subject, and encoder settings and limits for YouTube, Shorts, TikTok, Reels and X |
| [Generating projects](templates-and-sdk.md) | Making projects from data: templates and the TypeScript SDK |
| [Commands](commands.md) | CLI help, `--json` answers and exit codes |

## Contributing

| Page | What you'll find |
|---|---|
| [Building from source](building.md) | Build, run the checks, make a release |
