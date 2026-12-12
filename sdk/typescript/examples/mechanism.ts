import type { Object3d, Project } from "../src/index.js";

// Exploded bearing diagram. All parts share the same light and depth buffer.
const objects: Object3d[] = [
  { kind: "plane", size: [5.8, 3, 1], depth: 0.43, color: "#254474", material: { roughness: 0.9 } },
  {
    kind: "box",
    size: [0.68, 0.68, 0.09],
    depth: 0.18,
    rotation: 45,
    color: "#55779a",
    material: { metallic: 0.55, roughness: 0.45 },
  },
  {
    kind: "sphere",
    size: [0.42, 0.42, 0.24],
    color: "#edbf84",
    material: { metallic: 0.78, roughness: 0.21 },
    depth: [
      { t: 0, v: 0.04 },
      { t: 3, v: -0.22 },
    ],
  },
];
for (let i = 0; i < 12; i++) {
  const theta = (i * Math.PI) / 6;
  objects.push({
    kind: "sphere",
    size: [0.12, 0.12, 0.12],
    position: [Math.cos(theta) * 0.31, Math.sin(theta) * 0.31],
    depth: [
      { t: 0, v: 0.065 },
      { t: 3, v: -0.08 },
    ],
    color: "#b2d5f8",
    material: { metallic: 0.87, roughness: 0.24 },
  });
}
for (const part of objects.slice(1)) {
  part.wire = [
    { t: 0, v: 0.75 },
    { t: 2, v: 0 },
  ];
  part.wire_color = "#97dfff";
}
const project: Project = {
  version: 1,
  assets: {},
  output: { width: 960, height: 540, fps: 24 },
  tracks: [
    {
      id: "assembly",
      kind: "video",
      clips: [
        {
          id: "parts",
          start: 0,
          duration: 3,
          scene: {
            lighting: { shadows: true, direction: [-0.45, -0.6, -1], intensity: 1.4, ambient: 0.2 },
            camera: {
              depth: -0.22,
              position: [
                { t: 0, v: [0, 0] },
                { t: 3, v: [0.46, 0] },
              ],
              tilt: [
                { t: 0, v: [0, 0] },
                { t: 3, v: [0, -21] },
              ],
            },
            objects,
          },
        },
      ],
    },
  ],
};
console.log(JSON.stringify(project, null, 2));
