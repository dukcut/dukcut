import type { Project } from "../src/index.js";

export const project: Project = {
  version: 1,
  assets: {},
  output: { width: 960, height: 540, fps: 24, background: "#030818" },
  tracks: [
    {
      id: "world",
      kind: "video",
      clips: [
        {
          id: "turn",
          start: 0,
          duration: 5,
          scene: {
            lighting: {
              direction: [-0.65, -0.8, -0.32],
              intensity: 1.8,
              ambient: 0.055,
              bloom: 1.25,
            },
            camera: {
              depth: [
                { t: 0, v: -0.2, ease: "in_out" },
                { t: 5, v: 0.48 },
              ],
              position: [
                { t: 0, v: [0, 0], ease: "in_out" },
                { t: 5, v: [0, -0.34] },
              ],
            },
            objects: [
              {
                kind: "sphere",
                size: [0.84, 0.84, 0.84],
                tilt: [
                  { t: 0, v: [-15, 0] },
                  { t: 5, v: [-15, 86] },
                ],
                wire_color: "#72e0ff",
                material: {
                  roughness: 0.52,
                  metallic: 0.12,
                  rim_color: "#418bff",
                  rim: [
                    { t: 0, v: 0.4 },
                    { t: 3, v: 4.5 },
                  ],
                  shader: [
                    { op: "uv" },
                    { op: "value", value: 14 },
                    { op: "multiply", a: 0, b: 1 },
                    { op: "noise", input: 2 },
                    { op: "value", value: 4 },
                    { op: "multiply", a: 2, b: 4 },
                    { op: "noise", input: 5 },
                    { op: "value", value: 0.34 },
                    { op: "multiply", a: 6, b: 7 },
                    { op: "add", a: 3, b: 8 },
                    { op: "value", value: -0.68 },
                    { op: "add", a: 9, b: 10 },
                    { op: "value", value: 10 },
                    { op: "multiply", a: 11, b: 12 },
                    { op: "color", color: "#194a8a" },
                    { op: "color", color: "#71b8a2" },
                    { op: "mix", a: 14, b: 15, amount: 13 },
                    { op: "color", color: "#071834" },
                    {
                      op: "value",
                      value: [
                        { t: 1.2, v: 0 },
                        { t: 3, v: 1 },
                      ],
                    },
                    { op: "mix", a: 17, b: 16, amount: 18 },
                  ],
                },
                wire: [
                  { t: 0, v: 0 },
                  { t: 1.2, v: 1 },
                  { t: 3.5, v: 0 },
                ],
              },
            ],
          },
        },
      ],
    },
  ],
};
if (import.meta.main) console.log(JSON.stringify(project, null, 2));
