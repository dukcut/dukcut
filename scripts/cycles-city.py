"""Build a two-second tracking shot and an original lat-long dusk light probe."""
import random
import sys
from pathlib import Path

import bpy
import numpy as np
from mathutils import Vector

out = Path(sys.argv[1]).resolve()
out.mkdir(parents=True, exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
rng = random.Random(72)

# Scene-linear sky with a bright low sun toward +Y.
y, x = np.mgrid[-256:256, -512:512] * np.pi / 512
sky = np.exp(-np.abs(y[:, :, None]) * 4) * [0.055, 0.25, 0.52] + [0.012, 0.025, 0.09]
r = np.hypot(x + np.pi / 2, y - 0.15)
sky += (np.exp(-6*r) * 1.1 + (r < 0.092) * 9)[:, :, None] * [1., 0.32, 0.05]
image = bpy.data.images.new("Sunset", 1024, 512, float_buffer=True)
image.pixels.foreach_set(np.dstack((sky, np.ones_like(x))).astype("f").ravel())
image.filepath_raw = str(out / "sunset.hdr")
image.file_format = "HDR"
image.save()


def surface(name, color, metal, roughness, glow=0):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    inputs = mat.node_tree.nodes.get("Principled BSDF").inputs
    inputs["Base Color"].default_value = (*color, 1)
    inputs["Metallic"].default_value = metal
    inputs["Roughness"].default_value = roughness
    inputs["Emission Color"].default_value = (*color, 1)
    inputs["Emission Strength"].default_value = glow
    mat.cycles.emission_sampling = "NONE"
    return mat


glass = surface("Blue glass", (0.055, 0.12, 0.19), 0.96, 0.08)
water = surface("Harbour", (0.05, 0.18, 0.26), 1.0, 0.075)
mint = surface("Signal", (0.08, 1., 0.77), 0., 0.4, 3)
gold = surface("Windows", (1., 0.51, 0.16), 0., 0.4, 4)
# Shared cube geometry per finish.
meshes = {}
for mat in (glass, water, mint, gold):
    bpy.ops.mesh.primitive_cube_add(size=1)
    obj = bpy.context.object
    meshes[mat] = obj.data
    obj.data.materials.append(mat)
    bpy.data.objects.remove(obj, do_unlink=True)


def box(mat, p, size):
    obj = bpy.data.objects.new(mat.name, meshes[mat])
    scene.collection.objects.link(obj)
    obj.location = p
    obj.scale = size


box(water, (0, 25, -0.1), (120, 150, 0.2))
for side in (-1, 1):
    for row in range(3):
        for i in range(18):
            x = side * (7 + 5 * row + rng.uniform(-1, 1))
            y = 5 * i + rng.uniform(-0.6, 0.6)
            h = rng.uniform(4, 13) + row * 4
            width = rng.uniform(2, 4)
            box(glass, (x, y, h/2), (width, 4, h))
            edge = x - side * width/2
            light = rng.choice([gold, mint, mint])
            box(light, (edge, y-2, h/2), (0.06, 0.06, h))
            for k in range(1, int(h*2)):
                if rng.random() < 0.48:
                    box(light, (edge, y, k/2), (0.03, 3.8, 0.045))
            if i % 3 == 0:
                box(glass, (x, y, h+1), (0.09, 0.09, 2))
                box(gold, (x, y, h+2), (0.11, 0.11, 0.15))

bpy.ops.object.camera_add()
cam = scene.camera = bpy.context.object
cam.data.lens = 23
for frame, position in [(1, (-1.3, -10, 1.1)), (48, (1.4, 15, 5.4))]:
    cam.location = position
    cam.rotation_euler = (Vector((0, 55, 6)) - cam.location).to_track_quat("-Z", "Y").to_euler()
    cam.keyframe_insert(data_path="location", frame=frame)
    cam.keyframe_insert(data_path="rotation_euler", frame=frame)
scene.frame_end = 48
scene.render.fps = 24
scene.render.resolution_x = 640
scene.render.resolution_y = 360
scene.render.resolution_percentage = 100
scene.render.engine = "CYCLES"
scene.cycles.max_bounces = 2
scene.cycles.samples = 4
scene.cycles.use_denoising = False
scene.cycles.use_light_tree = False
scene.render.use_persistent_data = True
bpy.ops.wm.save_as_mainfile(filepath=str(out / "city.blend"))
