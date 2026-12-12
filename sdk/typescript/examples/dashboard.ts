// bun examples/dashboard.ts [--control] > dashboard.json
import type { Camera, Clip, Project, Track } from "../src/index.js";

const control = process.argv.includes("--control");
const data = [12, 18, 16, 24, 21, 32, 36, 31, 39, 44, 41, 48];
const mint = "#6fffd1";
const muted = "#a1bdd6";
const camera: Camera = {
  position: [
    { t: 0, v: [-0.09, 0.02], ease: "in_out" },
    { t: 6, v: [0.06, 0] },
    { t: 10, v: [0, 0] },
  ],
  depth: [
    { t: 0, v: -0.12, ease: "out" },
    { t: 7, v: 0 },
  ],
};
function layer(id: string, clip: Omit<Clip, "start" | "duration">): Track {
  return { id, kind: "video", clips: [{ id: id + "_clip", start: 0, duration: 10, ...clip }] };
}
function label(id: string, content: string, x: number, y: number) {
  return layer(id, { text: { content, size: 0.023, color: muted }, position: [x, y] });
}
function chart(values: number[]): Track[] {
  const max = Math.max(...values);
  const points: [number, number][] = values.map((v, i) => [
    -0.59 + (1.18 * i) / (values.length - 1),
    0.39 - (0.57 * v) / max,
  ]);
  return [
    layer("panel", {
      shape: {
        size: [0.72, 0.67],
        radius: 0.035,
        color: "#11243e",
        outline: 0.002,
        outline_color: "#375375",
      },
    }),
    label("title", "MONTHLY REVENUE    /    USD", -0.43, -0.49),
    layer("total", {
      text: {
        content: "{#}k",
        size: 0.068,
        color: mint,
        number: {
          value: [
            { t: 1, v: 0 },
            { t: 7, v: values.reduce((a, b) => a + b, 0) },
          ],
        },
      },
      position: [0.48, -0.46],
    }),
    ...[0, 1, 2, 3].map((i) =>
      layer("axis" + i, {
        shape: { size: [0.61, 0.0016], color: "#29415d" },
        position: [0, 0.39 - i * 0.19],
      }),
    ),
    ...points.map(([x, y], i) =>
      layer("bar" + i, {
        shape: { size: [0.021, (0.39 - y) / 2], color: "#22466b", radius: 0.006 },
        position: [x, (0.39 + y) / 2],
        fade_in: 0.4 + i * 0.12,
      }),
    ),
    layer("series", {
      shape: {
        kind: "line",
        points,
        color: mint,
        width: 0.004,
        trim_end: [
          { t: 1, v: 0 },
          { t: 7, v: 1 },
        ],
        marker_radius: control ? undefined : 0.012,
      },
    }),
    ...["JAN", "APR", "JUL", "OCT", "DEC"].map((month, i) =>
      label("month" + i, month, points[Math.min(i * 3, values.length - 1)]![0], 0.51),
    ),
  ];
}
const project: Project = {
  version: 1,
  assets: {},
  output: {
    width: 1920,
    height: 1080,
    fps: 24,
    background: { kind: "radial", stops: ["#244f71", "#040c1a"] },
  },
  compositions: { chart: { tracks: chart(data) } },
  tracks: [
    layer("orbit", {
      shape: {
        kind: "ellipse",
        size: [1.32, 0.72],
        fill_opacity: 0,
        outline: 0.002,
        outline_color: "#416887",
      },
      rotation: -18,
      plane: control ? undefined : { camera, depth: 0.42 },
    }),
    layer("card", {
      composition: "chart",
      position: [0, 0.11],
      plane: control
        ? undefined
        : {
            camera,
            tilt: [
              { t: 0, v: [8, -24], ease: "in_out" },
              { t: 7, v: [0, 0] },
            ],
          },
    }),
    layer("prompt", { shape: { size: [0.52, 0.092], radius: 0.046 }, position: [0, -0.76] }),
    layer("question", {
      text: {
        content: "How did revenue grow this year?",
        size: 0.034,
        color: "#11243e",
        animate: { in: { preset: "typewriter", duration: 2.3 }, cursor: !control },
      },
      position: [-0.034, -0.76],
    }),
    layer("icon", {
      position: [0.445, -0.76],
      shape: {
        kind: "path",
        size: [0.026, 0.046],
        color: "#126450",
        view: [0, 0, 24, 24],
        path: "M2 12 L12 2 L22 12 L19 15 L12 8 L5 15 Z",
        ...(!control && {
          morph_to: "M2 12 L5 9 L10 14 L20 4 L23 7 L10 20 Z",
          morph: [
            { t: 7, v: 0 },
            { t: 7.5, v: 1 },
          ],
        }),
      },
    }),
  ],
};
console.log(JSON.stringify(project, null, 2));
