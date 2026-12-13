// bun sdk/typescript/examples/atlas.ts target/phase6
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  motion,
  type Camera,
  type Clip,
  type Mesh,
  type Object3d,
  type Point3,
  type Project,
  type Text,
  type Track,
} from "../src/index.js";
import { score } from "./score.js";
import { project as globe } from "./globe.js";

const mint = "#77ffe0",
  white = "#effaff",
  ink = "#03091a",
  aspect = 16 / 9;
const tracks: Track[] = [];
function add(
  id: string,
  start: number,
  duration: number,
  data: Omit<Clip, "start" | "duration">,
) {
  tracks.push({
    id,
    kind: "video",
    clips: [{ id: id + "_layer", start, duration, ...data }],
  });
}
function text(content: string, size: number, color = white): Text {
  return { content, size, color, font: "DejaVu Sans", letter_spacing: 0.02 };
}
add("sky", 0, 30, {
  shape: {
    size: [1, 1],
    gradient: {
      kind: "radial",
      radius: 0.63,
      stops: ["#16355a", "#081631", ink],
    },
  },
});

// Pull away from a point on the surface, orbit and return to the hub.
const planet = structuredClone(globe.tracks[0]!.clips[0]!.scene!);
planet.objects[0]!.tilt = [-12, 24];
planet.camera = {
  orbit: {
    target: [0, 0, 0],
    elevation: 0,
    radius: [
      { t: 0, v: 0.49, ease: "out_quad" },
      { t: 4, v: 1.22, ease: "in_out" },
      { t: 7, v: 1.08, ease: "in_cubic" },
      { t: 10, v: 0.47 },
    ],
    azimuth: [
      { t: 0, v: 0, ease: "in_out" },
      { t: 4, v: -31, ease: "in_out_sine" },
      { t: 8, v: 12, ease: "in_out" },
      { t: 10, v: 0 },
    ],
  },
};
const hub: Point3 = [0, 0, -0.425];
const glow = { emission: 2.4 };
for (const [i, [x, y]] of (
  [
    [0.3, 0.12],
    [-0.27, -0.21],
    [0.13, -0.33],
    [-0.18, 0.28],
    [0.39, -0.09],
    [-0.37, 0.06],
    [0.16, 0.31],
  ] as [number, number][]
).entries()) {
  const z = -Math.sqrt(0.425 ** 2 - x * x - y * y);
  const mesh: Mesh = { vertices: [], triangles: [] };
  for (let j = 0; j <= 48; j++) {
    const u = j / 48,
      h = hub[2] * (1 - u) + z * u - 0.41 * u * (1 - u);
    for (const side of [-1, 1])
      mesh.vertices.push([
        x * u - y * side * 0.003,
        y * u + x * side * 0.003,
        h,
      ]);
    const n = j * 2;
    if (j) mesh.triangles.push([n - 2, n - 1, n], [n, n - 1, n + 1]);
  }
  const opacity = [
    { t: 2 + i * 0.5, v: 0 },
    { t: 2.45 + i * 0.5, v: 1 },
  ];
  planet.objects.push(
    {
      kind: "mesh",
      mesh,
      double_sided: true,
      color: mint,
      material: glow,
      opacity,
    },
    {
      kind: "sphere",
      position: [x, y],
      depth: z,
      size: [0.012, 0.012, 0.012],
      color: white,
      material: glow,
      opacity,
    },
  );
}
planet.objects.push({
  kind: "sphere",
  depth: hub[2],
  size: [0.018, 0.018, 0.018],
  color: mint,
  material: glow,
});
add("globe", 4, 10.5, { scene: planet, fade_in: 1, fade_out: 0.5 });

