// bun sdk/typescript/examples/swallows.ts target/swallows
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { crc32, deflateSync } from "node:zlib";
import type { Clip, Composition, Key, Project, Track } from "../src/index.js";

const dir = process.argv[2] ?? "target/swallows";
mkdirSync(dir, { recursive: true });

// ---------------------------------------------------------------------------
// Deterministic procedural PNG helpers (RGB and RGBA, zero dependencies)
// ---------------------------------------------------------------------------

function pngWord(n: number): Buffer {
  const b = Buffer.alloc(4);
  b.writeUInt32BE(n >>> 0);
  return b;
}

function pngChunk(type: string, data: Buffer): Buffer {
  const body = Buffer.concat([Buffer.from(type), data]);
  return Buffer.concat([pngWord(data.length), body, pngWord(crc32(body))]);
}

function encodePng(
  width: number,
  height: number,
  channels: 3 | 4,
  fill: (x: number, y: number, out: Uint8Array, offset: number) => void,
): Buffer {
  const stride = 1 + width * channels;
  const raw = Buffer.alloc(height * stride);
  for (let y = 0; y < height; y++) {
    const row = y * stride;
    raw[row] = 0; // filter: None
    for (let x = 0; x < width; x++) {
      fill(x, y, raw, row + 1 + x * channels);
    }
  }
  const colorType = channels === 4 ? 6 : 2;
  return Buffer.concat([
    Buffer.from("89504e470d0a1a0a", "hex"),
    pngChunk(
      "IHDR",
      Buffer.concat([
        pngWord(width),
        pngWord(height),
        Buffer.from([8, colorType, 0, 0, 0]),
      ]),
    ),
    pngChunk("IDAT", deflateSync(raw, { level: 6 })),
    pngChunk("IEND", Buffer.alloc(0)),
  ]);
}

// Fast deterministic 2D smooth value noise for washi paper and woodblock grain.
function hash2(ix: number, iy: number, seed: number): number {
  let h = (Math.imul(ix, 374761393) + Math.imul(iy, 668265263) + Math.imul(seed, 1442695041)) | 0;
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967295;
}

function noise2(x: number, y: number, seed: number): number {
  const ix = Math.floor(x);
  const iy = Math.floor(y);
  const fx = x - ix;
  const fy = y - iy;
  const ux = fx * fx * (3 - 2 * fx);
  const uy = fy * fy * (3 - 2 * fy);
  const a = hash2(ix, iy, seed);
  const b = hash2(ix + 1, iy, seed);
  const c = hash2(ix, iy + 1, seed);
  const d = hash2(ix + 1, iy + 1, seed);
  return a + (b - a) * ux + (c - a + (a - b - c + d) * ux) * uy;
}

function fbm(x: number, y: number, seed: number, octaves = 3): number {
  let value = 0;
  let amp = 0.5;
  let freq = 1;
  let norm = 0;
  for (let i = 0; i < octaves; i++) {
    value += amp * noise2(x * freq, y * freq, seed + i * 31);
    norm += amp;
    amp *= 0.5;
    freq *= 2.04;
  }
  return value / norm;
}

function clampByte(v: number): number {
  return v <= 0 ? 0 : v >= 255 ? 255 : Math.round(v);
}

// ---------------------------------------------------------------------------
// 1. Washi-paper cream sky (warm top parchment -> luminous ivory horizon)
// ---------------------------------------------------------------------------

function makeWashiSky(width: number, height: number): Buffer {
  return encodePng(width, height, 3, (x, y, out, off) => {
    const u = x / (width - 1);
    const v = y / (height - 1);
    // Warm cream gradient matched to the reference ukiyo-e print.
    const t = Math.pow(Math.min(1, v * 1.35), 0.85);
    const baseR = 221 + (246 - 221) * t;
    const baseG = 197 + (236 - 197) * t;
    const baseB = 162 + (206 - 162) * t;

    // Gentle cloudy wash and handmade kozo paper mottling.
    const cloud = (fbm(u * 5.2, v * 3.8, 11, 4) - 0.5) * 18;
    const fine = (fbm(u * 38, v * 28, 73, 3) - 0.5) * 9;
    // Subtle vertical/horizontal paper fiber strands.
    const fiberH = (noise2(u * 14, v * 165, 19) - 0.5) * 5.5;
    const fiberV = (noise2(u * 110, v * 18, 29) - 0.5) * 3.5;
    // Slight warm golden glow near the center horizon above the sun.
    const dx = (u - 0.49) * 1.45;
    const dy = (v - 0.52) * 1.8;
    const glow = Math.exp(-(dx * dx + dy * dy) * 2.2) * 8;

    const delta = cloud + fine + fiberH + fiberV;
    out[off] = clampByte(baseR + delta + glow);
    out[off + 1] = clampByte(baseG + delta * 0.94 + glow * 0.72);
    out[off + 2] = clampByte(baseB + delta * 0.82 + glow * 0.3);
  });
}

// ---------------------------------------------------------------------------
// 2. Giant vermilion-persimmon woodblock rising sun (RGBA with horizontal grain)
// ---------------------------------------------------------------------------

