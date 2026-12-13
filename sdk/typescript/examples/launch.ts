// bun sdk/typescript/examples/launch.ts <new-directory>
// Only the artwork generator needs playwright-core and a Chromium installation.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { motion, web, type Asset, type Clip, type Project, type Track } from "../src/index.js";
import { score } from "./score.js";

const ink = "#191924", paper = "#f7f4eb", red = "#f04424", blue = "#313cce";
const prints = [
  ["Ritmo", red, "#ffde9b"], ["Órbita", blue, "#d3f8ba"], ["Pulso", "#d8a9f1", ink],
  ["Onda", "#1e5240", "#ecff77"], ["Eco", "#f4bf27", "#ac282e"],
  ["Brisa", "#a1dedc", "#2939b0"], ["Fase", "#212028", "#ffa9ac"],
] as const;

function artwork(index: number) {
  const [name, bg, fg] = prints[index]!;
  const repeat = (n: number, draw: (i: number) => string) => Array.from({ length: n }, (_, i) => draw(i)).join("");
  const pattern = [
    () => repeat(18, i => `<ellipse rx="140" ry="315" transform="rotate(${i * 10})"/>`),
    () => repeat(18, i => `<circle r="${310 - i * 15}" cy="${-i * 8}"/>`),
    () => repeat(9, i => `<rect x="-225" y="-225" width="450" height="450" transform="rotate(${i * 10})"/>`),
    () => repeat(16, i => `<path d="M-320 ${i * 32 - 300} q160 215 320 0 t320 0"/>`),
    () => repeat(8, i => `<circle r="142" cx="158" transform="rotate(${45 * i})"/>`),
    () => repeat(23, i => `<path transform="rotate(${i * 8})" d="M-300 -80 Q0 250 300 -80"/>`),
    () => repeat(12, i => `<rect x="${-305 + i * 26}" y="${-305 + i * 26}" width="${610 - 42 * i}" height="${610 - 42 * i}" rx="75"/>`),
  ][index]!();
  return `<svg xmlns="http://www.w3.org/2000/svg" width="800" height="1000" viewBox="0 0 800 1000">
    <rect id="base" width="800" height="1000" fill="${bg}"/>
    <g id="drawing" transform="translate(400 500)" stroke="${fg}" stroke-width="12" fill="none">${pattern}</g>
    <g id="type" font-family="DejaVu Sans" fill="${fg}">
      <text x="50" y="110" font-size="88" font-weight="bold" letter-spacing="-5">${name}</text>
      <text x="745" y="105" text-anchor="end" font-size="36">0${index + 1}</text>
      <path d="M50 885 H750" stroke="${fg}" stroke-width="3"/>
      <text x="50" y="950" font-size="32" letter-spacing="4">TRAMA  /  ESTUDIOS</text>
      <circle cx="725" cy="937" r="17"/></g></svg>`;
}

