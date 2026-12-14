// bun sdk/typescript/examples/wanderer.ts target/wanderer
//
// A 36-second storybook illustration film inspired by a lone backpacker
// strolling across a vast curved planetary horizon as 4 worlds rotate and
// transform beneath their feet with true 3-layer depth:
//   Layer 1 (bg)   Trees, bushes, canyon mesas, jagged rocks & crystal spires
//                  rising naturally from BEHIND the curved planet crest
//   Layer 2 (body) Sculpted planet dome & clear walkable horizon ridge
//   Layer 3        Articulated walking backpacker (no-slip stride lock!)
//   Layer 4 (fg)   Foreground grass blades, wildflowers, snow lip & sprouts
//                  gently overlapping the hiker's boots so they walk IN the world

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { crc32, deflateSync } from "node:zlib";
import type { Clip, Composition, Ease, Key, Project, Track } from "../src/index.js";
import {
  makeAcousticMelody,
  makeBiomeFootsteps,
  makeCosmicAmbience,
  makeIceAmbience,
  makeMeadowAmbience,
  makeRockyAmbience,
  makeShootingStarSfx,
  makeStringsAndPiano,
  makeTransitionSwell,
} from "./wanderer-audio.js";

const dir = process.argv[2] ?? "target/wanderer";
mkdirSync(dir, { recursive: true });

// ---------------------------------------------------------------------------
// 1. Minimal deterministic PNG encoder (RGB & RGBA, zero dependencies)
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

function encodePngRgba(width: number, height: number, pixels: Uint8Array): Buffer {
  const stride = 1 + width * 4;
  const raw = Buffer.alloc(height * stride);
  for (let y = 0; y < height; y++) {
    const dst = y * stride;
    raw[dst] = 0;
    const src = y * width * 4;
    raw.set(pixels.subarray(src, src + width * 4), dst + 1);
  }
  return Buffer.concat([
    Buffer.from("89504e470d0a1a0a", "hex"),
    pngChunk(
      "IHDR",
      Buffer.concat([pngWord(width), pngWord(height), Buffer.from([8, 6, 0, 0, 0])]),
    ),
    pngChunk("IDAT", deflateSync(raw, { level: 5 })),
    pngChunk("IEND", Buffer.alloc(0)),
  ]);
}

function encodePngRgb(
  width: number,
  height: number,
  fill: (x: number, y: number, out: Uint8Array, off: number) => void,
): Buffer {
  const stride = 1 + width * 3;
  const raw = Buffer.alloc(height * stride);
  for (let y = 0; y < height; y++) {
    const row = y * stride;
    raw[row] = 0;
    for (let x = 0; x < width; x++) {
      fill(x, y, raw, row + 1 + x * 3);
    }
  }
  return Buffer.concat([
    Buffer.from("89504e470d0a1a0a", "hex"),
    pngChunk(
      "IHDR",
      Buffer.concat([pngWord(width), pngWord(height), Buffer.from([8, 2, 0, 0, 0])]),
    ),
    pngChunk("IDAT", deflateSync(raw, { level: 5 })),
    pngChunk("IEND", Buffer.alloc(0)),
  ]);
}

// ---------------------------------------------------------------------------
// 2. Deterministic noise, PRNG & software painterly canvas helpers
// ---------------------------------------------------------------------------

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
    freq *= 2.03;
  }
  return value / norm;
}

function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function clampByte(v: number): number {
  return v <= 0 ? 0 : v >= 255 ? 255 : Math.round(v);
}

function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

function smoothstep(e0: number, e1: number, x: number): number {
  const t = Math.max(0, Math.min(1, (x - e0) / (e1 - e0)));
  return t * t * (3 - 2 * t);
}

type Rgb = [number, number, number];

function mixRgb(a: Rgb, b: Rgb, t: number): Rgb {
  const u = Math.max(0, Math.min(1, t));
  return [lerp(a[0], b[0], u), lerp(a[1], b[1], u), lerp(a[2], b[2], u)];
}

/** Alpha-over blend a straight-alpha color onto an RGBA Uint8Array buffer. */
function blendPixel(
  buf: Uint8Array,
  width: number,
  height: number,
  x: number,
  y: number,
  r: number,
  g: number,
  b: number,
  a: number,
): void {
  if (x < 0 || y < 0 || x >= width || y >= height || a <= 0.001) return;
  const idx = (y * width + x) * 4;
  const sa = Math.min(1, a);
  const da = (buf[idx + 3] ?? 0) / 255;
  const outA = sa + da * (1 - sa);
  if (outA <= 0.0001) return;
  const inv = 1 / outA;
  buf[idx] = clampByte((r * sa + (buf[idx] ?? 0) * da * (1 - sa)) * inv);
  buf[idx + 1] = clampByte((g * sa + (buf[idx + 1] ?? 0) * da * (1 - sa)) * inv);
  buf[idx + 2] = clampByte((b * sa + (buf[idx + 2] ?? 0) * da * (1 - sa)) * inv);
  buf[idx + 3] = clampByte(outA * 255);
}

/** Soft anti-aliased disc / gouache dab on RGBA buffer. */
function fillDisc(
  buf: Uint8Array,
  w: number,
  h: number,
  cx: number,
  cy: number,
  radius: number,
  color: Rgb,
  alpha = 1,
  feather = 1.6,
): void {
  const rMax = radius + feather;
  const x0 = Math.max(0, Math.floor(cx - rMax));
  const x1 = Math.min(w - 1, Math.ceil(cx + rMax));
  const y0 = Math.max(0, Math.floor(cy - rMax));
  const y1 = Math.min(h - 1, Math.ceil(cy + rMax));
  for (let y = y0; y <= y1; y++) {
    const dy = y - cy;
    for (let x = x0; x <= x1; x++) {
      const d = Math.hypot(x - cx, dy);
      if (d >= rMax) continue;
      const cov = d <= radius - feather * 0.3 ? 1 : smoothstep(rMax, radius - feather * 0.3, d);
      blendPixel(buf, w, h, x, y, color[0], color[1], color[2], cov * alpha);
    }
  }
}

/** Soft foreshortened ellipse aligned with local planet tangent (tx,ty) and radial normal (nx,ny). */
function fillOrientedEllipse(
  buf: Uint8Array,
  w: number,
  h: number,
  cx: number,
  cy: number,
  rx: number,
  ry: number,
  tx: number,
  ty: number,
  nx: number,
  ny: number,
  color: Rgb,
  alpha = 1,
  feather = 3.0,
): void {
  const rBound = Math.max(rx, ry) + feather + 2;
  const x0 = Math.max(0, Math.floor(cx - rBound));
  const x1 = Math.min(w - 1, Math.ceil(cx + rBound));
  const y0 = Math.max(0, Math.floor(cy - rBound));
  const y1 = Math.min(h - 1, Math.ceil(cy + rBound));
  const invRx = 1 / Math.max(1, rx);
  const invRy = 1 / Math.max(1, ry);
  const fNorm = feather / Math.max(1, Math.min(rx, ry));
  for (let y = y0; y <= y1; y++) {
    const dy = y - cy;
    for (let x = x0; x <= x1; x++) {
      const dx = x - cx;
      const u = (dx * tx + dy * ty) * invRx;
      const v = (dx * nx + dy * ny) * invRy;
      const d = Math.hypot(u, v);
      if (d >= 1 + fNorm) continue;
      const cov = d <= 1 - fNorm * 0.4 ? 1 : smoothstep(1 + fNorm, 1 - fNorm * 0.4, d);
      blendPixel(buf, w, h, x, y, color[0], color[1], color[2], cov * alpha);
    }
  }
}

/** Anti-aliased filled polygon with optional procedural per-pixel shading (rock strata, mineral depth). */
function fillPolyShaded(
  buf: Uint8Array,
  w: number,
  h: number,
  pts: Array<[number, number]>,
  shade: (x: number, y: number) => [number, number, number, number],
): void {
  if (pts.length < 3) return;
  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  for (const [px, py] of pts) {
    if (px < minX) minX = px;
    if (px > maxX) maxX = px;
    if (py < minY) minY = py;
    if (py > maxY) maxY = py;
  }
  const x0 = Math.max(0, Math.floor(minX - 1));
  const x1 = Math.min(w - 1, Math.ceil(maxX + 1));
  const y0 = Math.max(0, Math.floor(minY - 1));
  const y1 = Math.min(h - 1, Math.ceil(maxY + 1));
  const n = pts.length;
  for (let y = y0; y <= y1; y++) {
    for (let x = x0; x <= x1; x++) {
      let hits = 0;
      for (let sy = 0; sy < 2; sy++) {
        const py = y + (sy === 0 ? 0.25 : 0.75);
        for (let sx = 0; sx < 2; sx++) {
          const px = x + (sx === 0 ? 0.25 : 0.75);
          let inside = false;
          for (let i = 0, j = n - 1; i < n; j = i++) {
            const pi = pts[i]!;
            const pj = pts[j]!;
            if (
              pi[1] > py !== pj[1] > py &&
              px < ((pj[0] - pi[0]) * (py - pi[1])) / (pj[1] - pi[1]) + pi[0]
            ) {
              inside = !inside;
            }
          }
          if (inside) hits++;
        }
      }
      if (hits > 0) {
        const [r, g, b, a] = shade(x, y);
        blendPixel(buf, w, h, x, y, r, g, b, (hits / 4) * a);
      }
    }
  }
}

/** Anti-aliased filled polygon on RGBA buffer. */
function fillPoly(
  buf: Uint8Array,
  w: number,
  h: number,
  pts: Array<[number, number]>,
  color: Rgb,
  alpha = 1,
): void {
  fillPolyShaded(buf, w, h, pts, () => [color[0], color[1], color[2], alpha]);
}

/** Draws a tapered curved stroke (grass blade, tree trunk, sprout) using discs. */
function drawTaperedCurve(
  buf: Uint8Array,
  w: number,
  h: number,
  p0: [number, number],
  p1: [number, number],
  p2: [number, number],
  rStart: number,
  rEnd: number,
  colorStart: Rgb,
  colorEnd: Rgb,
  alpha = 1,
): void {
  const approxLen =
    Math.hypot(p1[0] - p0[0], p1[1] - p0[1]) + Math.hypot(p2[0] - p1[0], p2[1] - p1[1]);
  const steps = Math.max(6, Math.ceil(approxLen * 1.4));
  for (let i = 0; i <= steps; i++) {
    const t = i / steps;
    const mt = 1 - t;
    const x = mt * mt * p0[0] + 2 * mt * t * p1[0] + t * t * p2[0];
    const y = mt * mt * p0[1] + 2 * mt * t * p1[1] + t * t * p2[1];
    const r = lerp(rStart, rEnd, t);
    const c = mixRgb(colorStart, colorEnd, t);
    fillDisc(buf, w, h, x, y, r, c, alpha, 0.9);
  }
}

// ---------------------------------------------------------------------------
// 3. Painterly gouache skies for the 4 worlds (1920x1080)
// ---------------------------------------------------------------------------

interface SkyPalette {
  top: Rgb;
  mid: Rgb;
  horizon: Rgb;
  glow: Rgb;
  glowStrength: number;
  cloudLit: Rgb;
  cloudShadow: Rgb;
  cloudOpacity: number;
  seed: number;
  stars?: boolean;
}

function makeSkyPng(width: number, height: number, pal: SkyPalette): Buffer {
  return encodePngRgb(width, height, (x, y, out, off) => {
    const u = x / (width - 1);
    const v = y / (height - 1);
    const tSky = Math.min(1, v / 0.68);
    const base =
      tSky < 0.55
        ? mixRgb(pal.top, pal.mid, smoothstep(0, 0.55, tSky))
        : mixRgb(pal.mid, pal.horizon, smoothstep(0.55, 1.0, tSky));

    const wash = (fbm(u * 4.2, v * 2.8, pal.seed, 4) - 0.5) * 12;
    const fine = (fbm(u * 26, v * 18, pal.seed + 47, 3) - 0.5) * 5;
    const grainH = (noise2(u * 10, v * 120, pal.seed + 91) - 0.5) * 3.0;

    const dx = (u - 0.5) * 1.15;
    const dy = (v - 0.53) * 2.4;
    const glowAmt = Math.exp(-(dx * dx + dy * dy) * 2.1) * pal.glowStrength;

    let r = base[0] + wash + fine + grainH;
    let g = base[1] + wash * 0.94 + fine + grainH;
    let b = base[2] + wash * 0.88 + fine + grainH;

    r = lerp(r, pal.glow[0], glowAmt);
    g = lerp(g, pal.glow[1], glowAmt);
    b = lerp(b, pal.glow[2], glowAmt);

    // Volumetric painterly clouds with sunlit upper crests & cool shadowed undersides
    if (pal.cloudOpacity > 0 && v < 0.6) {
      const warp = fbm(u * 3.2, v * 5.4, pal.seed + 131, 3) * 0.42;
      const density = fbm(u * 3.6 + warp, v * 10.5, pal.seed + 173, 4);
      const densityAbove = fbm(u * 3.6 + warp + 0.015, (v - 0.018) * 10.5, pal.seed + 173, 4);
      const cirrus = fbm(u * 8.0 + warp * 0.6, v * 24.0, pal.seed + 227, 3);
      const vMask = smoothstep(0.04, 0.18, v) * smoothstep(0.58, 0.34, v);
      const cAmt = (smoothstep(0.52, 0.72, density) * 0.82 + smoothstep(0.62, 0.8, cirrus) * 0.28) * vMask * pal.cloudOpacity;
      if (cAmt > 0.002) {
        // Directional cloud lighting: brighter where sky opens above, cooler in cloud belly
        const shadeT = smoothstep(-0.08, 0.1, density - densityAbove);
        const cCol = mixRgb(pal.cloudShadow, pal.cloudLit, shadeT);
        r = lerp(r, cCol[0], Math.min(1, cAmt));
        g = lerp(g, cCol[1], Math.min(1, cAmt));
        b = lerp(b, cCol[2], Math.min(1, cAmt));
      }
    }

    // Realistic varied-magnitude & star-temperature field in twilight sky
    if (pal.stars && v < 0.56) {
      const gx = Math.floor(u * 135);
      const gy = Math.floor(v * 76);
      const hVal = hash2(gx, gy, pal.seed + 401);
      if (hVal > 0.982) {
        const jitterX = (hash2(gx, gy, pal.seed + 503) - 0.5) * 0.5;
        const jitterY = (hash2(gx, gy, pal.seed + 607) - 0.5) * 0.5;
        const fx = u * 135 - gx - 0.5 - jitterX;
        const fy = v * 76 - gy - 0.5 - jitterY;
        const d = Math.hypot(fx, fy);
        const mag = (hVal - 0.982) / 0.018;
        const star = Math.exp(-d * d * (34 - mag * 14)) * smoothstep(0.55, 0.1, v) * (0.32 + 0.68 * mag * mag);
        const temp = hash2(gx, gy, pal.seed + 701);
        const sCol: Rgb = temp < 0.33 ? [210, 228, 255] : temp < 0.68 ? [255, 250, 240] : [255, 228, 192];
        r = lerp(r, sCol[0], Math.min(1, star));
        g = lerp(g, sCol[1], Math.min(1, star));
        b = lerp(b, sCol[2], Math.min(1, star));
      }
    }

    out[off] = clampByte(r);
    out[off + 1] = clampByte(g);
    out[off + 2] = clampByte(b);
  });
}

