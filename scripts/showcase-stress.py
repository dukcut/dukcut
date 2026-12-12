"""Sample Linux RSS while rendering four complete passes without piece reuse."""
import json
import os
from pathlib import Path
import subprocess
import sys

binary, project = map(Path, sys.argv[1:])
output = project.with_name("stress.mp4")
command = [binary.resolve(), "render", project, "--no-cache", "--workers", "2",
           "--scale", "0.25", "--progress", "--json", "-o", output]
peaks = [0] * 4
times = [None] * 4
with subprocess.Popen(command, stdout=subprocess.PIPE, text=True,
                      env={**os.environ, "RAYON_NUM_THREADS": "3"}) as proc:
    for line in proc.stdout:
        event = json.loads(line)
        if event["event"] == "plan":
            print(line.strip(), flush=True)
            assert event["encode_frames"] == 2880, "stress shots must be unique"
        if event["event"] == "progress" and event["stage"] == "pieces":
            done = int(event["done"])
            group = min(done // 720, 3)
            try:
                status = Path(f"/proc/{proc.pid}/status").read_text()
            except FileNotFoundError:
                continue
            for row in status.splitlines():
                if row.startswith("VmRSS:"):
                    peaks[group] = max(peaks[group], int(row.split()[1]))
            times[group] = event["t"]
        if event["event"] in ("done", "failed"):
            print(line.strip())
    if proc.wait() or event.get("encoded_frames") != 2880 or not all(peaks):
        raise SystemExit("Expected 2,880 uncached frames and four RSS samples")
print(json.dumps(dict(peak_rss_kib=peaks, last_sample_seconds=times)))
