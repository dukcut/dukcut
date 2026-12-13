"""Bake a Blender shot to a standalone dukcut project with optional linear masters."""
import argparse
import json
import math
import hashlib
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


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def checkpoint(path, data):
    draft = path.with_suffix(".tmp")
    draft.write_text(json.dumps(data, indent=2) + "\n")
    draft.replace(path)


def prepare(args):
    # Resolve Blender's linked files after loading the scene. The digest of
    # the blend alone cannot detect an edited texture at the same path.
    files = {args.source.resolve()}
    if args.hdri:
        files.add(args.hdri.resolve())
    for name in bpy.utils.blend_paths(absolute=True, packed=False):
        if name and Path(name).is_file():
            files.add(Path(name).resolve())
    options = {k: str(v) for k, v in vars(args).items() if k not in ("out", "resume")}
    manifest = {"version": 1, "blender": bpy.app.version_string, "options": options,
                "inputs": {str(p): digest(p) for p in sorted(files)}}
    path = args.out / ".cycles.json"
    if args.out.exists():
        if not args.resume or not path.is_file() or json.loads(path.read_text()) != manifest:
            raise ValueError("Unfinished shot exists. Use --resume with identical inputs or a new output.")
    else:
        args.out.mkdir()
        checkpoint(path, manifest)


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
    if args.passes:
        if render.use_motion_blur:
            raise ValueError("Disable camera motion blur to export unbiased motion vectors")
        layer = bpy.context.view_layer
        layer.use_pass_z = layer.use_pass_normal = layer.use_pass_vector = True
        layer.use_pass_object_index = layer.use_pass_ambient_occlusion = True
        layer.use_pass_emit = True
        # Preserve authored pass indices and assign unused IDs to the rest.
        objects = sorted((o for o in layer.objects if o.type in
                          {"MESH", "CURVE", "FONT", "SURFACE", "META", "VOLUME"}),
                         key=lambda obj: obj.name_full)
        used = {o.pass_index for o in objects}
        free = iter(i for i in range(1, 32768) if i not in used)
        for obj in objects:
            if not obj.pass_index:
                obj.pass_index = next(free)
    if args.transparent:
        render.film_transparent = True
    if args.denoise:
        scene.cycles.use_denoising = True
        scene.cycles.denoiser = "OPENIMAGEDENOISE"
    if args.tiles:
        scene.cycles.use_auto_tile = True
        scene.cycles.tile_size = args.tiles
    if args.region:
        render.use_border = True
        render.use_crop_to_border = False
        render.border_min_x, render.border_min_y, render.border_max_x, render.border_max_y = args.region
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
    prepare(args)
    if args.passes:
        checkpoint(args.out / "passes.json", {
            "layer": layer.name,
            "objects": {obj.name_full: obj.pass_index for obj in objects},
        })
    reused = 0
    for i, frame in enumerate(range(first, last + 1), 1):
        files = [args.out / f"shot_{i:04}.png"]
        if args.exr:
            files.append(args.out / f"linear_{i:04}.exr")
        if args.passes:
            files.append(args.out / f"passes_{i:04}.exr")
        stamp = args.out / f".frame_{i:04}.json"
        if stamp.exists() and all(f.is_file() for f in files):
            if json.loads(stamp.read_text()) == [digest(f) for f in files]:
                reused += 1
                continue
        scene.frame_set(frame)
        bpy.ops.render.render()
        result = bpy.data.images["Render Result"]
        if args.passes:
            settings.file_format = "OPEN_EXR_MULTILAYER"
            settings.color_depth = "32"
            result.save_render(str(files[-1]), scene=scene)
        if args.exr:
            settings.file_format = "OPEN_EXR"
            settings.color_depth = "16"
            result.save_render(str(args.out / f"linear_{i:04}.exr"), scene=scene)
        settings.file_format = "PNG"
        settings.color_depth = "8"
        result.save_render(str(files[0]), scene=scene)
        checkpoint(stamp, [digest(f) for f in files])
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
    checkpoint(args.out / "project.json", project)
    return {"devices": devices, "frames": last-first+1, "reused": reused,
            "view": scene.view_settings.view_transform, "denoise": scene.cycles.use_denoising}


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
    parser.add_argument("--passes", action="store_true", help="Export 32-bit multilayer EXR and object indices")
    parser.add_argument("--exr", action="store_true")
    parser.add_argument("--resume", action="store_true", help="Reuse verified frames in the partial directory")
    parser.add_argument("--denoise", action="store_true", help="Use Open Image Denoise")
    parser.add_argument("--tiles", type=int, help="Cycles tile size in pixels")
    parser.add_argument("--region", type=float, nargs=4, metavar=("LEFT","BOTTOM","RIGHT","TOP"))
    args = parser.parse_args()
    if args.tiles is not None and not 8 <= args.tiles <= 65536:
        parser.error("--tiles must be between 8 and 65536")
    if args.region:
        x, y, right, top = args.region
        if not (0 <= x < right <= 1 and 0 <= y < top <= 1):
            parser.error("--region needs ordered bounds between 0 and 1")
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
    args.out = dest.with_name(dest.name + ".partial")
    report = bake(args)
    args.out.rename(dest)
    report["output"] = str(dest / "project.json")
    print(json.dumps(report), flush=True)


if __name__ == "__main__":
    main()