/** Realistic painterly crescent moon with lunar maria, crisp curved terminator & gentle earthshine. */
function makeMoonPng(size: number): Buffer {
  const buf = new Uint8Array(size * size * 4);
  const cx = size * 0.5;
  const cy = size * 0.5;
  const R = size * 0.31;
  // Grazing sun angle creates a poetic realistic waxing crescent with lunar maria detail
  const sunX = -0.92;
  const sunY = 0.22;
  const sunZ = 0.32;

  for (let y = 0; y < size; y++) {
    const dy = y - cy;
    for (let x = 0; x < size; x++) {
      const dx = x - cx;
      const dist = Math.hypot(dx, dy);
      const idx = (y * size + x) * 4;

      // Subtle clean moonlight glow hugging the sunlit limb (no stepped ring)
      const halo = Math.exp(-Math.pow(Math.max(0, dist - R * 0.92) / (R * 0.42), 2)) * 0.14;
      const dirDot = dist > 0.01 ? (dx * sunX + dy * sunY) / dist : 0;
      const haloSide = smoothstep(-0.2, 0.72, dirDot);
      if (dist > R + 1.5) {
        const a = halo * haloSide;
        if (a > 0.002) {
          buf[idx] = 255;
          buf[idx + 1] = 244;
          buf[idx + 2] = 222;
          buf[idx + 3] = clampByte(a * 255);
        }
        continue;
      }

      const edgeAlpha = dist <= R - 1.2 ? 1 : smoothstep(R + 1.5, R - 1.2, dist);
      const nx = dx / R;
      const ny = dy / R;
      const nz = Math.sqrt(Math.max(0, 1 - nx * nx - ny * ny));

      const nDotL = nx * sunX + ny * sunY + nz * sunZ;
      const lit = smoothstep(0.08, 0.3, nDotL);
      const earthshine = 0.055 * (1 - lit);

      const maria = fbm(nx * 3.1 + 4.1, ny * 3.1 + 1.9, 9101, 4);
      const craters = fbm(nx * 10.5 + 1.2, ny * 10.5 + 6.4, 9137, 3);
      const albedo = lerp(0.74, 1.0, smoothstep(0.32, 0.66, maria)) * (0.9 + 0.16 * craters);

      const litCol: Rgb = [255 * albedo, 245 * albedo, 224 * albedo];
      const darkCol: Rgb = [138 * albedo, 124 * albedo, 152 * albedo];
      const col = mixRgb(darkCol, litCol, lit);
      const alpha = edgeAlpha * Math.max(lit * 0.96, earthshine);
      const combinedA = Math.min(1, alpha + halo * haloSide * (1 - alpha));

      buf[idx] = clampByte(col[0]);
      buf[idx + 1] = clampByte(col[1]);
      buf[idx + 2] = clampByte(col[2]);
      buf[idx + 3] = clampByte(combinedA * 255);
    }
  }
  return encodePngRgba(size, size, buf);
}

// ---------------------------------------------------------------------------
// 4. Four Rotating Illustrated Planets — split into 3 true depth layers:
//    bg   (trees, bushes, mesas, rocks, crystal spires BEHIND the hill crest)
//    body (sculpted curved planet surface & clear walkable ridge trail)
//    fg   (foreground grass blades, snow rim, pebbles, sprouts IN FRONT of boots)
// ---------------------------------------------------------------------------

const PLANET_TEX = 2400;
const PLANET_CX = PLANET_TEX / 2;
const PLANET_CY = PLANET_TEX / 2;
const PLANET_R = 960;
const INNER_CUTOFF = 710;

function polarToXY(angleRad: number, radius: number): [number, number] {
  return [PLANET_CX + Math.sin(angleRad) * radius, PLANET_CY - Math.cos(angleRad) * radius];
}

function radialFrame(angleRad: number): { nx: number; ny: number; tx: number; ty: number } {
  return {
    nx: Math.sin(angleRad),
    ny: -Math.cos(angleRad),
    tx: Math.cos(angleRad),
    ty: Math.sin(angleRad),
  };
}

/** Paint base textured circular planet disc inside [INNER_CUTOFF .. rim(angle)]. */
function paintPlanetBody(
  rimOffset: (angle: number) => number,
  innerColor: Rgb,
  shade: (angle: number, depth: number, ux: number, uy: number) => Rgb,
): Uint8Array {
  const buf = new Uint8Array(PLANET_TEX * PLANET_TEX * 4);
  const maxR = PLANET_R + 30;

  for (let y = 0; y < PLANET_TEX; y++) {
    const dy = y - PLANET_CY;
    for (let x = 0; x < PLANET_TEX; x++) {
      const dx = x - PLANET_CX;
      const r2 = dx * dx + dy * dy;
      if (r2 > maxR * maxR) continue;
      const idx = (y * PLANET_TEX + x) * 4;
      if (r2 < INNER_CUTOFF * INNER_CUTOFF) {
        buf[idx] = clampByte(innerColor[0]);
        buf[idx + 1] = clampByte(innerColor[1]);
        buf[idx + 2] = clampByte(innerColor[2]);
        buf[idx + 3] = 255;
        continue;
      }
      const r = Math.sqrt(r2);
      const angle = Math.atan2(dx, -dy);
      const rim = PLANET_R + rimOffset(angle);
      const dist = r - rim;
      if (dist > 1.8) continue;
      const alpha = dist <= -1.2 ? 1 : smoothstep(1.8, -1.2, dist);
      const depth = Math.max(0, rim - r);
      const ux = dx / PLANET_R;
      const uy = dy / PLANET_R;
      const col = shade(angle, depth, ux, uy);
      buf[idx] = clampByte(col[0]);
      buf[idx + 1] = clampByte(col[1]);
      buf[idx + 2] = clampByte(col[2]);
      buf[idx + 3] = clampByte(alpha * 255);
    }
  }
  return buf;
}

/** Shared gentle surface contour (kept subtle so the hiker's feet always stay grounded on the crest). */
function iceRim(a: number): number {
  return Math.sin(a * 7 + 0.4) * 1.8 + Math.sin(a * 17 - 1.1) * 0.9;
}
function meadowRim(a: number): number {
  return Math.sin(a * 9 + 0.8) * 2.2 + Math.sin(a * 19 - 0.5) * 1.1;
}
function rockyRim(a: number): number {
  return Math.sin(a * 11 + 1.2) * 2.6 + Math.cos(a * 23 - 0.6) * 1.2;
}
function cosmicRim(a: number): number {
  return Math.sin(a * 8 - 0.4) * 2.2 + Math.cos(a * 19 + 0.9) * 1.0;
}

interface PlanetLayers {
  bg: Buffer;
  body: Buffer;
  fg: Buffer;
}

// --- Planet 1: Glacial Blue Snow World (matches the attached reference image!) ---
function makeIcePlanet(): PlanetLayers {
  const bg = new Uint8Array(PLANET_TEX * PLANET_TEX * 4);
  const fg = new Uint8Array(PLANET_TEX * PLANET_TEX * 4);

  const body = paintPlanetBody(iceRim, [46, 76, 108], (angle, depth, ux, uy) => {
    const dNorm = Math.min(1, depth / 245);
    const swirl = fbm(ux * 6.5 + 3.1, uy * 6.5 + 1.7, 17, 3) * 0.32;
    const waveA = fbm(
      Math.cos(angle) * 5 + ux * 11 + swirl * 4.5,
      Math.sin(angle) * 5 + uy * 28 - depth * 0.042,
      31,
      4,
    );
    const waveB = fbm(ux * 22 - swirl * 5.2, uy * 42 + depth * 0.055, 47, 3);
    const fine = noise2(ux * 48 + swirl * 6, uy * 68 + depth * 0.09, 59);
    const windStreak = Math.sin(depth * 0.14 + waveA * 6.8 + swirl * 5.0) * 0.5 + 0.5;
    const drift = (waveA - 0.5) * 40 + (waveB - 0.5) * 26 + (fine - 0.5) * 12;

    const topCol: Rgb = [104, 142, 176];
    const midCol: Rgb = [74, 111, 148];
    const deepCol: Rgb = [48, 79, 112];
    let col =
      dNorm < 0.42
        ? mixRgb(topCol, midCol, dNorm / 0.42)
        : mixRgb(midCol, deepCol, (dNorm - 0.42) / 0.58);

    col = mixRgb(col, [126, 160, 190], smoothstep(0.62, 0.92, windStreak) * 0.24 * (1 - dNorm * 0.3));
    col = [col[0] + drift * 0.92, col[1] + drift * 0.98, col[2] + drift * 1.05];

    const rimLight = Math.exp(-depth / 12) * 0.36;
    return mixRgb(col, [240, 200, 164], rimLight);
  });

  // Delicate foreground snow crest lip hugging the very bottom of the hiker's boots
  for (let i = 0; i < 360; i++) {
    const a = (i / 360) * Math.PI * 2;
    const { nx, ny, tx, ty } = radialFrame(a);
    const [bx, by] = polarToXY(a, PLANET_R + iceRim(a) - 1.5);
    fillOrientedEllipse(fg, PLANET_TEX, PLANET_TEX, bx, by, 14, 2.2, tx, ty, nx, ny, [118, 152, 182], 0.45, 2.0);
  }

  return {
    bg: encodePngRgba(PLANET_TEX, PLANET_TEX, bg),
    body: encodePngRgba(PLANET_TEX, PLANET_TEX, body),
    fg: encodePngRgba(PLANET_TEX, PLANET_TEX, fg),
  };
}

