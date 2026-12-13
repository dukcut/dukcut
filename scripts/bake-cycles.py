"""Bake a Blender shot to a standalone dukcut project with optional linear masters."""
import argparse
import json
import math
import tempfile
from fractions import Fraction
from pathlib import Path

import bpy


def configure_device(scene, backend):
    scene.render.engine = "CYCLES"
    if backend == "CPU":
        scene.cycles.device = "CPU"
        return ["CPU"]
    prefs = bpy.context.preferences.addons["cycles"].preferences
    available = [d for d in prefs.get_devices_for_type(backend) if d.type == backend]
    if not available:
        raise RuntimeError(f"No {backend} device available. Select --device CPU explicitly.")
    prefs.compute_device_type = backend
    for device in prefs.devices:
        device.use = device.type == backend
    scene.cycles.device = "GPU"
    return [d.name for d in available]


def environment(scene, path, strength):
    world = bpy.data.worlds.new("Dukcut HDRI")
    scene.world = world
    world.use_nodes = True
    tree = world.node_tree
    env = tree.nodes.new("ShaderNodeTexEnvironment")
    env.image = bpy.data.images.load(str(path.resolve(strict=True)))
    bg = tree.nodes.get("Background")
    bg.inputs["Strength"].default_value = strength
    tree.links.new(env.outputs["Color"], bg.inputs["Color"])


def bake(args):
    bpy.ops.wm.open_mainfile(filepath=str(args.source.resolve(strict=True)), use_scripts=False)
    scene = bpy.context.scene
    if scene.camera is None:
        raise ValueError("The shot needs an active camera")
    devices = configure_device(scene, args.device)
    if args.hdri:
        environment(scene, args.hdri, args.strength)
    if args.view:
        scene.view_settings.view_transform = args.view
    if args.exposure is not None:
        scene.view_settings.exposure = args.exposure
    render = scene.render
    if args.transparent:
        render.film_transparent = True
    if args.samples:
        scene.cycles.samples = args.samples
    first = scene.frame_start if args.first is None else args.first
    last = scene.frame_end if args.last is None else args.last
    if last < first:
        raise ValueError("Empty frame range")
    rate = Fraction(render.fps, 1) / Fraction(render.fps_base).limit_denominator(10000)
    fps = str(rate) if rate.denominator != 1 else int(rate)
    settings = render.image_settings
    settings.file_format = "PNG"
    settings.color_mode = "RGBA"
    settings.color_management = "FOLLOW_SCENE"
    for i, frame in enumerate(range(first, last + 1), 1):
        scene.frame_set(frame)
        bpy.ops.render.render()
        result = bpy.data.images["Render Result"]
        if args.exr:
            settings.file_format = "OPEN_EXR"
            settings.color_depth = "16"
            result.save_render(str(args.out / f"linear_{i:04}.exr"), scene=scene)
        settings.file_format = "PNG"
        settings.color_depth = "8"
        result.save_render(str(args.out / f"shot_{i:04}.png"), scene=scene)
    image = bpy.data.images.load(str(args.out / "shot_0001.png"))
    width, height = image.size
    project = {
        "version": 1,
        "output": {"width": width, "height": height, "fps": fps},
        "assets": {"shot": {"path": "shot_%04d.png", "fps": fps}},
        "tracks": [{"id": "cycles", "kind": "video", "clips": [
            {"id": "take", "asset": "shot", "start": 0, "duration": float((last - first + 1) / rate)}
        ]}],
    }
    if render.film_transparent:
        project["output"]["background"] = "transparent"
    (args.out / "project.json").write_text(json.dumps(project, indent=2) + "\n")
    print(json.dumps({"devices": devices, "frames": last-first+1, "view": scene.view_settings.view_transform}))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("out", type=Path, help="New directory for the shot")
    parser.add_argument("--first", type=int)
    parser.add_argument("--last", type=int)
    parser.add_argument("--device", default="CPU", choices=["CPU", "CUDA", "OPTIX", "HIP", "METAL", "ONEAPI"])
    parser.add_argument("--hdri", type=Path)
    parser.add_argument("--strength", type=float, default=1.)
    parser.add_argument("--view", choices=["AgX", "Filmic", "Standard"])
    parser.add_argument("--exposure", type=float)
    parser.add_argument("--samples", type=int)
    parser.add_argument("--transparent", action="store_true")
    parser.add_argument("--exr", action="store_true")
    args = parser.parse_args()
    if not math.isfinite(args.strength) or args.strength < 0:
        parser.error("--strength must be finite and nonnegative")
    if args.exposure is not None and not math.isfinite(args.exposure):
        parser.error("--exposure must be finite")
    if args.samples is not None and args.samples < 1:
        parser.error("--samples must be positive")
    dest = args.out.resolve()
    if dest.exists():
        parser.error("Output already exists. Choose a new directory.")
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as staging:
        args.out = Path(staging)
        bake(args)
        args.out.rename(dest)


if __name__ == "__main__":
    main()
