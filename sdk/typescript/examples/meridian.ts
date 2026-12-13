// A single continuous take from orbit to street level.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type {
  Camera,
  Key,
  Mesh,
  Object3d,
  Point3,
  Project,
  Scene,
} from "../src/index.js";
import { project as globe } from "./globe.js";
import { score } from "./score.js";

const seconds = 12;
const planet = structuredClone(globe.tracks[0]!.clips[0]!.scene!.objects[0]!);
planet.position = [0, 64];
planet.size = [128, 128, 128];
planet.tilt = [-65, 0];
planet.wire = 0;
planet.material!.shader = planet.material!.shader!.slice(0, 17);
planet.material!.rim = 1.5;
planet.material!.rim_color = "#66b9fa";
planet.material!.emission = 0.18;
const objects: Object3d[] = [planet];

function mesh(): Mesh {
  return { vertices: [], triangles: [] };
}
function quad(m: Mesh, a: Point3, b: Point3, c: Point3, d: Point3) {
  const n = m.vertices.length;
  m.vertices.push(a, b, c, d);
  m.triangles.push([n, n + 1, n + 2], [n, n + 2, n + 3]);
}
function strip(m: Mesh, x: number, z: number, w: number, d: number, y: number) {
  quad(
    m,
    [x - w, y, z - d],
    [x + w, y, z - d],
    [x + w, y, z + d],
    [x - w, y, z + d],
  );
}
const streets = mesh(),
  gold = mesh(),
  cool = mesh(),
  glass = mesh(),
  roof = mesh(),
  land = mesh();
let seed = 19;
function random() {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
  return seed / 4294967296;
}

// Each block follows the local tangent of the planet near its north pole.
for (let j = -8; j <= 12; j++)
  for (let i = -7; i <= 7; i++) {
    if (i === 0 || Math.hypot(i / 8, j / 13) > 1 + random() * 0.1) continue;
    const x = i * 0.128,
      z = j * 0.138;
    const base = (x * x + z * z) / 128 - 0.006;
    strip(land, x, z, 0.063, 0.068, base);
    strip(streets, x - 0.062, z, 0.00065, 0.069, base - 0.001);
    strip(streets, x, z - 0.064, 0.064, 0.0007, base - 0.001);
    const height = 0.035 + random() ** 2 * 0.22 + (j > 6 ? 0.1 : 0);
    const w = 0.031 + random() * 0.022,
      d = 0.038 + random() * 0.019;
    const top = base - height;
    strip(roof, x, z, w, d, top);
    for (const sign of [-1, 1]) {
      const a = x + w * sign,
        b = z + d * sign;
      quad(
        glass,
        [x - w, top, b],
        [x + w, top, b],
        [x + w, base + 0.02, b],
        [x - w, base + 0.02, b],
      );
      quad(
        glass,
        [a, top, z - d],
        [a, top, z + d],
        [a, base + 0.02, z + d],
        [a, base + 0.02, z - d],
      );
    }
    if (Math.abs(i) > 3) continue;
    for (let y = top + 0.006; y < base - 0.006; y += 0.012) {
      const side = x - Math.sign(i) * (w + 0.0002),
        front = z - d - 0.0002;
      const m = random() < 0.65 ? gold : cool;
      for (let f = -2; f <= 2; f++) {
        const u = x + f * 0.012,
          v = z + f * 0.014;
        if (random() < 0.46)
          quad(
            m,
            [u - 0.004, y, front],
            [u + 0.004, y, front],
            [u + 0.004, y + 0.004, front],
            [u - 0.004, y + 0.004, front],
          );
        if (random() < 0.47)
          quad(
            m,
            [side, y, v - 0.005],
            [side, y, v + 0.005],
            [side, y + 0.004, v + 0.005],
            [side, y + 0.004, v - 0.005],
          );
      }
    }
  }
strip(land, 0, 0, 0.065, 1.65, -0.004);
for (const x of [-0.058, 0.058, -0.047, 0.047])
  strip(streets, x, 0, 0.00065, 1.65, -0.0045);
for (let j = -40; j <= 40; j++)
  strip(cool, 0, j * 0.04, 0.00045, 0.009, -0.0045);

function district(
  mesh: Mesh,
  color: string,
  emission: number,
  far: number,
  metallic = 0,
) {
  objects.push({
    kind: "mesh",
    mesh,
    color,
    double_sided: true,
    material: { roughness: 0.32, metallic, emission },
    visibility: { near: 0, far, fade: far * 0.28 },
  });
}
// Lower-detail suburbs bridge the planetary surface and individual buildings.
const suburbs = mesh(),
  lanes = mesh();