// --- Planet 2: Realistic Painterly Meadow World (branching oaks & pines, natural foliage, windswept grass) ---
function makeMeadowPlanet(): PlanetLayers {
  const bg = new Uint8Array(PLANET_TEX * PLANET_TEX * 4);
  const fg = new Uint8Array(PLANET_TEX * PLANET_TEX * 4);

  // Subtle morning haze tint so background hills & trees sit cleanly behind the walking ridge
  const skyMist: Rgb = [222, 232, 210];
  const atm = (col: Rgb, amount = 0.17): Rgb => mixRgb(col, skyMist, amount);

  // 1a) Far rolling wooded hills tucked gently behind the horizon crest
  const hillRng = mulberry32(290);
  for (let i = 0; i < 16; i++) {
    const a = (i / 16) * Math.PI * 2 + (hillRng() - 0.5) * 0.14;
    const { nx, ny, tx, ty } = radialFrame(a);
    const [bx, by] = polarToXY(a, PLANET_R + meadowRim(a) - 10);
    const rx = 58 + hillRng() * 48;
    const ry = 14 + hillRng() * 14;
    fillOrientedEllipse(bg, PLANET_TEX, PLANET_TEX, bx + nx * 3, by + ny * 3, rx, ry, tx, ty, nx, ny, atm([94, 134, 86], 0.44), 0.72, 6.0);
  }

  // 1b) Realistic branching broadleaf oak/birch tree (40+ irregular painterly leaf clusters, 4 light passes)
  const stampBroadleafTree = (a: number, height: number, spread: number, lean: number, seed: number) => {
    const rng = mulberry32(seed);
    const { nx, ny, tx, ty } = radialFrame(a);
    const r0 = PLANET_R + meadowRim(a) - 16;
    const [bx, by] = polarToXY(a, r0);
    const pt = (u: number, v: number): [number, number] => [bx + tx * u + nx * v, by + ty * u + ny * v];

    // Gnarled tapered trunk splitting into 3 organic boughs
    const forkH = height * 0.52;
    const forkU = lean * 0.45;
    drawTaperedCurve(bg, PLANET_TEX, PLANET_TEX, pt(0, 0), pt(forkU * 0.5, forkH * 0.5), pt(forkU, forkH), 5.6, 3.0, atm([72, 54, 44], 0.2), atm([84, 64, 50], 0.18), 0.96);
    // Sunlit bark highlight along right side of trunk
    drawTaperedCurve(bg, PLANET_TEX, PLANET_TEX, pt(1.8, 4), pt(forkU * 0.5 + 1.4, forkH * 0.5), pt(forkU + 1.0, forkH), 1.6, 0.9, atm([126, 102, 82], 0.16), atm([134, 110, 88], 0.16), 0.55);

    const boughs: Array<{ tipU: number; tipV: number; clusterR: number }> = [
      { tipU: forkU - spread * 0.62, tipV: height * (0.82 + rng() * 0.12), clusterR: spread * 0.54 },
      { tipU: forkU + spread * 0.66, tipV: height * (0.8 + rng() * 0.14), clusterR: spread * 0.56 },
      { tipU: forkU + (rng() - 0.5) * spread * 0.28, tipV: height * (1.06 + rng() * 0.1), clusterR: spread * 0.6 },
    ];
    for (const b of boughs) {
      drawTaperedCurve(
        bg,
        PLANET_TEX,
        PLANET_TEX,
        pt(forkU, forkH - 2),
        pt(lerp(forkU, b.tipU, 0.5), lerp(forkH, b.tipV, 0.6)),
        pt(b.tipU, b.tipV),
        2.5,
        0.9,
        atm([74, 56, 46], 0.18),
        atm([84, 66, 54], 0.18),
        0.94,
      );
    }

    // Generate 85 fine organic asymmetric foliage leaf-dabs around the 3 boughs for crisp leafy silhouettes!
    const tufts: Array<{ u: number; v: number; r: number; litBias: number }> = [];
    for (const b of boughs) {
      for (let k = 0; k < 28; k++) {
        const ang = rng() * Math.PI * 2;
        const rad = Math.pow(rng(), 0.58) * b.clusterR * 1.06;
        const u = b.tipU + Math.cos(ang) * rad * 1.18;
        const v = b.tipV + Math.sin(ang) * rad * 0.82;
        const r = 1.9 + rng() * 3.8;
        const litBias = (u - forkU) / (spread + 1) * 0.4 + (v - height * 0.85) / (height * 0.45) * 0.65;
        tufts.push({ u, v, r, litBias });
      }
    }

    // Pass 1: Deep cool forest interior shadow
    for (const tf of tufts) {
      const [px, py] = pt(tf.u - 1.0, tf.v - 2.0);
      fillDisc(bg, PLANET_TEX, PLANET_TEX, px, py, tf.r * 1.05, atm([34, 64, 42], 0.16), 0.9, 1.0);
    }
    // Pass 2: Rich mid-olive foliage clusters
    for (const tf of tufts) {
      const [px, py] = pt(tf.u, tf.v);
      const col = mixRgb([54, 94, 50], [78, 124, 62], smoothstep(-0.6, 0.5, tf.litBias));
      fillDisc(bg, PLANET_TEX, PLANET_TEX, px, py, tf.r * 0.9, atm(col, 0.15), 0.88, 1.1);
    }
    // Pass 3: Sunlit sage-emerald crown leaves
    for (const tf of tufts) {
      if (tf.litBias < -0.08) continue;
      const [px, py] = pt(tf.u + 1.1, tf.v + 1.4);
      fillDisc(bg, PLANET_TEX, PLANET_TEX, px, py, tf.r * 0.7, atm([114, 158, 72], 0.12), 0.78, 1.2);
    }
    // Pass 4: Delicate warm sunlit leaf-tip highlights
    for (const tf of tufts) {
      if (tf.litBias < 0.25) continue;
      const [px, py] = pt(tf.u + 1.5, tf.v + 2.0);
      fillDisc(bg, PLANET_TEX, PLANET_TEX, px, py, tf.r * 0.45, atm([172, 204, 102], 0.1), 0.65, 1.2);
    }
  };

  // 1c) Realistic feathery alpine spruce / fir tree (sweeping drooping needle boughs, NOT round dots!)
  const stampPineTree = (a: number, height: number, baseWidth: number, seed: number) => {
    const rng = mulberry32(seed);
    const { nx, ny, tx, ty } = radialFrame(a);
    const r0 = PLANET_R + meadowRim(a) - 16;
    const [bx, by] = polarToXY(a, r0);
    const pt = (u: number, v: number): [number, number] => [bx + tx * u + nx * v, by + ty * u + ny * v];

    // Slender trunk extending up to spire tip
    drawTaperedCurve(bg, PLANET_TEX, PLANET_TEX, pt(0, 0), pt(0, height * 0.52), pt(0, height), 3.6, 0.6, atm([62, 46, 38], 0.2), atm([72, 56, 46], 0.18), 0.94);

    // Sweeping horizontal-drooping evergreen boughs with irregular jagged foliage silhouette
    const tiers = 16;
    for (let t = 0; t < tiers; t++) {
      const frac = t / (tiers - 1);
      const v = lerp(height * 0.2, height * 0.96, frac);
      const tierW = baseWidth * Math.pow(1 - frac * 0.9, 0.85) * (0.8 + rng() * 0.36);
      const droop = 2.5 + (1 - frac) * 4.5;
      // Left bough (cool shadowed side)
      const lw = tierW * (0.85 + rng() * 0.3);
      drawTaperedCurve(
        bg,
        PLANET_TEX,
        PLANET_TEX,
        pt(0, v + 1.5),
        pt(-lw * 0.55, v - droop * 0.35),
        pt(-lw, v - droop),
        2.8 * (1 - frac * 0.55),
        0.5,
        atm([30, 58, 42], 0.18),
        atm([44, 80, 52], 0.18),
        0.92,
      );
      // Right bough (warmer sunlit side)
      const rw = tierW * (0.85 + rng() * 0.3);
      drawTaperedCurve(
        bg,
        PLANET_TEX,
        PLANET_TEX,
        pt(0, v + 1.5),
        pt(rw * 0.55, v - droop * 0.35),
        pt(rw, v - droop),
        2.8 * (1 - frac * 0.55),
        0.5,
        atm([44, 82, 50], 0.16),
        atm(mixRgb([68, 114, 62], [116, 158, 78], frac * 0.7), 0.14),
        0.92,
      );
      // Subtle center bough needles
      drawTaperedCurve(
        bg,
        PLANET_TEX,
        PLANET_TEX,
        pt(0, v + 2.0),
        pt((rng() - 0.5) * tierW * 0.4, v - droop * 0.2),
        pt((rng() - 0.5) * tierW * 0.75, v - droop * 0.75),
        2.2 * (1 - frac * 0.5),
        0.5,
        atm([36, 70, 46], 0.18),
        atm([62, 104, 58], 0.16),
        0.86,
      );
    }
  };

  const treeRng = mulberry32(303);
  for (let i = 0; i < 24; i++) {
    const deg = i * (360 / 24) + (treeRng() - 0.5) * 5.5;
    const a = (deg * Math.PI) / 180;
    if (i % 3 === 1) {
      stampPineTree(a, 54 + treeRng() * 26, 15 + treeRng() * 6, 400 + i * 19);
    } else {
      stampBroadleafTree(a, 46 + treeRng() * 24, 18 + treeRng() * 10, (treeRng() - 0.5) * 10, 400 + i * 17);
    }
  }

  // 1d) Natural irregular hedgerow shrubs behind the crest (clusters of fine leaf dabs, no round balls!)
  const bushRng = mulberry32(505);
  for (let i = 0; i < 40; i++) {
    const a = (i / 40) * Math.PI * 2 + (bushRng() - 0.5) * 0.06;
    const { nx, ny, tx, ty } = radialFrame(a);
    const [bx, by] = polarToXY(a, PLANET_R + meadowRim(a) - 6);
    const pt = (u: number, v: number): [number, number] => [bx + tx * u + nx * v, by + ty * u + ny * v];
    const span = 10 + bushRng() * 11;
    const h = 7 + bushRng() * 7;
    for (let k = 0; k < 14; k++) {
      const u = (bushRng() - 0.5) * 2 * span;
      const v = bushRng() * h * (1 - Math.abs(u) / (span * 1.3));
      const r = 2.4 + bushRng() * 3.6;
      const [sx, sy] = pt(u, v - 1.2);
      fillDisc(bg, PLANET_TEX, PLANET_TEX, sx, sy, r, atm([42, 80, 44], 0.2), 0.9, 1.2);
      const [lx, ly] = pt(u + 0.8, v + 0.6);
      const lit = smoothstep(0, h, v);
      fillDisc(bg, PLANET_TEX, PLANET_TEX, lx, ly, r * 0.82, atm(mixRgb([64, 110, 56], [134, 178, 82], lit), 0.16), 0.85, 1.3);
    }
  }

  // Back-side meadow grass & slender seed-reeds behind the trail
  const bgGrassRng = mulberry32(606);
  for (let i = 0; i < 850; i++) {
    const a = (i / 850) * Math.PI * 2 + (bgGrassRng() - 0.5) * 0.004;
    const { nx, ny, tx, ty } = radialFrame(a);
    const [bx, by] = polarToXY(a, PLANET_R + meadowRim(a) - 3);
    const tallReed = bgGrassRng() < 0.07;
    const len = tallReed ? 14 + bgGrassRng() * 9 : 5 + bgGrassRng() * 9;
    // Consistent gentle breeze swaying softly left-to-right / right-to-left
    const breeze = -3.5 + (bgGrassRng() - 0.5) * 6.5;
    const p1: [number, number] = [bx + nx * len * 0.55 + tx * breeze * 0.35, by + ny * len * 0.55 + ty * breeze * 0.35];
    const p2: [number, number] = [bx + nx * len + tx * breeze, by + ny * len + ty * breeze];
    drawTaperedCurve(bg, PLANET_TEX, PLANET_TEX, [bx, by], p1, p2, tallReed ? 0.9 : 1.05, 0.24, atm([64, 110, 54], 0.2), atm(tallReed ? [184, 198, 124] : [132, 176, 86], 0.2), 0.82);
    if (tallReed) {
      fillDisc(bg, PLANET_TEX, PLANET_TEX, p2[0], p2[1], 1.4, atm([218, 212, 152], 0.15), 0.8, 0.8);
    }
  }

  // 2) Planet body (`body`): Rolling sunlit pasture with wind-swept grass sheen & soft cloud shadows
  const body = paintPlanetBody(meadowRim, [40, 74, 44], (angle, depth, ux, uy) => {
    const dNorm = Math.min(1, depth / 245);
    const cloudShadow = smoothstep(0.42, 0.68, fbm(ux * 3.8 + 1.5, uy * 3.8 + 2.3, 241, 3));
    const hillWave = fbm(ux * 9.5 + 4.2, uy * 18 - depth * 0.028, 211, 4);
    const fineGrass = noise2(angle * 320 + hillWave * 3, depth * 0.35, 229);
    const windSheen = fbm(ux * 22 + 2.0, uy * 36 - depth * 0.06, 263, 3);

    const rimGreen: Rgb = [124, 166, 82];
    const midGreen: Rgb = [78, 124, 60];
    const deepGreen: Rgb = [42, 78, 44];
    let col =
      dNorm < 0.38
        ? mixRgb(rimGreen, midGreen, dNorm / 0.38)
        : mixRgb(midGreen, deepGreen, (dNorm - 0.38) / 0.62);

    // Natural dappled sunlight & gentle cool cloud shadows rolling across the pasture
    col = mixRgb(col, [160, 192, 96], cloudShadow * 0.32 * (1 - dNorm * 0.5));
    col = mixRgb(col, [48, 84, 52], (1 - cloudShadow) * 0.2);
    const grain = (hillWave - 0.5) * 26 + (windSheen - 0.5) * 16 + (fineGrass - 0.5) * 12;
    col = [col[0] + grain * 0.78, col[1] + grain * 1.0, col[2] + grain * 0.55];

    const rimLight = Math.exp(-depth / 11) * 0.24;
    return mixRgb(col, [242, 232, 174], rimLight);
  });

  // Subtle slope grass tufts & realistic multi-petal wildflower sprigs on the lower hillside
  const slopeRng = mulberry32(777);
  for (let t = 0; t < 110; t++) {
    const a = slopeRng() * Math.PI * 2;
    const depth = 22 + slopeRng() * 145;
    const { nx, ny, tx, ty } = radialFrame(a);
    const [cx, cy] = polarToXY(a, PLANET_R + meadowRim(a) - depth);
    const blades = 4 + Math.floor(slopeRng() * 4);
    for (let b = 0; b < blades; b++) {
      const fan = (b - (blades - 1) / 2) * 3.0 - 1.5;
      const len = 4.5 + slopeRng() * 5.5;
      drawTaperedCurve(body, PLANET_TEX, PLANET_TEX, [cx + tx * fan * 0.25, cy + ty * fan * 0.25], [cx + nx * len * 0.55 + tx * fan * 0.65, cy + ny * len * 0.55 + ty * fan * 0.65], [cx + nx * len + tx * fan * 1.15, cy + ny * len + ty * fan * 1.15], 0.9, 0.22, [46, 84, 42], [112, 158, 72], 0.56);
    }
  }
  const flowerColors: Array<{ petal: Rgb; center: Rgb }> = [
    { petal: [250, 224, 114], center: [164, 112, 42] },
    { petal: [242, 156, 134], center: [152, 64, 58] },
    { petal: [254, 248, 230], center: [224, 182, 74] },
    { petal: [176, 206, 238], center: [104, 128, 174] },
  ];
  const stampFlower = (
    target: Uint8Array,
    x: number,
    y: number,
    tx: number,
    ty: number,
    nx: number,
    ny: number,
    scale: number,
    f: { petal: Rgb; center: Rgb },
  ) => {
    for (let p = 0; p < 4; p++) {
      const ang = (p / 4) * Math.PI * 2 + 0.4;
      const ox = Math.cos(ang) * scale;
      const oy = Math.sin(ang) * scale * 0.72;
      fillDisc(target, PLANET_TEX, PLANET_TEX, x + tx * ox + nx * oy, y + ty * ox + ny * oy, scale * 0.75, f.petal, 0.88, 0.5);
    }
    fillDisc(target, PLANET_TEX, PLANET_TEX, x, y, scale * 0.55, f.center, 0.92, 0.45);
  };
  for (let i = 0; i < 75; i++) {
    const a = slopeRng() * Math.PI * 2;
    const depth = 22 + slopeRng() * 115;
    const { nx, ny, tx, ty } = radialFrame(a);
    const [fx, fy] = polarToXY(a, PLANET_R + meadowRim(a) - depth);
    const fl = flowerColors[i % flowerColors.length]!;
    stampFlower(body, fx, fy, tx, ty, nx, ny, 1.35 + slopeRng() * 0.6, fl);
  }

  // 3) Foreground layer (`fg`): Fine wind-swept grass blades & delicate stemmed wildflowers overlapping hiker's boots!
  const fgGrassRng = mulberry32(808);
  const fgPalette: Array<[Rgb, Rgb]> = [
    [[54, 102, 46], [122, 170, 78]],
    [[68, 120, 52], [148, 190, 90]],
    [[46, 88, 42], [104, 152, 68]],
    [[82, 134, 60], [168, 202, 100]],
  ];
  for (let i = 0; i < 420; i++) {
    const a = (i / 420) * Math.PI * 2;
    const { nx, ny, tx, ty } = radialFrame(a);
    const [bx, by] = polarToXY(a, PLANET_R + meadowRim(a) - 2.2);
    fillOrientedEllipse(fg, PLANET_TEX, PLANET_TEX, bx, by, 10, 2.5, tx, ty, nx, ny, [98, 146, 68], 0.68, 1.8);
  }
  for (let i = 0; i < 1650; i++) {
    const a = (i / 1650) * Math.PI * 2 + (fgGrassRng() - 0.5) * 0.003;
    const { nx, ny, tx, ty } = radialFrame(a);
    const [bx, by] = polarToXY(a, PLANET_R + meadowRim(a) - 3.0 + (fgGrassRng() - 0.5) * 2.2);
    const len = 4.5 + Math.pow(fgGrassRng(), 1.35) * 9.5;
    // Gentle breeze lean with organic cluster variation
    const sway = -3.2 + (fgGrassRng() - 0.5) * 7.5;
    const pair = fgPalette[i % fgPalette.length]!;
    drawTaperedCurve(
      fg,
      PLANET_TEX,
      PLANET_TEX,
      [bx, by],
      [bx + nx * len * 0.55 + tx * sway * 0.35, by + ny * len * 0.55 + ty * sway * 0.35],
      [bx + nx * len + tx * sway, by + ny * len + ty * sway],
      1.05,
      0.22,
      pair[0],
      pair[1],
      0.9,
    );
  }
  for (let i = 0; i < 72; i++) {
    const a = fgGrassRng() * Math.PI * 2;
    const { nx, ny, tx, ty } = radialFrame(a);
    const [bx, by] = polarToXY(a, PLANET_R + meadowRim(a) - 2.0);
    const h = 4.5 + fgGrassRng() * 5.0;
    const lean = -2.0 + (fgGrassRng() - 0.5) * 4.0;
    const tip: [number, number] = [bx + nx * h + tx * lean, by + ny * h + ty * lean];
    drawTaperedCurve(fg, PLANET_TEX, PLANET_TEX, [bx, by], [bx + nx * h * 0.5, by + ny * h * 0.5], tip, 0.55, 0.3, [58, 102, 48], [94, 140, 64], 0.82);
    stampFlower(fg, tip[0], tip[1], tx, ty, nx, ny, 1.15 + fgGrassRng() * 0.45, flowerColors[i % flowerColors.length]!);
  }

  return {
    bg: encodePngRgba(PLANET_TEX, PLANET_TEX, bg),
    body: encodePngRgba(PLANET_TEX, PLANET_TEX, body),
    fg: encodePngRgba(PLANET_TEX, PLANET_TEX, fg),
  };
}

