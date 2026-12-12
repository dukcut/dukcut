"""Exercise the shipped CLI on the showcase from an empty directory."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[1]
binary = Path(sys.argv[1]).resolve(strict=True)
os.environ.pop("DISPLAY", None)
os.environ.pop("WAYLAND_DISPLAY", None)
os.environ["RAYON_NUM_THREADS"] = "3"


def cli(*args):
    result = subprocess.run([binary, "--json", *args], capture_output=True)
    if result.returncode:
        raise RuntimeError((args, result.stdout, result.stderr))
    return json.loads(result.stdout)


def cancel():
    # Send Ctrl-Break to this child only, including on a service runner.
    flags = 0
    stop = signal.SIGINT
    if os.name == "nt":
        import ctypes

        kernel = ctypes.windll.kernel32
        if not kernel.GetConsoleCP() and not kernel.AllocConsole():
            raise ctypes.WinError()
        flags = subprocess.CREATE_NEW_PROCESS_GROUP
        stop = signal.CTRL_BREAK_EVENT
    destination = Path("cancel.mp4")
    destination.write_bytes(b"previous export")
    command = [binary, "render", "project.json", "--no-cache", "--workers", "1",
               "--progress", "--json", "-o", destination]
    with subprocess.Popen(command, stdout=subprocess.PIPE, creationflags=flags) as child:
        try:
            for line in child.stdout:
                event = json.loads(line)
                if event.get("stage") == "pieces" and event["event"] == "progress":
                    child.send_signal(stop)
                    break
            rest, _ = child.communicate(timeout=60)
            assert child.returncode in (130, 143), child.returncode
            assert json.loads(rest.splitlines()[-1])["event"] == "cancelled"
            assert destination.read_bytes() == b"previous export"
        finally:
            if child.poll() is None:
                child.kill()


def check():
    subprocess.run(["bun", root / "sdk/typescript/examples/showcase.ts", "."], check=True)
    project = Path("project.json")
    checked_in = root / "examples/showcase/project.json"
    assert json.loads(project.read_bytes()) == json.loads(checked_in.read_bytes()), "stale JSON example"
    shutil.copyfile(checked_in, project)
    assert cli("validate", project)["summary"]["frames"] == 720
    assert cli("validate", "stress.json")["summary"]["frames"] == 2880
    for name, at in [("square", 19), ("vertical", 3)]:
        cli("frame", project, "--at", str(at), "--variant", name, "-o", name + ".png")
        assert Path(name + ".png").read_bytes().startswith(b"\x89PNG")
    cli("render", project, "--preview", "--range", "8.5:9.5", "-o", "preview.mp4")
    assert cli("probe", "preview.mp4")["video"]["width"] == 480
    cancel()
    unavailable = next((e for e in cli("encoders")["encoders"]
                        if e["codec"] == "h264" and not e["available"]), None)
    if unavailable:
        name = unavailable["kind"]
        result = subprocess.run([binary, "render", project, "--json", "--encoder", name,
                                 "--range", "0:1", "-o", "missing.mp4"], capture_output=True)
        assert result.returncode and name in json.loads(result.stdout)["error"], result
    for warm in [False, True]:
        result = cli("render", project, "--workers", "2", "--crf", "16", "-o", "showcase.mp4")
        print(result, flush=True)
        assert result["frames"] == 720 and result["cached_frames"] == (720 if warm else 0)
        video = cli("probe", "showcase.mp4")
        assert abs(video["duration"] - 30) < 0.05 and len(video["chapters"]) == 6
        assert video["video"]["width"] == 960 and video["audio"]["codec"] == "aac"
        cli("frame", project, "--at", "18.5", "-o", "fish.png")
        digest = hashlib.sha256(Path("fish.png").read_bytes()).digest()
        if warm:
            assert digest == cold
        cold = digest


with tempfile.TemporaryDirectory() as directory:
    old = Path.cwd()
    try:
        os.chdir(directory)
        check()
    finally:
        os.chdir(old)
