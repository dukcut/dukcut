"""Measure cumulative composition costs on the globe example, without cache."""
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile


def variant(level):
    project = json.loads(source)
    project["output"].update(width=320, height=180)
    scene = project["tracks"][0]["clips"][0]["scene"]
    globe = scene["objects"][0]
    if level == 0:
        del globe["material"]
    elif level == 1:
        del globe["material"]["shader"]
    scene["lighting"]["shadows"] = level >= 3
    if level < 4:
        scene["lighting"]["bloom"] = 0
    return project


source = subprocess.check_output(["bun", "sdk/typescript/examples/globe.ts"])
labels = ["geometry + wire", "+ lighting", "+ shader", "+ shadows", "+ bloom"]
samples = [[] for _ in labels]
with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / "project.json"
    for run in range(5):
        for i in range(len(labels)):
            level = (run + i) % len(labels)
            path.write_text(json.dumps(variant(level)))
            report = json.loads(subprocess.check_output(
                [sys.argv[1], "bench", path, "--workers", "1", "--json", "--range", "2:2.5"],
                env={**os.environ, "RAYON_NUM_THREADS": "1"},
            ))
            samples[level].append(1000 * report["stages"]["compose"] / report["frames"])
for label, times in zip(labels, samples):
    print(f"{label}: {statistics.median(times):.2f} ms/frame")