// --- Planet 3: Realistic Canyon & Red-Rock Geology (distant ridges, stratified mesas, eroded craters) ---
function makeRockyPlanet(): PlanetLayers {
  const bg = new Uint8Array(PLANET_TEX * PLANET_TEX * 4);
  const fg = new Uint8Array(PLANET_TEX * PLANET_TEX * 4);

  const duskHaze: Rgb = [234, 174, 134];
  const atm = (col: Rgb, amount = 0.16): Rgb => mixRgb(col, duskHaze, amount);

  // 1a) Distant hazy canyon mountain range along the far horizon for atmospheric depth!
  const rangeRng = mulberry32(1420);
  for (let i = 0; i < 26; i++) {
    const a = (i / 26) * Math.PI * 2 + (rangeRng() - 0.5) * 0.12;
    const { nx, ny, tx, ty } = radialFrame(a);
    const [bx, by] = polarToXY(a, PLANET_R + rockyRim(a) - 10);
    const pt = (u: number, v: number): [number, number] => [bx + tx * u + nx * v, by + ty * u + ny * v];
    const w = 44 + rangeRng() * 44;
    const h = 14 + rangeRng() * 18;
    const ridgePts: Array<[number, number]> = [pt(-w * 0.65, -6)];
    const segs = 7;
    for (let s = 0; s <= segs; s++) {
      const f = s / segs;
      const u = lerp(-w * 0.5, w * 0.5, f);
      const env = Math.sin(f * Math.PI);
      const jag = (rangeRng() - 0.45) * 5.5;
      ridgePts.push(pt(u, Math.max(2, env * h + jag)));
    }
    ridgePts.push(pt(w * 0.65, -6));
    fillPoly(bg, PLANET_TEX, PLANET_TEX, ridgePts, atm([156, 94, 86], 0.48), 0.72);
  }

  // 1b) Stratified eroded canyon mesas & jagged rocky crags with procedural geological bands!
  const stampStratifiedButte = (
    a: number,
    width: number,
    height: number,
    mesa: boolean,
    rng: () => number,
  ) => {
    const { nx, ny, tx, ty } = radialFrame(a);
    const r0 = PLANET_R + rockyRim(a) - 12;
    const [bx, by] = polarToXY(a, r0);
    const pt = (u: number, v: number): [number, number] => [bx + tx * u + nx * v, by + ty * u + ny * v];

    // Build an irregular, weathered 14-point rocky silhouette (talus skirt + stepped cliff + eroded cap)
    const w2 = width * 0.5;
    const silhouette: Array<[number, number]> = [];
    const ridgeLineX = (rng() - 0.42) * width * 0.24; // Separates sunlit left cliff from shadowed right cliff

    if (mesa) {
      const topL = -w2 * (0.42 + rng() * 0.14);
      const topR = w2 * (0.38 + rng() * 0.16);
      silhouette.push(
        pt(-w2 * 1.35, -8),
        pt(-w2 * 1.02, height * 0.24),
        pt(-w2 * 0.74, height * 0.44),
        pt(-w2 * 0.68, height * 0.66),
        pt(topL - 3, height * 0.78),
        pt(topL, height * (0.96 + rng() * 0.06)),
        pt(lerp(topL, topR, 0.35), height * (0.98 + rng() * 0.05)),
        pt(lerp(topL, topR, 0.7), height * (0.94 + rng() * 0.06)),
        pt(topR, height * (0.95 + rng() * 0.05)),
        pt(topR + 3, height * 0.72),
        pt(w2 * 0.7, height * 0.56),
        pt(w2 * 0.84, height * 0.34),
        pt(w2 * 1.08, height * 0.18),
        pt(w2 * 1.38, -8),
      );
    } else {
      silhouette.push(
        pt(-w2 * 1.3, -8),
        pt(-w2 * 0.92, height * 0.26),
        pt(-w2 * 0.64, height * (0.48 + rng() * 0.14)),
        pt(-w2 * 0.36, height * (0.68 + rng() * 0.12)),
        pt(ridgeLineX - 2, height * 0.92),
        pt(ridgeLineX, height),
        pt(ridgeLineX + w2 * 0.22, height * (0.76 + rng() * 0.1)),
        pt(w2 * 0.54, height * (0.52 + rng() * 0.14)),
        pt(w2 * 0.8, height * 0.32),
        pt(w2 * 1.05, height * 0.16),
        pt(w2 * 1.32, -8),
      );
    }

    const seedBase = Math.floor(rng() * 5000) + 1600;
    fillPolyShaded(bg, PLANET_TEX, PLANET_TEX, silhouette, (px, py) => {
      const dx = px - bx;
      const dy = py - by;
      const u = dx * tx + dy * ty; // horizontal along rock
      const v = dx * nx + dy * ny; // height up rock

      // Organic ridge divide between warm sunlit west face & shadowed east face
      const ridgeWobble = (fbm(u * 0.09, v * 0.09, seedBase, 3) - 0.5) * 7.5;
      const isShadow = smoothstep(-2.0, 2.5, u - (ridgeLineX + ridgeWobble));

      // Horizontal sedimentary canyon rock strata + surface pitting noise
      const strata = Math.sin(v * 0.42 + fbm(u * 0.08, v * 0.06, seedBase + 17, 2) * 2.2) * 0.5 + 0.5;
      const grit = (fbm(px * 0.14, py * 0.14, seedBase + 41, 3) - 0.5) * 26;
      const crevasse = smoothstep(0.62, 0.82, fbm(u * 0.22, v * 0.07, seedBase + 73, 2));

      const litBase = mixRgb([196, 114, 74], [234, 162, 108], strata * 0.65);
      const shadBase = mixRgb([88, 44, 46], [126, 66, 58], strata * 0.55);
      let col = mixRgb(litBase, shadBase, isShadow);
      col = mixRgb(col, [70, 34, 38], crevasse * 0.35);
      col = [col[0] + grit * 0.9, col[1] + grit * 0.65, col[2] + grit * 0.5];

      // Warm golden sunlit rim catch near upper crest
      const topCatch = smoothstep(height * 0.72, height, v) * (1 - isShadow * 0.6) * 0.22;
      col = mixRgb(col, [252, 206, 152], topCatch);
      const out = atm(col, 0.15);
      return [out[0], out[1], out[2], 0.98];
    });
  };

  const rockRng = mulberry32(1501);
  for (let i = 0; i < 36; i++) {
    const a = (i / 36) * Math.PI * 2 + (rockRng() - 0.5) * 0.065;
    const isMesa = i % 3 === 1;
    const w = isMesa ? 44 + rockRng() * 34 : 26 + rockRng() * 28;
    const h = isMesa ? 28 + rockRng() * 26 : 20 + rockRng() * 32;
    stampStratifiedButte(a, w, h, isMesa, rockRng);
  }

  // 2) Planet body (`body`): Sculpted terracotta sandstone strata & eroded wind-swept craters
  const body = paintPlanetBody(rockyRim, [84, 42, 36], (angle, depth, ux, uy) => {
    const dNorm = Math.min(1, depth / 245);
    const warp = fbm(ux * 7.5, uy * 7.5, 1103, 4) * 28;
    const strata = Math.sin((depth + warp) * 0.14) * 0.5 + 0.5;
    const microStrata = Math.sin((depth + warp * 1.4) * 0.38) * 0.5 + 0.5;
    const grit = (fbm(ux * 28, uy * 28, 1129, 4) - 0.5) * 30;
    const fissure = smoothstep(0.68, 0.84, fbm(angle * 32, depth * 0.06, 1151, 3));

    const rimOchre: Rgb = [212, 134, 88];
    const midTerra: Rgb = [164, 86, 58];
    const deepUmber: Rgb = [86, 42, 38];
    let col =
      dNorm < 0.36
        ? mixRgb(rimOchre, midTerra, dNorm / 0.36)
        : mixRgb(midTerra, deepUmber, (dNorm - 0.36) / 0.64);

    col = mixRgb(col, [226, 162, 108], (strata * 0.18 + microStrata * 0.08) * (1 - dNorm * 0.4));
    col = mixRgb(col, [68, 32, 34], fissure * 0.28);
    col = [col[0] + grit, col[1] + grit * 0.72, col[2] + grit * 0.55];

    const rimLight = Math.exp(-depth / 11) * 0.32;
    return mixRgb(col, [248, 202, 146], rimLight);
  });

  // Eroded natural craters with perturbed rocky rims & asymmetric sunlit/shadowed inner walls
  const crRng = mulberry32(1301);
  for (let i = 0; i < 38; i++) {
    const a = crRng() * Math.PI * 2;
    const depth = 36 + crRng() * 170;
    const [cx, cy] = polarToXY(a, PLANET_R + rockyRim(a) - depth);
    const { nx, ny, tx, ty } = radialFrame(a);
    const rx = 14 + crRng() * 32;
    const ry = rx * lerp(0.3, 0.52, Math.min(1, depth / 200));
    const cSeed = 1700 + i * 29;
    const bound = rx + 8;
    const x0 = Math.max(0, Math.floor(cx - bound));
    const x1 = Math.min(PLANET_TEX - 1, Math.ceil(cx + bound));
    const y0 = Math.max(0, Math.floor(cy - bound));
    const y1 = Math.min(PLANET_TEX - 1, Math.ceil(cy + bound));
    for (let y = y0; y <= y1; y++) {
      const dy = y - cy;
      for (let x = x0; x <= x1; x++) {
        const dx = x - cx;
        const u = (dx * tx + dy * ty) / rx;
        const v = (dx * nx + dy * ny) / ry;
        const wobble = (fbm(u * 2.6 + 3.1, v * 2.6 + 1.4, cSeed, 3) - 0.5) * 0.24;
        const d = Math.hypot(u, v) + wobble;
        if (d > 1.25) continue;
        // Raised outer lip (sunlit on lower/right wall)
        if (d > 0.88) {
          const lip = smoothstep(1.25, 1.0, d) * smoothstep(0.84, 0.96, d);
          const lit = smoothstep(-0.6, 0.6, -v * 0.8 - u * 0.35);
          const c = mixRgb([108, 54, 44], [232, 158, 106], lit);
          blendPixel(body, PLANET_TEX, PLANET_TEX, x, y, c[0], c[1], c[2], lip * 0.42);
        } else {
          // Inner shadowed cliff wall & sandy crater floor
          const bowl = smoothstep(0.92, 0.55, d);
          const innerLit = smoothstep(-0.3, 0.75, -v * 0.9 - u * 0.25);
          const wall = mixRgb([70, 32, 34], [176, 102, 68], innerLit * 0.75);
          const floor = [138, 72, 52] as Rgb;
          const c = mixRgb(wall, floor, smoothstep(0.75, 0.32, d) * 0.72);
          blendPixel(body, PLANET_TEX, PLANET_TEX, x, y, c[0], c[1], c[2], bowl * 0.52);
        }
      }
    }
  }

  // Scattered angular desert stones & scree clusters on foreground slope
  for (let i = 0; i < 80; i++) {
    const a = rockRng() * Math.PI * 2;
    const depth = 18 + rockRng() * 120;
    const { nx, ny, tx, ty } = radialFrame(a);
    const [px, py] = polarToXY(a, PLANET_R + rockyRim(a) - depth);
    const rx = 3.0 + rockRng() * 5.5;
    fillOrientedEllipse(body, PLANET_TEX, PLANET_TEX, px + tx * 1.5 - nx * 1.0, py + ty * 1.5 - ny * 1.0, rx * 1.05, rx * 0.4, tx, ty, nx, ny, [68, 32, 32], 0.42, 1.4);
    fillOrientedEllipse(body, PLANET_TEX, PLANET_TEX, px, py, rx * 0.85, rx * 0.42, tx, ty, nx, ny, rockRng() < 0.45 ? [126, 62, 48] : [204, 124, 80], 0.74, 1.1);
  }

  // 3) Foreground layer (`fg`): Subtle irregular clusters of weathered sandstone pebbles along the rim trail
  for (let c = 0; c < 44; c++) {
    const baseA = rockRng() * Math.PI * 2;
    const count = 2 + Math.floor(rockRng() * 3);
    for (let k = 0; k < count; k++) {
      const a = baseA + (rockRng() - 0.5) * 0.02;
      const { nx, ny, tx, ty } = radialFrame(a);
      const [px, py] = polarToXY(a, PLANET_R + rockyRim(a) - 1.8 + (rockRng() - 0.5) * 1.6);
      const rx = 1.8 + rockRng() * 3.4;
      const ry = 1.0 + rockRng() * 1.2;
      fillOrientedEllipse(fg, PLANET_TEX, PLANET_TEX, px, py, rx, ry, tx, ty, nx, ny, rockRng() < 0.45 ? [136, 68, 50] : [192, 114, 74], 0.64, 1.0);
    }
  }

  return {
    bg: encodePngRgba(PLANET_TEX, PLANET_TEX, bg),
    body: encodePngRgba(PLANET_TEX, PLANET_TEX, body),
    fg: encodePngRgba(PLANET_TEX, PLANET_TEX, fg),
  };
}

// --- Planet 4: Realistic Twilight Mineral Crystal World & Basalt Lunar Terrain ---
function makeCosmicPlanet(): PlanetLayers {
  const bg = new Uint8Array(PLANET_TEX * PLANET_TEX * 4);
  const fg = new Uint8Array(PLANET_TEX * PLANET_TEX * 4);

  // 1a) Distant shadowed lunar basalt ridges behind the horizon
  const ridgeRng = mulberry32(2420);
  for (let i = 0; i < 20; i++) {
    const a = (i / 20) * Math.PI * 2 + (ridgeRng() - 0.5) * 0.14;
    const { nx, ny, tx, ty } = radialFrame(a);
    const [bx, by] = polarToXY(a, PLANET_R + cosmicRim(a) - 10);
    const pt = (u: number, v: number): [number, number] => [bx + tx * u + nx * v, by + ty * u + ny * v];
    const w = 48 + ridgeRng() * 44;
    const h = 10 + ridgeRng() * 14;
    const pts: Array<[number, number]> = [pt(-w * 0.6, -6)];
    for (let s = 0; s <= 6; s++) {
      const f = s / 6;
      pts.push(pt(lerp(-w * 0.5, w * 0.5, f), Math.max(2, Math.sin(f * Math.PI) * h + (ridgeRng() - 0.5) * 4)));
    }
    pts.push(pt(w * 0.6, -6));
    fillPoly(bg, PLANET_TEX, PLANET_TEX, pts, [72, 66, 116], 0.52);
  }

  // 1b) Realistic mineral quartz/amethyst/aquamarine crystal formations emerging from basalt crags!
  const crystalPalettes: Array<{ deep: Rgb; mid: Rgb; tip: Rgb; spec: Rgb; glow: Rgb }> = [
    { deep: [28, 86, 114], mid: [78, 188, 194], tip: [204, 250, 248], spec: [242, 255, 255], glow: [96, 224, 224] },
    { deep: [58, 42, 116], mid: [148, 112, 214], tip: [232, 210, 255], spec: [250, 240, 255], glow: [176, 138, 240] },
    { deep: [88, 44, 86], mid: [204, 126, 164], tip: [252, 212, 228], spec: [255, 242, 246], glow: [232, 152, 188] },
  ];

  const crysRng = mulberry32(2501);
  for (let c = 0; c < 30; c++) {
    const a = (c / 30) * Math.PI * 2 + (crysRng() - 0.5) * 0.08;
    const pal = crystalPalettes[c % crystalPalettes.length]!;
    const { nx, ny, tx, ty } = radialFrame(a);
    const r0 = PLANET_R + cosmicRim(a) - 10;
    const [bx, by] = polarToXY(a, r0);

    // Subtle atmospheric subsurface radiance behind the mineral cluster
    fillDisc(bg, PLANET_TEX, PLANET_TEX, bx + nx * 20, by + ny * 20, 36 + crysRng() * 14, pal.glow, 0.17, 28);

    // Rugged dark basalt rock base behind the rim supporting the crystal spires
    const ptBase = (u: number, v: number): [number, number] => [bx + tx * u + nx * v, by + ty * u + ny * v];
    const rockBase = [
      ptBase(-26, -6),
      ptBase(-18, 10),
      ptBase(-8, 15),
      ptBase(6, 16),
      ptBase(19, 11),
      ptBase(26, -6),
    ];
    fillPoly(bg, PLANET_TEX, PLANET_TEX, rockBase, [44, 46, 86], 0.94);

    // 4 to 6 asymmetric hexagonal mineral spires with translucent internal depth gradient & specular facets
    const shards = 4 + Math.floor(crysRng() * 3);
    for (let s = 0; s < shards; s++) {
      const frac = s / Math.max(1, shards - 1) - 0.5;
      const tilt = frac * 0.72 + (crysRng() - 0.5) * 0.16;
      const isHero = Math.abs(frac) < 0.18;
      const h = (isHero ? 36 : 16) + crysRng() * (isHero ? 22 : 18);
      const w = (isHero ? 6.4 : 4.0) + crysRng() * 3.2;
      const ox = frac * 24 + (crysRng() - 0.5) * 4;
      const cosT = Math.cos(tilt);
      const sinT = Math.sin(tilt);
      const snx = nx * cosT + tx * sinT;
      const sny = ny * cosT + ty * sinT;
      const stx = tx * cosT - nx * sinT;
      const sty = ty * cosT - ny * sinT;
      const sx0 = bx + tx * ox;
      const sy0 = by + ty * ox;
      const pt = (u: number, v: number): [number, number] => [sx0 + stx * u + snx * v, sy0 + sty * u + sny * v];

      const shoulderH = h * (0.72 + crysRng() * 0.1);
      const full = [
        pt(-w * 0.48, -6),
        pt(-w * 0.56, shoulderH),
        pt(-w * 0.04, h),
        pt(w * 0.54, shoulderH * 0.96),
        pt(w * 0.46, -6),
      ];
      const shardSeed = 2800 + c * 31 + s * 7;

      fillPolyShaded(bg, PLANET_TEX, PLANET_TEX, full, (px, py) => {
        const dx = px - sx0;
        const dy = py - sy0;
        const u = dx * stx + dy * sty;
        const v = dx * snx + dy * sny;
        const vNorm = Math.max(0, Math.min(1, v / h));
        // Translucent internal color gradient: dark saturated mineral base -> frosted luminous tip
        let col = vNorm < 0.55 ? mixRgb(pal.deep, pal.mid, vNorm / 0.55) : mixRgb(pal.mid, pal.tip, (vNorm - 0.55) / 0.45);
        // Three crisp crystal prism facets across width u
        const uNorm = u / (w * 0.55);
        if (uNorm < -0.15) {
          col = mixRgb(col, pal.tip, 0.32); // Sunlit left facet
        } else if (uNorm > 0.2) {
          col = mixRgb(col, pal.deep, 0.42); // Deep shaded right facet
        }
        // Subtle internal mineral fracture veils
        const veil = smoothstep(0.62, 0.82, fbm(u * 0.25, v * 0.14, shardSeed, 2));
        col = mixRgb(col, pal.spec, veil * 0.28);
        // Crisp specular highlight along the central vertical facet ridge & crystal apex
        const ridgeSpec = Math.exp(-Math.pow((uNorm + 0.14) * 7.5, 2)) * (0.35 + 0.45 * vNorm);
        col = mixRgb(col, pal.spec, ridgeSpec * 0.65);
        return [col[0], col[1], col[2], 0.92];
      });
    }
  }

  // 2) Planet body (`body`): Realistic lunar basalt regolith with eroded mare basins & rose twilight rim
  const body = paintPlanetBody(cosmicRim, [26, 28, 58], (angle, depth, ux, uy) => {
    const dNorm = Math.min(1, depth / 245);
    const mare = smoothstep(0.38, 0.68, fbm(ux * 4.5 + 2.1, uy * 4.5 + 3.4, 2111, 4));
    const swirl = fbm(ux * 7.0, uy * 7.0, 2129, 3);
    const vein = smoothstep(0.68, 0.82, fbm(ux * 14 + swirl * 2.0, uy * 14 - depth * 0.032, 2143, 3));
    const regolith = (fbm(ux * 32, uy * 32, 2179, 4) - 0.5) * 18 + (noise2(angle * 120, depth * 0.2, 2197) - 0.5) * 10;

    const rimViolet: Rgb = [94, 96, 158];
    const midIndigo: Rgb = [56, 60, 112];
    const deepNight: Rgb = [26, 28, 60];
    let col =
      dNorm < 0.38
        ? mixRgb(rimViolet, midIndigo, dNorm / 0.38)
        : mixRgb(midIndigo, deepNight, (dNorm - 0.38) / 0.62);

    col = mixRgb(col, [36, 40, 82], mare * 0.34);
    col = mixRgb(col, [86, 186, 198], vein * 0.2 * (1 - dNorm * 0.45));
    col = [col[0] + regolith * 0.8, col[1] + regolith * 0.85, col[2] + regolith * 1.05];

    const rimLight = Math.exp(-depth / 11) * 0.34;
    return mixRgb(col, [230, 166, 182], rimLight);
  });

  // Eroded moonlit lunar craters with perturbed rims
  const crRng = mulberry32(2301);
  for (let i = 0; i < 32; i++) {
    const a = crRng() * Math.PI * 2;
    const depth = 36 + crRng() * 165;
    const [cx, cy] = polarToXY(a, PLANET_R + cosmicRim(a) - depth);
    const { nx, ny, tx, ty } = radialFrame(a);
    const rx = 14 + crRng() * 28;
    const ry = rx * lerp(0.3, 0.52, Math.min(1, depth / 200));
    const cSeed = 2600 + i * 23;
    const bound = rx + 7;
    const x0 = Math.max(0, Math.floor(cx - bound));
    const x1 = Math.min(PLANET_TEX - 1, Math.ceil(cx + bound));
    const y0 = Math.max(0, Math.floor(cy - bound));
    const y1 = Math.min(PLANET_TEX - 1, Math.ceil(cy + bound));
    for (let y = y0; y <= y1; y++) {
      const dy = y - cy;
      for (let x = x0; x <= x1; x++) {
        const dx = x - cx;
        const u = (dx * tx + dy * ty) / rx;
        const v = (dx * nx + dy * ny) / ry;
        const wobble = (fbm(u * 2.5 + 1.1, v * 2.5 + 2.8, cSeed, 3) - 0.5) * 0.22;
        const d = Math.hypot(u, v) + wobble;
        if (d > 1.22) continue;
        if (d > 0.88) {
          const lip = smoothstep(1.22, 1.0, d) * smoothstep(0.84, 0.96, d);
          const lit = smoothstep(-0.6, 0.6, -v * 0.85 - u * 0.25);
          const c = mixRgb([36, 38, 76], [136, 138, 198], lit);
          blendPixel(body, PLANET_TEX, PLANET_TEX, x, y, c[0], c[1], c[2], lip * 0.34);
        } else {
          const bowl = smoothstep(0.92, 0.55, d);
          const innerLit = smoothstep(-0.3, 0.75, -v * 0.85);
          const c = mixRgb([20, 22, 48], [76, 80, 138], innerLit * 0.58);
          blendPixel(body, PLANET_TEX, PLANET_TEX, x, y, c[0], c[1], c[2], bowl * 0.44);
        }
      }
    }
  }

  // 3) Foreground layer (`fg`): Organic clusters of delicate glowing bioluminescent fern-tendrils (not evenly spaced pins!)
  for (let patch = 0; patch < 34; patch++) {
    const patchA = (patch / 34) * Math.PI * 2 + (crysRng() - 0.5) * 0.12;
    const stems = 3 + Math.floor(crysRng() * 4);
    for (let s = 0; s < stems; s++) {
      const a = patchA + (crysRng() - 0.5) * 0.024;
      const { nx, ny, tx, ty } = radialFrame(a);
      const [bx, by] = polarToXY(a, PLANET_R + cosmicRim(a) - 2.5);
      const len = 4.5 + crysRng() * 8.5;
      const bend = (crysRng() - 0.5) * 8.5;
      const tip: [number, number] = [bx + nx * len + tx * bend, by + ny * len + ty * bend];
      drawTaperedCurve(fg, PLANET_TEX, PLANET_TEX, [bx, by], [bx + nx * len * 0.55 + tx * bend * 0.35, by + ny * len * 0.55 + ty * bend * 0.35], tip, 0.9, 0.22, [54, 62, 112], [116, 206, 214], 0.78);
      fillDisc(fg, PLANET_TEX, PLANET_TEX, tip[0], tip[1], 3.2, [120, 232, 232], 0.18, 2.8);
      fillDisc(fg, PLANET_TEX, PLANET_TEX, tip[0], tip[1], 1.15, [218, 252, 248], 0.85, 0.7);
    }
  }

  return {
    bg: encodePngRgba(PLANET_TEX, PLANET_TEX, bg),
    body: encodePngRgba(PLANET_TEX, PLANET_TEX, body),
    fg: encodePngRgba(PLANET_TEX, PLANET_TEX, fg),
  };
}