async function assets(directory: string) {
  const { chromium } = require("playwright-core");
  const browser = await chromium.launch({ executablePath: process.env.DUKCUT_CHROMIUM });
  const result: Record<string, Asset> = {};
  try {
    const page = await browser.newPage({ viewport: { width: 800, height: 1000 } });
    const style = "<style>*{box-sizing:border-box}body{margin:0;font-family:'DejaVu Sans',sans-serif;color:#191924}svg{display:block;width:100%;height:auto}</style>";
    for (let i = 0; i < prints.length; i++) {
      await page.setContent(style + artwork(i));
      const name = "print" + i;
      result[name] = await web.capture(page, { directory, name });
    }
    const gallery = await browser.newPage({ viewport: { width: 2400, height: 1350 }, deviceScaleFactor: 2 });
    await gallery.setContent(style + `<style>
      body{background:white;padding:60px 96px;font-size:36px}header,nav,section{display:flex;align-items:center;gap:55px}
      header{border-bottom:2px solid #dadbe0;padding-bottom:44px}b{font-size:62px;letter-spacing:-4px;margin-right:90px}
      strong{margin-left:auto;background:#191924;color:white;padding:23px 55px;border-radius:90px;font-size:32px}
      h1{font-family:'DejaVu Serif';font-weight:400;font-size:108px;letter-spacing:-6px;margin:68px 0 38px}
      nav{margin-bottom:52px;font-size:32px}span{background:#e8e8fc;border-radius:60px;padding:20px 40px;color:#23288c}
      section{gap:36px}article{flex:1;min-width:0}svg{border-radius:20px;margin-bottom:28px}
      </style><header><b>trama.</b> Explorar <div>Mi colección</div><strong>+ Crear</strong></header>
      <h1>La colección gráfica</h1><nav><span>Destacados</span> Tipografía &nbsp; Geometría &nbsp; Color</nav>
      <section>${[1, 0, 3, 2].map(i => `<article>${artwork(i)}${prints[i]![0]} &nbsp; ↗</article>`).join("")}</section>`);
    result.gallery = await web.capture(gallery, { directory, name: "gallery" });
  } finally {
    await browser.close();
  }
  await writeFile(join(directory, "poster.svg"), artwork(0));
  for (const id of ["base", "drawing", "type"]) result[id] = { path: "poster.svg", svg_layer: id };
  await writeFile(join(directory, "pulse.wav"), score());
  result.music = { path: "pulse.wav" };
  return result;
}

