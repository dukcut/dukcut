// bun sdk/typescript/examples/orrery.ts target/phase13
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Mesh, Object3d, Project } from "../src/index.js";
import { score } from "./score.js";

const tau = 2 * Math.PI;

// Original linear studio panorama with luminous panels above display white.
function studio() {
  const w = 512, h = 256;
  const rgb = Buffer.alloc(4 * w * h);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const u = (x + 0.5) / w - 0.5, v = (y + 0.5) / h - 0.5;
      const panel = (a: number, b: number, sx: number, sy: number) =>
        Math.exp(-(((u - a) / sx) ** 8 + ((v - b) / sy) ** 8));
      const white = 11 * panel(-0.32, -0.19, 0.057, 0.096)
        + 5 * panel(0.44, -0.27, 0.12, 0.018);
      const blue = 6 * panel(-0.19, 0, 0.008, 0.25);
      const gold = 8 * panel(0.23, -0.04, 0.012, 0.24)
        + 2 * panel(0.34, 0.13, 0.04, 0.014);
      const glow = Math.exp(-(((u + 0.055) / 0.079) ** 2 + ((v - 0.04) / 0.11) ** 2));
      const r = 0.006 + 0.033 * glow + white + gold + blue * 0.1;
      const g = 0.01 + 0.19 * glow + white + gold * 0.48 + blue * 0.6;
      const b = 0.024 + 0.32 * glow + white + gold * 0.16 + blue;
      const e = 1 + Math.floor(Math.log2(Math.max(r, g, b)));
      const scale = 2 ** (8 - e);
      rgb.set([r * scale, g * scale, b * scale, e + 128], 4 * (y * w + x));
    }
  }
  return Buffer.concat([
    Buffer.from(`#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y ${h} +X ${w}\n`), rgb,
  ]);
}

function ring(radius: number, tube: number): Mesh {
  const m: Mesh = { vertices: [], triangles: [], normals: [], uv: [] };
  const steps = 128, sides = 12;
  for (let i = 0; i <= steps; i++) {
    const a = tau * i / steps;
    for (let j = 0; j <= sides; j++) {
      const b = tau * j / sides, r = radius + tube * Math.cos(b);
      const k = m.vertices.length;
      m.vertices.push([r * Math.cos(a), r * Math.sin(a), tube * Math.sin(b)]);
      m.normals!.push([Math.cos(a) * Math.cos(b), Math.sin(a) * Math.cos(b), Math.sin(b)]);
      m.uv!.push([i / steps, j / sides]);
      if (i && j) m.triangles.push([k - sides - 2, k - 1, k], [k - sides - 2, k, k - sides - 1]);
    }
  }
  return m;
}

const copper = { metallic: 0.94, roughness: 0.27, anisotropy: 0.85, clearcoat: 0.35 };
const objects: Object3d[] = [
  { kind: "sphere", size: [1.05, 1.05, 1.05], color: "#81e6ff",
    material: { transmission: 0.99, ior: 1.48, roughness: 0.06, clearcoat: 0.45 } },
  { kind: "mesh", mesh: ring(0.89, 0.026), color: "#ffbc72", material: copper,
    tilt: [{ t: 0, v: [69, -42], ease: "in_out_sine" }, { t: 6, v: [75, 42] }] },
  { kind: "mesh", mesh: ring(1.04, 0.01), color: "#ffcb91", material: copper,
    tilt: [{ t: 0, v: [55, 38], ease: "in_out_sine" }, { t: 6, v: [54, -38] }] },
  { kind: "sphere", parent: 1, position: [0.89, 0], size: [0.19, 0.19, 0.19],
    color: "#e48645", material: copper },
  { kind: "sphere", parent: 2, position: [-1.04, 0], size: [0.26, 0.26, 0.26],
    color: "#036a78", material: { roughness: 0.32, clearcoat: 1, clearcoat_roughness: 0.09 } },
];
export const orrery: Project = {
  version: 1, output: { width: 1920, height: 1080, fps: 24 },
  assets: { music: { path: "score.wav" } },
  tracks: [
    { kind: "video", id: "studio", clips: [{ id: "orrery", start: 0, duration: 6,
      scene: { objects, pixel_shading: true,
        camera: { focal_mm: 42, depth: [{ t: 0, v: -2.6, ease: "in_out_sine" }, { t: 6, v: -1.92 }] },
        lighting: {
          environment: { path: "studio.hdr", intensity: 0.86, background: true,
            rotation: [{ t: 0, v: -13 }, { t: 6, v: 15 }] },
          color: "#fff3da", direction: [-0.65, -0.65, -0.5], intensity: 1.3,
          indirect: { radius: 4, reflections: 0.95 },
          ambient: 0.015, bloom: 0.2, highlight_rolloff: 0.67,
        },
      },
    }] },
    { kind: "audio", id: "sound", clips: [
      { id: "cue", asset: "music", start: 0, duration: 6, in: 8, fade_out: 0.6 },
    ] },
  ],
};

if (import.meta.main) {
  const dir = process.argv[2] ?? "target/phase13";
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "studio.hdr"), studio());
  writeFileSync(join(dir, "score.wav"), score());
  writeFileSync(join(dir, "project.json"), JSON.stringify(orrery));
  const preview = structuredClone(orrery);
  Object.assign(preview.output, { width: 960, height: 540 });
  writeFileSync(join(dir, "preview.json"), JSON.stringify(preview));
}
