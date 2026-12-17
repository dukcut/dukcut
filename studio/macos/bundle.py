"""Build an ad-hoc signed local macOS application from the locked Cargo workspaces."""
import os, plistlib, shutil, subprocess, tempfile
from pathlib import Path

root = Path(__file__).resolve().parents[1]
os.chdir(root)
run = subprocess.check_call
run(["cargo", "build", "--locked", "--bin", "dukcut"], cwd=root.parent)
run(["cargo", "build", "--locked"])
dest = root / "target/DukCut Studio.app"
with tempfile.TemporaryDirectory(dir=root / "target") as stage:
    app = Path(stage) / dest.name
    contents = app / "Contents"
    binaries = contents / "MacOS"
    libs = contents / "Frameworks"
    resources = contents / "Resources"
    for folder in (binaries, libs, resources):
        folder.mkdir(parents=True)
    info = dict(CFBundleIdentifier="dev.dukcut.studio", CFBundleName="DukCut Studio",
                CFBundleExecutable="dukcut-studio", CFBundlePackageType="APPL",
                CFBundleShortVersionString="0.1.0", CFBundleVersion="5",
                CFBundleIconFile="Studio.icns", NSHighResolutionCapable=True,
                NSPrincipalClass="NSApplication")
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    icon = Path(stage) / "Studio.iconset"
    icon.mkdir()
    run(["swift", "macos/icon.swift", icon])
    run(["iconutil", "-c", "icns", icon, "-o", resources / "Studio.icns"])
    seen = {}
    def bundle(src, dst):
        src = Path(src).resolve()
        if dst in seen:
            if seen[dst] != src:
                raise RuntimeError(f"Library collision at {dst}")
            return
        seen[dst] = src
        shutil.copyfile(src, dst)
        dst.chmod(0o755)
        changes = []
        if dst.parent == libs:
            changes += ["-id", "@rpath/" + dst.name]
        deps = subprocess.check_output(["otool", "-L", src], text=True).splitlines()[1:]
        for line in deps:
            dep = line.strip().split(" (compatibility")[0]
            if dep.startswith(("/System/", "/usr/lib/")):
                continue
            path = Path(dep.replace("@loader_path", str(src.parent)).replace("@rpath", str(src.parent)))
            if path.resolve() == src:
                continue
            if not path.is_absolute():
                raise RuntimeError(f"Unresolved dependency {dep} in {src}")
            bundle(path, libs / path.name)
            changes += ["-change", dep, "@executable_path/../Frameworks/" + path.name]
        if changes:
            subprocess.run(["install_name_tool", *changes, dst], check=True, capture_output=True)
        run(["codesign", "--force", "--sign", "-", dst], stderr=subprocess.DEVNULL)
    bundle(root / "target/debug/dukcut-studio", binaries / "dukcut-studio")
    bundle(root.parent / "target/debug/dukcut", binaries / "dukcut")
    for tool in ("ffmpeg", "ffprobe"):
        bundle(shutil.which(tool), binaries / tool)
    # Homebrew sdl2-compat uses dlopen rather than a Mach-O load command.
    if any(b"@loader_path/libSDL3.dylib" in lib.read_bytes() for lib in libs.glob("libSDL2*.dylib")):
        sdl = Path(shutil.which("ffmpeg")).parent.parent / "lib/libSDL3.dylib"
        bundle(sdl, libs / sdl.name)
    run(["codesign", "--force", "--sign", "-", app])
    run(["codesign", "--verify", "--deep", "--strict", app])
    for tool in ("ffmpeg", "ffprobe", "dukcut"):
        run([binaries / tool, "--version" if tool == "dukcut" else "-version"],
            env={"PATH": "/usr/bin:/bin"}, stdout=subprocess.DEVNULL)
    if dest.exists():
        dest.rename(Path(stage) / "previous.app")
    app.rename(dest)
    print(dest)