// ---------------------------------------------------------------------------
// 5. Handmade watercolor/gouache paper overlay (1920x1080)
// ---------------------------------------------------------------------------

function makePaperOverlay(width: number, height: number): Buffer {
  const buf = new Uint8Array(width * height * 4);
  for (let y = 0; y < height; y++) {
    const v = y / (height - 1);
    for (let x = 0; x < width; x++) {
      const u = x / (width - 1);
      const tooth = fbm(u * 56, v * 32, 3109, 3);
      const fiberH = noise2(u * 14, v * 140, 3121);
      const fiberV = noise2(u * 110, v * 16, 3137);
      const tone = 226 + (tooth - 0.5) * 34 + (fiberH - 0.5) * 16 + (fiberV - 0.5) * 12;
      const idx = (y * width + x) * 4;
      buf[idx] = clampByte(tone);
      buf[idx + 1] = clampByte(tone * 0.985);
      buf[idx + 2] = clampByte(tone * 0.955);
      buf[idx + 3] = 255;
    }
  }
  return encodePngRgba(width, height, buf);
}

// ---------------------------------------------------------------------------
// 6. Realistic 8-Phase Walking Backpacker SVG Composition (1.20s calm stroll!)
//    Adult 7.4-head proportions, 2-bone IK knees & elbows (zero rubber limbs),
//    smooth anatomical cubic Bézier contours (jacket, trousers, calves, boots,
//    structured hiking backpack, facial/hair profile, subtle rim light), and
//    classic Contact -> Down -> Passing -> Up weight-shift kinematics.
// ---------------------------------------------------------------------------

const HIKER_VIEW: [number, number, number, number] = [0, 0, 200, 240];
const STRIDE_STEP_UNITS = 34; // Exact stance travel per step (117 -> 83), natural upright stride!

function fmt(n: number): string {
  return n.toFixed(1);
}

function unitNormal(ax: number, ay: number, bx: number, by: number): [number, number] {
  const dx = bx - ax;
  const dy = by - ay;
  const len = Math.hypot(dx, dy) || 1;
  return [-dy / len, dx / len];
}

/**
 * Exact 2-bone inverse kinematics in SVG coords (x right, y down).
 * `bendSign = +1` bends knee forward (+x for downward leg); `-1` bends elbow backward (-x).
 */
function solveTwoBoneIK(
  root: [number, number],
  target: [number, number],
  l1: number,
  l2: number,
  bendSign: 1 | -1,
): [number, number] {
  const dx = target[0] - root[0];
  const dy = target[1] - root[1];
  const distRaw = Math.hypot(dx, dy) || 0.001;
  const minD = Math.abs(l1 - l2) + 0.5;
  const maxD = l1 + l2 - 0.15;
  const d = Math.max(minD, Math.min(maxD, distRaw));
  const ux = dx / distRaw;
  const uy = dy / distRaw;
  const a = (l1 * l1 - l2 * l2 + d * d) / (2 * d);
  const h = Math.sqrt(Math.max(0, l1 * l1 - a * a));
  // Left perpendicular of (ux, uy) in SVG (y-down) points forward (+x) when limb points down (+y): (uy, -ux)
  const px = uy * bendSign;
  const py = -ux * bendSign;
  return [root[0] + ux * a + px * h, root[1] + uy * a + py * h];
}

/**
 * Smooth anatomical leg + trouser fold + hiking boot silhouette using cubic Béziers
 * with a FIXED SVG command sequence (M, C, C, C, C, C, C, C, C, C, Z) across all 8 poses.
 */
function legPath(
  hip: [number, number],
  knee: [number, number],
  ankle: [number, number],
  footAngleDeg: number,
  toeLiftDeg = 0,
): string {
  const [n1x, n1y] = unitNormal(hip[0], hip[1], knee[0], knee[1]);
  const [n2x, n2y] = unitNormal(knee[0], knee[1], ankle[0], ankle[1]);
  // In SVG y-down, for a downward vector (hip->knee, dy>0), unitNormal=(-dy,dx) points LEFT (back),
  // so `-n` points RIGHT (front of leg)!
  const f1x = -n1x;
  const f1y = -n1y;
  const f2x = -n2x;
  const f2y = -n2y;
  const fkRawX = f1x + f2x;
  const fkRawY = f1y + f2y;
  const fkLen = Math.hypot(fkRawX, fkRawY) || 1;
  const fkx = fkRawX / fkLen;
  const fky = fkRawY / fkLen;

  // Natural trousered human leg widths (thigh -> knee -> calf -> ankle cuff)
  const wHipF = 6.2;
  const wHipB = 6.4;
  const wKneeF = 4.7;
  const wKneeB = 4.3;
  const wAnkF = 3.1;
  const wAnkB = 3.3;

  // Mid-thigh & muscular calf control anchors
  const midThighX = (hip[0] + knee[0]) * 0.5;
  const midThighY = (hip[1] + knee[1]) * 0.5;
  const calfX = lerp(knee[0], ankle[0], 0.38);
  const calfY = lerp(knee[1], ankle[1], 0.38);
  const shinMidX = lerp(knee[0], ankle[0], 0.5);
  const shinMidY = lerp(knee[1], ankle[1], 0.5);

  const hipB: [number, number] = [hip[0] - f1x * wHipB, hip[1] - f1y * wHipB];
  const hipF: [number, number] = [hip[0] + f1x * wHipF, hip[1] + f1y * wHipF];
  const thighCtrlF: [number, number] = [midThighX + f1x * 6.0, midThighY + f1y * 6.0];
  const kneeF: [number, number] = [knee[0] + fkx * wKneeF, knee[1] + fky * wKneeF];
  const shinCtrlF: [number, number] = [shinMidX + f2x * 3.7, shinMidY + f2y * 3.7];
  const ankF: [number, number] = [ankle[0] + f2x * wAnkF, ankle[1] + f2y * wAnkF];

  // Realistic hiking boot oriented along footAngleDeg, with optional toe bend for push-off
  const rad = (footAngleDeg * Math.PI) / 180;
  const fx = Math.cos(rad);
  const fy = Math.sin(rad);
  const dxDown = -fy;
  const dyDown = fx;

  const toeRad = ((footAngleDeg - toeLiftDeg) * Math.PI) / 180;
  const tfx = Math.cos(toeRad);
  const tfy = Math.sin(toeRad);

  const instep: [number, number] = [ankle[0] + fx * 6.2 + dxDown * 0.4, ankle[1] + fy * 6.2 + dyDown * 0.4];
  const toeTop: [number, number] = [ankle[0] + fx * 6.0 + tfx * 6.2 + dxDown * 0.5, ankle[1] + fy * 6.0 + tfy * 6.2 + dyDown * 0.5];
  const toeSole: [number, number] = [ankle[0] + fx * 5.6 + tfx * 6.4 + dxDown * 4.2, ankle[1] + fy * 5.6 + tfy * 6.4 + dyDown * 4.2];
  const ballSole: [number, number] = [ankle[0] + fx * 5.2 + dxDown * 4.3, ankle[1] + fy * 5.2 + dyDown * 4.3];
  const heelSole: [number, number] = [ankle[0] - fx * 4.4 + dxDown * 4.2, ankle[1] - fy * 4.4 + dyDown * 4.2];
  const heelBack: [number, number] = [ankle[0] - fx * 4.8 + dxDown * 1.6, ankle[1] - fy * 4.8 + dyDown * 1.6];

  const ankB: [number, number] = [ankle[0] - f2x * wAnkB, ankle[1] - f2y * wAnkB];
  const calfCtrlB: [number, number] = [calfX - f2x * 5.1, calfY - f2y * 5.1];
  const kneeB: [number, number] = [knee[0] - fkx * wKneeB, knee[1] - fky * wKneeB];
  const thighCtrlB: [number, number] = [midThighX - f1x * 5.8, midThighY - f1y * 5.8];

  return (
    `M ${fmt(hipB[0])} ${fmt(hipB[1])} ` +
    // Rounded hip top cap
    `C ${fmt(hip[0] - f1x * 2)} ${fmt(hip[1] - 4.5)} ${fmt(hip[0] + f1x * 2)} ${fmt(hip[1] - 4.5)} ${fmt(hipF[0])} ${fmt(hipF[1])} ` +
    // Front thigh -> knee
    `C ${fmt(thighCtrlF[0])} ${fmt(thighCtrlF[1])} ${fmt(kneeF[0] + f1x * 0.6)} ${fmt(kneeF[1] - 3.5)} ${fmt(kneeF[0])} ${fmt(kneeF[1])} ` +
    // Front shin -> ankle cuff
    `C ${fmt(shinCtrlF[0])} ${fmt(shinCtrlF[1])} ${fmt(ankF[0] + f2x * 0.4)} ${fmt(ankF[1] - 3.0)} ${fmt(ankF[0])} ${fmt(ankF[1])} ` +
    // Boot instep -> rounded toe box
    `C ${fmt(instep[0])} ${fmt(instep[1])} ${fmt(toeTop[0])} ${fmt(toeTop[1] - 0.8)} ${fmt(toeTop[0])} ${fmt(toeTop[1])} ` +
    // Toe tip -> sole
    `C ${fmt(toeTop[0] + tfx * 1.4)} ${fmt(toeTop[1] + 1.8)} ${fmt(toeSole[0] + tfx * 1.0)} ${fmt(toeSole[1])} ${fmt(toeSole[0])} ${fmt(toeSole[1])} ` +
    // Boot sole (ball -> heel)
    `C ${fmt(ballSole[0])} ${fmt(ballSole[1])} ${fmt(lerp(ballSole[0], heelSole[0], 0.6))} ${fmt(lerp(ballSole[1], heelSole[1], 0.6))} ${fmt(heelSole[0])} ${fmt(heelSole[1])} ` +
    // Heel counter -> back ankle
    `C ${fmt(heelBack[0])} ${fmt(heelBack[1])} ${fmt(ankB[0] - f2x * 0.5)} ${fmt(ankB[1] + 1.8)} ${fmt(ankB[0])} ${fmt(ankB[1])} ` +
    // Back calf contour -> behind knee
    `C ${fmt(calfCtrlB[0])} ${fmt(calfCtrlB[1])} ${fmt(kneeB[0] - f2x * 0.4)} ${fmt(kneeB[1] + 3.2)} ${fmt(kneeB[0])} ${fmt(kneeB[1])} ` +
    // Back thigh -> hip
    `C ${fmt(thighCtrlB[0])} ${fmt(thighCtrlB[1])} ${fmt(hipB[0] - f1x * 0.4)} ${fmt(hipB[1] + 4.0)} ${fmt(hipB[0])} ${fmt(hipB[1])} Z`
  );
}

/**
 * Smooth anatomical jacket sleeve + forearm + relaxed cupped hand using cubic Béziers
 * (fixed command sequence: M, 7xC, Z).
 */
