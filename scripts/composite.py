"""Composite scene-linear EXR layers and deliver a graded Dukcut image sequence."""
import argparse
import json
import tempfile
from fractions import Fraction
from importlib.util import find_spec
from pathlib import Path

import cv2
import numpy as np
import OpenEXR
import PyOpenColorIO as ocio


def fields(obj, names):
    if not isinstance(obj, dict):
        raise ValueError("Expected a JSON object")
    unknown = obj.keys() - set(names.split())
    if unknown:
        raise ValueError(f"Unknown settings: {sorted(unknown)}")


def number(obj, key, low=0, high=1, default=0):
    value = obj.get(key, default)
    if type(value) not in (float, int) or not low <= value <= high:
        raise ValueError(f"{key} must be between {low} and {high}")
    return float(value)


def sequence(root, pattern, frame):
    name = pattern.replace("%04d", f"{frame:04}").replace("%d", str(frame))
    if "%" in name:
        raise ValueError("Sequence paths support %04d and %d")
    return (root / name).resolve(strict=True)


def read(path):
    with OpenEXR.File(str(path), separate_channels=True) as image:
        if len(image.parts) != 1:
            raise ValueError(f"Expected a single-part EXR in {path}")
        return {name: c.pixels for name, c in image.channels().items()}


class Passes:
    def __init__(self, channels, layer):
        self.channels = channels
        if layer is None:
            layers = [n.removesuffix(".Combined.R") for n in channels if n.endswith(".Combined.R")]
            if len(layers) > 1:
                raise ValueError("Choose a layer for this multilayer EXR")
            layer = layers[0] if layers else ""
        self.prefix = layer + "." if layer else ""

    def get(self, name, keys):
        prefix = self.prefix + (name + "." if name else "")
        planes = []
        for key in keys:
            channel = prefix + key
            if channel not in self.channels:
                raise ValueError(f"Missing EXR channel {channel}. Bake with --passes")
            planes.append(self.channels[channel])
        values = np.stack(planes, axis=-1).astype(np.float32, copy=False)
        if not np.isfinite(values).all():
            if name != "Depth":
                raise ValueError(f"Non-finite values in {prefix}")
            np.nan_to_num(values, copy=False, nan=1e10, posinf=1e10, neginf=1e10)
        return values

    def color(self, name):
        if name == "Combined" and not self.prefix:
            name = ""
        alpha = self.prefix + (name + "." if name else "") + "A"
        if alpha in self.channels:
            return self.get(name, "RGBA")
        rgb = self.get(name, "RGB")
        coverage = self.channels.get(self.prefix + "Combined.A")
        if coverage is None:
            coverage = np.ones(rgb.shape[:2], np.float32)
        return np.dstack((rgb, coverage))


