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

Export one triangle primitive in one mesh with one mesh node. Static
meshes may omit nodes. Use one embedded buffer, nonsparse accessors,
and optional embedded PNG base color on TEXCOORD_0. The importer flips
Y and Z to convert glTF axes. Specify tint and material in dukcut.
Other GLB material properties are ignored. Files are resolved relative
to the project and their contents participate in nested render cache keys.

Use up to 512 nodes in a forest and one skin with at most 256 joints.
Supply JOINTS_0 and WEIGHTS_0 with four influences per vertex. Weights
are normalized and missing inverse bind matrices default to identity.
Use translation, rotation and scale tracks with LINEAR or STEP sampling,
up to 64 animations and a million keys in total. Rotations interpolate
along the shortest quaternion arc. Bake cubic curves before exporting.
Morph targets, external resources and required extensions are unsupported.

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
- Enable clip or output `motion_blur` to average four evenly spaced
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
| `bloom` | Animated glow from highlights above white, default 0. Intensity, ambient and bloom accept 0 to 16 |

| Field under `scene.objects[].material` | Meaning |
|---|---|
| `roughness` | Animated reflection spread from 0 to 1, default 0.5. A minimum of 0.05 keeps highlights finite |
| `metallic` | Animated metal fraction from 0 to 1, default 0 |
| `emission` | Animated multiplier of the base color added as light, 0 to 16, default 0 |
| `rim`, `rim_color` | Animated Fresnel edge strength from 0 to 16 (0) and color (white) |
| `shader` | Up to 32 ordered operations computing the base color before tint. Empty uses the texture or white |

The reflection gradient approximates a distant environment. It does not
trace other objects. The shadow map fits all geometry, so very large
backgrounds reduce shadow resolution. The [mechanism example](../sdk/typescript/examples/mechanism.ts)
uses box and sphere primitives to show a moving assembly.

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
  Component magnitudes are limited to 10,000. Object size defines a box
  around its center. The soft discs face the camera and move with that
  box. Use object color and opacity. Emission starts prefilled.
- Optional `scene.fog` fills the background. Animate its `color`,
  `density` for distance absorption and optional `rays` for stylized
  screen-space shafts. Both strengths range from 0 to 16.
- `scene.time_offset` adds seconds to procedural time, including shader
  time. Splits and trims preserve phase by updating it and moving keys.
  Wave phase and particle age are evaluated independently at each sample.
