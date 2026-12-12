import type { Mesh, Object3d, Project } from "../src/index.js";

// The car and road follow the same circular arc in XZ.
const radius = 1.48;
const path = Array.from({ length: 25 }, (_, i) => {
  const a = (i / 24 - 0.5) * 1.36;
  return {
    t: i / 8,
    x: radius * Math.sin(a),
    z: radius * (1 - Math.cos(a)),
    yaw: (-a * 180) / Math.PI,
  };
});
const objects: Object3d[] = [
  {
    kind: "box",
    size: [0.68, 0.135, 0.33],
    color: "#ff4a28",
    material: { roughness: 0.34, metallic: 0.32 },
    position: path.map(({ t, x }) => ({ t, v: [x, 0] as [number, number] })),
    depth: path.map(({ t, z }) => ({ t, v: z })),
    tilt: path.map(({ t, yaw }) => ({ t, v: [0, yaw] as [number, number] })),
  },
];
function box(
  size: [number, number, number],
  x: number,
  y: number,
  z: number,
  color: string,
) {
  objects.push({
    kind: "box",
    parent: 0,
    size,
    position: [x, y],
    depth: z,
    color,
    material: { roughness: 0.38, metallic: 0.24 },
  });
}
box([0.37, 0.125, 0.292], -0.045, -0.12, 0, "#183347");
box([0.38, 0.025, 0.3], -0.045, -0.19, 0, "#ff5527");
box([0.025, 0.13, 0.3], -0.075, -0.12, 0, "#ff5527");
box([0.7, 0.028, 0.34], 0, 0.064, 0, "#273444");
box([0.034, 0.048, 0.26], 0.337, -0.025, 0, "#fff7bd");
box([0.028, 0.044, 0.32], -0.337, -0.025, 0, "#a10c23");
for (const x of [-0.214, 0.214])
  for (const sign of [-1, 1]) {
    const wheel = objects.length;
    objects.push({
      kind: "sphere",
      parent: 0,
      size: [0.204, 0.204, 0.093],
      position: [x, 0.074],
      depth: sign * 0.167,
      color: "#141b28",
      material: { roughness: 0.78 },
      rotation: [
        { t: 0, v: 0 },
        { t: 3, v: 1130 },
      ],
    });
    objects.push({
      kind: "sphere",
      parent: wheel,
      size: [0.13, 0.13, 0.026],
      depth: sign * 0.045,
      color: "#c2d4e5",
      material: { metallic: 0.7 },
    });
    for (const rotation of [0, 90]) {
      objects.push({
        kind: "box",
        parent: wheel,
        depth: sign * 0.06,
        size: [0.1, 0.022, 0.01],
        rotation,
        color: "#293748",
      });
    }
  }

function arc(inner: number, outer: number, y: number, color: string) {
  const mesh: Mesh = { vertices: [], triangles: [] };
  for (let i = 0; i <= 96; i++) {
    const a = (i / 96 - 0.5) * 2 * Math.PI;
    for (const r of [inner, outer])
      mesh.vertices.push([r * Math.sin(a), y, radius - r * Math.cos(a)]);
    const k = 2 * i;
    if (i) mesh.triangles.push([k - 2, k - 1, k], [k, k - 1, k + 1]);
  }
  objects.push({
    kind: "mesh",
    mesh,
    double_sided: true,
    color,
    material: { roughness: 0.92 },
  });
}
arc(radius - 0.54, radius + 0.54, 0.178, "#39435b");
for (const r of [radius - 0.46, radius + 0.43])
  arc(r, r + 0.03, 0.176, "#ffcf6d");
objects.push({
  kind: "box",
  size: [13, 0.1, 13],
  position: [0, 0.24],
  color: "#649391",
  material: {},
});
export const project: Project = {
  version: 1,
  assets: {},
  output: { width: 640, height: 360, fps: 24, background: "#78aba7" },
  tracks: [
    {
      id: "road",
      kind: "video",
      clips: [
        {
          id: "car",
          start: 0,
          duration: 3,
          scene: {
            camera: {
              position: [
                { t: 0, v: [-0.22, -0.96] },
                { t: 3, v: [0.34, -0.96] },
              ],
              depth: 0.06,
              fov: 44,
            },
            follow: { target: 0, limit: 48 },
            lighting: {
              direction: [0.52, -1, -0.32],
              shadows: true,
              intensity: 1.55,
              ambient: 0.23,
            },
            objects,
          },
        },
      ],
    },
  ],
};
if (import.meta.main) console.log(JSON.stringify(project, null, 2));