function armPath(
  shoulder: [number, number],
  elbow: [number, number],
  hand: [number, number],
): string {
  const [n1x, n1y] = unitNormal(shoulder[0], shoulder[1], elbow[0], elbow[1]);
  const [n2x, n2y] = unitNormal(elbow[0], elbow[1], hand[0], hand[1]);
  const f1x = -n1x;
  const f1y = -n1y;
  const f2x = -n2x;
  const f2y = -n2y;
  const ekx = f1x + f2x;
  const eky = f1y + f2y;
  const ekLen = Math.hypot(ekx, eky) || 1;
  const fx = ekx / ekLen;
  const fy = eky / ekLen;

  const hdx = hand[0] - elbow[0];
  const hdy = hand[1] - elbow[1];
  const hLen = Math.hypot(hdx, hdy) || 1;
  const hux = hdx / hLen;
  const huy = hdy / hLen;

  const wSh = 4.3;
  const wEl = 3.4;
  const wWr = 2.1;

  const shB: [number, number] = [shoulder[0] - f1x * wSh, shoulder[1] - f1y * wSh];
  const shF: [number, number] = [shoulder[0] + f1x * wSh, shoulder[1] + f1y * wSh];
  const elF: [number, number] = [elbow[0] + fx * wEl, elbow[1] + fy * wEl];
  const wrF: [number, number] = [hand[0] + f2x * wWr, hand[1] + f2y * wWr];
  const fingerTip: [number, number] = [hand[0] + hux * 5.2 + f2x * 0.8, hand[1] + huy * 5.2 + f2y * 0.8];
  const palmBack: [number, number] = [hand[0] + hux * 3.2 - f2x * 2.1, hand[1] + huy * 3.2 - f2y * 2.1];
  const wrB: [number, number] = [hand[0] - f2x * wWr, hand[1] - f2y * wWr];
  const elB: [number, number] = [elbow[0] - fx * wEl, elbow[1] - fy * wEl];

  return (
    `M ${fmt(shB[0])} ${fmt(shB[1])} ` +
    // Deltoid shoulder curve
    `C ${fmt(shoulder[0] - f1x * 1.5)} ${fmt(shoulder[1] - 4.0)} ${fmt(shoulder[0] + f1x * 2.0)} ${fmt(shoulder[1] - 3.6)} ${fmt(shF[0])} ${fmt(shF[1])} ` +
    // Upper sleeve front -> elbow crease
    `C ${fmt(lerp(shF[0], elF[0], 0.5) + f1x * 0.5)} ${fmt(lerp(shF[1], elF[1], 0.5) + f1y * 0.5)} ${fmt(elF[0])} ${fmt(elF[1])} ${fmt(elF[0])} ${fmt(elF[1])} ` +
    // Forearm sleeve -> wrist cuff
    `C ${fmt(lerp(elF[0], wrF[0], 0.45) + f2x * 0.8)} ${fmt(lerp(elF[1], wrF[1], 0.45) + f2y * 0.8)} ${fmt(wrF[0])} ${fmt(wrF[1])} ${fmt(wrF[0])} ${fmt(wrF[1])} ` +
    // Thumb/hand front -> fingertip
    `C ${fmt(wrF[0] + hux * 2.6 + f2x * 0.9)} ${fmt(wrF[1] + huy * 2.6 + f2y * 0.9)} ${fmt(fingerTip[0] + f2x * 0.5)} ${fmt(fingerTip[1] + f2y * 0.5)} ${fmt(fingerTip[0])} ${fmt(fingerTip[1])} ` +
    // Relaxed curved hand back -> wrist
    `C ${fmt(palmBack[0] + hux * 1.4)} ${fmt(palmBack[1] + huy * 1.4)} ${fmt(palmBack[0])} ${fmt(palmBack[1])} ${fmt(wrB[0])} ${fmt(wrB[1])} ` +
    // Forearm back -> elbow
    `C ${fmt(lerp(wrB[0], elB[0], 0.55) - f2x * 0.7)} ${fmt(lerp(wrB[1], elB[1], 0.55) - f2y * 0.7)} ${fmt(elB[0] - f2x * 0.4)} ${fmt(elB[1] - f2y * 0.4)} ${fmt(elB[0])} ${fmt(elB[1])} ` +
    // Upper arm back -> shoulder
    `C ${fmt(lerp(elB[0], shB[0], 0.5) - f1x * 0.6)} ${fmt(lerp(elB[1], shB[1], 0.5) - f1y * 0.6)} ${fmt(shB[0])} ${fmt(shB[1])} ${fmt(shB[0])} ${fmt(shB[1])} Z`
  );
}

/**
 * Realistic human torso, jacket collar/hem, slender neck & profiled head
 * (7.4-head adult ratio, subtle nose/chin/brow & hair silhouette; fixed M + 12xC + Z).
 */
function torsoHeadPath(bobY: number, leanX: number, headNod: number): string {
  const dy = bobY;
  const lx = leanX;
  const hx = lx * 1.15;
  const hy = dy + headNod;
  return (
    // Start at back jacket hem over hip
    `M ${fmt(91.5 + lx * 0.25)} ${fmt(74.5 + dy)} ` +
    // Back waist -> upper back under backpack
    `C ${fmt(92.0 + lx * 0.4)} ${fmt(65.0 + dy)} ${fmt(93.5 + lx * 0.65)} ${fmt(53.0 + dy)} ${fmt(95.5 + lx * 0.85)} ${fmt(43.5 + dy)} ` +
    // Jacket collar / hood fold at back of neck
    `C ${fmt(96.5 + lx * 0.9)} ${fmt(40.2 + dy)} ${fmt(98.5 + lx * 0.95)} ${fmt(39.0 + dy)} ${fmt(99.8 + hx)} ${fmt(36.2 + hy)} ` +
    // Back of neck -> occipital skull & hair crown
    `C ${fmt(98.4 + hx)} ${fmt(33.2 + hy)} ${fmt(97.2 + hx)} ${fmt(29.0 + hy)} ${fmt(98.2 + hx)} ${fmt(25.2 + hy)} ` +
    // Hair crown -> forehead
    `C ${fmt(99.2 + hx)} ${fmt(21.4 + hy)} ${fmt(103.5 + hx)} ${fmt(19.8 + hy)} ${fmt(107.0 + hx)} ${fmt(21.4 + hy)} ` +
    // Forehead -> brow & subtle nose bridge
    `C ${fmt(109.2 + hx)} ${fmt(22.6 + hy)} ${fmt(110.2 + hx)} ${fmt(25.2 + hy)} ${fmt(110.8 + hx)} ${fmt(27.4 + hy)} ` +
    // Subtle nose tip -> lips & chin
    `C ${fmt(111.5 + hx)} ${fmt(28.5 + hy)} ${fmt(110.2 + hx)} ${fmt(30.4 + hy)} ${fmt(109.5 + hx)} ${fmt(32.2 + hy)} ` +
    // Chin -> front throat indent
    `C ${fmt(108.8 + hx)} ${fmt(33.5 + hy)} ${fmt(106.4 + hx)} ${fmt(34.0 + hy)} ${fmt(106.0 + hx)} ${fmt(36.6 + hy)} ` +
    // Front collar -> upper chest
    `C ${fmt(107.2 + lx)} ${fmt(38.8 + dy)} ${fmt(110.6 + lx * 0.95)} ${fmt(41.8 + dy)} ${fmt(111.4 + lx * 0.85)} ${fmt(47.2 + dy)} ` +
    // Chest -> natural waist taper
    `C ${fmt(112.0 + lx * 0.72)} ${fmt(53.2 + dy)} ${fmt(110.2 + lx * 0.55)} ${fmt(60.5 + dy)} ${fmt(109.8 + lx * 0.42)} ${fmt(65.8 + dy)} ` +
    // Jacket lower hem flaring slightly over front hip
    `C ${fmt(110.5 + lx * 0.35)} ${fmt(69.5 + dy)} ${fmt(111.2 + lx * 0.3)} ${fmt(72.8 + dy)} ${fmt(110.4 + lx * 0.25)} ${fmt(75.0 + dy)} ` +
    // Curved jacket bottom hem across hips
    `C ${fmt(105.0 + lx * 0.25)} ${fmt(77.2 + dy)} ${fmt(96.5 + lx * 0.25)} ${fmt(77.0 + dy)} ${fmt(91.5 + lx * 0.25)} ${fmt(74.5 + dy)} Z`
  );
}

/**
 * Delicate atmospheric rim highlight hugging the hiker's sunlit front face, chest & collar
 * so the figure reads as 3D illustrated volume rather than a flat cutout!
 */
function frontRimPath(bobY: number, leanX: number, headNod: number): string {
  const dy = bobY;
  const lx = leanX;
  const hx = lx * 1.15;
  const hy = dy + headNod;
  return (
    `M ${fmt(106.6 + hx)} ${fmt(21.4 + hy)} ` +
    `C ${fmt(109.2 + hx)} ${fmt(22.6 + hy)} ${fmt(110.2 + hx)} ${fmt(25.2 + hy)} ${fmt(110.8 + hx)} ${fmt(27.4 + hy)} ` +
    `C ${fmt(111.5 + hx)} ${fmt(28.5 + hy)} ${fmt(110.2 + hx)} ${fmt(30.4 + hy)} ${fmt(109.5 + hx)} ${fmt(32.2 + hy)} ` +
    `C ${fmt(108.6 + hx)} ${fmt(33.5 + hy)} ${fmt(106.4 + hx)} ${fmt(34.2 + hy)} ${fmt(106.0 + hx)} ${fmt(36.6 + hy)} ` +
    `C ${fmt(107.6 + lx)} ${fmt(39.0 + dy)} ${fmt(110.6 + lx * 0.95)} ${fmt(42.2 + dy)} ${fmt(111.3 + lx * 0.85)} ${fmt(47.4 + dy)} ` +
    `C ${fmt(111.8 + lx * 0.72)} ${fmt(53.0 + dy)} ${fmt(110.3 + lx * 0.55)} ${fmt(60.0 + dy)} ${fmt(109.7 + lx * 0.42)} ${fmt(65.5 + dy)} ` +
    `C ${fmt(108.5 + lx * 0.42)} ${fmt(64.5 + dy)} ${fmt(109.6 + lx * 0.58)} ${fmt(53.5 + dy)} ${fmt(109.4 + lx * 0.8)} ${fmt(47.5 + dy)} ` +
    `C ${fmt(108.8 + lx * 0.9)} ${fmt(42.8 + dy)} ${fmt(106.0 + lx * 0.95)} ${fmt(39.5 + dy)} ${fmt(104.5 + hx)} ${fmt(36.6 + hy)} ` +
    `C ${fmt(105.0 + hx)} ${fmt(33.5 + hy)} ${fmt(107.4 + hx)} ${fmt(32.6 + hy)} ${fmt(108.0 + hx)} ${fmt(31.2 + hy)} ` +
    `C ${fmt(108.8 + hx)} ${fmt(29.2 + hy)} ${fmt(109.4 + hx)} ${fmt(27.5 + hy)} ${fmt(108.8 + hx)} ${fmt(26.0 + hy)} ` +
    `C ${fmt(108.2 + hx)} ${fmt(24.0 + hy)} ${fmt(107.4 + hx)} ${fmt(22.4 + hy)} ${fmt(106.6 + hx)} ${fmt(21.4 + hy)} Z`
  );
}

/**
 * Structured hiking backpack (top lid flap, tapered pack body, subtle lower pocket, snug strap)
 * with secondary vertical bounce lag. Fixed command sequence (M, 6xC, Z).
 */
function backpackPath(bobY: number, packLagY: number, leanX: number): string {
  const dy = bobY + packLagY;
  const lx = leanX;
  return (
    // Top shoulder strap meeting upper back
    `M ${fmt(96.0 + lx * 0.85)} ${fmt(41.5 + dy)} ` +
    // Top pack lid / rolled sleeping pad crown
    `C ${fmt(91.5 + lx * 0.88)} ${fmt(36.8 + dy)} ${fmt(84.2 + lx * 0.88)} ${fmt(36.6 + dy)} ${fmt(80.6 + lx * 0.82)} ${fmt(40.2 + dy)} ` +
    // Upper outer pack wall + flap notch
    `C ${fmt(77.4 + lx * 0.72)} ${fmt(44.2 + dy)} ${fmt(76.8 + lx * 0.62)} ${fmt(51.5 + dy)} ${fmt(77.4 + lx * 0.55)} ${fmt(57.8 + dy)} ` +
    // Lower pack pocket contour
    `C ${fmt(77.6 + lx * 0.48)} ${fmt(62.8 + dy)} ${fmt(79.4 + lx * 0.44)} ${fmt(67.8 + dy)} ${fmt(83.2 + lx * 0.42)} ${fmt(69.8 + dy)} ` +
    // Bottom pack base resting above hip
    `C ${fmt(87.2 + lx * 0.42)} ${fmt(71.4 + dy)} ${fmt(91.6 + lx * 0.44)} ${fmt(70.4 + dy)} ${fmt(93.8 + lx * 0.48)} ${fmt(66.5 + dy)} ` +
    // Inner back panel hugging torso
    `C ${fmt(95.4 + lx * 0.62)} ${fmt(60.0 + dy)} ${fmt(96.4 + lx * 0.76)} ${fmt(49.5 + dy)} ${fmt(96.0 + lx * 0.85)} ${fmt(41.5 + dy)} Z`
  );
}

interface WalkPose {
  nearLeg: string;
  farLeg: string;
  nearArm: string;
  farArm: string;
  torso: string;
  rim: string;
  pack: string;
}

function makeWalkPoses(): WalkPose[] {
  // 8 classic Richard Williams walk phases (Contact -> Down -> Passing -> Up, mirrored).
  // Exact 2-bone IK limb lengths: thigh = 24.0, shin = 23.6 (total 47.6); upperArm = 16.0, forearm = 15.6.
  // Hip height rises cleanly at Passing/Up so the supporting leg stands TALL and straight (zero crouch!),
  // while the stance ankle moves linearly x=117 -> 108.5 -> 100 -> 91.5 -> 83 (34 units/step).
  const THIGH = 24.0;
  const SHIN = 23.6;
  const UARM = 16.0;
  const FARM = 15.6;

  interface PhaseSpec {
    bobY: number;
    packLagY: number;
    leanX: number;
    headNod: number;
    nearAnkle: [number, number];
    nearFootDeg: number;
    nearToeLift: number;
    farAnkle: [number, number];
    farFootDeg: number;
    farToeLift: number;
    nearHand: [number, number];
    farHand: [number, number];
  }

  // First half-cycle (Right/Near leg takes stance, Left/Far leg swings forward)
  const half: PhaseSpec[] = [
    // 0: Contact R — Tall extended Right leg heel-strikes at x=117, Left pushes off at x=83
    {
      bobY: 0.4,
      packLagY: -0.5,
      leanX: 2.0,
      headNod: 0.1,
      nearAnkle: [117.0, 116.0],
      nearFootDeg: -14,
      nearToeLift: 0,
      farAnkle: [83.0, 114.2],
      farFootDeg: 32,
      farToeLift: 22,
      nearHand: [89.0, 72.5],
      farHand: [118.0, 66.5],
    },
    // 1: Down R — Gentle weight absorption (soft ~14° bend in Right knee), Left lifts off cleanly
    {
      bobY: 2.0,
      packLagY: -0.9,
      leanX: 2.2,
      headNod: 0.4,
      nearAnkle: [108.5, 116.0],
      nearFootDeg: 0,
      nearToeLift: 0,
      farAnkle: [86.0, 109.5],
      farFootDeg: 34,
      farToeLift: 8,
      nearHand: [92.5, 74.5],
      farHand: [114.0, 69.5],
    },
    // 2: Passing R — Tall upright Right supporting leg (hip high, straight knee!), Left swings past
    {
      bobY: -1.8,
      packLagY: 0.5,
      leanX: 1.5,
      headNod: -0.2,
      nearAnkle: [100.0, 116.0],
      nearFootDeg: 0,
      nearToeLift: 0,
      farAnkle: [97.0, 108.5],
      farFootDeg: 18,
      farToeLift: 0,
      nearHand: [101.0, 73.5],
      farHand: [102.0, 73.0],
    },
    // 3: Up / Push-off R — Tallest upright crest! Straight Right leg pushes off, Left extends forward
    {
      bobY: -2.4,
      packLagY: 0.9,
      leanX: 1.4,
      headNod: -0.3,
      nearAnkle: [91.5, 115.4],
      nearFootDeg: 14,
      nearToeLift: 12,
      farAnkle: [111.5, 112.5],
      farFootDeg: -8,
      farToeLift: 0,
      nearHand: [113.0, 69.5],
      farHand: [93.0, 73.5],
    },
  ];

  // Second half-cycle (exact anatomical mirror: Near and Far swapped)
  const mirror = (s: PhaseSpec): PhaseSpec => ({
    ...s,
    nearAnkle: s.farAnkle,
    nearFootDeg: s.farFootDeg,
    nearToeLift: s.farToeLift,
    farAnkle: s.nearAnkle,
    farFootDeg: s.nearFootDeg,
    farToeLift: s.nearToeLift,
    nearHand: s.farHand,
    farHand: s.nearHand,
  });

  const all = [...half, ...half.map(mirror)];

  return all.map((s): WalkPose => {
    const hip: [number, number] = [101.0 + s.leanX * 0.2, 71.0 + s.bobY];
    const shoulder: [number, number] = [102.5 + s.leanX * 0.8, 45.0 + s.bobY];

    const nearKnee = solveTwoBoneIK(hip, s.nearAnkle, THIGH, SHIN, 1);
    const farKnee = solveTwoBoneIK(hip, s.farAnkle, THIGH, SHIN, 1);
    const nearElbow = solveTwoBoneIK(shoulder, s.nearHand, UARM, FARM, -1);
    const farElbow = solveTwoBoneIK(shoulder, s.farHand, UARM, FARM, -1);

    return {
      nearLeg: legPath(hip, nearKnee, s.nearAnkle, s.nearFootDeg, s.nearToeLift),
      farLeg: legPath(hip, farKnee, s.farAnkle, s.farFootDeg, s.farToeLift),
      nearArm: armPath(shoulder, nearElbow, s.nearHand),
      farArm: armPath(shoulder, farElbow, s.farHand),
      torso: torsoHeadPath(s.bobY, s.leanX, s.headNod),
      rim: frontRimPath(s.bobY, s.leanX, s.headNod),
      pack: backpackPath(s.bobY, s.packLagY, s.leanX),
    };
  });
}