function makeWoodblockSun(width: number, height: number): Buffer {
  // Exact low-horizon dome geometry sampled from the reference illustration:
  // crest near x = 0.49, y = 0.496; edges near y = 0.67 at x = 0 and x = 1.
  const cx = width * 0.49;
  const radius = height * 2.14;
  const cy = height * 0.496 + radius;

  return encodePng(width, height, 4, (x, y, out, off) => {
    const u = x / (width - 1);
    const v = y / (height - 1);
    const dx = x - cx;
    const dy = y - cy;
    // Subtle hand-carved irregularity along the sun's rim.
    const rimWobble = (noise2(u * 26, 3.1, 41) - 0.5) * 2.4;
    const dist = Math.hypot(dx, dy) - (radius + rimWobble);
    if (dist > 1.8) {
      out[off] = 0;
      out[off + 1] = 0;
      out[off + 2] = 0;
      out[off + 3] = 0;
      return;
    }
    const alpha = dist <= -1.2 ? 1 : Math.max(0, Math.min(1, (1.8 - dist) / 3.0));

    // Vertical ukiyo-e bokashi (ink gradation): deeper vermilion near the top rim,
    // glowing warm persimmon-ochre toward the bottom.
    const depth = Math.max(0, Math.min(1, (v - 0.49) / 0.51));
    const rimShadow = Math.exp(-Math.max(0, -dist) / 14) * 18;
    let r = 198 + (222 - 198) * depth - rimShadow * 0.8;
    let g = 67 + (128 - 67) * Math.pow(depth, 0.92) - rimShadow * 0.9;
    let b = 32 + (62 - 32) * depth - rimShadow * 0.5;

    // Characteristic horizontal Japanese woodblock grain streaks across the sun.
    const woodBroad = (fbm(u * 4.5, v * 58, 101, 3) - 0.5) * 24;
    const woodFine = (noise2(u * 9.5, v * 210, 137) - 0.5) * 16;
    const woodRipple = Math.sin(v * 340 + fbm(u * 3.2, v * 12, 151, 2) * 9) * 5.5;
    const inkMottle = (fbm(u * 10, v * 16, 173, 3) - 0.5) * 12;

    const grain = woodBroad + woodFine + woodRipple + inkMottle;
    out[off] = clampByte(r + grain * 0.72);
    out[off + 1] = clampByte(g + grain * 0.58);
    out[off + 2] = clampByte(b + grain * 0.34);
    out[off + 3] = clampByte(alpha * 255);
  });
}

// ---------------------------------------------------------------------------
// 3. Delicate kozo paper overlay (multiplied lightly over the entire print)
// ---------------------------------------------------------------------------

function makePaperOverlay(width: number, height: number): Buffer {
  return encodePng(width, height, 4, (x, y, out, off) => {
    const u = x / (width - 1);
    const v = y / (height - 1);
    const tooth = fbm(u * 64, v * 42, 211, 3);
    const strand = noise2(u * 18, v * 180, 223);
    const tone = 216 + (tooth - 0.5) * 44 + (strand - 0.5) * 24;
    out[off] = clampByte(tone);
    out[off + 1] = clampByte(tone * 0.97);
    out[off + 2] = clampByte(tone * 0.91);
    out[off + 3] = 255;
  });
}

// ---------------------------------------------------------------------------
// 4. Serene Japanese pentatonic koto & dawn-wind soundtrack (48 kHz stereo WAV)
// ---------------------------------------------------------------------------