export function launch(assets: Record<string, Asset>): Project {
  const tracks: Track[] = [];
  function layer(id: string, start: number, duration: number, clip: Omit<Clip, "start" | "duration">) {
    tracks.push({ id, kind: "video", clips: [{ ...clip, id: id + "_clip", start, duration }] });
  }
  function title(id: string, start: number, duration: number, content: string, y: number, size: number, color = ink, serif = false) {
    layer(id, start, duration, { position: [0, y], fade_out: 0.35, text: {
      content, size, color, font: serif ? "DejaVu Serif" : "DejaVu Sans Bold",
      letter_spacing: serif ? -0.06 : -0.035, animate: { in: { preset: "rise", by: "word", duration: 0.7 } },
    } });
  }
  title("open", 0, 3.5, "Una idea.", 0, 0.155, ink, true);
  title("brand", 3.5, 3.5, "trama.", -0.05, 0.21);
  title("tag", 4.25, 2.75, "UNA GALERÍA PARA CREAR", 0.34, 0.032, red);
  const path = motion.follow([[[-0.86, 0.32], [-0.5, -1.18], [0.48, 1.18], [0.86, -0.32]]], 3.4, { aspect: 16 / 9, smooth: true });
  layer("spark", 0, 3.5, { ...path, fade_out: 0.35,
    shape: { kind: "star", sides: 8, size: [0.055, 0.098], color: red, inner: 0.54 } });

  const camera = { position: [{ t: 0, v: [-0.1, 0.05] as [number, number] }, { t: 12, v: [0.1, 0.05] as [number, number] }] };
  tracks.push(...motion.carousel({ id: "orbit", start: 7, duration: 12, camera, turns: 1, radius: 1.02, depth: 0.48 },
    prints.map((_, i) => ({ asset: "print" + i, scale: 0.48, fade_in: 0.4, fade_out: 0.45, radius: 0.025 }))));
  title("discover", 7.35, 11.65, "Explora la colección.", 0.68, 0.075, ink, true);

  layer("app", 19, 11, { asset: "gallery", radius: 0.028, fade_in: 0.45, fade_out: 0.4,
    scale: [{ t: 0, v: 0.68, ease: "out" }, { t: 1, v: 0.81 }, { t: 6, v: 0.81, ease: "in_out" }, { t: 9, v: 1.50 }],
    position: [{ t: 0, v: [0, 0.12], ease: "out" }, { t: 1, v: [0, 0] }, { t: 6, v: [0, 0], ease: "in_out" }, { t: 9, v: [0.35, -0.60] }] });
  const cursor = motion.follow([[[0.86, 0.52], [0.24, -0.5], [-0.45, -0.63], [-0.19, 0.31]]], 3.5, { smooth: true, aspect: 16 / 9 });
  layer("mouse", 20.5, 4.5, { position: cursor.position, fade_out: 0.25, shape: { kind: "path",
    path: "M1 1 L27 19 L15 19 L8 30 Z", size: [0.04, 0.07], color: ink, outline: 0.003, outline_color: paper } });
  layer("press", 24, 0.6, { position: [-0.19, 0.31], fade_out: 0.6, shape: { kind: "ellipse",
    size: [0.065, 0.115], outline: 0.004, outline_color: paper, fill_opacity: 0 }, scale: [{ t: 0, v: 0.4 }, { t: 0.6, v: 1.7 }] });

  for (const [i, id] of ["base", "drawing", "type"].entries()) {
    layer(id, 30 + i * 0.22, 10 - i * 0.22, { asset: id, fade_in: 0.5, fade_out: 0.4, position: [-0.39, 0], scale: 0.76,
      rotation: i === 1 ? [{ t: 0, v: -75, ease: "out" }, { t: 4, v: 0 }, { t: 9, v: 45 }] : 0 });
  }
  layer("edit", 30.5, 9.5, { position: [0.39, -0.08], fade_out: 0.4, text: { content: "Hazla\ntuya.", font: "DejaVu Serif",
    letter_spacing: -0.055, align: "left", size: 0.14, color: ink, animate: { in: { by: "line", preset: "rise" } } } });
  for (let i = 0; i < 5; i++) {
    layer("chip" + i, 32 + i * 0.15, 8 - i * 0.15, { shape: { kind: "ellipse", color: prints[i]![1], size: [0.043, 0.076] },
      position: [0.17 + i * 0.105, 0.43], scale: [{ t: 0, v: 0.01 }, { t: 0.45, v: 1 }], fade_out: 0.4 });
  }

  for (let i = 0; i < 18; i++) {
    const x = (i % 6 - 2.5) * 0.285, y = (Math.floor(i / 6) - 1) * 0.58;
    const delay = i * 0.085;
    layer("wall" + i, 40 + delay, 12 - delay, { asset: "print" + (i * 3 % prints.length), radius: 0.035,
      position: [{ t: 0, v: [x, y + 1.95], ease: "out" }, { t: 1, v: [x, y] }, { t: 7 - delay, v: [x, y], ease: "in_out" },
        { t: 9 - delay, v: [x * 1.6, y * 1.6] }, { t: 12 - delay, v: [x * 2.1, y * 2.1] }],
      fade_out: 0.65, scale: [{ t: 0, v: 0.25 }, { t: 7 - delay, v: 0.25, ease: "in_out" }, { t: 12 - delay, v: 0.38 }] });
  }
  title("closing", 52, 4, "Comparte tu mirada.", 0, 0.115, ink, true);
  title("logo", 56, 4, "trama.", 0, 0.19, blue);
  // A short, small plane demonstrates shutter integration for camera-only motion.
  layer("dot", 55.5, 1.25, { shape: { kind: "ellipse", size: [0.028, 0.05], color: red },
    plane: { camera: { position: [{ t: 0, v: [0.4, 0.19] }, { t: 1.25, v: [-0.4, 0.19] }] } },
    motion_blur: { shutter: 0.1 }, fade_in: 0.2, fade_out: 0.2 });
  tracks.push({ id: "score", kind: "audio", clips: [0, 30].map(start => ({ id: "cue" + start, asset: "music", start, duration: 30, gain_db: -4 })) });
  const chapters = ["Trama", "Explorar", "Galería", "Personalizar", "Colección", "Compartir"];
  return { version: 1, output: { width: 3840, height: 2160, fps: 24, background: paper }, assets, tracks,
    markers: [0, 7, 19, 30, 40, 52].map((at, i) => ({ id: "part" + i, at, chapter: chapters[i] })) };
}

if (import.meta.main) {
  const dir = process.argv[2];
  if (!dir) throw new Error("Pass a new output directory");
  await mkdir(dir);
  await writeFile(join(dir, "project.json"), JSON.stringify(launch(await assets(dir)), null, 2));
}