function makeWalkerComposition(cycleDuration: number): Composition {
  const poses = makeWalkPoses();
  const nPhases = poses.length; // 8
  const phaseDur = cycleDuration / nPhases;
  const hikerSize: [number, number] = [0.22, 0.24];

  const morphTrack = (
    id: string,
    getPath: (p: WalkPose) => string,
    color: string,
    eases: Ease[],
    opacity = 1,
  ): Track => ({
    id,
    kind: "video",
    clips: poses.map((pose, idx): Clip => {
      const next = poses[(idx + 1) % nPhases]!;
      return {
        id: `${id}_${idx}`,
        start: Number((idx * phaseDur).toFixed(6)),
        duration: phaseDur,
        opacity,
        shape: {
          kind: "path",
          size: hikerSize,
          view: HIKER_VIEW,
          color,
          path: getPath(pose),
          morph_to: getPath(next),
          morph: [
            { t: 0, v: 0, ease: eases[idx] ?? "linear" },
            { t: phaseDur, v: 1 },
          ],
        },
      };
    }),
  });

  // Soft ground-contact shadow pulsing subtly with the Down/Up body weight
  const shadowTrack: Track = {
    id: "walker_shadow",
    kind: "video",
    clips: [
      {
        id: "walker_shadow_c",
        start: 0,
        duration: cycleDuration,
        position: [0, 0.004],
        opacity: [
          { t: 0, v: 0.28, ease: "in_out_sine" },
          { t: phaseDur * 1, v: 0.34, ease: "in_out_sine" },
          { t: phaseDur * 3, v: 0.2, ease: "in_out_sine" },
          { t: phaseDur * 5, v: 0.34, ease: "in_out_sine" },
          { t: phaseDur * 7, v: 0.2, ease: "in_out_sine" },
          { t: cycleDuration, v: 0.28 },
        ],
        effects: { blur: 0.008 },
        shape: {
          kind: "ellipse",
          size: [0.036, 0.01],
          color: "#0f141c",
        },
      },
    ],
  };

  // With 8 dense poses (0.15s apart), linear interpolation keeps stance feet 100% locked
  // to the rotating ground while the 8 poses themselves trace smooth sine/weight curves!
  const linear8: Ease[] = Array(nPhases).fill("linear");
  const smooth8: Ease[] = Array(nPhases).fill("in_out_sine");

  return {
    tracks: [
      shadowTrack,
      morphTrack("w_far_arm", (p) => p.farArm, "#2f3848", linear8),
      morphTrack("w_far_leg", (p) => p.farLeg, "#2c2b33", linear8),
      morphTrack("w_pack", (p) => p.pack, "#332a24", smooth8),
      morphTrack("w_torso", (p) => p.torso, "#1c2432", smooth8),
      morphTrack("w_rim", (p) => p.rim, "#7a8599", smooth8, 0.45),
      morphTrack("w_near_leg", (p) => p.nearLeg, "#1a1920", linear8),
      morphTrack("w_near_arm", (p) => p.nearArm, "#202a3a", linear8),
    ],
  };
}

// ---------------------------------------------------------------------------
// 7. Exact No-Slip Walking Physics & 36-second dukcut project assembly
//    (Multi-track 48 kHz audio synthesis lives in ./wanderer-audio.ts)
// ---------------------------------------------------------------------------

const DURATION = 36.0;
const ACT_DUR = 9.0;
const WALK_CYCLE = 1.2; // Calm, meditative 100 steps/min stroll (2 steps per 1.20s)

const CANVAS_W = 1920;
const CANVAS_H = 1080;
const PLANET_SCREEN_R = 2500;
const CREST_Y = 550;
const PLANET_CENTER_Y = CREST_Y + PLANET_SCREEN_R; // 3050 px
const PLANET_POS: [number, number] = [0, PLANET_CENTER_Y / (CANVAS_H / 2) - 1];
const PLANET_SCALE = PLANET_SCREEN_R / (540 * (PLANET_R / (PLANET_TEX / 2)));

// Exact physical stride speed:
// 1 step = STRIDE_STEP_UNITS (34) => 1 full 2-step cycle = 68 SVG units * (0.24 * 1080 / 240) = 73.44 px
// Ground speed = 73.44 px / 1.20 s = 61.2 px/s => angular speed on R=2500 px = 1.403 deg/s!
const GROUND_OMEGA_DEG_PER_SEC =
  ((STRIDE_STEP_UNITS * 2 * (0.24 * CANVAS_H / 240)) / WALK_CYCLE / PLANET_SCREEN_R) *
  (180 / Math.PI);

/**
 * Hiker screen angle along the planet curve (degrees: 0 = crest, negative = left).
 * Peak derivative in every segment stays <= 1.125 deg/s (< GROUND_OMEGA_DEG_PER_SEC ~= 1.403 deg/s),
 * so the planet ALWAYS rotates monotonically counter-clockwise while maintaining exact zero
 * foot-slip: hikerTheta'(t) - planetAngle'(t) === GROUND_OMEGA_DEG_PER_SEC!
 */
function hikerThetaAt(t: number): number {
  const clamped = Math.max(0, Math.min(DURATION, t));
  if (clamped <= 14.0) {
    // Calm climb from far-left (-17.5 deg, matching the reference image) toward crest (-7.0 deg)
    // Peak smoothstep slope = 1.5 * 10.5 / 14 = 1.125 deg/s < GROUND_OMEGA_DEG_PER_SEC
    return lerp(-17.5, -7.0, smoothstep(0, 14.0, clamped));
  }
  if (clamped <= 27.0) {
    // Serene climb over the crest through meadow & rocky canyon (-7.0 deg -> +1.5 deg)
    // Peak smoothstep slope = 1.5 * 8.5 / 13 = 0.981 deg/s < GROUND_OMEGA_DEG_PER_SEC
    return lerp(-7.0, 1.5, smoothstep(14.0, 27.0, clamped));
  }
  // Gentle descent down the right twilight horizon (+1.5 deg -> +8.2 deg)
  // Peak smoothstep slope = 1.5 * 6.7 / 9 = 1.117 deg/s < GROUND_OMEGA_DEG_PER_SEC
  return lerp(1.5, 8.2, smoothstep(27.0, DURATION, clamped));
}

/**
 * Exact no-slip planet rotation angle (degrees, negative = counter-clockwise).
 * Satisfies: hikerTheta'(t) - planetAngle'(t) === GROUND_OMEGA_DEG_PER_SEC at every instant!
 */
function planetAngleAt(t: number): number {
  if (t < 0) {
    // Linear extrapolation before t=0 for transition lead-in safety
    return t * -GROUND_OMEGA_DEG_PER_SEC;
  }
  if (t > DURATION) {
    const end = planetAngleAt(DURATION);
    return end - (t - DURATION) * GROUND_OMEGA_DEG_PER_SEC;
  }
  return hikerThetaAt(t) - hikerThetaAt(0) - GROUND_OMEGA_DEG_PER_SEC * t;
}

/** Sample clip-local rotation keyframes across [-2, ACT_DUR + 2] for exact lockstep. */
function planetRotationKeys(clipStart: number): Key<number>[] {
  const keys: Key<number>[] = [];
  for (let local = -2.0; local <= ACT_DUR + 2.0 + 0.001; local += 0.5) {
    const v = Number(planetAngleAt(clipStart + local).toFixed(4));
    const prev = keys[keys.length - 1];
    if (prev !== undefined && v >= prev.v) {
      throw new Error(
        `Non-monotonic planet rotation at t=${(clipStart + local).toFixed(2)}s: ${prev.v} -> ${v}`,
      );
    }
    keys.push({
      t: Number(local.toFixed(3)),
      v,
    });
  }
  return keys;
}

function hikerPlacementAt(t: number): { pos: [number, number]; rot: number } {
  const deg = hikerThetaAt(t);
  const rad = (deg * Math.PI) / 180;
  // Boots sit right on the rim (slightly nestled by 3px inside foreground grass/snow)
  const r = PLANET_SCREEN_R - 3;
  const sx = CANVAS_W / 2 + r * Math.sin(rad);
  const sy = PLANET_CENTER_Y - r * Math.cos(rad);
  return {
    pos: [Number((sx / (CANVAS_W / 2) - 1).toFixed(5)), Number((sy / (CANVAS_H / 2) - 1).toFixed(5))],
    rot: Number(deg.toFixed(3)),
  };
}

const jsonOnly = process.argv.includes("--json-only");
const audioOnly = process.argv.includes("--audio-only");
const skipVisuals = jsonOnly || audioOnly;
const skipAudio = jsonOnly;

if (!skipVisuals) {
  console.log("Generating painted volumetric skies (1920x1080) & textured moon...");
  writeFileSync(
    join(dir, "sky_ice.png"),
    makeSkyPng(1920, 1080, {
      top: [215, 200, 184],
      mid: [228, 204, 180],
      horizon: [242, 198, 156],
      glow: [250, 212, 172],
      glowStrength: 0.34,
      cloudLit: [252, 242, 228],
      cloudShadow: [214, 194, 178],
      cloudOpacity: 0.24,
      seed: 11,
    }),
  );
  writeFileSync(
    join(dir, "sky_meadow.png"),
    makeSkyPng(1920, 1080, {
      top: [158, 198, 204],
      mid: [200, 222, 208],
      horizon: [246, 226, 174],
      glow: [255, 240, 196],
      glowStrength: 0.44,
      cloudLit: [255, 250, 236],
      cloudShadow: [182, 204, 202],
      cloudOpacity: 0.44,
      seed: 29,
    }),
  );
  writeFileSync(
    join(dir, "sky_rocky.png"),
    makeSkyPng(1920, 1080, {
      top: [158, 104, 112],
      mid: [212, 136, 112],
      horizon: [248, 188, 130],
      glow: [255, 210, 152],
      glowStrength: 0.42,
      cloudLit: [252, 202, 156],
      cloudShadow: [148, 92, 98],
      cloudOpacity: 0.38,
      seed: 47,
    }),
  );
  writeFileSync(
    join(dir, "sky_cosmic.png"),
    makeSkyPng(1920, 1080, {
      top: [30, 32, 70],
      mid: [74, 60, 114],
      horizon: [202, 134, 146],
      glow: [236, 166, 164],
      glowStrength: 0.38,
      cloudLit: [176, 132, 178],
      cloudShadow: [60, 50, 96],
      cloudOpacity: 0.22,
      seed: 71,
      stars: true,
    }),
  );
  writeFileSync(join(dir, "moon.png"), makeMoonPng(384));

  console.log(`Generating 4 illustrated planets x 3 depth layers (${PLANET_TEX}x${PLANET_TEX})...`);
  const planets: Array<{ name: string; layers: PlanetLayers }> = [
    { name: "ice", layers: makeIcePlanet() },
    { name: "meadow", layers: makeMeadowPlanet() },
    { name: "rocky", layers: makeRockyPlanet() },
    { name: "cosmic", layers: makeCosmicPlanet() },
  ];
  for (const p of planets) {
    writeFileSync(join(dir, `planet_${p.name}_bg.png`), p.layers.bg);
    writeFileSync(join(dir, `planet_${p.name}_body.png`), p.layers.body);
    writeFileSync(join(dir, `planet_${p.name}_fg.png`), p.layers.fg);
  }

  console.log("Generating gouache paper texture (1920x1080)...");
  writeFileSync(join(dir, "paper.png"), makePaperOverlay(1920, 1080));
}

if (!skipAudio) {
  console.log("Generating 5-stem cinematic soundtrack, biome ambiences, footsteps & SFX (48 kHz)...");
  writeFileSync(join(dir, "music_strings.wav"), makeStringsAndPiano(DURATION));
  writeFileSync(join(dir, "music_melody.wav"), makeAcousticMelody(DURATION));
  writeFileSync(join(dir, "amb_ice.wav"), makeIceAmbience(13.0));
  writeFileSync(join(dir, "amb_meadow.wav"), makeMeadowAmbience(13.0));
  writeFileSync(join(dir, "amb_rocky.wav"), makeRockyAmbience(13.0));
  writeFileSync(join(dir, "amb_cosmic.wav"), makeCosmicAmbience(13.0));
  writeFileSync(join(dir, "foley_steps.wav"), makeBiomeFootsteps(DURATION, WALK_CYCLE / 2));
  writeFileSync(join(dir, "swell_meadow.wav"), makeTransitionSwell([62, 67, 71, 74], 6101));
  writeFileSync(join(dir, "swell_rocky.wav"), makeTransitionSwell([60, 67, 71, 76], 6201));
  writeFileSync(join(dir, "swell_cosmic.wav"), makeTransitionSwell([62, 66, 69, 73], 6301));
  writeFileSync(join(dir, "sfx_meteor.wav"), makeShootingStarSfx());
}

// Build a rotating planet layer track:
// - `body` and `fg` use long silky cross-dissolves (3.8s / 3.4s) in exact rotational lockstep
// - `bg` (trees, bushes, mesas, crystals) fades gracefully out into atmospheric haze before
//   the next world's landmarks emerge, preventing awkward double-exposed trees/rocks!
function makePlanetLayerTrack(layer: "bg" | "body" | "fg"): Track {
  const names = ["ice", "meadow", "rocky", "cosmic"] as const;
  if (layer === "bg") {
    return {
      id: "planets_bg",
      kind: "video",
      clips: names.map((name, idx): Clip => {
        const isFirst = idx === 0;
        const isLast = idx === names.length - 1;
        // Slight breath between outgoing and incoming background landmarks so
        // outgoing trees/mesas vanish smoothly into horizon mist before new ones appear
        const start = isFirst ? 0 : idx * ACT_DUR + 0.35;
        const end = isLast ? DURATION : (idx + 1) * ACT_DUR - 0.35;
        const duration = Number((end - start).toFixed(3));
        const clip: Clip = {
          id: `world_${name}_bg`,
          asset: `planet_${name}_bg`,
          start,
          duration,
          fit: "contain",
          position: PLANET_POS,
          scale: PLANET_SCALE,
          rotation: planetRotationKeys(start),
        };
        if (!isFirst) clip.fade_in = 2.4;
        if (!isLast) clip.fade_out = 2.2;
        return clip;
      }),
    };
  }
  const dissolveDur = layer === "body" ? 3.8 : 3.4;
  return {
    id: `planets_${layer}`,
    kind: "video",
    clips: names.map((name, idx): Clip => {
      const start = idx * ACT_DUR;
      const base: Clip = {
        id: `world_${name}_${layer}`,
        asset: `planet_${name}_${layer}`,
        start,
        duration: ACT_DUR,
        fit: "contain",
        position: PLANET_POS,
        scale: PLANET_SCALE,
        rotation: planetRotationKeys(start),
      };
      if (idx > 0) {
        base.transition = { kind: "dissolve", duration: dissolveDur };
      }
      return base;
    }),
  };
}

// Dreamy atmospheric horizon mist breath that swells gently during each world transition
const horizonMistTrack: Track = {
  id: "horizon_mist",
  kind: "video",
  clips: [
    { at: ACT_DUR, color: "#fff3d4", inner: "#fff9e6" },
    { at: ACT_DUR * 2, color: "#ffd8b2", inner: "#ffe7cc" },
    { at: ACT_DUR * 3, color: "#e8bfd6", inner: "#f5d7e6" },
  ].map((m, idx): Clip => {
    const dur = 4.6;
    const start = Number((m.at - dur / 2).toFixed(3));
    return {
      id: `mist_${idx}`,
      start,
      duration: dur,
      position: [0, 0.06],
      opacity: [
        { t: 0, v: 0, ease: "in_out_sine" },
        { t: dur * 0.48, v: 0.24, ease: "in_out_sine" },
        { t: dur, v: 0 },
      ],
      blend: "screen",
      effects: { blur: 0.055 },
      shape: {
        kind: "ellipse",
        size: [1.35, 0.52],
        gradient: {
          kind: "radial",
          center: [0.5, 0.5],
          stops: [
            { at: 0, color: m.inner, opacity: 1 },
            { at: 0.55, color: m.color, opacity: 0.5 },
            { at: 1, color: m.color, opacity: 0 },
          ],
        },
      },
    };
  }),
};

// Hiker keyframes across the 36s timeline
const hikerPosKeys: Key<[number, number]>[] = [];
const hikerRotKeys: Key<number>[] = [];
for (let t = 0; t <= DURATION + 0.001; t += 0.5) {
  const clamped = Math.min(DURATION, Number(t.toFixed(3)));
  const pl = hikerPlacementAt(clamped);
  hikerPosKeys.push({ t: clamped, v: pl.pos });
  hikerRotKeys.push({ t: clamped, v: pl.rot });
}