const push: Camera = {
  focal_mm: 24,
  path: {
    segments: [
      [
        [0, 0, 0],
        [0, 0, 0.1],
        [0, 0, 0.42],
        [0, 0, 0.82],
      ],
    ],
    progress: [
      { t: 3, v: 0, ease: "in_quad" },
      { t: 5, v: 1 },
    ],
  },
};
const intro = { plane: { camera: push }, fade_out: 0.8 };
add("field", 0, 4.5, {
  ...intro,
  shape: {
    size: [0.61, 0.15],
    radius: 0.075,
    color: "#112344",
    outline: 0.002,
    outline_color: "#49709b",
  },
});
add("question", 0, 4.5, {
  ...intro,
  position: [-0.065, 0],
  text: {
    ...text("¿Cómo se conecta mi ciudad?", 0.047),
    animate: { in: { preset: "typewriter", duration: 2 } },
  },
});
add("brand", 0, 4, {
  ...intro,
  position: [0, -0.37],
  text: text("A T L A S    /    01", 0.025, mint),
});
add("send", 0, 5, {
  ...motion.sharedElement(
    { position: [0.52, 0] },
    { world: [0, 0, 0.25], scale: 1.7 },
    { camera: push, aspect, start: 2.5, end: 4 },
  ),
  fade_out: 0.55,
  shape: { kind: "ellipse", size: [0.095 / aspect, 0.095], color: mint },
});
add("arrow", 0, 3, {
  ...intro,
  position: [0.52, 0],
  text: text("↑", 0.057, ink),
});
add("network", 6, 6.5, {
  position: [0, 0.84],
  fade_in: 0.5,
  fade_out: 0.5,
  text: { ...text("07   /   ENLACES ACTIVOS", 0.026), animate: { in: "rise" } },
});

// Fly along a central avenue. Roof strips mark network nodes.
const city: Object3d[] = [];
const windows: Mesh = { vertices: [], triangles: [] },
  roads: Mesh = { vertices: [], triangles: [] };
function quad(mesh: Mesh, a: Point3, b: Point3, c: Point3, d: Point3) {
  const n = mesh.vertices.length;
  mesh.vertices.push(a, b, c, d);
  mesh.triangles.push([n, n + 1, n + 2], [n, n + 2, n + 3]);
}
for (let k = -24; k <= 24; k++) {
  const x = (k + 0.5) * 0.225,
    z = (k + 0.5) * 0.25;
  quad(roads, [x, 0, -6], [x + 0.003, 0, -6], [x + 0.003, 0, 6], [x, 0, 6]);
  quad(roads, [-6, 0, z], [-6, 0, z + 0.003], [6, 0, z + 0.003], [6, 0, z]);
}
city.push(
  {
    kind: "mesh",
    mesh: roads,
    double_sided: true,
    color: "#255c99",
    material: { emission: 0.65 },
  },
  {
    kind: "mesh",
    mesh: windows,
    double_sided: true,
    color: "#96dfff",
    material: { emission: 1.1 },
  },
);

for (let i = 0; i < 9; i++)
  for (let j = -3; j <= 3; j++) {
    if (!j) continue;
    const x = j * 0.225,
      z = i * 0.25 - 0.5,
      height = 0.1 + 0.32 * (0.5 + 0.5 * Math.sin(i * 31 + j * 17));
    for (let floor = 1; floor * 0.025 < height - 0.01; floor++)
      for (let bay = -3; bay <= 3; bay++) {
        const y = -floor * 0.025,
          u = x + bay * 0.022,
          v = z - 0.096,
          side = x - Math.sign(x) * 0.086,
          w = z + bay * 0.025;
        if (Math.cos(floor * 3 + bay * 23 + i * j) > 0.1)
          quad(
            windows,
            [u, y, v],
            [u + 0.013, y, v],
            [u + 0.013, y + 0.007, v],
            [u, y + 0.007, v],
          );
        if (Math.sin(floor + bay * 7 + i * j) > 0)
          quad(
            windows,
            [side, y, w],
            [side, y, w + 0.014],
            [side, y + 0.007, w + 0.014],
            [side, y + 0.007, w],
          );
      }
    city.push({
      kind: "box",
      position: [x, -height / 2],
      depth: z,
      size: [0.17, height, 0.19],
      color: (i + j) % 2 ? "#152b48" : "#193761",
      material: { metallic: 0.3, roughness: 0.32 },
    });
    city.push({
      kind: "box",
      position: [x, -height],
      depth: z,
      size: [0.17, 0.004, 0.19],
      color: (i + j) % 3 ? "#367bdb" : mint,
      material: { emission: 1.35 },
    });
  }
