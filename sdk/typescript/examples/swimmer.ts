// Run with Bun in the output directory. Both files are generated from scratch.
import { writeFileSync } from "node:fs";
import type { Project } from "../src/index.js";

const parts: Buffer[] = [];
const views: object[] = [];
const accessors: object[] = [];
let offset = 0;
function data(
  values: number[],
  type: string,
  width: number,
  bounds = {},
  bytes = false,
) {
  const part = bytes
    ? Buffer.from(values)
    : Buffer.from(new Float32Array(values).buffer);
  views.push({ buffer: 0, byteOffset: offset, byteLength: part.length });
  accessors.push({
    bufferView: views.length - 1,
    componentType: bytes ? 5121 : 5126,
    type,
    count: values.length / width,
    ...bounds,
  });
  parts.push(part);
  offset += part.length;
  return accessors.length - 1;
}

// Rings taper into a narrow peduncle and then flare into the tail.
const sections = [
  [-0.51, 0.2, 0.008],
  [-0.42, 0.115, 0.018],
  [-0.33, 0.047, 0.027],
  [-0.23, 0.079, 0.056],
  [-0.1, 0.132, 0.09],
  [0.07, 0.166, 0.118],
  [0.2, 0.146, 0.109],
  [0.29, 0.094, 0.081],
  [0.36, 0.026, 0.031],
  [0.37, 0, 0],
] as const;
const xyz: number[] = [],
  joints: number[] = [],
  weights: number[] = [];
function vertex(i: number, j: number) {
  const [x, h, w] = sections[i]!;
  const a = (Math.PI * j) / 8;
  xyz.push(x, h * Math.cos(a), w * Math.sin(a));
  const k = Math.max(0, Math.min(1, (-x - 0.06) / 0.25));
  joints.push(0, 1, 0, 0);
  weights.push(1 - k, k, 0, 0);
}
for (let i = 1; i < sections.length; i++) {
  for (let j = 0; j < 16; j++) {
    vertex(i - 1, j);
    vertex(i - 1, j + 1);
    vertex(i, j);
    vertex(i, j);
    vertex(i - 1, j + 1);
    vertex(i, j + 1);
  }
}
const attributes = {
  POSITION: data(xyz, "VEC3", 3, {
    min: [-0.51, -0.2, -0.118],
    max: [0.37, 0.2, 0.118],
  }),
  JOINTS_0: data(joints, "VEC4", 4, {}, true),
  WEIGHTS_0: data(weights, "VEC4", 4),
};
const binds = data(
  [0, 0.16].flatMap((x) => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, 0, 0, 1]),
  "MAT4",
  16,
);
const times = data([0, 0.25, 0.5, 0.75, 1], "SCALAR", 1, {
  min: [0],
  max: [1],
});
const animations = [0.32, 0.84].map((swing) => {
  const rotations = [0, swing, 0, -swing, 0].flatMap((a) => [
    0,
    Math.sin(a / 2),
    0,
    Math.cos(a / 2),
  ]);
  const output = data(rotations, "VEC4", 4);
  return {
    samplers: [{ input: times, output }],
    channels: [{ sampler: 0, target: { node: 2, path: "rotation" } }],
  };
});
const doc = {
  asset: { version: "2.0" },
  scene: 0,
  scenes: [{ nodes: [0, 1] }],
  nodes: [
    { mesh: 0, skin: 0 },
    { children: [2] },
    { translation: [-0.16, 0, 0] },
  ],
  skins: [{ joints: [1, 2], inverseBindMatrices: binds }],
  meshes: [{ primitives: [{ attributes }] }],
  animations,
  buffers: [{ byteLength: offset }],
  bufferViews: views,
  accessors,
};
const json = Buffer.from(JSON.stringify(doc));
const padded = Buffer.concat([
  json,
  Buffer.alloc((4 - (json.length % 4)) % 4, 32),
]);
const words = (...v: number[]) => Buffer.from(new Uint32Array(v).buffer);
export const fish = Buffer.concat([
  words(0x46546c67, 2, 28 + padded.length + offset, padded.length, 0x4e4f534a),
  padded,
  words(offset, 0x004e4942),
  ...parts,
]);

export const project: Project = {
  version: 1,
  assets: {},
  output: { width: 640, height: 360, fps: 24 },
  tracks: [
    {
      id: "reef",
      kind: "video",
      clips: [
        {
          id: "swimmer",
          start: 0,
          duration: 4,
          scene: {
            fog: { color: "#075473", density: 0.18, rays: 0.62 },
            lighting: {
              direction: [0.2, -0.85, -0.5],
              intensity: 1.85,
              ambient: 0.24,
            },
            objects: [
              {
                kind: "glb",
                glb: "fish.glb",
                double_sided: true,
                color: "#ff973e",
                material: { roughness: 0.46, rim: 0.36, rim_color: "#ffe997" },
                position: [
                  { t: 0, v: [-0.48, 0.08] },
                  { t: 2, v: [-0.04, -0.05] },
                  { t: 4, v: [0.42, 0.04] },
                ],
                tilt: [
                  { t: 0, v: [0, -18] },
                  { t: 4, v: [0, 24] },
                ],
                action: {
                  index: 0,
                  repeat: true,
                  speed: 1.6,
                  blend_with: 1,
                  blend: [
                    { t: 0, v: 0 },
                    { t: 3, v: 1 },
                  ],
                },
              },
              {
                kind: "sphere",
                parent: 0,
                size: [0.064, 0.064, 0.04],
                position: [0.235, -0.036],
                depth: -0.098,
                color: "#fff2ba",
              },
              {
                kind: "sphere",
                parent: 1,
                size: [0.042, 0.042, 0.03],
                depth: -0.015,
                color: "#07121b",
                material: {},
              },
              {
                kind: "sphere",
                parent: 2,
                size: [0.013, 0.013, 0.01],
                position: [0.006, -0.006],
                depth: -0.014,
              },
              {
                kind: "particles",
                size: [3, 2, 2.5],
                opacity: 0.5,
                emitter: {
                  seed: 1,
                  life: 4,
                  rate: 120,
                  radius: 0.006,
                  velocity: [-0.08, -0.05, 0],
                },
              },
            ],
          },
        },
      ],
    },
  ],
};
if (import.meta.main) {
  writeFileSync("fish.glb", fish);
  writeFileSync("project.json", JSON.stringify(project, null, 2));
}
