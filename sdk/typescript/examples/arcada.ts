// bun sdk/typescript/examples/arcada.ts target/phase8
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { crc32, deflateSync } from "node:zlib";
import type {
  Instance,
  Mesh,
  Object3d,
  Point3,
  Project,
} from "../src/index.js";
import { score } from "./score.js";

// Linear data maps. The floor alternates stone panels and narrow brass inlays.
export function png(sample: (u: number, v: number) => Point3) {
  const size = 256;
  function word(n: number) {
    const b = Buffer.alloc(4);
    b.writeUInt32BE(n);
    return b;
  }
  function chunk(type: string, data: Buffer) {
    const body = Buffer.concat([Buffer.from(type), data]);
    return Buffer.concat([word(data.length), body, word(crc32(body))]);
  }
  const raw = Buffer.alloc(size * (1 + 3 * size));
  for (let y = 0; y < size; y++)
    for (let x = 0; x < size; x++)
      raw.set(
        sample(x / (size - 1), y / (size - 1)),
        y * (1 + 3 * size) + 1 + 3 * x,
      );
  return Buffer.concat([
    Buffer.from("89504e470d0a1a0a", "hex"),
    chunk(
      "IHDR",
      Buffer.concat([word(size), word(size), Buffer.from([8, 2, 0, 0, 0])]),
    ),
    chunk("IDAT", deflateSync(raw)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

const arches: Instance[] = [],
  columns: Instance[] = [],
  tiles: Instance[] = [],
  lamps: Instance[] = [];
for (let i = 0; i < 16; i++) {
  const z = i * 1.45;
  arches.push({ offset: [0, -0.32, z] });
  for (const side of [-1, 1]) {
    columns.push({ offset: [side * 1.42, 0.31, z] });
    lamps.push({ offset: [side * 1.265, 0.17, z - 0.12] });
  }
  for (let j = -4; j <= 4; j++)
    tiles.push({ offset: [j * 1.45, 0.96, z - 1.45] });
}

function arch(steps: number): Mesh {
  const m: Mesh = { vertices: [], triangles: [] };
  for (let i = 0; i <= steps; i++) {
    const a = (Math.PI * i) / steps;
    for (const z of [-0.16, 0.16])
      for (const r of [1.27, 1.57])
        m.vertices.push([r * Math.cos(a), -r * Math.sin(a), z]);
    if (!i) continue;
    const n = i * 4;
    for (const [a, b] of [
      [0, 1],
      [1, 3],
      [3, 2],
      [2, 0],
    ] as const)
      m.triangles.push(
        [n + a - 4, n + b - 4, n + a],
        [n + a, n + b - 4, n + b],
      );
  }
  return m;
}
const copper = {
  color: "#e39963",
  material: { metallic: 0.73, roughness: 0.28 },
};
const objects: Object3d[] = [
  {
    kind: "mesh",
    mesh: arch(64),
    instances: arches,
    double_sided: true,
    ...copper,
    lod: { simplify_below: 360, proxy: arch(18) },
  },
  { kind: "box", size: [0.3, 1.26, 0.32], instances: columns, ...copper },
  {
    kind: "box",
    size: [0.38, 0.12, 0.42],
    instances: columns,
    position: [0, 0.56],
    color: "#193349",
    material: { metallic: 0.5 },
  },
  {
    kind: "box",
    size: [0.38, 0.07, 0.42],
    instances: columns,
    position: [0, -0.59],
    color: "#ffb66d",
    material: { emission: 0.8 },
  },
  {
    kind: "plane",
    size: [1.446, 1.446, 1],
    tilt: [-90, 0],
    position: [0, 0.94],
    instances: tiles.map(({ offset: [x, , z] }) => ({ offset: [x, -z, 0] })),
    color: "#486874",
    material: { roughness: 1, metallic: 1 },
    metallic_roughness: "surface.png",
    normal_map: "relief.png",
  },
  {
    kind: "sphere",
    size: [0.095, 0.095, 0.095],
    instances: lamps,
    color: "#ffb268",
    material: { emission: 6 },
    lod: { min_pixels: 1.5, simplify_below: 38 },
  },
  {
    kind: "sphere",
    size: [0.85, 0.85, 0.85],
    depth: 10.6,
    position: [0, 0.04],
    color: "#2ba9bb",
    material: {
      metallic: 0.82,
      roughness: 0.15,
      rim: 0.7,
      rim_color: "#a6fff7",
    },
  },
  {
    kind: "box",
    size: [0.62, 0.48, 0.62],
    position: [0, 0.7],
    depth: 10.6,
    rotation: 0,
    ...copper,
  },
];
const duration = 6;
export const arcada: Project = {
  version: 1,
  output: { width: 1920, height: 1080, fps: 24 },
  assets: { music: { path: "score.wav" } },
  tracks: [
    {
      kind: "video",
      id: "gallery",
      clips: [
        {
          id: "flight",
          start: 0,
          duration,
          scene: {
            objects,
            pixel_shading: true,
            camera: {
              focal_mm: 21,
              position: [
                { t: 0, v: [-0.65, 0.26], ease: "in_out_sine" },
                { t: 3, v: [0.34, 0.15], ease: "in_out_sine" },
                { t: 6, v: [0, 0] },
              ],
              depth: [
                { t: 0, v: -0.35, ease: "in_out_sine" },
                { t: 6, v: 10.12 },
              ],
            },
            lighting: {
              direction: [0.8, -0.55, -0.23],
              color: "#ffdfaa",
              intensity: 2.6,
              shadows: true,
              sky: "#081a35",
              ground: "#153245",
              ambient: 0.13,
              atmosphere: { horizon: "#58879a", density: 0.029, sun: 2 },
              bloom: 0.45,
              highlight_rolloff: 0.67,
              points: [
                {
                  position: [-0.8, -0.55],
                  depth: 10,
                  radius: 3,
                  color: "#77ffff",
                  intensity: 14,
                },
                {
                  position: [0.9, 0.26],
                  depth: 10,
                  radius: 2.4,
                  color: "#ff8047",
                  intensity: 12,
                },
              ],
            },
          },
        },
      ],
    },
    {
      kind: "audio",
      id: "audio",
      clips: [
        { id: "cue", asset: "music", start: 0, duration, in: 8, fade_out: 0.6 },
      ],
    },
  ],
};

export function writeArcada(dir: string, project: Project) {
  mkdirSync(dir, { recursive: true });
  const edge = (u: number) => Math.min(u, 1 - u);
  writeFileSync(
    join(dir, "surface.png"),
    png((u, v) => {
      const d = Math.min(edge(u), edge(v));
      return d > 0.038 && d < 0.052
        ? [0, 60, 255]
        : [0, 120 + 25 * Math.sin(u * 23 + v * 9), 90];
    }),
  );
  writeFileSync(
    join(dir, "relief.png"),
    png((u, v) => {
      const slope = (a: number) =>
        edge(a) < 0.02 ? (a < 0.5 ? -66 : 66) : 6 * Math.cos(35 * a);
      return [128 + slope(u), 128 + slope(v), 254];
    }),
  );
  writeFileSync(join(dir, "score.wav"), score());
  writeFileSync(join(dir, "project.json"), JSON.stringify(project, null, 2));
}

if (import.meta.main) writeArcada(process.argv[2] ?? "target/phase8", arcada);