for (const x of [-0.1, 0, 0.1])
  city.push({
    kind: "box",
    size: [0.003, 0.003, 4],
    position: [x, 0],
    depth: 0.6,
    color: mint,
    material: glow,
  });
const camera: Camera = {
  focal_mm: [
    { t: 0, v: 28 },
    { t: 10, v: 23 },
  ],
  path: motion.travel(
    [
      [
        [0, -2.5, 0.72],
        [-0.55, -1.5, 0.3],
        [0.2, -0.55, 0.05],
        [0, -0.36, 0.33],
      ],
      [
        [0, -0.36, 0.33],
        [-0.07, -0.23, 0.6],
        [0, -0.21, 1.1],
        [0, -0.23, 1.75],
      ],
    ],
    11,
    { smooth: true, rate: 24 },
  ),
  tilt: [
    { t: 0, v: [-72, 0], ease: "in_out_sine" },
    { t: 6, v: [-9, 0], ease: "out" },
    { t: 10, v: [0, 0] },
  ],
};
add("avenue", 13.5, 11.5, {
  scene: {
    camera,
    objects: city,
    lighting: {
      direction: [-0.5, -1, -0.2],
      ambient: 0.35,
      intensity: 1.5,
      bloom: 0.55,
    },
  },
  fade_in: 0.9,
  fade_out: 1,
});
for (const [i, world] of (
  [
    [-0.225, -0.5, 0.5],
    [0.225, -0.49, 1],
  ] as Point3[]
).entries()) {
  const pin = motion.pin(world, aspect, camera);
  const opacity = [
    { t: 3 + i, v: 0 },
    { t: 4 + i, v: 1 },
    { t: 7 + i, v: 1 },
    { t: 8 + i, v: 0 },
  ];
  add("panel" + i, 13.5, 11.5, {
    ...pin,
    opacity,
    shape: {
      size: [0.18, 0.085],
      color: ink,
      radius: 0.018,
      outline: 0.002,
      outline_color: mint,
    },
  });
  add("metric" + i, 13.5, 11.5, {
    ...pin,
    opacity,
    text: text(i ? "SUR    /    14 ms" : "NORTE    /    8 ms", 0.027, mint),
  });
}
const titles = motion.sequence(
  24.5,
  [
    {
      duration: 5.5,
      position: [0, -0.07],
      text: {
        ...text("Atlas", 0.18),
        letter_spacing: -0.06,
        animate: {
          in: {
            by: "letter",
            preset: "rise",
            ease: { kind: "spring", bounce: 0.18 },
            duration: 1.25,
          },
        },
      },
    },
    {
      duration: 4.5,
      position: [0, 0.25],
      text: {
        ...text("Una ciudad. Mil conexiones.", 0.043, mint),
        animate: { in: { by: "word", preset: "rise", duration: 1 } },
      },
    },
  ],
  1,
);
titles.forEach((clip, i) =>
  tracks.push({
    id: "title" + i,
    kind: "video",
    clips: [{ ...clip, id: "line" + i, fade_out: 0.75 }],
  }),
);
tracks.push({
  id: "music",
  kind: "audio",
  clips: [{ id: "sound", asset: "cue", start: 0, duration: 30 }],
});
export const atlas: Project = {
  version: 1,
  assets: { cue: { path: "score.wav" } },
  output: { width: 1920, height: 1080, fps: 24, background: ink },
  tracks,
};
if (import.meta.main) {
  const dir = process.argv[2] ?? "target/phase6";
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "score.wav"), score());
  writeFileSync(
    join(dir, "project.json"),
    JSON.stringify(atlas, null, 2) + "\n",
  );
}