def blur(a, sigma):
    # Limit kernel cost at large radii by building a smaller working image.
    h, w = a.shape[:2]
    factor = max(1, int(sigma / 4))
    if factor > 1:
        a = cv2.resize(a, (max(1, w // factor), max(1, h // factor)), interpolation=cv2.INTER_AREA)
    result = cv2.GaussianBlur(a, (0, 0), sigma / factor)
    if factor > 1:
        result = cv2.resize(result, (w, h))
    return result


def defocus(image, z, focus, radius):
    # Signed thin-lens circle of confusion. Normalize each side of focus
    # separately to avoid pulling near silhouettes into a blurred background.
    coc = np.clip(1 - focus / np.maximum(z, 1e-5), -1, 1)
    result = image.copy()
    for sign in (-1, 1):
        amount = np.maximum(coc * sign, 0)
        if not amount.any():
            continue
        mask = (coc * sign >= 0).astype(np.float32)
        previous = image
        for i in range(1, 5):
            sigma = max(0.1, radius * i / 8)
            current = blur(image * mask, sigma) / np.maximum(blur(mask, sigma)[:, :, None], 1e-6)
            blend = np.clip(amount * 4 - i + 1, 0, 1)
            result += blend * (current - previous)
            previous = current
    return result


def motion(image, vectors, shutter):
    y, x = np.indices(image.shape[:2], dtype=np.float32)
    total = image.copy()
    # Cycles stores the backward displacement and negated forward displacement
    # in pixels, with Y pointing up. Sample an exposure centered on the frame.
    for offset, sign in ((0, 1), (2, -1)):
        dx, dy = np.moveaxis(vectors[:, :, offset:offset+2], -1, 0)
        for i in range(1, 5):
            t = sign * shutter * i / 9
            total += cv2.remap(image, x + dx*t, y - dy*t, cv2.INTER_LINEAR,
                               borderMode=cv2.BORDER_REPLICATE)
    return total / 9


def finish(image, settings):
    rgb = image[:, :, :3]
    alpha = image[:, :, 3:4]
    h, w = alpha.shape[:2]
    bloom = number(settings, "bloom", high=3)
    flare = number(settings, "flare")
    if bloom or flare:
        peak = np.maximum(rgb.max(axis=2, keepdims=True), 1e-6)
        threshold = number(settings, "threshold", high=65504, default=1)
        bright = rgb * np.maximum(1 - threshold / peak, 0)
        added = np.zeros_like(rgb)
        if bloom:
            for scale, weight in ((0.004, 0.50), (0.018, 0.32), (0.07, 0.18)):
                added += blur(bright, max(0.5, h*scale)) * (bloom*weight)
        if flare:
            source = blur(bright, max(1, h*0.014))
            for k, tint in ((-0.55, [0.45, 0.8, 1]), (-1.3, [1, 0.6, 0.3])):
                matrix = cv2.getRotationMatrix2D(((w-1)/2, (h-1)/2), 0, k)
                added += cv2.warpAffine(source, matrix, (w, h)) * (np.array(tint, 'f') * flare)
        rgb += added
        alpha += (1 - alpha) * np.minimum(added.max(axis=2, keepdims=True), 1)
    pixels = number(settings, "aberration", high=32)
    if pixels:
        original_alpha = image[:, :, 3].copy()
        # Red and blue diverge radially. Preserve the center and expand coverage.
        for channel, shift in ((0, pixels), (2, -pixels)):
            scale = 1 + shift / np.hypot((w-1)/2, (h-1)/2)
            matrix = cv2.getRotationMatrix2D(((w-1)/2, (h-1)/2), 0, scale)
            rgb[:, :, channel] = cv2.warpAffine(rgb[:, :, channel], matrix, (w, h),
                                                borderMode=cv2.BORDER_REPLICATE)
            coverage = cv2.warpAffine(original_alpha, matrix, (w, h), borderMode=cv2.BORDER_REPLICATE)
            image[:, :, 3] = np.maximum(image[:, :, 3], coverage)


def compose(root, spec, frame):
    merged = None
    previous = None
    for layer in spec["layers"]:
        fields(layer, "source layer pass mode opacity objects gain ao light focus radius shutter")
        path = sequence(root, layer["source"], frame)
        if path != previous:
            channels = read(path)
            previous = path
        passes = Passes(channels, layer.get("layer"))
        image = passes.color(layer.get("pass", "Combined"))
        h, w = image.shape[:2]
        if min(w, h) < 2 or w % 2 or h % 2:
            raise ValueError("Dukcut needs even image dimensions of at least two pixels")
        if merged is not None and merged.shape != image.shape:
            raise ValueError("Layers must have the same resolution")
        rgb = image[:, :, :3]
        rgb *= number(layer, "gain", high=64, default=1)
        ao = number(layer, "ao")
        if ao:
            occlusion = passes.get("AO", "RGB").clip(0, 1)
            surface = passes.get("Depth", "Z") < 1e9
            rgb *= 1 - ao * surface * (1 - occlusion)
        if "light" in layer:
            direction = np.asarray(layer["light"], np.float32)
            if direction.shape != (3,) or not np.isfinite(direction).all() or not 0 < np.linalg.norm(direction) <= 8:
                raise ValueError("light must be a nonzero XYZ vector of length up to 8")
            rgb *= 1 + np.maximum(passes.get("Normal", "XYZ") @ direction, 0)[:, :, None]
        if "objects" in layer:
            ids = layer["objects"]
            if not isinstance(ids, list) or not ids or not all(type(i) is int and i >= 0 for i in ids):
                raise ValueError("objects needs a list of integer pass IDs")
            image *= np.isin(passes.get("IndexOB", "X"), ids)
        if "focus" in layer or "radius" in layer:
            focus = number(layer, "focus", 1e-6, 1e9)
            radius = number(layer, "radius", 0.01, 128)
            image = defocus(image, passes.get("Depth", "Z"), focus, radius)
        shutter = number(layer, "shutter")
        if shutter:
            image = motion(image, passes.get("Vector", "XYZW"), shutter)
        image *= number(layer, "opacity", default=1)
        mode = layer.get("mode", "over")
        if mode not in ("over", "add"):
            raise ValueError(f"Unknown mode {mode}")
        if merged is None:
            merged = image
        elif mode == "over":
            merged *= 1 - image[:, :, 3:4]
            merged += image
        else:
            merged[:, :, :3] += image[:, :, :3]
            merged[:, :, 3] = np.maximum(merged[:, :, 3], image[:, :, 3])
    merged[:, :, :3] *= 2 ** number(spec, "exposure", -20, 20)
    finish(merged, spec)
    if not np.isfinite(merged).all():
        raise ValueError("Non-finite composite")
    return merged


def processors(root, spec):
    if "config" in spec:
        path = (root / spec["config"]).resolve(strict=True)
    else:
        bpy = find_spec("bpy")
        if not bpy:
            raise ValueError("Install bpy or supply an OCIO config")
        path, = Path(bpy.origin).parent.glob("*/datafiles/colormanagement/config.ocio")
    config = ocio.Config.CreateFromFile(str(path))
    display = spec.get("display", "sRGB")
    view = spec.get("view", "AgX")
    transform = config.getProcessor(ocio.ROLE_SCENE_LINEAR, display, view, ocio.TRANSFORM_DIR_FORWARD)
    lut = None
    if "lut" in spec:
        path = (root / spec["lut"]).resolve(strict=True)
        if path.suffix.lower() != ".cube":
            raise ValueError("Expected a .cube LUT")
        lut = config.getProcessor(ocio.FileTransform(src=str(path))).getDefaultCPUProcessor()
    elif "lut_mix" in spec:
        raise ValueError("lut_mix requires lut")
    return transform.getDefaultCPUProcessor(), lut


def deliver(image, processor, lut, spec, frame):
    alpha = image[:, :, 3:4].clip(0, 1)
    rgb = np.ascontiguousarray(image[:, :, :3] / np.maximum(alpha, 1e-6))
    processor.applyRGB(rgb)
    if lut is not None:
        graded = rgb.copy()
        lut.applyRGB(graded)
        rgb += number(spec, "lut_mix", default=1) * (graded - rgb)
    grain = number(spec, "grain", high=0.25)
    if grain:
        noise = np.random.default_rng(frame).standard_normal(alpha.shape, dtype=np.float32)
        rgb += noise * grain * np.sqrt(np.maximum(rgb * (1-rgb), 0))
    if not np.isfinite(rgb).all():
        raise ValueError("Non-finite display colors")
    rgb[alpha[:, :, 0] == 0] = 0
    return np.rint(np.dstack((rgb[:, :, ::-1], alpha)).clip(0, 1)*65535).astype(np.uint16)


def run(recipe, out):
    spec = json.loads(recipe.read_text(encoding="utf8"))
    fields(spec, "layers first last fps config display view exposure bloom threshold flare aberration grain lut lut_mix")
    if not isinstance(spec.get("layers"), list) or not spec["layers"]:
        raise ValueError("At least one layer is required")
    first, last = spec.get("first", 1), spec["last"]
    if type(first) is not int or type(last) is not int or not 0 <= first <= last:
        raise ValueError("Expected an inclusive integer frame range")
    fps = Fraction(str(spec["fps"]))
    if fps <= 0:
        raise ValueError("fps must be positive")
    root = recipe.parent
    processor, lut = processors(root, spec)
    dimensions = None
    transparent = False
    for i, frame in enumerate(range(first, last+1), 1):
        image = compose(root, spec, frame)
        h, w = image.shape[:2]
        if dimensions is not None and dimensions != (w, h):
            raise ValueError("Resolution changed during sequence")
        dimensions = w, h
        transparent |= bool((image[:, :, 3] < 1).any())
        with OpenEXR.File({}, {"RGBA": image}) as master:
            master.write(str(out / f"linear_{i:04}.exr"))
        pixels = deliver(image, processor, lut, spec, frame)
        if not cv2.imwrite(str(out / f"shot_{i:04}.png"), pixels):
            raise OSError("Failed writing composite")
    count = last - first + 1
    rate = str(fps) if fps.denominator != 1 else int(fps)
    project = {"version": 1, "output": {"width": w, "height": h, "fps": rate},
               "assets": {"shot": {"path": "shot_%04d.png", "fps": rate}},
               "tracks": [{"kind": "video", "id": "composite", "clips": [
                   {"id": "shot", "asset": "shot", "start": 0, "duration": float(count/fps)}]}]}
    if transparent:
        project["output"]["background"] = "transparent"
    (out / "project.json").write_text(json.dumps(project, indent=2) + "\n")
    return {"frames": count, "view": spec.get("view", "AgX"), "width": w, "height": h}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("recipe", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    dest = args.out.resolve()
    if dest.exists():
        parser.error("Choose a new directory")
    dest.parent.mkdir(parents=True, exist_ok=True)
    cv2.setNumThreads(2)
    with tempfile.TemporaryDirectory(dir=dest.parent) as staging:
        report = run(args.recipe.resolve(strict=True), Path(staging))
        Path(staging).rename(dest)
    report["output"] = str(dest / "project.json")
    print(json.dumps(report))


if __name__ == "__main__":
    main()