function makeSwallowsScore(durationSeconds: number): Buffer {
  const rate = 48000;
  const totalSamples = Math.ceil(durationSeconds * rate);
  const left = new Float32Array(totalSamples);
  const right = new Float32Array(totalSamples);

  // Deterministic PRNG for warm filtered breeze noise.
  let rng = 0x5eed1234;
  const rand = () => {
    rng = (Math.imul(rng, 1664525) + 1013904223) >>> 0;
    return rng / 2147483648 - 1;
  };

  // Soft low-passed breeze + meditative D2/A2 warm drone.
  let lpL = 0;
  let lpR = 0;
  let lpL2 = 0;
  let lpR2 = 0;
  for (let i = 0; i < totalSamples; i++) {
    const t = i / rate;
    const env =
      Math.min(1, t / 1.8) * Math.min(1, Math.max(0, (durationSeconds - t) / 2.0));
    // Gentle breeze swell peaking around the middle of the swallows' pass.
    const swell = 0.55 + 0.45 * Math.sin((t / durationSeconds) * Math.PI);
    const cutoff = 0.014 + 0.01 * swell;
    lpL += (rand() - lpL) * cutoff;
    lpL2 += (lpL - lpL2) * (cutoff * 0.6);
    lpR += (rand() - lpR) * cutoff;
    lpR2 += (lpR - lpR2) * (cutoff * 0.6);
    const windL = lpL2 * 0.24 * swell * env;
    const windR = lpR2 * 0.24 * swell * env;

    // Subtle warm drone (D2 = 73.42 Hz, A2 = 110.0 Hz, D3 = 146.83 Hz).
    const droneEnv = env * (0.35 + 0.65 * Math.sin((t / durationSeconds) * Math.PI));
    const d2 = Math.sin(2 * Math.PI * 73.416 * t);
    const a2 = Math.sin(2 * Math.PI * 110.0 * t + 0.4);
    const d3 = Math.sin(2 * Math.PI * 146.832 * t + 1.1);
    const drone = (d2 * 0.075 + a2 * 0.045 + d3 * 0.025) * droneEnv;

    left[i] = windL + drone;
    right[i] = windR + drone;
  }

  // Add plucked koto notes (Japanese Yo pentatonic in D: D, E, G, A, B).
  const notes: Array<{ t: number; freq: number; gain: number; decay: number; pan: number }> = [
    { t: 0.45, freq: 293.66, gain: 0.24, decay: 2.8, pan: -0.25 }, // D4
    { t: 1.35, freq: 329.63, gain: 0.20, decay: 2.4, pan: 0.15 },  // E4
    { t: 2.20, freq: 440.00, gain: 0.25, decay: 3.1, pan: -0.1 },  // A4
    { t: 3.10, freq: 392.00, gain: 0.19, decay: 2.2, pan: 0.28 },  // G4
    { t: 3.85, freq: 587.33, gain: 0.24, decay: 3.3, pan: -0.18 }, // D5
    { t: 4.95, freq: 659.25, gain: 0.22, decay: 3.0, pan: 0.05 },  // E5
    { t: 5.75, freq: 440.00, gain: 0.26, decay: 3.5, pan: -0.05 }, // A4 (hero alignment)
    { t: 5.92, freq: 587.33, gain: 0.21, decay: 3.4, pan: 0.12 },  // D5 shimmer
    { t: 6.20, freq: 783.99, gain: 0.16, decay: 3.2, pan: 0.30 },  // G5
    { t: 7.40, freq: 659.25, gain: 0.20, decay: 2.8, pan: -0.22 }, // E5
    { t: 8.35, freq: 493.88, gain: 0.18, decay: 2.6, pan: 0.20 },  // B4
    { t: 9.25, freq: 440.00, gain: 0.22, decay: 3.2, pan: -0.10 }, // A4
    { t: 10.30, freq: 293.66, gain: 0.25, decay: 3.8, pan: 0.0 },  // D4 resolve
  ];

  for (const n of notes) {
    const start = Math.floor(n.t * rate);
    const len = Math.min(totalSamples - start, Math.floor((n.decay + 1.0) * rate));
    const panL = Math.cos(((n.pan + 1) * Math.PI) / 4);
    const panR = Math.sin(((n.pan + 1) * Math.PI) / 4);
    for (let k = 0; k < len; k++) {
      const dt = k / rate;
      // Soft silk-string pluck envelope + natural koto pitch bend settling.
      const attack = Math.min(1, dt / 0.009);
      const bend = 1 + 0.012 * Math.exp(-dt * 18);
      const phase = 2 * Math.PI * n.freq * dt * bend;
      const body =
        Math.sin(phase) * Math.exp(-dt / n.decay) +
        0.48 * Math.sin(phase * 2.002) * Math.exp(-dt / (n.decay * 0.55)) +
        0.22 * Math.sin(phase * 3.005) * Math.exp(-dt / (n.decay * 0.32)) +
        0.09 * Math.sin(phase * 4.01) * Math.exp(-dt / (n.decay * 0.18));
      const s = body * attack * n.gain;
      const idx = start + k;
      left[idx] = (left[idx] ?? 0) + s * panL;
      right[idx] = (right[idx] ?? 0) + s * panR;
    }
  }

  // Subtle soft-clip + 16-bit PCM WAV header.
  const dataSize = totalSamples * 4;
  const buf = Buffer.alloc(44 + dataSize);
  buf.write("RIFF", 0);
  buf.writeUInt32LE(36 + dataSize, 4);
  buf.write("WAVEfmt ", 8);
  buf.writeUInt32LE(16, 16);
  buf.writeUInt16LE(1, 20); // PCM
  buf.writeUInt16LE(2, 22); // stereo
  buf.writeUInt32LE(rate, 24);
  buf.writeUInt32LE(rate * 4, 28);
  buf.writeUInt16LE(4, 32);
  buf.writeUInt16LE(16, 34);
  buf.write("data", 36);
  buf.writeUInt32LE(dataSize, 40);
  let pos = 44;
  for (let i = 0; i < totalSamples; i++) {
    const l = Math.tanh((left[i] ?? 0) * 1.15);
    const r = Math.tanh((right[i] ?? 0) * 1.15);
    buf.writeInt16LE(Math.max(-32767, Math.min(32767, Math.round(l * 31000))), pos);
    buf.writeInt16LE(Math.max(-32767, Math.min(32767, Math.round(r * 31000))), pos + 2);
    pos += 4;
  }
  return buf;
}

// ---------------------------------------------------------------------------
// 5. Detailed ukiyo-e Barn Swallow SVG Paths (exact matching commands for morph!)
//    Coordinate space: viewBox [0, 0, 400, 320], swallow flying left -> right.
// ---------------------------------------------------------------------------

const SWALLOW_VIEW: [number, number, number, number] = [0, 0, 400, 320];

// Near wing: broad, lush curved ukiyo-e fan wing with delicate primary feather tips
// (pose 0 — matches the hero swallow's iconic outstretched indigo wing in the print!)
// Command sequence: M, C, C, L, L, L, L, L, L, L, L, C, C, Z
const NEAR_WING_UP =
  "M 262 184 " +
  "C 242 130 198 68 102 34 " +
  "C 106 46 116 58 124 66 " +
  "L 106 60 L 126 80 L 112 79 L 134 99 L 122 101 L 146 121 L 136 125 L 160 144 " +
  "C 172 162 188 182 204 198 " +
  "C 224 202 246 196 262 184 Z";

