# A 30-second native 3D project

[Open the JSON](../examples/showcase/project.json) or
[edit the TypeScript generator](../sdk/typescript/examples/showcase.ts).
The Spanish spot “¿Hasta dónde llega una idea?” follows a typed question
from orbit into the ocean, follows a fish and a car, then reveals the
dukcut wordmark. Six chapter markers locate the cuts. Every picture comes
from the project, including the two transitions across the water and the
whip pan onto the road.

## Reproduce it

Start in the repository root with Bun and a dukcut build containing scene
animation. Use an empty output directory. The generator writes project.json,
stress.json, score.wav and fish.glb, replacing files with those names.
It uses only Bun and local modules. A typical development run is

```sh
bun sdk/typescript/examples/showcase.ts target/showcase
cd target/showcase
dukcut validate project.json
dukcut frame project.json --at 18.5 -o fish.png
dukcut render project.json --preview -o preview.mp4
dukcut render project.json --workers 2 --crf 16 -o film.mp4
dukcut render project.json --variant vertical -o vertical.mp4
dukcut render project.json --variant square -o square.mp4
```

Use the path of your compiled or unpacked binary in place of `dukcut`.
The JSON in the repository needs its two generated files beside it.
[score.ts](../sdk/typescript/examples/score.ts) synthesizes the original
120 bpm soundtrack as 48 kHz PCM. [swimmer.ts](../sdk/typescript/examples/swimmer.ts)
builds a skinned GLB with two actions. Keep these two resources with the
JSON when moving the project. Once generated, it renders offline without
Bun. No input video, network, GPU or display is required.

The landscape master is 960 × 540 at 24 fps. The square and vertical
variants crop the picture with a moving focus and draw the interface and
titles at their own aspect ratios. Text uses the system font fallback.
Install a Latin font with Spanish punctuation and accents, such as DejaVu
Sans on Linux. For matching typography across systems, supply the same
licensed font file and set the text clips' font explicitly.

## Check a build

From the repository root run

```sh
python3 scripts/check-showcase.py target/debug/dukcut
python3 scripts/showcase-stress.py target/debug/dukcut target/showcase/stress.json
```

The first check regenerates everything in a temporary directory, compares
the JSON with the checked-in project, opens both variants, previews the
orbit-to-water transition and cancels a render while preserving an existing
destination. It checks an unavailable H.264 encoder when present, exports
all 720 frames, probes chapters and AAC, and requires all frames to come
from cache on the second export. The Release workflow runs this check on
the packaged Linux x86-64, Apple silicon and Windows x86-64 binaries.

The second check requires Linux procfs. The two-minute project repeats
the spot four times with a continuous moving indicator to keep the pieces
distinct. It renders 2,880 frames at quarter resolution with caching
disabled. It reports the highest sampled resident memory in each group
of 720 frames as workers report progress. Groups measure completed work
and can include frames from adjacent shots. Sampling can miss short peaks.

The renderer runs on CPU. Software H.264 and AAC are included in the
distribution. Hardware encoders need compatible hardware and drivers,
run in a single pass and bypass piece caching. See [rendering](rendering.md)
for encoder selection and [scenes](scenes.md) for the GLB subset, shader
budget, particle limits and lighting model. The project uses one skinned
primitive, a maximum of 1,450 live particles and a 512 × 512 shadow map.
