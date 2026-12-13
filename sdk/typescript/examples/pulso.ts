// DUKCUT_BIN=$PWD/target/release/dukcut bun sdk/typescript/examples/pulso.ts target/phase14
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Dukcut, motion, type Clip, type Mesh, type Project, type Track } from "../src/index.js";
import { png } from "./arcada.js";
import { score } from "./score.js";

const ink = "#141532", paper = "#fff5df", coral = "#ff522c";
const duration = 6;
const video = (id: string, ...clips: Clip[]): Track => ({ id, kind: "video", clips: clips.map((clip, i) => ({ id: id + i, ...clip })) });

// A subdivided sheet gives the vertex deformation room to curve.
function sheet(): Mesh {
  const m: Mesh = { vertices: [], normals: [], triangles: [], uv: [] };
  const nx = 120, ny = 16;
  for (let j = 0; j <= ny; j++) {
    for (let i = 0; i <= nx; i++) {
      const k = m.vertices.length;
      m.vertices.push([(i / nx - 0.5) * 2.8, (j / ny - 0.5) * 0.235, 0]);
      m.normals!.push([0, 0, -1]);
      m.uv!.push([i / nx, j / ny]);
      if (i && j) m.triangles.push([k - nx - 2, k, k - 1], [k - nx - 2, k - nx - 1, k]);
    }
  }
  return m;
}

const circle = "M50 2 A48 48 0 1 1 50 98 A48 48 0 1 1 50 2Z";
const spark = Array.from({ length: 24 }, (_, i) => {
  const r = i % 2 ? 29 : 49, a = Math.PI * i / 12;
  return (i ? "L" : "M") + (50 + r * Math.sin(a)) + " " + (50 - r * Math.cos(a));
}).join(" ") + "Z";
const flower = "M50 24C94 -24 124 44 76 50C124 94 56 124 50 76C6 124 -24 56 24 50C-24 6 44 -24 50 24Z";

function graphics(beats: { time: number; strength: number }[]): Track[] {
  const pulse = (base: number, peak: number) => motion.beatPulse(beats, { duration, base, peak });
  const forms: motion.Silhouette[] = [circle, spark, flower, circle].map((path, i) => ({
    path, color: [coral, "#ff7519", "#fa3352", coral][i]!, position: [0.62, -0.23],
    rotation: i * 90, size: [0.22, 0.39],
  }));
  const label = (id: string, content: string, x: number, y: number): Track =>
    video(id, { start: 0, duration, position: [x, y],
      text: { content, font: "DejaVu Sans Mono", size: 0.029, color: ink, letter_spacing: 0.065 } });
  return [
    video("silhouette", ...forms.slice(1).map((to, i) => ({
      ...motion.morph(forms[i]!, to, { start: 2 * i, duration: 2, view: [0, 0, 100, 100],
        id: "form" + i, holdIn: 0.25, holdOut: 0.35 }),
      scale: motion.beatPulse(beats, { start: 2 * i, duration: 2, base: 1, peak: 1.16 }),
    }))),
    video("title", ...["PULSO", "FORMA", "ONDA"].map((content, i): Clip => ({
      id: "title" + i, start: i * 2, duration: 2, position: [-0.27, -0.23],
      text: { content, color: ink, size: 0.286, font: "DejaVu Sans Bold", letter_spacing: -0.045,
        animate: {
          in: { preset: "rise", by: "letter", duration: 0.38, stagger: 0.45, rotation: -8 },
          wave: { by: "letter", period: 1, delay: 0.115, offset: [0, 0.065], rotation: 3.5, scale: 0.045 },
          out: { preset: "fade", by: "letter", duration: 0.22, offset: [0, -0.25] },
        } },
    }))),
    video("ribbon", { start: 0, duration, scene: {
      pixel_shading: true,
      lighting: { direction: [-0.5, -0.7, -0.6], ambient: 0.34, intensity: 2.1,
        sky: "#b3faff", ground: "#1624f7", highlight_rolloff: 0.58 },
      objects: [{ kind: "mesh", mesh: sheet(), texture: "stripes.png", double_sided: true,
        material: { roughness: 0.31, metallic: 0.27, clearcoat: 0.25 },
        position: [0, 0.294], tilt: [-46, 0],
        deform: { amplitude: pulse(0.098, 0.17), frequency: 1.25,
          phase: [{ t: 0, v: 0 }, { t: duration, v: -3 }],
          twist: [{ t: 0, v: -50, ease: "in_out_sine" }, { t: 3, v: 70, ease: "in_out_sine" }, { t: 6, v: -50 }] } }],
    } }),
    label("brand", "DUKCUT   /   MOTION", -0.678, -0.827),
    label("edition", "ESTUDIO   014", 0.738, -0.827),
    video("rule", { start: 0, duration, position: [0, -0.72], shape: {
      size: [0.878, 0.003], color: ink,
    } }),
  ];
}

if (import.meta.main) {
  const dir = process.argv[2] ?? "target/phase14";
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "score.wav"), score());
  writeFileSync(join(dir, "stripes.png"), png((_, v) =>
    [0.68, 0.75, 0.82].some(y => Math.abs(v - y) < 0.012)
      ? [124, 242, 255] : [50, 91, 255]));
  const project: Project = {
    version: 1, output: { width: 1920, height: 1080, fps: 24, background: paper },
    assets: { music: { path: "score.wav" } },
    tracks: [{ kind: "audio", id: "sound", clips: [
      { id: "cue", asset: "music", start: 0, duration, in: 8, fade_out: 0.4 },
    ] }],
  };
  const source = join(dir, "cue.json");
  writeFileSync(source, JSON.stringify(project));
  const rhythm = await new Dukcut().beats(source, "cue");
  const events = rhythm.beats.length ? rhythm.beats : rhythm.onsets;
  writeFileSync(join(dir, "beats.json"), JSON.stringify(events, null, 2));
  project.tracks.unshift(...graphics(events));
  writeFileSync(join(dir, "project.json"), JSON.stringify(project));
  Object.assign(project.output, { width: 960, height: 540 });
  writeFileSync(join(dir, "preview.json"), JSON.stringify(project));
}