// Near wing: deep, sweeping aerodynamic downstroke (pose 1 — exact same commands!)
const NEAR_WING_DOWN =
  "M 262 192 " +
  "C 248 234 212 276 138 308 " +
  "C 142 296 148 284 156 274 " +
  "L 142 274 L 160 258 L 148 256 L 168 240 L 158 236 L 178 222 L 172 218 L 192 206 " +
  "C 206 200 220 198 232 198 " +
  "C 244 198 254 196 262 192 Z";

// Broad slate-teal wing covert panel (gives the rich painterly two-tone blue sheen!)
// Command sequence: M, C, C, C, Z
const NEAR_COVERT_UP =
  "M 256 184 " +
  "C 238 142 208 98 148 64 " +
  "C 156 102 174 148 198 186 " +
  "C 218 196 240 194 256 184 Z";

const NEAR_COVERT_DOWN =
  "M 256 192 " +
  "C 244 224 218 256 172 280 " +
  "C 182 254 196 226 212 204 " +
  "C 226 198 242 196 256 192 Z";

// Subtle lighter slate-indigo feather-vane highlights fanning across the broad wing
// Command sequence: M, C, C, C, Z
const NEAR_FEATHERS_UP =
  "M 232 172 C 206 134 170 92 118 52 C 132 76 154 114 180 156 C 198 176 216 180 232 172 Z";
const NEAR_FEATHERS_DOWN =
  "M 232 196 C 214 222 186 254 148 290 C 160 268 176 242 196 216 C 208 202 220 198 232 196 Z";

// Far wing: tucked cleanly just behind the leading shoulder (natural perspective, no split gap!)
// Command sequence: M, C, C, C, Z
const FAR_WING_UP =
  "M 264 182 " +
  "C 246 140 218 96 172 68 " +
  "C 178 96 194 134 216 168 " +
  "C 232 180 248 184 264 182 Z";

const FAR_WING_DOWN =
  "M 264 192 " +
  "C 254 218 236 246 206 266 " +
  "C 212 246 224 224 238 206 " +
  "C 248 198 256 194 264 192 Z";

// Forked swallow tail: slender scissor streamers opening and closing gently
// Command sequence: M, C, L, C, L, C, Z
const TAIL_OPEN =
  "M 196 202 " +
  "C 162 194 126 182 88 168 " +
  "L 142 202 " +
  "C 124 214 98 232 74 252 " +
  "L 162 222 " +
  "C 176 216 188 212 196 202 Z";

const TAIL_CLOSED =
  "M 196 204 " +
  "C 162 200 126 194 88 184 " +
  "L 144 206 " +
  "C 126 216 102 228 82 242 " +
  "L 162 220 " +
  "C 176 214 188 210 196 204 Z";

// Sleek aerodynamic swallow body, dark navy crown & sharp pointed beak
const BODY_DARK =
  "M 178 206 " +
  "C 202 188 242 178 278 178 " +
  "C 294 178 308 182 316 190 " +
  "L 334 193 L 315 198 " +
  "C 306 214 284 226 254 230 " +
  "C 222 234 194 222 178 206 Z";

// Crisp luminous cream-ivory belly sweeping smoothly under the breast
const BODY_BELLY =
  "M 192 214 " +
  "C 216 216 248 214 274 206 " +
  "C 286 202 294 202 300 205 " +
  "C 290 219 268 229 242 230 " +
  "C 218 231 200 223 192 214 Z";

// Delicate dark russet-chestnut throat patch tucked right under the chin/cheek
const BODY_THROAT =
  "M 290 191 " +
  "C 300 190 309 192 314 196 " +
  "C 311 204 303 209 294 209 " +
  "C 289 208 288 201 290 195 Z";

// Subtle twin pale ivory flecks tucked inside the swallow tail fork
const TAIL_SPOTS =
  "M 138 196 C 142 195 145 197 144 199.5 C 142 201 138 200.5 136.5 198.5 C 135.5 197 136.5 196 138 196 Z " +
  "M 139 210 C 143 209 146 211 145 213.5 C 143 215 139 214.5 137.5 212.5 C 136.5 211 137.5 210 139 210 Z";

// Dark eye with crisp crown contour
const EYE_DOT =
  "M 299 186.5 C 301.2 186.5 303 188 303 189.8 C 303 191.6 301.2 193 299 193 " +
  "C 296.8 193 295 191.6 295 189.8 C 295 188 296.8 186.5 299 186.5 Z";

// ---------------------------------------------------------------------------
// 6. Build reusable looping swallow compositions
// ---------------------------------------------------------------------------