for (let j = -22; j <= 22; j++)
  for (let i = -23; i <= 23; i++) {
    const x = i * 0.218,
      z = j * 0.205;
    const r = Math.hypot(x, z);
    if (r > 3.5 + random() * 1.3) continue;
    const h = (x * x + z * z) / 128 - 0.002;
    const w = 0.102 + 0.007 * random();
    strip(suburbs, x, z, w, 0.101, h);
    if (random() < 0.6) strip(lanes, x - w, z, 0.0012, 0.101, h - 0.001);
    if (random() < 0.5) strip(lanes, x, z - 0.101, w, 0.0012, h - 0.001);
  }
district(suburbs, "#122239", 0.15, 33, 0.15);
district(lanes, "#ffbf77", 1.5, 33);
district(land, "#172235", 0, 15, 0.36);
district(glass, "#263c5a", 0, 13, 0.64);
district(roof, "#756767", 0, 13, 0.27);
district(streets, "#ffae5e", 2, 18);
district(gold, "#ffb66d", 1.6, 6);
district(cool, "#92ddff", 1.1, 6);

const position: Key<[number, number]>[] = [],
  depth: Key<number>[] = [],
  tilt: Key<[number, number]>[] = [];
for (let i = 0; i <= seconds * 24; i++) {
  const t = i / 24,
    u = t / seconds;
  const height = 136 * Math.exp(-1.02 * t) + 0.043;
  const z = -136 * Math.exp(-1.0 * t) - 0.85 + 1.45 * u ** 2;
  const x = 16 * Math.exp(-1.05 * t) * Math.cos(t * 0.71);
  const down = height + 64 * Math.exp(-1.8 * t);
  const ahead = Math.max(0, -z) + 0.24 + 0.6 * u ** 3;
  position.push({ t, v: [x, -height] });
  depth.push({ t, v: z + 1 });
  tilt.push({
    t,
    v: [
      (-Math.atan2(down, Math.hypot(ahead, x)) * 180) / Math.PI,
      (Math.atan2(-x, ahead) * 180) / Math.PI,
    ],
  });
}
const camera: Camera = {
  position,
  depth,
  tilt,
  near: 0.001,
  focal_mm: [
    { t: 0, v: 29, ease: "in_out" },
    { t: 8, v: 21 },
  ],
};
const scene: Scene = {
  objects,
  camera,
  lighting: {
    sky: [
      { t: 0, v: "#020619" },
      { t: 4, v: "#15335c" },
      { t: 10, v: "#265587" },
    ],
    ground: "#071329",
    direction: [0.09, -0.115, 1],
    color: "#ffbd84",
    intensity: 2.25,
    ambient: 0.15,
    atmosphere: {
      horizon: [
        { t: 0, v: "#061435" },
        { t: 4, v: "#704961" },
        { t: 9, v: "#ffad74" },
      ],
      density: [
        { t: 0, v: 0.0001 },
        { t: 2, v: 0.0005 },
        { t: 4, v: 0.012 },
        { t: 8, v: 0.17 },
        { t: 12, v: 0.32 },
      ],
      sun: [
        { t: 0, v: 0 },
        { t: 5, v: 5 },
      ],
    },
    points: [
      {
        position: [-0.04, -0.06],
        depth: [
          { t: 6, v: -0.85 },
          { t: 12, v: 0.92 },
        ],
        radius: 0.32,
        color: "#66cbff",
        intensity: 12,
      },
      {
        position: [0.05, -0.04],
        depth: 0.22,
        radius: 0.35,
        color: "#ff633b",
        intensity: 10,
      },
    ],
    bloom: 0.48,
    bloom_threshold: 0.8,
    highlight_rolloff: 0.64,
  },
};
export const meridian: Project = {
  version: 1,
  output: { width: 1920, height: 1080, fps: 24 },
  assets: { music: { path: "score.wav" } },
  tracks: [
    {
      kind: "video",
      id: "world",
      clips: [{ id: "descent", scene, start: 0, duration: seconds }],
    },
    {
      kind: "audio",
      id: "audio",
      clips: [
        { id: "cue", asset: "music", start: 0, duration: seconds, fade_out: 1 },
      ],
    },
  ],
};
if (import.meta.main) {
  const dir = process.argv[2] ?? "target/phase7";
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "score.wav"), score());
  writeFileSync(join(dir, "project.json"), JSON.stringify(meridian));
}
