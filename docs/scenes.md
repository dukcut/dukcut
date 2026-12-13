# 3D scenes

Put objects that must occlude each other in the same video clip. A scene
renders as one transparent picture. The clip's mask, placement, effects
and track order apply to that picture. Separate scenes have separate
depth buffers. See the [globe example](../sdk/typescript/examples/globe.ts).

```json
{
  "id": "world", "start": 0, "duration": 4,
  "scene": {
    "camera": {"depth": [{"t": 0, "v": -0.3}, {"t": 4, "v": 0.2}]},
    "objects": [
      {"kind": "sphere", "size": [0.6, 0.6, 0.6], "color": "#124578",
       "wire": 0.6, "tilt": [{"t": 0, "v": [10, 0]}, {"t": 4, "v": [10, 90]}]},
      {"kind": "box", "size": [0.2, 0.2, 0.2], "position": [0.25, 0.05],
       "depth": -0.15, "tilt": [20, 30], "color": "#ffa744"}
    ]
  }
}
```

Use [camera settings](animation.md#perspective-planes) in `scene.camera`.
The camera starts at [0, 0, -1] looking along +Z. One world unit is one
canvas height at depth zero and the default field of view. All object
coordinates use X right, Y down and Z away. The origin is the frame center.
There are 1 to 128 entries in `scene.objects`.

| Object field | Meaning |
|---|---|
| `kind` | `sphere`, `box`, `plane`, `mesh`, `glb`, `water` or `particles` |
| `size` | Positive XYZ multipliers, default [1, 1, 1]. Unit sphere diameter 1, unit cube side 1, unit plane in XY |
| `position`, `depth` | Animated [x, y] and z, default zero |
| `rotation`, `tilt` | Animated degrees about the local origin, applied as clockwise roll, then pitch and yaw |
| `color`, `opacity` | Animated tint (white) and coverage multiplier (1), from 0 to 1 |
| `wire`, `wire_color` | Animated edge strength (0 to 1) and color (white). Evaluated on the surface without a second depth layer |
| `double_sided` | Draw back faces too, default false |
| `texture` | Project-relative PNG, up to 16 megapixels. Overrides the GLB base texture |
| `mesh` | Required only for `mesh`. XYZ `vertices`, index triples in `triangles`, optional XYZ `normals` and UV pairs in `uv` per vertex |
| `glb` | Required only for `glb`. Project-relative binary glTF file |

Triangles use zero-based indices, counterclockwise on screen when front-facing.
Mesh limits are 300,000 vertices and 100,000 triangles. Textured meshes need UVs,
with [0, 0] at top left and [1, 1] at bottom right. Omitted normals use face
normals. Keep glass surfaces separated in depth. Coincident surfaces may tie.
Four samples per pixel are depth tested after near clipping. Transparent samples
are composited far to near over the nearest opaque surface.

## GLB subset

One object can contain multiple meshes, instances and triangle primitives.
Dukcut traverses the default scene, falling back to the first scene, then
all nodes when no scene exists. Node-free static files use every mesh.
Each object supports up to 512 primitive instances, 300,000 vertices
and 100,000 triangles after instancing. The importer flips Y and Z to
convert glTF axes. Use one embedded buffer and nonsparse accessors.

Each primitive can supply a base color factor, a base color PNG, metallic
and roughness factors, a packed metallic-roughness PNG (linear green for
roughness and blue for metal), and double-sided rendering. Embedded PNGs
share a 16 megapixel budget, use TEXCOORD_0 and clamp at the edges. The
object color tints the result. Its optional `texture` replaces the base
image, and `material` replaces the imported surface settings including
the packed map. Primitives without a material stay unlit unless given a
dukcut material. Earlier versions ignored glTF material factors, so check
the look of older projects that include them. Texture alpha uses dukcut
blending. For glTF alpha cutoffs, normal maps, emissive maps or custom
shaders, use the [Cycles workflow](#cycles-shots).
Files are resolved relative to the project and their contents participate
in nested render cache keys.

Use up to 512 nodes in a forest and one skin with at most 256 joints.
Supply JOINTS_0 and WEIGHTS_0 with four influences per vertex. Weights
are normalized and missing inverse bind matrices default to identity.
Use translation, rotation and scale tracks with LINEAR or STEP sampling,
up to 64 animations and a million keys in total. Rotations interpolate
along the shortest quaternion arc. Bake cubic curves before exporting.
Morph targets, external resources and required extensions are unsupported.

### Lens, travel and focus

Both `scene.camera` and `plane.camera` accept these controls. A 24 mm lens
on the default 24 mm high sensor gives the original framing. Animated
`focal_mm` (1–2000) overrides `fov`. Set `sensor_height_mm` (1–200) for
another sensor. Vertical field of view is twice the arctangent of sensor
height divided by twice the focal length.

Choose one of two camera moves. Position, depth and tilt are added to
the move, so leave them at zero to keep an orbit centered.

- `path.segments` takes 1–256 connected cubic Béziers. Each has four
  XYZ offsets in canvas heights, starting point, two handles and end.
  The final point must equal the next starting point. Animated `progress`
  goes from 0 to 1, dividing that interval equally among the segments.
  Easing overshoot clamps at the ends. Use `motion.travel` in TypeScript
  to distribute time by distance.
- `orbit` takes a fixed world `target` and animated positive `radius`,
  `azimuth` and `elevation` in degrees. Elevation ranges from −90 to 90.
  At zero angles the eye is on the negative Z side of the target.
  Use `scene.follow` with a path or a free camera. An orbit already
  aims at its target.

This scene orbits the first sphere while pulling focus to the second.

```json
{
  "camera": {
    "focal_mm": 50,
    "orbit": {
      "target": [0, 0, 0], "radius": 1.2, "elevation": -8,
      "azimuth": [{"t": 0, "v": -12, "ease": "in_out"}, {"t": 4, "v": 12}]
    }
  },
  "focus": {
    "distance": [{"t": 1, "v": 1.2, "ease": "in_out"}, {"t": 3, "v": 2}],
    "f_stop": 1.4, "samples": 8
  },
  "objects": [
    {"kind": "sphere", "size": [0.2, 0.2, 0.2], "color": "#82eac8"},
    {"kind": "sphere", "position": [0.4, 0], "depth": 0.8, "size": [0.3, 0.3, 0.3]}
  ]
}
```

- For autofocus replace `distance` with `"target": 0`. The renderer uses
  the object's world origin after parenting. Focus distance is measured
  along the optical axis and bounded below by the near plane. One world
  unit represents a metre for aperture calculations.
- Lower animated `f_stop` (0.5–128) to widen the aperture. This changes
  defocus independently of exposure. Each lens sample draws a shifted
  view with the same plane in focus. The cost scales with `samples` (2–32,
  default 8) and, by default, multiplies by four with scene motion blur. Omit `focus`
  for a single pinhole view. Projected UI layers remain sharp.
- For a damped pan use `"follow":{"target":0,"limit":48,"lag":0.2}`.
  Lag is an exponential time constant in seconds (0–10, default 0).
  The renderer samples the last four time constants of the world path
  for each frame, so seeking and parallel rendering use the same history.

The [Atlas example](../sdk/typescript/examples/atlas.ts) generates a
30-second product film and soundtrack. From the repository root, run

```sh
bun sdk/typescript/examples/atlas.ts target/phase6
target/release/dukcut validate target/phase6/project.json
target/release/dukcut render target/phase6/project.json --workers 2 --crf 16 -o target/phase6/atlas.mp4
```

### Actions, parents and camera tracking

Set `action` on a GLB object to play an animation. Omitting the field
shows the rest pose. This example loops seconds 0.2 through 0.8 backwards
and crossfades from animation zero to animation one over two seconds.

```json
{
  "kind": "glb", "glb": "fish.glb",
  "action": {
    "index": 0, "start": 0.2, "end": 0.8, "speed": -1, "repeat": true,
    "blend_with": 1, "blend": [{"t": 0, "v": 0}, {"t": 2, "v": 1}]
  }
}
```

Indices start at zero. The default interval is the full animation,
speed defaults to 1 (maximum magnitude 1,000), and playback holds the
last pose unless repeated. Negative speeds start at the end. Both actions
use the same elapsed clock and settings, with their own duration if end
is omitted. Blend local poses before applying parents and skinning.
The blend weight defaults to zero. Scene time_offset preserves playback
across cuts.

- Set an object's `parent` to an earlier object index. Position, depth
  and angles become local to its origin and rotation. Size affects the
  parent's geometry only. Use an invisible object as a pivot.
- Combine animated XY position and Z depth for a 3D path. Add
  `"follow":{"target":0,"limit":48}` to the scene to aim the camera at
  object zero's origin. The limit clamps each tracking angle to ±48°
  before adding camera tilt. Choose 0–89°. Targets behind the near
  plane use that plane's depth to avoid a 180° turn. The limit controls
  angle, not angular velocity. Ease the path to control speed.
- Enable clip or output `motion_blur` to average, by default, four evenly spaced
  samples of the entire scene in linear light across the shutter.
  Each sample uses matching camera, material and object times.
  Set `footage: false` to disable this internal sampling.

The [swimmer](../sdk/typescript/examples/swimmer.ts) builds an original
skinned fish and two actions. The [drive](../sdk/typescript/examples/drive.ts)
uses nested wheels and a camera tracking a car on a circular road.
From the repository root with a debug build, run

```sh
mkdir -p target/swimmer target/drive
(cd target/swimmer && bun ../../sdk/typescript/examples/swimmer.ts)
bun sdk/typescript/examples/drive.ts > target/drive/project.json
for scene in swimmer drive; do
  target/debug/dukcut render "target/$scene/project.json" -o "target/$scene/$scene.mp4"
done
```

## Cycles shots

Use the optional [baker](../scripts/bake-cycles.py) with a local Blender
file with an active camera. Cycles renders the scene including its animation,
volumes, materials and lights. It writes numbered RGBA PNGs and a standalone
dukcut project to a new directory. Rendered shots can be composited with
native layers as [image sequences](images-and-shapes.md#image-sequences).
They have their own depth buffers. Changing the Blender scene requires a
new bake. Playback and final encoding need only dukcut and the PNGs.

Run this example from the repository root in a fresh output directory.
The [city generator](../scripts/cycles-city.py) builds a waterfront,
an animated camera and an equirectangular HDR environment. The
[cinema example](../sdk/typescript/examples/cinema.ts) inserts the two-second
pass between the reef and the road in the [showcase](showcase.md).

```sh
uv venv --python 3.11 target/blender
uv pip install --python target/blender/bin/python bpy==4.5.3 'numpy<2'
target/blender/bin/python scripts/cycles-city.py target/cinema
target/blender/bin/python scripts/bake-cycles.py target/cinema/city.blend target/cinema/harbour \
  --hdri target/cinema/sunset.hdr --samples 3 --view AgX --exr
bun sdk/typescript/examples/cinema.ts target/cinema
target/release/dukcut validate target/cinema/project.json
target/release/dukcut render target/cinema/project.json -o target/cinema/film.mp4
```

- For an existing scene, skip the generator and pass your own `.blend`.
  By default the shot uses its frame range, frame rate and view settings.
  `--first` and `--last` are inclusive. Sequences start at 0001 regardless
  of the source frame. Audio belongs on a separate dukcut track.
- CPU is the default. Select `--device OPTIX`, `CUDA`, `HIP`, `METAL` or
  `ONEAPI` for a compatible Cycles installation and GPU. An unavailable
  device fails the bake. This choice affects only Cycles. The native scene
  rasterizer still runs on CPU.
- `--hdri` replaces the world with a latitude-longitude environment.
  `--strength` scales that light. Omit both to preserve an authored world
  including any world volume. `--transparent` hides the sky from camera
  rays while keeping its lighting.
- `--view` selects AgX, Filmic or Standard. `--exposure` sets stops.
  PNGs carry the display transform. `--exr` also saves half-float linear
  OpenEXR frames for grading outside dukcut. The project uses the PNGs for
  SDR delivery. Use more samples for a final shot to reduce reflection noise.

### Multilayer passes

Add `--passes` after the standalone `--` to export full-float
`passes_%04d.exr` alongside the PNGs. The active view layer includes
Combined, Depth, Normal, Vector, IndexOB, AO and Emit. Disable Blender's
render motion blur for vector export. Unassigned objects receive unused
pass indices during the bake. Existing indices are retained, so objects
can share an ID. `passes.json` records the layer and object names.
Both `--exr` and `--passes` can be enabled and are checked on resume.
Use [linear EXR finishing](color-and-effects.md#linear-exr-finishing)
to relight, refocus or grade the resulting sequence.

### Regional rendering and recovery

With the Python environment above, the CLI can launch the bundled baker.
Put the baker options after the standalone `--`. For example, to check the
middle of a shot on CPU with Open Image Denoise, use

```sh
dukcut cycles target/cinema/city.blend target/detail --python target/blender/bin/python -- \
  --first 1 --last 12 --hdri target/cinema/sunset.hdr --samples 4 \
  --tiles 128 --region 0.2 0.2 0.8 0.8 --denoise --resume
```

- `--tiles` sets Cycles' tile size in pixels. `--region` takes normalized
  left, bottom, right and top coordinates from the lower left. The canvas
  keeps its dimensions. Use a separate output for a full-frame bake.
- `--denoise` requests Open Image Denoise in the installed Cycles build.
  Omit it to preserve the scene's denoising setting.
- Incomplete work stays in a sibling directory ending in `.partial`.
  Rerun with `--resume` and the same settings. The baker checks the Blender
  version, options, scene, HDRI and linked files reported by Blender.
  Each numbered PNG and optional EXR must match its SHA-256 checkpoint.
  Missing or damaged outputs are regenerated. Changed inputs require a
  new output directory. Bake dynamic simulations first so frames can be
  evaluated independently. Use only one writer per output directory.
- On success the directory is renamed to its final name. Existing completed
  directories are never replaced. `dukcut --json cycles ...` reports
  `frames`, `reused`, devices, view transform and project path.

## Backend check

The shipped CPU path works without a display or graphics runtime. An
optional [OpenGL probe](../scripts/scene-probe.py) compares two intersecting
triangles against the same project, with a tolerance of one mean level
per channel at 640 × 360. Run it from the repository root with
`uv run --with moderngl --with pillow scripts/scene-probe.py target/debug/dukcut`.
It requires an OpenGL 3.3 driver with four-sample rendering and uses EGL
on Linux. It is a development comparison of rasterization and readback,
not a full compositor. The CPU timing includes composition and color
conversion. The driver and system determine the sample positions.

On a headless Linux x86-64 worker with Mesa llvmpipe (LLVM 20.1.2), the
probe measured 0.12 mean levels of error, 17.2 ms per GL frame including
readback, and 71.5 ms per compositor frame in a development build. Both
paths ran on CPU. Process high-water marks were about 130 MiB including
driver startup and inherited memory. These figures cannot predict hardware
speedups. Production uses Rust on CPU to keep the same renderer in all
three packages without an adapter, display server or GL dependency.
Physical GPU, macOS and Windows measurements remain open.

## Materials and lighting

Set `material: {}` on an object to light it. Objects without a material
keep their original tint and texture. Lighting is evaluated in linear RGB
with interpolated normals, diffuse and GGX specular contributions. The
renderer keeps values above white through bloom and converts to SDR once
when making the transparent scene layer. Wire edges keep their own color.

| Field under `scene.lighting` | Meaning |
|---|---|
| `direction` | Fixed vector **toward** the directional light, default [-0.55, -0.7, -0.65] |
| `color`, `intensity` | Animated light color (white) and strength (1.25) |
| `ambient` | Animated diffuse fill strength, default 0.12 |
| `sky`, `ground` | Animated upper and lower colors of the reflection gradient, defaults #a0c4ff and #192134 |
| `shadows` | Enable a 512 × 512 directional shadow map with nine filter taps. Opaque objects cast, texture alpha cuts at 0.5. Default false |
| `bloom` | Animated glow from highlights, default 0. Intensity, ambient and bloom accept 0 to 16 |
| `bloom_threshold` | Animated linear threshold for bloom, 0–16, default 1 |
| `exposure` | Animated scene exposure before bloom, −20 to 20 stops, default 0. Each stop doubles RGB and preserves alpha. |
| `highlight_rolloff` | Animated highlight compression after temporal sampling, 0–1, default 0. A value of 0.25 starts compressing peak intensities above 0.75 while keeping RGB ratios. |

| Field under `scene.objects[].material` | Meaning |
|---|---|
| `roughness` | Animated reflection spread from 0 to 1, default 0.5. A minimum of 0.05 keeps highlights finite |
| `metallic` | Animated metal fraction from 0 to 1, default 0 |
| `emission` | Animated multiplier of the base color added as light, 0 to 16, default 0 |
| `rim`, `rim_color` | Animated Fresnel edge strength from 0 to 16 (0) and color (white) |
| `shader` | Up to 32 ordered operations computing the base color before tint. Empty uses the texture or white |

The default reflection gradient approximates a distant environment.
Enable `indirect.reflections` to trace nearby objects. The shadow map fits all geometry, so very large
backgrounds reduce shadow resolution. The [mechanism example](../sdk/typescript/examples/mechanism.ts)
uses box and sphere primitives to show a moving assembly.

### Atmosphere and local lighting

The optional environment below fills uncovered pixels, so the scene is
opaque. The camera sees the same world-space horizon, sun and halo that
glossy objects reflect. Roughness broadens the reflected disc. The sun
follows the existing directional light's direction, color and intensity.

```json
{
  "direction": [0.12, -0.15, 1],
  "sky": "#245887", "ground": "#12192d",
  "atmosphere": {"horizon": "#ffb784", "density": 0.12, "sun": 4},
  "points": [
    {"position": [-0.2, -0.1], "depth": -0.25, "radius": 0.8,
     "color": "#75cfff", "intensity": [{"t": 0, "v": 0}, {"t": 1, "v": 8}]}
  ],
  "highlight_rolloff": 0.6
}
```

- Set the above fields inside `scene.lighting`. The horizon color,
  density (0–16) and sun strength (0–16, default 0) accept keyframes.
  Transmission is `exp(-density * distance)` along each viewing ray.
  Use a low density for long shots. Zero leaves the background visible
  with clear air. Choose either atmosphere or the underwater `scene.fog`.
- Up to eight `points` add diffuse and specular light to materials.
  Position (XY), depth (Z), color and peak intensity (0–256) accept keys.
  Each light has a fixed world-space radius (0.00001–1000000) with
  smooth falloff to zero. Enable `shadows` on a point to trace visibility
  between the surface and that light.

### Ambient occlusion, diffuse bounce and reflections

Add `indirect` under `scene.lighting`. Each point light also accepts its
own `shadows` switch, independent of the directional shadow map.

```json
{
  "indirect": {
    "radius": 5, "samples": 6,
    "occlusion": 0.75, "bounce": 0.4, "reflections": 0.9
  },
  "points": [
    {"position": [-0.8, -0.5], "depth": -0.5, "radius": 3,
     "intensity": 8, "color": "#ffe2ac", "shadows": true}
  ]
}
```

The three strengths accept keyframes and default to zero. Set a
`material` on each receiver. Opaque objects can cast shadows and appear
in reflections even when they are off camera. The renderer builds a
bounding volume hierarchy over world-space triangles and reuses it
while the geometry stays fixed. Instances, detail selection, skinning and parent transforms apply
before tracing. Rays see both sides of a triangle. Transparent objects
and particles are omitted as blockers. A base texture cuts out at alpha
below 0.5.

- `radius` (required, 0.00001–1000000 world units) limits secondary
  rays. Choose a radius near the size of the features that should
  exchange light. Local shadows trace up to the light itself.
- `occlusion` (0–1) attenuates ambient fill and environment reflections
  near surrounding objects. It leaves direct light and emission intact.
- `bounce` (0–4) returns one diffuse bounce of nearby color and emission.
  Secondary hits evaluate base textures, shader color, metal fraction,
  directional shadows and local illumination. They omit local shadow
  rays and further specular or diffuse bounces.
- `samples` (1–32, default 6) sets a deterministic cosine-weighted
  hemisphere pattern shared by occlusion and bounce. Low counts can
  produce visible bands, particularly near small bright emitters.
- `reflections` (0–1) traces one mirror ray and mixes the hit with the
  sky according to roughness and distance. This approximates glossy
  surfaces without sampling a blurred reflection lobe. A miss keeps
  the environment. A fully rough surface skips the mirror ray.
- A point with `shadows: true` casts hard shadows. It can be used without
  `indirect`. Each contributing shadowed light costs one visibility ray.

For CPU previews start with `scene.pixel_shading: true` and two to four
samples. Raising the sample count affects bounce and occlusion only.
Aperture and motion blur multiply the work. Omit the new controls to
keep the original lighting path.

[Arcada with indirect light](../sdk/typescript/examples/arcada-lit.ts)
generates two projects with identical camera timing, geometry and audio.

```sh
bun sdk/typescript/examples/arcada-lit.ts target/phase9
target/release/dukcut validate target/phase9/project.json
target/release/dukcut frame target/phase9/baseline.json --at 5 -o target/phase9/before.png
target/release/dukcut frame target/phase9/project.json --at 5 -o target/phase9/after.png
```

### Deforming geometry

Add `deform` to a scene object to bend a subdivided mesh. The example
below sends a wave along local X and twists the result around local Y.

```json
"deform": {
  "amplitude": 0.12, "frequency": 1.25,
  "phase": [{"t":0,"v":0},{"t":6,"v":-3}],
  "twist": [{"t":0,"v":-50},{"t":3,"v":70},{"t":6,"v":-50}]
}
```

All four fields accept keyframes. `amplitude` displaces Z in local units
(±100), `frequency` is cycles per local X unit (±1000, default 1),
`phase` is turns (±1000000), and `twist` is degrees per local Y unit
(±3600). Other defaults are zero. Deformation runs after skinning and
before size, rotation and placement. It transforms normals and rebuilds
geometry for every pose, including shadow and reflection geometry.
Use enough vertices to sample the bends. A four-corner plane stays coarse.
Particle emitters cannot use this setting.

### Glass, coated surfaces and studio light

The [Orrery example](../sdk/typescript/examples/orrery.ts) generates its
own floating-point studio lighting in a local Radiance RGBE file.
The following scene uses the same panorama.

```json
{
  "pixel_shading": true,
  "lighting": {
    "environment": {
      "path": "studio.hdr", "intensity": 0.86, "background": true,
      "rotation": [{"t": 0, "v": -13}, {"t": 6, "v": 15}]
    }
  },
  "objects": [
    {
      "kind": "sphere", "size": [0.55, 0.55, 0.55], "color": "#81e6ff",
      "material": {"transmission": 0.99, "ior": 1.48, "roughness": 0.06}
    },
    {
      "kind": "sphere", "position": [0.4, 0], "size": [0.2, 0.2, 0.2],
      "color": "#ffbc72",
      "material": {
        "metallic": 0.94, "roughness": 0.27, "anisotropy": 0.85,
        "clearcoat": 0.35, "clearcoat_roughness": 0.15
      }
    }
  ]
}
```

- `transmission` (0–1, animatable) passes light through the nonmetallic
  part of the material. For solid glass use opacity 1, a closed mesh
  with consistent normals, and `metallic: 0`. The index of refraction
  `ior` (1–3, default 1.5) also controls dielectric reflectance. The ray
  bends at entry and exit. Linear base color is the fraction of light
  retained per world unit inside the same surface. An open sheet uses
  one interface and one tint. The ray sees opaque geometry in the scene
  and falls back to the environment. Other tracks are outside the scene.
  Secondary shading is diffuse. The tracer allows one internal reflection,
  with no nested media, caustics, frosted transmission or colored shadows.
  Opaque glass geometry still blocks shadow rays.
- `clearcoat` (0–1, animatable) adds a dielectric GGX layer above the
  base and attenuates it. `clearcoat_roughness` (0–1, default 0.15)
  controls the width of its direct and environment highlights.
- `anisotropy` (−1 to 1) stretches direct GGX highlights along the U
  axis for positive values and V for negative values. Missing or
  degenerate UVs use an orthogonal frame derived from the normal.
  Glossy scene rays still use the original circular cone.
- `lighting.environment.path` resolves relative to the project.
  Use an equirectangular Radiance HDR file in `-Y +X` orientation
  (flat RGBE or per-channel scanline RLE, up to 96 MiB, 16 megapixels
  and 16384 per side). Radiance is capped at 65504 per channel. Diffuse
  lighting uses second-order spherical harmonics, while reflections
  interpolate between filtered panorama resolutions by roughness.
  The map replaces the analytic reflection sky. Ambient, point and
  directional lights are additive. Set `background: true` to show
  the map in uncovered pixels. The default keeps the existing backdrop.
  Both `intensity` (0–64, default 1) and `rotation` (degrees around
  the vertical axis, default 0) accept keyframes.

```sh
bun sdk/typescript/examples/orrery.ts target/phase13
target/release/dukcut frame target/phase13/project.json --at 4.5 -o target/phase13/frame.png
target/release/dukcut render target/phase13/preview.json --crf 15 -o target/phase13/orrery.mp4
```

### Reusing indirect light during camera moves

For a rigid set, enable surface sampling under `scene.lighting.indirect`.
The [cached Arcada example](../sdk/typescript/examples/arcada-cached.ts)
uses the same materials, camera, light sources and timings as Arcada.

```json
{
  "radius": 5, "samples": 12, "spacing": 0.065, "adaptive": 0.035,
  "occlusion": 0.78, "bounce": 0.5, "reflections": 0.94
}
```

- `spacing` defaults to 0, which retains the per-shading-point calculation.
  Positive values from 0.00001 to 1000000 set the target spacing in world
  units. Each triangle has its own grid on each side, anchored before
  camera clipping. The renderer interpolates three nearby samples of
  diffuse bounce and occlusion. This smooths small variations and lets
  later frames reuse the samples without blending past images. Each
  edge has at most 65534 subdivisions. Reduce spacing around small
  contact shadows. Coarse grids can soften detail or show seams between
  triangles. The grid uses vertex normals. Normal maps still affect
  direct lighting and specular reflections at each shading point.
- `adaptive` (0–1, default 0) enables progressive hemisphere directions
  when positive. After at least four rays, stop if the estimated standard
  error in each linear color channel and occlusion falls within this
  tolerance. `samples` is the upper bound. Higher tolerances reduce
  work but may miss small sources. Zero preserves the fixed pattern.
  Both controls work independently. Neither changes the mirror ray
  count or the point-light shadow tests.
- Each compositor retains one scene's transformed triangles, ray
  hierarchy and directional shadow map. Camera movement reuses these
  when the same objects, opacity classes and detail levels remain.
  Changes in pose, culling, detail or full opacity rebuild them. Water,
  particles and animated rigs rebuild at every sampled pose. Lighting,
  paint or shader time changes that affect bounce invalidate the diffuse
  samples. Each worker keeps up to 131072 samples. A collision only
  costs a recomputation. The cache is in memory and independent of
  encoded pieces and the on-disk layer cache.

To compare the two methods at the same resolution, render `baseline.json`
and `project.json`. Use `preview.json` for a 960 × 540 quick pass.

```sh
bun sdk/typescript/examples/arcada-cached.ts target/phase10
target/release/dukcut render target/phase10/preview.json --crf 15 -o target/phase10/arcada.mp4
```

### Cinematic sampling

The [Arcada cinema example](../sdk/typescript/examples/arcada-cinema.ts)
uses a six-blade aperture focused on the turquoise sphere. The camera
moves during a 35% shutter. These optional controls all default to zero.

| Scene field | Effect |
| --- | --- |
| `temporal_samples` | Set 2–16 for joint subpixel, aperture and shutter sampling. Zero keeps the original independent shutter and aperture passes. |
| `focus.blades` | Use 3–16 for a regular polygonal pupil or zero for a circular one. Use more lens samples for distinct out-of-focus highlights. |
| `lighting.shadow_softness` | With directional shadows enabled, a positive radius up to 8 atlas texels applies a weighted 3×3 filter with bilinear depth comparisons. Start around 1–2. Large radii can detach contact shadows. Point shadows stay sharp. |
| `lighting.indirect.reflection_samples` | Set 2–16 for rays in a cone around the mirror direction. Roughness widens the cone. Zero and one keep the single mirror ray. Requires positive `reflections`. |
| `lighting.atmosphere.scattering` | Strength from 0 to 4. Positive density scatters directional light along the camera ray. With shadows enabled, by default eight visibility samples approximate light shafts in the air. Small occluders may fall between samples. |

With joint sampling enabled the renderer uses the larger of
`temporal_samples` and `focus.samples` (one for a pinhole). For example,
four lens samples and four temporal samples take four scene passes.
Each pass shifts the subpixel grid and samples a different shutter time
when footage motion blur is enabled. With the shutter closed only the
spatial and lens samples vary. The renderer averages in linear light
without carrying image history between frames. Fast motion can show
multiple edges at low sample counts. Raise the count or shorten the shutter.

The preview uses two passes and two glossy rays at 512 × 288. The 1080p
project uses four passes and four glossy rays. Compare against
`baseline.json` at the same dimensions and time.

```sh
bun sdk/typescript/examples/arcada-cinema.ts target/phase11
target/release/dukcut frame target/phase11/project.json --at 5.5 -o target/phase11/frame.png
target/release/dukcut render target/phase11/preview.json --crf 15 -o target/phase11/arcada.mp4
```

### Selective cinematic sampling

The [adaptive Arcada example](../sdk/typescript/examples/arcada-adaptive.ts)
keeps the four shutter passes and four glossy rays as upper bounds.
Three independent settings trade detail for rendering time.

- `scene.temporal_tolerance` (0–1, default 0) requires joint
  `temporal_samples` when positive. With at least three total passes,
  sample opposite ends of the shutter first, retaining each time’s
  original aperture and subpixel offsets. Compare the two exposed linear RGBA values
  before bloom. If any component differs by more than the tolerance,
  keep shading that pixel and its eight neighbours. Else reuse the
  two-pass mean in the remaining passes, including as input to bloom.
  The mask lasts one frame. It costs one extra RGBA float image and
  two temporary masks. Fast objects crossing between the first two
  times and fine defocused highlights can escape detection. Zero
  restores the original shutter order and full shading.
- `scene.lighting.indirect.reflection_tolerance` (0–1, default 0)
  tests the inner and outer parts of the glossy cone first. Stop after
  two valid rays if all linear RGB differences fall within the tolerance.
  Otherwise use the remaining rays up to `reflection_samples`. Small
  reflected lights between the tested directions can disappear.
- `scene.lighting.atmosphere.scattering_samples` sets 1–16 visibility
  tests per camera ray. Zero or omission selects eight. Four saves
  half the shadow lookups in scattering, with a risk of banding in
  narrow shafts. This only affects shadowed atmospheric scattering.

Use the same frame range, resolution and worker count to compare
`reference.json` with `preview.json` at 512 × 288, or `baseline.json`
with `project.json` at 1920 × 1080. For a more conservative 1080p pass,
`quality.json` applies only a 0.008 temporal tolerance and retains the
original reflection and atmospheric samples.

```sh
bun sdk/typescript/examples/arcada-adaptive.ts target/phase12
for name in reference preview; do
  target/release/dukcut render target/phase12/$name.json --no-cache --workers 1 --range 5.25:5.5 --crf 15 -o target/phase12/$name.mp4
done
```

### Detail by distance

Set `"visibility":{"near":0,"far":6,"fade":1}` on a scene object to
draw it fully until five world units from the camera, ease out over the
next unit, then skip geometry and shading. Distance uses the transformed
object origin and the optical center before lens sampling. For a mesh
covering a large area, split it into districts with local origins.

Use `0 <= near < far <= 1000000`. Fade defaults to zero and can cover
up to half the interval. A positive near boundary also fades in over
that distance. Visibility multiplies opacity. It applies separately to
each child. Assets are still loaded and validated. Keep a base mesh
visible and add windows, cables or trim closer to the camera to avoid
coincident faces. As with other transparent objects, fading geometry
casts directional shadows only at full opacity.

[Meridian](../sdk/typescript/examples/meridian.ts) flies from orbit to
an avenue in one scene. The street grid, towers and windows have separate
visibility ranges. The camera descends exponentially, then levels out.
Generate and render the twelve-second example from the repository root.

```sh
bun sdk/typescript/examples/meridian.ts target/phase7
target/release/dukcut validate target/phase7/project.json
target/release/dukcut render target/phase7/project.json --crf 16 -o target/phase7/meridian.mp4
```

### Instances and screen-space detail

`instances` draws multiple copies of a box, plane, sphere or inline mesh.
An empty or missing array draws the original once. A nonempty array
replaces it with the listed copies. They share one material, decoded
textures and source geometry. The CPU transforms visible vertices for
each copy. Each offset is in the object's local axes, before the parent
transforms. Object size and instance scale multiply the geometry only.
Yaw is in degrees about local Y. Animate the object to move the group.
Parent indices, autofocus and tracking refer to the group origin.

```json
{
  "kind": "sphere", "size": [0.1, 0.1, 0.1],
  "instances": [
    {"offset": [-0.2, 0, 0]},
    {"offset": [0.2, 0, 1], "scale": [1, 1.5, 1], "yaw": 30}
  ],
  "lod": {"min_pixels": 1, "simplify_below": 40},
  "material": {"metallic": 0.8, "roughness": 0.3}
}
```

- Use up to 4,096 instances per object. The scene budget for instanced
  geometry is one million triangles and two million vertices, counting
  the larger of each source and its proxy before culling.
- Optional `lod` selects detail for each copy independently using the
  optical center, vertical field of view, view depth and render height.
  Size is estimated from the largest scaled dimension for primitives
  (XY for planes), or twice the maximum distance from the origin times
  the largest scale for inline meshes. Keep mesh origins near the center.
- Below `min_pixels` omit the copy, including its shadow. Below
  `simplify_below` use `lod.proxy`, a mesh in the same local coordinates.
  Spheres default to a 12 × 6 proxy. Other shapes require an explicit
  proxy for simplification. Textured proxies require UVs. Each threshold
  defaults to zero (off). A positive simplification threshold must exceed
  the culling threshold. Switches are discrete, so match silhouettes.
  Use `visibility` for gradual distance fades.

### Data maps and CPU shading

Set `normal_map` and/or `metallic_roughness` on a scene object alongside
`material`. Each path names a project-relative PNG up to 16 megapixels.
Supply UVs for custom meshes. Both maps use linear channels and bilinear
filtering. The RGB normal map encodes tangent-space XYZ from −1 to 1
with positive Y along increasing V. Degenerate UVs keep the interpolated
normal. Green multiplies material roughness and blue multiplies metallic
in the packed map. Set both material factors to 1 to use its full range.
The existing `texture` field remains the sRGB base color.

The rasterizer resolves depth before shading opaque samples without a
base-color texture. Set `scene.pixel_shading` to `true` to shade at the
pixel center when all four samples see the same eligible triangle.
The default shades each visible sample separately. Edges retain four
coverage tests in both modes. Thin highlights and fine shader patterns
can change with pixel shading. Particles, alpha-blended surfaces and
base-color textures keep per-sample shading.

The [Arcada example](../sdk/typescript/examples/arcada.ts) builds a gallery
with instanced arches, lamp spheres, tile maps and a simpler arch proxy.

```sh
bun sdk/typescript/examples/arcada.ts target/phase8
target/release/dukcut validate target/phase8/project.json
target/release/dukcut render target/phase8/project.json --crf 16 -o target/phase8/arcada.mp4
```

### Shader graphs

Each node reads earlier nodes by zero-based index. This makes cycles and
forward references invalid. The last result is a linear RGB vector or a
scalar used as gray. The clip's clock drives the graph independently on
every frame. No external shader compiler or project-supplied code runs.

```json
"material": {
  "roughness": 0.4, "rim": 2, "rim_color": "#6bbaff",
  "shader": [
    {"op": "uv"},
    {"op": "value", "value": [{"t": 0, "v": 6}, {"t": 2, "v": 12}]},
    {"op": "multiply", "a": 0, "b": 1},
    {"op": "noise", "input": 2},
    {"op": "color", "color": "#122954"},
    {"op": "color", "color": "#5cdbca"},
    {"op": "mix", "a": 4, "b": 5, "amount": 3}
  ]
}
```

| `op` | Inputs and result |
|---|---|
| `uv`, `texture` | Vector [u, v, 0] or sampled RGB. Texture alpha still controls coverage |
| `time`, `fresnel` | Local seconds or the fifth power of one minus the view-normal cosine |
| `value`, `color` | Animated number in `value` or animated RGB in `color` |
| `add`, `multiply` | Componentwise `a` and `b`, broadcasting scalars |
| `sin` | Sine of each component of `input` in radians |
| `noise` | Smooth deterministic scalar noise at vector `input` |
| `mix` | Interpolate matching types `a` and `b` by scalar `amount` clamped to 0–1 |

Each operation clamps intermediate components to ±100,000. A negative
final color is clipped at zero. The 32-node limit applies per material,
including constants. Shader cost scales with visible samples and overdraw.

Generate either example from the repository root with Bun and a built binary.

```sh
bun sdk/typescript/examples/globe.ts > globe.json
target/debug/dukcut render globe.json -o globe.mp4
bun sdk/typescript/examples/mechanism.ts > mechanism.json
target/debug/dukcut render mechanism.json -o mechanism.mp4
```

## Water and particles

Generate the [dive](../sdk/typescript/examples/dive.ts) with
`bun sdk/typescript/examples/dive.ts > dive.json`.

- `kind: "water"` creates a 64 × 64 grid in XZ. Four traveling waves
  displace Y and supply analytic normals. Size X and Z set the extent,
  Y scales the waves. Use `double_sided: true` to dive beneath the surface
  and a material for reflections.
- `kind: "particles"` requires an `emitter`. Set unsigned 32-bit `seed`,
  positive `rate` (births/second, up to 10,000), `life` (seconds, up to
  3,600) and `radius` (up to 1 canvas height). At most 4,096 particles
  may be alive per emitter. The XYZ `velocity` and `gravity` vectors
  default to zero in canvas heights per second and per second squared.
  Set `spread` to nonnegative XYZ half-widths for uniform random initial
  velocity, for example `[0.04, 0.02, 0.01]`. Set `drag` to a linear damping
  coefficient from 0 to 100 per second. Both default to zero. Motion is
  evaluated from particle age, so seeking does not need a simulation cache.
  Component magnitudes are limited to 10,000. Object size defines a box
  around its center. The soft discs face the camera and move with that
  box. Use object color and opacity. Emission starts prefilled.
- Optional `scene.fog` fills the background. Animate its `color`,
  `density` for distance absorption and optional `rays` for stylized
  screen-space shafts. Both strengths range from 0 to 16.
- `scene.time_offset` adds seconds to procedural time, including shader
  time. Splits and trims preserve phase by updating it and moving keys.
  Wave phase and particle age are evaluated independently at each sample.

## Cloth, collisions and spring formations

Generate [Viento](../sdk/typescript/examples/viento.ts) from the repository root.
It includes a patterned sheet, moving particles, 88 spring-driven copies,
animated type and a generated soundtrack.

```sh
bun sdk/typescript/examples/viento.ts target/phase15
target/release/dukcut validate target/phase15/project.json
target/release/dukcut render target/phase15/project.json --workers 4 --crf 15 -o target/phase15/viento.mp4
```

### Particle dynamics

For a finite burst, set `emitter.burst` to a count from 1 to 4096. Births
start at local time zero, spaced by `1 / rate`. At rate 500 a burst of
50 completes in 0.1 seconds. Omit the count for continuous prefilled emission.

```json
{
  "kind": "particles", "size": [0.1, 0.1, 0.1],
  "emitter": {
    "seed": 12, "rate": 500, "burst": 50, "life": 2, "radius": 0.01,
    "spread": [0.4, 0.3, 0.1], "gravity": [0, 0.5, 0], "drag": 0.15,
    "dynamics": {
      "fields": [{"center": [0.2, 0, 0], "radius": 0.6, "attraction": 0.3, "swirl": 1}],
      "colliders": [{"kind": "floor", "y": 0.35},
                    {"kind": "sphere", "center": [0, 0.2, 0], "radius": 0.08}],
      "spring": 0.4, "restitution": 0.7, "friction": 0.2
    }
  }
}
```

With `dynamics`, each particle replays its own lifetime at 60 Hz, with
a fractional last step. Omitting it keeps analytic gravity and drag.
Coordinates follow the emitter center along world axes in canvas heights.
Positive attraction pulls inward. Positive swirl turns clockwise around
the Z axis. Both accelerations fall linearly to zero at the radius.
Use negative values for repulsion or reverse spin. The spring pulls each
particle toward its own birth point with stiffness 0–1000 per second squared.
Restitution retains a fraction of normal speed on impact. Friction removes
a fraction of tangential speed. Both range from 0 to 1 and default to 0.
Collisions use the full individual disc radius even during the visual fade.

Use at most eight fields and eight obstacles, component magnitudes up to
10,000 and positive radii up to 10,000. Dynamic lifetimes are capped at
30 seconds. Per emitter, multiply the burst count (or rounded-up live
count) by `ceil(life * 60) * (1 + fields.length + colliders.length)`.
Keep the result at or below two million.

### Fabric

```json
{
  "kind": "plane", "double_sided": true, "size": [0.6, 0.6, 0.6],
  "cloth": {
    "columns": 24, "rows": 24, "pin": "corners", "duration": 6,
    "gravity": [0, 3, 0], "wind": [1, 0, -4],
    "colliders": [{"kind": "sphere", "center": [0, 0, -0.3], "radius": 0.2}]
  }
}
```

The sheet starts flat in local XY from -0.5 to 0.5. Pin the top edge
(`top`), its two ends (`corners`) or the left edge (`left`). Use 2–48
cells on each axis. Gravity and gusting wind act in local units per second
squared. The solver applies stretch, shear and bending constraints five
times per tick, then the renderer interpolates positions and recomputes
normals. UVs stay attached to the fabric. Keep the Z size nonzero to show
depth. Use a plane without instances or LOD.

The sheet starts at rest before zero, runs at 60 Hz for the requested
duration (up to 30 seconds) and holds its final shape. A backward seek
replays from rest. Obstacles use the same formats as particle colliders,
in local sheet space before mesh deformation and object transforms.
Contacts constrain free vertices. There is no self-collision, interaction
between particles or automatic collision against other scene meshes.

### Group motion

Add `spring` to any instance to move from a local XYZ point to its
`offset`. The closed-form solution handles arbitrary time jumps.
Frequency is in Hz (positive, at most 120). Damping ratio 0 oscillates
indefinitely, 1 settles without overshoot. Delay is in seconds relative to
the scene clock and can be negative for pre-roll, up to one day either way.
All three systems honor `scene.time_offset`.

```ts
const instances = motion.formation(
  [[-0.4, 0, 0], [0.4, 0, 0]],
  [[0, -0.2, 0], [0, 0.2, 0]],
  { delay: 0.1, stagger: 0.05, frequency: 2, damping: 0.6 },
);
```

The SDK pairs points by index. Each copy has its own release time.
The resulting array can be serialized directly in the object's `instances`.