function makeSwallowComposition(
  prefix: string,
  cycleDuration: number,
  nearMorph: Key<number>[],
  farMorph: Key<number>[],
  tailMorph: Key<number>[],
  bodyBob: Key<[number, number]>[],
  wingSize: [number, number] = [0.72, 0.72],
): Composition {
  const pathClip = (
    id: string,
    path: string,
    color: string,
    opts?: {
      morphTo?: string;
      morph?: Key<number>[];
      position?: Key<[number, number]>;
      outline?: number;
      outlineColor?: string;
    },
  ): Track => ({
    id: `${prefix}_${id}_t`,
    kind: "video",
    clips: [
      {
        id: `${prefix}_${id}`,
        start: 0,
        duration: cycleDuration,
        position: opts?.position ? bodyBob : bodyBob,
        shape: {
          kind: "path",
          size: wingSize,
          view: SWALLOW_VIEW,
          path,
          color,
          ...(opts?.morphTo ? { morph_to: opts.morphTo, morph: opts.morph } : {}),
          ...(opts?.outline
            ? { outline: opts.outline, outline_color: opts.outlineColor ?? "#101b26" }
            : {}),
        },
      },
    ],
  });

  return {
    tracks: [
      pathClip("far_wing", FAR_WING_UP, "#152536", {
        morphTo: FAR_WING_DOWN,
        morph: farMorph,
      }),
      pathClip("tail", TAIL_OPEN, "#142230", {
        morphTo: TAIL_CLOSED,
        morph: tailMorph,
      }),
      pathClip("tail_spots", TAIL_SPOTS, "#e7ddc0"),
      pathClip("body_dark", BODY_DARK, "#1d3348", {
        outline: 0.002,
        outlineColor: "#101a24",
      }),
      pathClip("body_belly", BODY_BELLY, "#f2ead1"),
      pathClip("body_throat", BODY_THROAT, "#842e20"),
      pathClip("eye", EYE_DOT, "#0a1118"),
      pathClip("near_wing", NEAR_WING_UP, "#1c3348", {
        morphTo: NEAR_WING_DOWN,
        morph: nearMorph,
        outline: 0.002,
        outlineColor: "#0e1924",
      }),
      pathClip("near_covert", NEAR_COVERT_UP, "#30526c", {
        morphTo: NEAR_COVERT_DOWN,
        morph: nearMorph,
      }),
      pathClip("near_feathers", NEAR_FEATHERS_UP, "#1d3a52", {
        morphTo: NEAR_FEATHERS_DOWN,
        morph: nearMorph,
      }),
    ],
  };
}

// Hero & companion swallow cycle (1.45s): lively rhythmic wingbeats + graceful high-wing glide!
const heroNearMorph: Key<number>[] = [
  { t: 0.0, v: 0.02, ease: "in_out_sine" },
  { t: 0.28, v: 0.0, ease: "in_quad" },
  { t: 0.50, v: 0.98, ease: "out_cubic" },
  { t: 0.76, v: 0.04, ease: "in_quad" },
  { t: 0.96, v: 0.94, ease: "out_cubic" },
  { t: 1.22, v: 0.02, ease: "in_out_sine" },
  { t: 1.45, v: 0.02 },
];

const heroFarMorph: Key<number>[] = [
  { t: 0.0, v: 0.06, ease: "in_out_sine" },
  { t: 0.25, v: 0.02, ease: "in_quad" },
  { t: 0.47, v: 0.94, ease: "out_cubic" },
  { t: 0.72, v: 0.08, ease: "in_quad" },
  { t: 0.93, v: 0.90, ease: "out_cubic" },
  { t: 1.20, v: 0.05, ease: "in_out_sine" },
  { t: 1.45, v: 0.06 },
];

const heroTailMorph: Key<number>[] = [
  { t: 0.0, v: 0.1, ease: "in_out_sine" },
  { t: 0.50, v: 0.85, ease: "in_out_sine" },
  { t: 0.76, v: 0.15, ease: "in_out_sine" },
  { t: 0.96, v: 0.82, ease: "in_out_sine" },
  { t: 1.24, v: 0.08, ease: "in_out_sine" },
  { t: 1.45, v: 0.1 },
];

const heroBodyBob: Key<[number, number]>[] = [
  { t: 0.0, v: [0, 0.0], ease: "in_out_sine" },
  { t: 0.28, v: [0, 0.012], ease: "out_sine" },
  { t: 0.52, v: [0, -0.024], ease: "in_out_sine" },
  { t: 0.76, v: [0, 0.014], ease: "out_sine" },
  { t: 0.98, v: [0, -0.022], ease: "in_out_sine" },
  { t: 1.24, v: [0, 0.008], ease: "in_out_sine" },
  { t: 1.45, v: [0, 0.0] },
];

// Agile right-flank glider cycle (1.25s): sleek tucked glide + nimble double flap!
const gliderNearMorph: Key<number>[] = [
  { t: 0.0, v: 0.46, ease: "in_out_sine" },
  { t: 0.42, v: 0.54, ease: "in_quad" },
  { t: 0.60, v: 0.98, ease: "out_cubic" },
  { t: 0.80, v: 0.08, ease: "in_quad" },
  { t: 0.98, v: 0.92, ease: "out_cubic" },
  { t: 1.15, v: 0.38, ease: "in_out_sine" },
  { t: 1.25, v: 0.46 },
];

const gliderFarMorph: Key<number>[] = [
  { t: 0.0, v: 0.50, ease: "in_out_sine" },
  { t: 0.40, v: 0.58, ease: "in_quad" },
  { t: 0.57, v: 0.94, ease: "out_cubic" },
  { t: 0.77, v: 0.12, ease: "in_quad" },
  { t: 0.95, v: 0.88, ease: "out_cubic" },
  { t: 1.12, v: 0.42, ease: "in_out_sine" },
  { t: 1.25, v: 0.50 },
];

const gliderTailMorph: Key<number>[] = [
  { t: 0.0, v: 0.7, ease: "in_out_sine" },
  { t: 0.60, v: 0.25, ease: "in_out_sine" },
  { t: 0.98, v: 0.85, ease: "in_out_sine" },
  { t: 1.25, v: 0.7 },
];

const gliderBodyBob: Key<[number, number]>[] = [
  { t: 0.0, v: [0, 0.0], ease: "in_out_sine" },
  { t: 0.42, v: [0, 0.010], ease: "out_sine" },
  { t: 0.62, v: [0, -0.020], ease: "in_out_sine" },
  { t: 1.00, v: [0, -0.016], ease: "in_out_sine" },
  { t: 1.25, v: [0, 0.0] },
];

