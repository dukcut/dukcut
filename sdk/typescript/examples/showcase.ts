// bun sdk/typescript/examples/showcase.ts target/showcase
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Clip, Project, Track } from "../src/index.js";
import { project as globe } from "./globe.js";
import { project as dive } from "./dive.js";
import { fish, project as swimmer } from "./swimmer.js";
import { project as drive } from "./drive.js";
import { score } from "./score.js";

const mint = "#6bf5ce",
  ink = "#081329",
  paper = "#f5faf8";
const timing = [
  ["prompt", 0, "Una idea"],
  ["planet", 4, "Órbita"],
  ["ocean", 9, "Inmersión"],
  ["reef", 17, "Vida"],
  ["road", 21, "Movimiento"],
  ["title", 24, "dukcut"],
] as const;
const scene = (p: Project) => p.tracks[0]!.clips[0]!.scene!;
const shots: Clip[] = [
  { id: "orbit", start: 4, duration: 5, scene: scene(globe), fade_in: 0.32 },
  {
    id: "water",
    start: 9,
    duration: 8,
    scene: scene(dive),
    transition: { kind: "dissolve", duration: 0.5 },
  },
  {
    id: "swim",
    start: 17,
    duration: 4,
    scene: scene(swimmer),
    transition: { kind: "dissolve", duration: 0.5 },
  },
  {
    id: "car",
    start: 21,
    duration: 3,
    scene: scene(drive),
    transition: { kind: "whip", direction: "left", duration: 1 / 3 },
    fade_out: 0.33,
  },
];
const tracks: Track[] = [];
function layer(id: string, ...clips: Clip[]) {
  tracks.push({ id, kind: "video", clips });
}
layer("pictures", ...shots);
const intro = { start: 0, duration: 4, fade_in: 0.25, fade_out: 0.35 };
const outro = { start: 24, duration: 6, fade_in: 0.5, fade_out: 0.55 };
layer("panel", {
  id: "field",
  ...intro,
  shape: {
    size: [0.73, 0.178],
    color: "#132a45",
    radius: 0.09,
    outline: 0.002,
    outline_color: "#38627a",
  },
});
layer("button", {
  id: "send",
  ...intro,
  shape: { kind: "ellipse", size: [0.074, 0.132], color: mint },
  position: [0.625, 0],
  scale: [
    { t: 2.6, v: 1 },
    { t: 2.8, v: 0.86 },
    { t: 3, v: 1 },
  ],
});
layer("symbol", {
  id: "arrow",
  ...intro,
  position: [0.625, 0],
  shape: {
    kind: "path",
    view: [0, 0, 24, 24],
    size: [0.031, 0.056],
    color: ink,
    path: "M2 12 L12 2 L22 12 L19 15 L12 8 L5 15 Z",
    morph_to: "M2 12 L5 9 L10 14 L20 4 L23 7 L10 20 Z",
    morph: [
      { t: 2.7, v: 0 },
      { t: 3, v: 1 },
    ],
  },
});
layer(
  "headings",
  {
    id: "question",
    ...intro,
    text: {
      content: "¿Hasta dónde llega una idea?",
      size: 0.061,
      color: paper,
      animate: { in: { preset: "typewriter", duration: 2.5 }, cursor: true },
    },
    position: [-0.083, 0],
  },
  {
    id: "mark",
    ...outro,
    text: {
      content: "dukcut",
      size: 0.18,
      color: paper,
      letter_spacing: -0.04,
    },
    scale: [
      { t: 0, v: 0.8, ease: "out" },
      { t: 1.2, v: 1 },
    ],
    position: [0, -0.055],
  },
);
layer(
  "details",
  {
    id: "tag",
    ...intro,
    text: {
      content: "DUKCUT    /    01",
      letter_spacing: 0.17,
      size: 0.03,
      color: mint,
    },
    position: [0, -0.36],
  },
  {
    id: "claim",
    ...outro,
    start: 25,
    duration: 5,
    text: {
      content: "Tu historia en un archivo JSON.",
      size: 0.043,
      color: mint,
    },
    position: [0, 0.26],
  },
);
layer("line", {
  id: "path",
  ...outro,
  position: [0, -0.45],
  shape: {
    kind: "line",
    points: [
      [-0.15, 0],
      [-0.06, 0],
      [0, -0.12],
      [0.06, 0],
      [0.15, 0],
    ],
    width: 0.009,
    color: mint,
    marker_radius: 0.014,
    trim_end: [
      { t: 0, v: 0, ease: "out" },
      { t: 1.25, v: 1 },
    ],
  },
});
tracks.push({
  id: "music",
  kind: "audio",
  clips: [{ id: "cue", asset: "score", start: 0, duration: 30 }],
});