// Atmospheric drifting motes
const moteRng = mulberry32(4242);
const moteTracks: Track[] = [];
for (let i = 0; i < 12; i++) {
  const yStart = -0.58 + moteRng() * 0.68;
  const xStart = 0.25 + moteRng() * 0.95;
  const speedX = 0.045 + moteRng() * 0.06;
  const size = 0.004 + moteRng() * 0.0065;
  const phase = moteRng() * 12;
  const driftY = (moteRng() - 0.5) * 0.12;
  const clips: Clip[] = [];
  const span = 9.5 + moteRng() * 5.0;
  for (let start = -(phase % span); start < DURATION; start += span) {
    const clipStart = Math.max(0, Number(start.toFixed(3)));
    const clipEnd = Math.min(DURATION, Number((start + span).toFixed(3)));
    const dur = Number((clipEnd - clipStart).toFixed(3));
    if (dur < 0.8) continue;
    const mid = clipStart + dur * 0.5;
    const color =
      mid < 9 ? "#f4f6fa" : mid < 18 ? "#fff3b8" : mid < 27 ? "#ffd0a0" : "#aef4ee";
    clips.push({
      id: `mote_${i}_${Math.round(clipStart * 10)}`,
      start: clipStart,
      duration: dur,
      position: [
        { t: 0, v: [xStart, yStart] },
        {
          t: dur,
          v: [
            Number((xStart - speedX * dur).toFixed(4)),
            Number((yStart + driftY).toFixed(4)),
          ],
        },
      ],
      opacity: [
        { t: 0, v: 0, ease: "in_out_sine" },
        { t: dur * 0.3, v: 0.4, ease: "in_out_sine" },
        { t: dur * 0.75, v: 0.36, ease: "in_out_sine" },
        { t: dur, v: 0 },
      ],
      effects: { blur: 0.0025 },
      shape: {
        kind: "ellipse",
        size: [size * (CANVAS_H / CANVAS_W), size],
        color,
      },
    });
  }
  moteTracks.push({ id: `motes_${i}`, kind: "video", clips });
}

const crescentPath =
  "M 56 12 C 30 12 12 31 12 54 C 12 77 30 96 56 96 C 68 96 79 91 86 83 " +
  "C 74 87 60 85 50 76 C 36 64 35 42 48 28 C 56 19 68 15 79 16 C 72 13 64 12 56 12 Z";

const celestialTracks: Track[] = [
  {
    id: "meadow_sun",
    kind: "video",
    clips: [
      {
        id: "sun_halo",
        start: 8.5,
        duration: 10.5,
        position: [
          { t: 0, v: [0.42, -0.18], ease: "in_out_sine" },
          { t: 10.5, v: [0.30, -0.28] },
        ],
        opacity: [
          { t: 0, v: 0, ease: "in_out_sine" },
          { t: 2.4, v: 0.46, ease: "in_out_sine" },
          { t: 8.0, v: 0.4, ease: "in_out_sine" },
          { t: 10.5, v: 0 },
        ],
        effects: { blur: 0.045 },
        shape: {
          kind: "ellipse",
          size: [0.22, 0.39],
          gradient: {
            kind: "radial",
            center: [0.5, 0.5],
            stops: [
              { at: 0, color: "#fff8db", opacity: 1 },
              { at: 0.45, color: "#ffe4a3", opacity: 0.55 },
              { at: 1, color: "#ffd88a", opacity: 0 },
            ],
          },
        },
      },
    ],
  },
  {
    id: "moon",
    kind: "video",
    clips: [
      {
        id: "crescent_moon",
        asset: "moon",
        start: 17.5,
        duration: 18.5,
        fit: "contain",
        scale: 0.22,
        position: [
          { t: 0, v: [0.56, -0.34], ease: "in_out_sine" },
          { t: 18.5, v: [0.42, -0.58] },
        ],
        rotation: [
          { t: 0, v: -8 },
          { t: 18.5, v: -16 },
        ],
        opacity: [
          { t: 0, v: 0, ease: "in_out_sine" },
          { t: 2.8, v: 0.78, ease: "in_out_sine" },
          { t: 10.5, v: 0.96 },
          { t: 18.5, v: 0.92 },
        ],
        blend: "screen",
        effects: { glow: { amount: 0.55, radius: 0.032, threshold: 0.55 } },
      },
    ],
  },
  {
    id: "shooting_star",
    kind: "video",
    clips: [
      {
        id: "meteor",
        start: 30.8,
        duration: 1.4,
        opacity: [
          { t: 0, v: 0 },
          { t: 0.14, v: 0.92 },
          { t: 1.0, v: 0.45 },
          { t: 1.4, v: 0 },
        ],
        effects: { glow: { amount: 1.5, radius: 0.022, threshold: 0.35 } },
        shape: {
          kind: "line",
          points: [
            [-0.52, -0.78],
            [-0.14, -0.56],
            [0.18, -0.4],
          ],
          width: 0.0018,
          color: "#fff8e8",
          marker_radius: 0.0034,
          trim_start: [
            { t: 0, v: 0 },
            { t: 0.22, v: 0, ease: "out_cubic" },
            { t: 1.32, v: 1 },
          ],
          trim_end: [
            { t: 0, v: 0, ease: "out_cubic" },
            { t: 0.9, v: 1 },
          ],
        },
      },
    ],
  },
];

const starRng = mulberry32(8888);
const starTracks: Track[] = [];
for (let i = 0; i < 8; i++) {
  const sx = -0.85 + (i / 7) * 1.65 + (starRng() - 0.5) * 0.12;
  const sy = -0.82 + starRng() * 0.46;
  const sz = 0.011 + starRng() * 0.01;
  const delay = starRng() * 2.2;
  starTracks.push({
    id: `star_${i}`,
    kind: "video",
    clips: [
      {
        id: `star_c_${i}`,
        start: Number((25.8 + delay).toFixed(2)),
        duration: Number((DURATION - (25.8 + delay)).toFixed(2)),
        position: [Number(sx.toFixed(3)), Number(sy.toFixed(3))],
        opacity: [
          { t: 0, v: 0, ease: "in_out_sine" },
          { t: 1.8, v: 0.82, ease: "in_out_sine" },
          { t: 3.4, v: 0.35, ease: "in_out_sine" },
          { t: 5.2, v: 0.9, ease: "in_out_sine" },
          { t: 7.2, v: 0.45, ease: "in_out_sine" },
          { t: 9.0, v: 0.85 },
        ],
        effects: { glow: { amount: 0.85, radius: 0.018, threshold: 0.5 } },
        shape: {
          kind: "star",
          sides: 4,
          inner: 0.24,
          size: [sz * (CANVAS_H / CANVAS_W), sz],
          color: "#fff7e2",
        },
      },
    ],
  });
}

const skyTrack: Track = {
  id: "sky",
  kind: "video",
  clips: [
    { id: "sky_1", asset: "sky_ice", start: 0, duration: ACT_DUR, fit: "cover" },
    {
      id: "sky_2",
      asset: "sky_meadow",
      start: ACT_DUR,
      duration: ACT_DUR,
      fit: "cover",
      transition: { kind: "dissolve", duration: 4.0 },
    },
    {
      id: "sky_3",
      asset: "sky_rocky",
      start: ACT_DUR * 2,
      duration: ACT_DUR,
      fit: "cover",
      transition: { kind: "dissolve", duration: 4.0 },
    },
    {
      id: "sky_4",
      asset: "sky_cosmic",
      start: ACT_DUR * 3,
      duration: ACT_DUR,
      fit: "cover",
      transition: { kind: "dissolve", duration: 4.0 },
    },
  ],
};

const hikerTrack: Track = {
  id: "hiker",
  kind: "video",
  clips: [
    {
      id: "walker_clip",
      composition: "walker",
      start: 0,
      duration: DURATION,
      loop: true,
      position: hikerPosKeys,
      rotation: hikerRotKeys,
      effects: {
        displace: { amount: 0.0011, size: 0.032, hold: 3, seed: 77 },
      },
    },
  ],
};

const finishTracks: Track[] = [
  {
    id: "paper_tex",
    kind: "video",
    clips: [
      {
        id: "paper_overlay",
        asset: "paper",
        start: 0,
        duration: DURATION,
        fit: "cover",
        blend: "multiply",
        opacity: 0.16,
      },
    ],
  },
  {
    id: "illustration_look",
    kind: "video",
    clips: [
      {
        id: "painterly_grade",
        adjustment: {},
        start: 0,
        duration: DURATION,
        fade_in: 0.6,
        fade_out: 1.2,
        grade: { contrast: 1.03, saturation: 1.04 },
        effects: {
          displace: { amount: 0.0011, size: 0.045, hold: 3, seed: 19 },
          posterize: { levels: 20, softness: 0.55, amount: 0.36 },
          vignette: 0.16,
          grain: { amount: 0.14, size: 0.0024, chroma: 0.06, response: 0.78, hold: 3, seed: 9 },
        },
      },
    ],
  },
];

const assets: Project["assets"] = {
  sky_ice: { path: "sky_ice.png" },
  sky_meadow: { path: "sky_meadow.png" },
  sky_rocky: { path: "sky_rocky.png" },
  sky_cosmic: { path: "sky_cosmic.png" },
  moon: { path: "moon.png" },
  paper: { path: "paper.png" },
  music_strings: { path: "music_strings.wav" },
  music_melody: { path: "music_melody.wav" },
  amb_ice: { path: "amb_ice.wav" },
  amb_meadow: { path: "amb_meadow.wav" },
  amb_rocky: { path: "amb_rocky.wav" },
  amb_cosmic: { path: "amb_cosmic.wav" },
  foley_steps: { path: "foley_steps.wav" },
  swell_meadow: { path: "swell_meadow.wav" },
  swell_rocky: { path: "swell_rocky.wav" },
  swell_cosmic: { path: "swell_cosmic.wav" },
  sfx_meteor: { path: "sfx_meteor.wav" },
};
for (const name of ["ice", "meadow", "rocky", "cosmic"]) {
  assets[`planet_${name}_bg`] = { path: `planet_${name}_bg.png` };
  assets[`planet_${name}_body`] = { path: `planet_${name}_body.png` };
  assets[`planet_${name}_fg`] = { path: `planet_${name}_fg.png` };
}

const audioTracks: Track[] = [
  // 1) Warm bowed strings & felt piano harmonic bed with concert-hall reverb
  {
    id: "music_strings",
    kind: "audio",
    audio: {
      highpass: 38,
      eq: [
        { kind: "low_shelf", freq: 180, gain_db: 1.5 },
        { kind: "high_shelf", freq: 6500, gain_db: -1.5 },
      ],
      reverb: { mix: 0.24, decay: 1.8, damping: 0.55, pre_delay: 0.02 },
    },
    clips: [
      {
        id: "strings_bed",
        asset: "music_strings",
        start: 0,
        duration: 35.0,
        gain_db: -2.0,
        fade_in: 1.0,
        fade_out: 2.2,
        audio: { curve: "exp" },
      },
    ],
  },
  // 2) Karplus-Strong harp, acoustic guitar & starlight celesta with ping-pong delay + hall reverb
  {
    id: "music_melody",
    kind: "audio",
    audio: {
      highpass: 110,
      eq: [{ kind: "peak", freq: 2400, gain_db: 1.5, q: 1.2 }],
      delay: { time: 0.34, feedback: 0.18, mix: 0.14, ping_pong: true },
      reverb: { mix: 0.26, decay: 1.45, damping: 0.45, pre_delay: 0.025 },
    },
    clips: [
      {
        id: "melody_lead",
        asset: "music_melody",
        start: 0,
        duration: 34.4,
        gain_db: 0.0,
        fade_in: 0.4,
        fade_out: 1.2,
        audio: { curve: "exp" },
      },
    ],
  },
  // 3) Four distinct planetary nature ambiences blended with equal-power 3.6s crossfades
  {
    id: "ambience",
    kind: "audio",
    audio: {
      highpass: 45,
      lowpass: 11000,
      reverb: { mix: 0.14, decay: 1.0, damping: 0.6 },
    },
    clips: [
      {
        id: "amb_ice_c",
        asset: "amb_ice",
        start: 0,
        in: 0,
        duration: ACT_DUR,
        gain_db: -5.5,
        fade_in: 1.2,
      },
      {
        id: "amb_meadow_c",
        asset: "amb_meadow",
        start: ACT_DUR,
        in: 2.0,
        duration: ACT_DUR,
        gain_db: -1.0,
        audio: { crossfade: 3.6, curve: "equal_power" },
      },
      {
        id: "amb_rocky_c",
        asset: "amb_rocky",
        start: ACT_DUR * 2,
        in: 2.0,
        duration: ACT_DUR,
        gain_db: -4.5,
        audio: { crossfade: 3.6, curve: "equal_power" },
      },
      {
        id: "amb_cosmic_c",
        asset: "amb_cosmic",
        start: ACT_DUR * 3,
        in: 2.0,
        duration: 8.4,
        gain_db: 2.5,
        fade_out: 2.2,
        audio: { crossfade: 3.6, curve: "equal_power" },
      },
    ],
  },
  // 4) Surface-accurate biome footsteps locked to the 0.60s stride + animated stereo pan tracking hiker
  {
    id: "foley_steps",
    kind: "audio",
    audio: {
      highpass: 65,
      eq: [{ kind: "peak", freq: 3200, gain_db: 1.5, q: 1.0 }],
      reverb: { mix: 0.12, decay: 0.65, damping: 0.65 },
    },
    clips: [
      {
        id: "footsteps_c",
        asset: "foley_steps",
        start: 0,
        duration: 35.4,
        gain_db: -1.0,
        fade_in: 0.6,
        fade_out: 1.6,
        audio: {
          pan: [
            { t: 0, v: -0.48, ease: "in_out_sine" },
            { t: 12, v: -0.06, ease: "in_out_sine" },
            { t: 28, v: 0.04, ease: "in_out_sine" },
            { t: 35.4, v: 0.3 },
          ],
        },
      },
    ],
  },
  // 5) World transition atmospheric swells & shooting star stereo-panned shimmer whoosh
  {
    id: "sfx_events",
    kind: "audio",
    audio: {
      delay: { time: 0.32, feedback: 0.2, mix: 0.15, ping_pong: true },
      reverb: { mix: 0.3, decay: 1.9, damping: 0.4 },
    },
    clips: [
      {
        id: "sfx_swell_1",
        asset: "swell_meadow",
        start: Number((ACT_DUR - 2.3).toFixed(3)),
        duration: 4.6,
        gain_db: -3.5,
      },
      {
        id: "sfx_swell_2",
        asset: "swell_rocky",
        start: Number((ACT_DUR * 2 - 2.3).toFixed(3)),
        duration: 4.6,
        gain_db: -3.5,
      },
      {
        id: "sfx_swell_3",
        asset: "swell_cosmic",
        start: Number((ACT_DUR * 3 - 2.3).toFixed(3)),
        duration: 4.6,
        gain_db: -3.5,
      },
      {
        id: "sfx_meteor_c",
        asset: "sfx_meteor",
        start: 30.8,
        duration: 2.4,
        gain_db: -1.5,
        audio: {
          pan: [
            { t: 0, v: -0.58, ease: "out_cubic" },
            { t: 1.4, v: 0.3 },
          ],
        },
      },
    ],
  },
];

const project: Project = {
  version: 1,
  output: {
    width: CANVAS_W,
    height: CANVAS_H,
    fps: 24,
    background: "#d8cabd",
    loudness: -16,
    limiter: { ceiling_db: -1 },
  },
  assets,
  compositions: {
    walker: makeWalkerComposition(WALK_CYCLE),
  },
  tracks: [
    skyTrack,
    ...celestialTracks,
    ...starTracks,
    // TRUE 3-LAYER DEPTH SANDWICH:
    makePlanetLayerTrack("bg"),   // Trees, bushes, mesas, rocks & crystals BEHIND the hill crest
    horizonMistTrack,             // Soft atmospheric horizon light breath during biome morphs
    makePlanetLayerTrack("body"), // Curved planet surface & clear walkable crest trail
    hikerTrack,                   // Walking backpacker (no obstacles on the trail!)
    makePlanetLayerTrack("fg"),   // Foreground grass blades, snow rim & sprouts IN FRONT of boots!
    ...moteTracks,
    ...finishTracks,
    ...audioTracks,
  ],
};

writeFileSync(join(dir, "project.json"), JSON.stringify(project, null, 2));
const preview: Project = {
  ...project,
  output: { ...project.output, width: 960, height: 540 },
};
writeFileSync(join(dir, "preview.json"), JSON.stringify(preview));
console.log(
  `Wrote ${join(dir, "project.json")} and preview.json (${DURATION}s @ 24fps, walk=${WALK_CYCLE}s, omega=${GROUND_OMEGA_DEG_PER_SEC.toFixed(3)} deg/s)`,
);