// ---------------------------------------------------------------------------
// 7. Write generated media assets
// ---------------------------------------------------------------------------

const duration = 12;
writeFileSync(join(dir, "washi-sky.png"), makeWashiSky(1920, 1080));
writeFileSync(join(dir, "woodblock-sun.png"), makeWoodblockSun(1920, 1080));
writeFileSync(join(dir, "paper-overlay.png"), makePaperOverlay(1920, 1080));
writeFileSync(join(dir, "score.wav"), makeSwallowsScore(duration + 0.5));

// ---------------------------------------------------------------------------
// 8. Assemble the full dukcut project timeline
// ---------------------------------------------------------------------------

// Delicate horizontal golden-cream mist/shimmer bars on the left shoulder of the sun
// (matching the iconic pale horizontal lines in the reference woodblock print).
const mistSpecs = [
  { id: "mist_1", y: 0.365, x0: -0.90, x1: -0.68, w: 0.22, h: 0.0044, op: 0.80, delay: 0.5 },
  { id: "mist_2", y: 0.425, x0: -0.80, x1: -0.58, w: 0.26, h: 0.0048, op: 0.88, delay: 0.3 },
  { id: "mist_3", y: 0.482, x0: -1.00, x1: -0.80, w: 0.20, h: 0.0040, op: 0.76, delay: 0.8 },
  { id: "mist_4", y: 0.540, x0: -0.93, x1: -0.71, w: 0.22, h: 0.0044, op: 0.78, delay: 0.5 },
  { id: "mist_5", y: 0.595, x0: -1.04, x1: -0.84, w: 0.18, h: 0.0038, op: 0.68, delay: 1.0 },
];

const mistTracks: Track[] = mistSpecs.map((m, idx) => ({
  id: m.id,
  kind: "video",
  clips: [
    {
      id: `${m.id}_clip`,
      start: 0,
      duration,
      position: [
        { t: 0, v: [m.x0, m.y + 0.14], ease: "out_cubic" },
        { t: 3.8, v: [m.x0 + (m.x1 - m.x0) * 0.38, m.y + 0.01], ease: "in_out_sine" },
        { t: duration, v: [m.x1, m.y - 0.015] },
      ],
      opacity: [
        { t: 0, v: 0, ease: "out_sine" },
        { t: m.delay + 1.8, v: m.op, ease: "in_out_sine" },
        { t: 6.5, v: Math.min(1, m.op * 1.08), ease: "in_out_sine" },
        { t: duration - 1.2, v: m.op * 0.85, ease: "in_sine" },
        { t: duration, v: 0.2 },
      ],
      shape: {
        kind: "rect",
        size: [m.w, m.h],
        radius: 0.002,
        gradient: {
          angle: 90,
          stops: [
            { at: 0, color: "#f4dfb0", opacity: 0.15 },
            { at: 0.25, color: "#f6e5bc", opacity: 1.0 },
            { at: 0.75, color: "#f4dfb0", opacity: 0.95 },
            { at: 1, color: "#f0d39c", opacity: 0.0 },
          ],
        },
      },
      effects: {
        displace: { amount: 0.0014, size: 0.05, speed: 0.3, seed: 30 + idx },
      },
    },
  ],
}));

// Subtle warm sunlit pollen/dust motes drifting slowly across the golden air.
const moteConfigs = [
  { x0: -0.78, y0: 0.12, x1: -0.25, y1: -0.35, size: 0.007, op: 0.45 },
  { x0: -0.30, y0: -0.05, x1: 0.28, y1: -0.58, size: 0.006, op: 0.38 },
  { x0: 0.10, y0: 0.05, x1: 0.68, y1: -0.40, size: 0.008, op: 0.42 },
  { x0: -0.55, y0: -0.32, x1: 0.05, y1: -0.78, size: 0.005, op: 0.32 },
  { x0: 0.35, y0: 0.16, x1: 0.88, y1: -0.26, size: 0.0065, op: 0.36 },
];

const moteTracks: Track[] = moteConfigs.map((m, i) => ({
  id: `mote_${i}`,
  kind: "video",
  clips: [
    {
      id: `mote_clip_${i}`,
      start: 0,
      duration,
      position: [
        { t: 0, v: [m.x0, m.y0], ease: "in_out_sine" },
        { t: duration, v: [m.x1, m.y1] },
      ],
      opacity: [
        { t: 0, v: 0, ease: "in_out_sine" },
        { t: 2.5 + i * 0.4, v: m.op, ease: "in_out_sine" },
        { t: 8.5, v: m.op * 0.7, ease: "in_out_sine" },
        { t: duration, v: 0 },
      ],
      shape: {
        kind: "ellipse",
        size: [m.size * (9 / 16), m.size],
        color: "#f8ecc8",
      },
      effects: { blur: 0.003 },
    },
  ],
}));