export function showcase(copies = 1): Project {
  // Piece keys describe pixels. A continuous playhead prevents the renderer
  // from collapsing identical shots into a single encode within the stress run.
  const playhead: Track = {
    id: "progress",
    kind: "video",
    clips: [
      {
        id: "elapsed",
        start: 0,
        duration: 30 * copies,
        position: [
          { t: 0, v: [-1, 0.97] },
          { t: 30 * copies, v: [1, 0.97] },
        ],
        shape: { size: [0.04, 0.018], color: mint },
      },
    ],
  };
  const overlay = ["panel", "button", "symbol", "headings", "details", "line"];
  return {
    version: 1,
    assets: { score: { path: "score.wav" } },
    output: {
      width: 960,
      height: 540,
      fps: 24,
      background: { kind: "radial", stops: ["#133553", "#04091b"] },
    },
    metadata: { title: "¿Hasta dónde llega una idea?", artist: "dukcut" },
    markers: Array.from({ length: copies }, (_, i) =>
      timing.map(([id, at, chapter]) => ({
        id: id + i,
        at: at + 30 * i,
        chapter,
      })),
    ).flat(),
    tracks: [
      ...tracks.map((track) => ({
        ...track,
        clips: Array.from({ length: copies }, (_, i) =>
          track.clips.map((clip) => ({
            ...clip,
            id: clip.id! + i,
            start: clip.start + i * 30,
          })),
        ).flat(),
      })),
      ...(copies > 1 ? [playhead] : []),
    ],
    variants:
      copies === 1
        ? {
            square: {
              width: 540,
              height: 540,
              fit: "cover",
              overlay,
              background: ink,
              focus: [
                { t: 0, v: [0.5, 0.5] },
                { t: 15, v: [0.5, 0.5] },
                { t: 17, v: [0.08, 0.5] },
                { t: 20.85, v: [0.83, 0.5] },
                { t: 21.15, v: [0.5, 0.5] },
              ],
              ops: [
                {
                  op: "set",
                  clip: "swim0",
                  fields: { "scene.camera": { fov: 70 } },
                },
                {
                  op: "set",
                  clip: "question0",
                  fields: { "text.size": 0.037 },
                },
                {
                  op: "set",
                  track: "button",
                  fields: { "shape.size": [0.09, 0.09] },
                },
                {
                  op: "set",
                  track: "symbol",
                  fields: { "shape.size": [0.04, 0.04] },
                },
              ],
            },
            vertical: {
              width: 540,
              height: 960,
              fit: "cover",
              focus: [
                { t: 0, v: [0.5, 0.5] },
                { t: 15, v: [0.5, 0.5] },
                { t: 17, v: [0.286, 0.5] },
                { t: 20.85, v: [0.65, 0.5] },
                { t: 21.15, v: [0.5, 0.5] },
              ],
              overlay,
              ops: [
                {
                  op: "set",
                  clip: "orbit0",
                  fields: { "scene.camera.fov": 82 },
                },
                {
                  op: "set",
                  clip: "swim0",
                  fields: { "scene.camera": { fov: 94 } },
                },
                {
                  op: "set",
                  clip: "car0",
                  fields: {
                    "scene.camera.fov": [
                      { t: 0, v: 52 },
                      { t: 1.5, v: 65 },
                      { t: 3, v: 52 },
                    ],
                  },
                },
                {
                  op: "set",
                  clip: "question0",
                  fields: { "text.size": 0.023, position: [-0.1, 0] },
                },
                { op: "set", clip: "mark0", fields: { "text.size": 0.1 } },
                { op: "set", track: "details", fields: { "text.size": 0.023 } },
                {
                  op: "set",
                  track: "panel",
                  fields: { "shape.size": [0.91, 0.083], "shape.radius": 0.04 },
                },
                {
                  op: "set",
                  track: "button",
                  fields: { "shape.size": [0.11, 0.062], position: [0.74, 0] },
                },
                {
                  op: "set",
                  track: "symbol",
                  fields: { "shape.size": [0.05, 0.028], position: [0.74, 0] },
                },
                { op: "set", track: "line", fields: { scale: [1.2, 0.9] } },
              ],
            },
          }
        : undefined,
  };
}

if (import.meta.main) {
  const dir = process.argv[2] ?? "target/showcase";
  if (!existsSync(dir)) mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "score.wav"), score());
  writeFileSync(join(dir, "fish.glb"), fish);
  for (const [name, n] of [
    ["project", 1],
    ["stress", 4],
  ] as const) {
    const json = JSON.stringify(
      showcase(n),
      (_, v) => (typeof v === "number" ? Number(v.toFixed(7)) : v),
      2,
    );
    // Keep numeric vectors on one line, including mesh vertices and triangles.
    const compact = json.replace(
      /\[\s*(-?[\d.e+\-]+(?:,\s*-?[\d.e+\-]+)*)\s*\]/g,
      (_, values: string) => "[" + values.replace(/,\s*/g, ", ") + "]",
    );
    writeFileSync(join(dir, name + ".json"), compact + "\n");
  }
}
