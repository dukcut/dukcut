// bun sdk/typescript/examples/viento.ts target/phase15
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { motion, type Clip, type Point3, type Project, type Track } from "../src/index.js";
import { png } from "./arcada.js";
import { score } from "./score.js";

const dir = process.argv[2] ?? "target/phase15";
mkdirSync(dir, { recursive: true });
writeFileSync(join(dir, "score.wav"), score());
writeFileSync(join(dir, "silk.png"), png((u, v) => {
  const r = Math.hypot(u - 0.5, v - 0.5);
  if (r < 0.23 || (r > 0.26 && r < 0.27)) return [255, 227, 149];
  if (Math.min(u, 1 - u, v, 1 - v) < 0.018) return [255, 72, 41];
  const stripe = (v + 0.12 * Math.sin(u * 5 + v * 3)) * 15;
  return stripe % 1 < 0.22 ? [255, 127, 41] : [238, 40, 44];
}, 1024));

const duration = 6, cream = "#fff2cf", gold = "#ffbb5a";
function video(id: string, clip: Omit<Clip, "start" | "duration">): Track {
  return { id, kind: "video", clips: [{ start: 0, duration, id: id + "Clip", ...clip }] };
}
function label(id: string, content: string, x: number, y: number): Track {
  return video(id, { position: [x, y], text: {
    content, size: 0.026, font: "DejaVu Sans Mono", color: cream, letter_spacing: 0.09,
  } });
}

const count = 88;
const start = Array.from({ length: count }, (_, i): Point3 =>
  [0.54 + Math.sin(i * 2) * 0.15, 0.36 * Math.cos(i), 0.25]);
const end = start.map((_, i): Point3 => {
  const a = i * 2 * Math.PI / count;
  return [0.43 * Math.cos(a), 0.43 * Math.sin(a), 0.1];
});
const tracks: Track[] = [
  video("wind", { scene: {
    pixel_shading: true,
    lighting: { direction: [-0.6, -0.65, -0.55], ambient: 0.36, intensity: 2.3,
      sky: "#ffc980", ground: "#9b367f", highlight_rolloff: 0.52 },
    objects: [
      { kind: "box", position: [0.397, 0], size: [0.009, 0.009, 0.009], color: gold,
        rotation: [{ t: 0, v: -85 }, { t: 6, v: 50 }],
        instances: motion.formation(start, end, { stagger: 0.035, frequency: 1.15, damping: 0.69 }) },
      { kind: "plane", double_sided: true, texture: "silk.png",
        material: { roughness: 0.43, metallic: 0.12, clearcoat: 0.14 },
        position: [0.33, 0.01], size: [0.535, 0.535, 0.37],
        rotation: [{ t: 0, v: -14 }, { t: 3, v: 14, ease: "in_out_sine" }, { t: 6, v: -8 }],
        tilt: [7, -15],
        cloth: { pin: "left", columns: 34, rows: 34, duration, gravity: [3, 0.65, 0],
          wind: [1, -0.8, -7], colliders: [{ kind: "sphere", center: [0, 0, -0.35], radius: 0.23 }] } },
      { kind: "particles", size: [0.04, 0.11, 0.08], position: [0.067, 0.23], depth: -0.14,
        color: gold, emitter: { seed: 15, life: 2.6, rate: 84, radius: 0.0045,
          velocity: [0.34, -0.44, 0], spread: [0.19, 0.28, 0.11], gravity: [0, 0.38, 0], drag: 0.22,
          dynamics: { fields: [{ center: [0.29, -0.24, 0], radius: 0.55, swirl: 1.2, attraction: 0.42 }],
            colliders: [{ kind: "floor", y: 0.15 }], restitution: 0.65, friction: 0.15, spring: 0.12 } } },
    ],
  } }),
  video("title", { position: [-0.485, -0.04], text: {
    content: "Viento", size: 0.202, font: "DejaVu Sans Bold", color: cream, letter_spacing: -0.05,
    animate: { in: { by: "letter", preset: "rise", duration: 0.5, stagger: 0.46 },
      wave: { period: 2.5, delay: 0.14, by: "letter", offset: [0, 0.035], rotation: 2 } },
  } }),
  label("brand", "DUKCUT    /    ESTUDIO 015", -0.60, -0.81),
  label("caption", "SIMULACIÓN    +    MOVIMIENTO", -0.56, 0.238),
  video("rule", { position: [-0.488, 0.153], shape: { color: gold, size: [0.365, 0.003] } }),
  { id: "music", kind: "audio", clips: [
    { id: "cue", asset: "score", start: 0, duration, in: 8, fade_out: 0.5 },
  ] },
];
const project: Project = { version: 1, output: { width: 1920, height: 1080, fps: 24, background: "#211432" },
  tracks, assets: { score: { path: "score.wav" } } };
writeFileSync(join(dir, "project.json"), JSON.stringify(project, null, 2));
Object.assign(project.output, { width: 960, height: 540 });
writeFileSync(join(dir, "preview.json"), JSON.stringify(project));
