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
| `kind` | `sphere`, `box`, `plane`, `mesh` or `glb` |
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

Export one static mesh with one triangle primitive, at most one node and
baked transforms. Use one embedded buffer, ordinary nonsparse accessors,
and optional embedded PNG base color on TEXCOORD_0. No skins, morph targets,
animation, external resources or required extensions. The importer flips Y
and Z to convert glTF axes. Specify the tint in dukcut. Other GLB material
properties are ignored. Files are resolved relative to the project and their
contents participate in nested render cache keys.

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