const tracks: Track[] = [
  // 1. Washi paper sky with static print grain (grain.hold = 0!)
  {
    id: "sky",
    kind: "video",
    clips: [
      {
        id: "sky_clip",
        asset: "washi_sky",
        start: 0,
        duration,
        grade: {
          brightness: [
            { t: 0, v: -0.04, ease: "out_sine" },
            { t: 4.5, v: 0.0, ease: "in_out_sine" },
            { t: duration, v: 0.015 },
          ],
          temperature: [
            { t: 0, v: -0.03, ease: "out_sine" },
            { t: 5.5, v: 0.02, ease: "in_out_sine" },
            { t: duration, v: 0.05 },
          ],
        },
        effects: {
          grain: { amount: 0.14, size: 0.0024, chroma: 0.06, response: 0.6, hold: 0, seed: 7 },
        },
      },
    ],
  },

  // 2. Soft golden sunrise halo breathing gently behind the vermilion sun crest
  {
    id: "sun_halo",
    kind: "video",
    clips: [
      {
        id: "sun_halo_clip",
        start: 0,
        duration,
        position: [
          { t: 0, v: [-0.02, 0.34], ease: "out_cubic" },
          { t: 4.2, v: [-0.02, 0.14], ease: "in_out_sine" },
          { t: duration, v: [-0.02, 0.10] },
        ],
        opacity: [
          { t: 0, v: 0.18, ease: "out_sine" },
          { t: 5.5, v: 0.38, ease: "in_out_sine" },
          { t: duration, v: 0.44 },
        ],
        shape: {
          kind: "ellipse",
          size: [1.35, 0.92],
          gradient: {
            kind: "radial",
            center: [0.5, 0.5],
            radius: 0.5,
            stops: [
              { at: 0, color: "#f6c982", opacity: 0.72 },
              { at: 0.55, color: "#f2dba8", opacity: 0.22 },
              { at: 1, color: "#f4e9ca", opacity: 0.0 },
            ],
          },
        },
      },
    ],
  },

  // 3. Giant vermilion woodblock sun rising gently with smooth atmospheric heat shimmer
  {
    id: "sun",
    kind: "video",
    clips: [
      {
        id: "sun_clip",
        asset: "woodblock_sun",
        start: 0,
        duration,
        scale: 1.08,
        position: [
          { t: 0, v: [0, 0.24], ease: "out_cubic" },
          { t: 4.0, v: [0, 0.02], ease: "in_out_sine" },
          { t: 6.0, v: [0, 0.005], ease: "in_out_sine" },
          { t: duration, v: [0, -0.025] },
        ],
        effects: {
          displace: {
            amount: [
              { t: 0, v: 0.0022, ease: "in_out_sine" },
              { t: 6, v: 0.0032, ease: "in_out_sine" },
              { t: duration, v: 0.0026 },
            ],
            size: 0.075,
            speed: 0.4,
            seed: 19,
          },
        },
      },
    ],
  },

  // 4. Delicate pale cream/gold horizontal woodblock mist lines across the sun's left face
  ...mistTracks,

  // 5. Sunlit warm air motes
  ...moteTracks,

  // 6. Upper-left companion swallow (looping composition + hand-drawn woodblock line boil!)
  // Passes right through the iconic upper-left position around t = 5.8s.
  {
    id: "swallow_left",
    kind: "video",
    clips: [
      {
        id: "swallow_left_clip",
        composition: "swallow_cycle",
        loop: true,
        in: 0.18,
        start: 0,
        duration,
        scale: [
          { t: 0, v: 0.30, ease: "in_out_sine" },
          { t: 5.8, v: 0.35, ease: "in_out_sine" },
          { t: duration, v: 0.32 },
        ],
        position: [
          { t: 0, v: [-1.28, -0.44], ease: "out_sine" },
          { t: 3.0, v: [-0.95, -0.56], ease: "in_out_sine" },
          { t: 5.8, v: [-0.66, -0.63], ease: "in_out_sine" },
          { t: 9.0, v: [-0.14, -0.66], ease: "in_out_sine" },
          { t: duration, v: [0.56, -0.68] },
        ],
        rotation: [
          { t: 0, v: -9, ease: "in_out_sine" },
          { t: 3.0, v: -5, ease: "in_out_sine" },
          { t: 5.8, v: -2, ease: "in_out_sine" },
          { t: 9.0, v: -4, ease: "in_out_sine" },
          { t: duration, v: -3 },
        ],
        effects: {
          displace: { amount: 0.0022, size: 0.04, hold: 3, seed: 42 },
        },
        motion_blur: { shutter: 0.3, footage: false },
      },
    ],
  },

  // 7. Lower-right agile swallow (looping glider composition + line boil)
  // Passes right through the iconic lower-right position around t = 5.8s.
  {
    id: "swallow_right",
    kind: "video",
    clips: [
      {
        id: "swallow_right_clip",
        composition: "swallow_glider",
        loop: true,
        in: 0.42,
        start: 0,
        duration,
        scale: [
          { t: 0, v: 0.24, ease: "in_out_sine" },
          { t: 5.8, v: 0.28, ease: "in_out_sine" },
          { t: duration, v: 0.26 },
        ],
        position: [
          { t: 0, v: [-0.92, -0.02], ease: "out_sine" },
          { t: 3.0, v: [-0.20, -0.14], ease: "in_out_sine" },
          { t: 5.8, v: [0.48, -0.22], ease: "in_out_sine" },
          { t: 8.8, v: [0.96, -0.34], ease: "in_out_sine" },
          { t: duration, v: [1.38, -0.50] },
        ],
        rotation: [
          { t: 0, v: -7, ease: "in_out_sine" },
          { t: 3.0, v: -4, ease: "in_out_sine" },
          { t: 5.8, v: -4, ease: "in_out_sine" },
          { t: 8.8, v: -10, ease: "in_out_sine" },
          { t: duration, v: -12 },
        ],
        effects: {
          displace: { amount: 0.002, size: 0.038, hold: 3, seed: 84 },
        },
        motion_blur: { shutter: 0.3, footage: false },
      },
    ],
  },

  // 8. Hero center swallow — foreground star!
  // At t ≈ 5.8s (4 full 1.45s cycles -> pose 0!) it glides right over the crest of the
  // vermilion sun with its iconic broad high indigo wing raised against the cream sky.
  {
    id: "swallow_center",
    kind: "video",
    clips: [
      {
        id: "swallow_center_clip",
        composition: "swallow_cycle",
        loop: true,
        in: 0.06,
        start: 0,
        duration,
        scale: [
          { t: 0, v: 0.56, ease: "out_sine" },
          { t: 5.8, v: 0.68, ease: "in_out_sine" },
          { t: duration, v: 0.62 },
        ],
        position: [
          { t: 0, v: [-1.32, -0.22], ease: "out_sine" },
          { t: 3.0, v: [-0.66, -0.38], ease: "in_out_sine" },
          { t: 5.8, v: [-0.04, -0.44], ease: "in_out_sine" },
          { t: 8.8, v: [0.62, -0.50], ease: "in_out_sine" },
          { t: duration, v: [1.34, -0.60] },
        ],
        rotation: [
          { t: 0, v: -9, ease: "in_out_sine" },
          { t: 3.0, v: -5, ease: "in_out_sine" },
          { t: 5.8, v: -2, ease: "in_out_sine" },
          { t: 8.8, v: -6, ease: "in_out_sine" },
          { t: duration, v: -8 },
        ],
        effects: {
          displace: { amount: 0.0024, size: 0.042, hold: 3, seed: 108 },
        },
        motion_blur: { shutter: 0.32, footage: false },
      },
    ],
  },

  // 9. Unified handmade kozo paper texture multiplied gently over the whole print
  {
    id: "paper_texture",
    kind: "video",
    clips: [
      {
        id: "paper_texture_clip",
        asset: "paper_overlay",
        start: 0,
        duration,
        blend: "multiply",
        opacity: 0.22,
      },
    ],
  },

  // 10. Subtle meditative camera push-in, warm woodblock print grade & boiling 8fps paper grain
  {
    id: "finish",
    kind: "video",
    clips: [
      {
        id: "finish_clip",
        adjustment: {},
        start: 0,
        duration,
        scale: [
          { t: 0, v: 1.01, ease: "in_out_sine" },
          { t: duration, v: 1.06 },
        ],
        position: [
          { t: 0, v: [0.012, 0.008], ease: "in_out_sine" },
          { t: duration, v: [-0.012, -0.01] },
        ],
        grade: {
          contrast: 1.04,
          saturation: 1.04,
          temperature: 0.02,
          curves: {
            master: [
              [0, 0.015],
              [0.3, 0.28],
              [0.75, 0.78],
              [1, 0.99],
            ],
          },
        },
        effects: {
          vignette: 0.14,
          grain: {
            amount: 0.15,
            size: 0.0024,
            chroma: 0.06,
            response: 0.65,
            hold: 3,
            seed: 2026,
          },
        },
      },
    ],
  },

  // 11. Serene washi-paper fade in & fade out (clean full-frame parchment veil)
  {
    id: "veil",
    kind: "video",
    clips: [
      {
        id: "veil_in",
        start: 0,
        duration: 0.9,
        opacity: [
          { t: 0, v: 1, ease: "out_cubic" },
          { t: 0.9, v: 0 },
        ],
        shape: { kind: "rect", size: [1.1, 1.1], color: "#eadbc0" },
      },
      {
        id: "veil_out",
        start: duration - 1.1,
        duration: 1.1,
        opacity: [
          { t: 0, v: 0, ease: "in_cubic" },
          { t: 1.1, v: 1 },
        ],
        shape: { kind: "rect", size: [1.1, 1.1], color: "#eadbc0" },
      },
    ],
  },

  // 12. Japanese pentatonic koto & dawn wind soundscape
  {
    id: "music",
    kind: "audio",
    clips: [
      {
        id: "score_clip",
        asset: "score",
        start: 0,
        duration,
        fade_in: 0.6,
        fade_out: 1.4,
      },
    ],
  },
];

const project: Project = {
  version: 1,
  output: {
    width: 1920,
    height: 1080,
    fps: 24,
    background: "#e6d4b3",
    loudness: -16,
    limiter: { ceiling_db: -1 },
  },
  assets: {
    washi_sky: { path: "washi-sky.png" },
    woodblock_sun: { path: "woodblock-sun.png" },
    paper_overlay: { path: "paper-overlay.png" },
    score: { path: "score.wav" },
  },
  compositions: {
    swallow_cycle: makeSwallowComposition(
      "hero",
      1.45,
      heroNearMorph,
      heroFarMorph,
      heroTailMorph,
      heroBodyBob,
    ),
    swallow_glider: makeSwallowComposition(
      "glider",
      1.25,
      gliderNearMorph,
      gliderFarMorph,
      gliderTailMorph,
      gliderBodyBob,
    ),
  },
  tracks,
};

writeFileSync(join(dir, "project.json"), JSON.stringify(project, null, 2));
console.log(`Wrote swallows ukiyo-e project to ${join(dir, "project.json")}`);
