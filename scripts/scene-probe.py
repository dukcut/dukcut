"""Optional headless OpenGL reference for the native triangle renderer.

Run with uv run --with moderngl --with pillow scripts/scene-probe.py target/debug/dukcut
"""
import json
from pathlib import Path
import struct
import subprocess
import sys
if sys.platform != "win32":
    import resource
import tempfile
import time

import moderngl
from PIL import Image, ImageChops, ImageStat

size = (640, 360)
ctx = moderngl.create_standalone_context(**({"backend": "egl"} if sys.platform == "linux" else {}))
program = ctx.program(vertex_shader="""#version 330
in vec3 point;
void main() {
    float z = 1.0 + point.z;
    gl_Position = vec4(point.x * 2.0 * 360.0 / 640.0, -2.0 * point.y, z - 0.02, z);
}
""", fragment_shader="""#version 330
uniform float shade;
out vec4 color;
void main() { color = vec4(vec3(shade), 1.0); }
""")
ctx.enable(moderngl.DEPTH_TEST)
target = ctx.simple_framebuffer(size, samples=4)
result = ctx.simple_framebuffer(size)
target.use()
objects, draws = [], []
for depth, gray in [(0.25, 255), (-0.25, 100)]:
    vertices = [[-0.52, 0.26, depth], [0.52, 0.26, -depth], [0, -0.36, 0]]
    objects.append(dict(kind="mesh", color="#" + f"{gray:02x}" * 3,
                        mesh=dict(vertices=vertices, triangles=[[0, 1, 2]])))
    vbo = ctx.buffer(b"".join(struct.pack("fff", *v) for v in vertices))
    draws.append((ctx.simple_vertex_array(program, vbo, "point"), gray / 255))


def frame():
    target.clear()
    for vao, color in draws:
        program["shade"].value = color
        vao.render()
    ctx.copy_framebuffer(result, target)
    return result.read(components=3)


frame()
start = time.perf_counter()
for _ in range(30):
    raw = frame()
print(ctx.info["GL_RENDERER"], "GL incl. readback ms/frame", (time.perf_counter()-start)*1000/30)
gpu = Image.frombytes("RGB", size, raw).transpose(Image.Transpose.FLIP_TOP_BOTTOM)
with tempfile.TemporaryDirectory() as tmp:
    project = Path(tmp) / "scene.json"
    png = project.with_suffix(".png")
    clip = dict(id="cross", scene=dict(objects=objects), start=0, duration=1)
    project.write_text(json.dumps(dict(version=1, output=dict(width=size[0], height=size[1], fps=30),
                                      tracks=[dict(id="v", kind="video", clips=[clip])])))
    subprocess.run([sys.argv[1], "frame", project, "--at", "0", "-o", png], check=True)
    diff = ImageChops.difference(Image.open(png).convert("RGB"), gpu)
    error = max(ImageStat.Stat(diff).mean)
    print("max channel mean absolute error", error)
    if error > 1:
        raise SystemExit("expected at most one level of average error per channel")
    report = json.loads(subprocess.check_output(
        [sys.argv[1], "bench", project, "--json", "--workers", "1"]))
    print("CPU compositor ms/frame", 1000 * report["stages"]["compose"] / report["frames"])
    if sys.platform != "win32":
        print("Peak RSS (driver process, largest child)",
          resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,
          resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss)
