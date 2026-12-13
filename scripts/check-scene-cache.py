"""Exercise progressive drafts and lossless scene reuse after a title edit."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path, help="New directory for the benchmark")
    args = parser.parse_args()
    args.output.mkdir(parents=True)
    project = args.output / "project.json"
    title = {"content": "Órbita", "size": 0.085, "color": "#ebfff8"}
    scene = {
        "lighting": {"intensity": 2, "bloom": 0.3},
        "objects": [
            {"kind": "sphere", "position": [0.16, 0], "size": [0.62]*3,
             "material": {"metallic": 0.35, "rim": 0.55, "rim_color": "#72efdc"},
             "color": "#0c6199"},
            {"kind": "sphere", "size": [0.74]*3, "wire": 1,
             "wire_color": "#98e9fb", "opacity": 0.25,
             "position": [0.16, 0], "tilt": [{"t": 0, "v": [18, 0]}, {"t": 1, "v": [18, 90]}]},
        ],
    }
    data = {
        "version": 1, "output": {"width": 1920, "height": 1080, "fps": 24, "background": "#061329"},
        "tracks": [
            {"kind": "video", "id": "planet", "clips": [
                {"id": "world", "scene": scene, "start": 0, "duration": 1}]},
            {"kind": "video", "id": "label", "clips": [
                {"id": "title", "text": title, "start": 0, "duration": 1, "position": [-0.5, 0]}]},
        ],
    }

    def render(name, *flags):
        project.write_text(json.dumps(data, indent=2), encoding="utf8")
        output = args.output / (name + ".mp4")
        result = subprocess.check_output([args.binary.resolve(), "--json", "render",
                                          project, "-o", output, *flags])
        report = json.loads(result)
        print(json.dumps(report), flush=True)
        return report, hashlib.sha256(output.read_bytes()).digest()

    render("progressive", "--progressive", "--range", "0:0.125")
    for side in (360, 540, 720):
        assert (args.output / f"progressive.draft-{side}.mp4").is_file()
    data["output"].update(width=960, height=540)
    first, first_hash = render("initial")
    title["content"] = "Atmósfera"
    edited, edited_hash = render("edited")
    cold, cold_hash = render("uncached", "--no-cache")
    assert first["scene_cache_hits"] == cold["scene_cache_hits"] == 0
    assert edited["cached_frames"] == 0 and edited["scene_cache_hits"] == 24
    assert first_hash != edited_hash == cold_hash


if __name__ == "__main__":
    main()
