/** Helpers for ordinary JSON keyframes. All durations are in seconds. */
import type { Camera, Clip, Key, Plane, Track } from "./types.js";

type Point = [number, number];
export type Cubic = [Point, Point, Point, Point];

function samples(duration: number, rate: number) {
  const n = Math.ceil(duration * rate);
  if (!Number.isFinite(n) || !(duration > 0 && rate > 0) || n > 100000 || duration / n < 1e-6)
    throw new Error("Expected a positive duration and rate with 1–100000 distinct steps");
  return Array.from({ length: n + 1 }, (_, i) => ({ t: Math.round(duration * 1e6 * i / n) / 1e6, u: i / n }));
}

/** Follow connected cubic Béziers at approximately constant screen speed.
 * Pass output.width / output.height for normalized clip positions, or 1 for
 * camera paths in canvas heights. Rotation is unwrapped across the ±180° seam. */
export function follow(curves: Cubic[], duration: number, options: {
  aspect?: number; rate?: number; smooth?: boolean;
} = {}): { position: Key<Point>[]; rotation: Key<number>[] } {
  const { aspect = 1, rate = 30, smooth = false } = options;
  if (!Number.isFinite(aspect) || aspect <= 0) throw new Error("Invalid aspect ratio");
  const times = samples(duration, rate);
  const points: { p: Point; distance: number }[] = [];
  let length = 0;
  for (const [a, b, c, d] of curves) {
    if (![a, b, c, d].every(point => point.every(Number.isFinite))) throw new Error("Invalid Bézier point");
    const end = points.at(-1)?.p;
    if (end && (a[0] !== end[0] || a[1] !== end[1])) throw new Error("Disconnected Bézier curves");
    const steps = Math.max(64, Math.ceil(times.length * 2 / curves.length));
    for (let i = 0; i <= steps; i++) {
      const t = i / steps, s = 1 - t;
      const value = (k: 0 | 1) => s ** 3 * a[k] + 3 * s * t * (s * b[k] + t * c[k]) + t ** 3 * d[k];
      const p: Point = [value(0), value(1)];
      const prev = points.at(-1)?.p;
      if (prev) {
        const distance = Math.hypot((p[0] - prev[0]) * aspect, p[1] - prev[1]);
        if (distance === 0) continue;
        length += distance;
      }
      points.push({ p, distance: length });
    }
  }
  if (!Number.isFinite(length) || !length) throw new Error("Expected a finite path with nonzero length");
  let index = 1;
  const position: Key<Point>[] = [], rotation: Key<number>[] = [];
  for (const { t, u } of times) {
    const at = length * (smooth ? u * u * (3 - 2 * u) : u);
    while (points[index]!.distance < at) index++;
    const a = points[index - 1]!, b = points[index]!;
    const f = (at - a.distance) / (b.distance - a.distance);
    const dx = b.p[0] - a.p[0], dy = b.p[1] - a.p[1];
    const degrees = Math.atan2(dy, dx * aspect) * 180 / Math.PI;
    const turns = Math.round(((rotation.at(-1)?.v ?? degrees) - degrees) / 360);
    position.push({ t, v: u === 1 ? b.p : [a.p[0] + f * dx, a.p[1] + f * dy] });
    rotation.push({ t, v: degrees + turns * 360 });
  }
  return { position, rotation };
}

export interface Shot {
  id: string;
  start: number;
  duration: number;
  camera?: Camera;
}
export type Layer = Omit<Clip, "start" | "duration" | "plane" | "adjustment"> & Pick<Plane, "depth" | "tilt">;

/** One synchronized camera for every plane. Append overlays after these tracks. */
export function shot({ id, start, duration, camera }: Shot, layers: Layer[]): Track[] {
  if (!(start >= 0 && duration > 0 && Number.isFinite(start + duration)) || !layers.length)
    throw new Error("Expected a timed shot with at least one layer");
  return layers.map(({ depth, tilt, ...clip }, i) => ({
    id: id + "_" + i, kind: "video",
    clips: [{ ...clip, id: clip.id ?? id + "_layer_" + i, start, duration,
      plane: { camera, depth_sort: true, depth, tilt } }],
  }));
}

/** Orbit around a vertical axis. Positive turns move the front card right.
 * Radii use horizontal position units and canvas heights respectively. */
export function carousel(options: Shot & {
  radius?: number; depth?: number; turns?: number; rate?: number; tilt?: number;
}, cards: Omit<Layer, "position" | "depth" | "tilt">[]): Track[] {
  const { radius = 0.94, depth = 0.55, turns = 1, rate = 24, tilt = 32 } = options;
  if (![radius, depth, turns, tilt].every(Number.isFinite) || depth < 0 || radius < 0)
    throw new Error("Invalid carousel dimensions");
  const times = samples(options.duration, rate);
  return shot(options, cards.map((card, index) => {
    const path = times.map(({ t, u }) => {
      const angle = 2 * Math.PI * (index / cards.length + turns * u);
      return { t, x: Math.sin(angle), z: 1 - Math.cos(angle) };
    });
    return {
      ...card,
      position: path.map(({ t, x, z }) => ({ t, v: [radius * x, -z * 0.21] as Point })),
      depth: path.map(({ t, z }) => ({ t, v: depth * z })),
      tilt: path.map(({ t, x }) => ({ t, v: [0, -tilt * x] as Point })),
    };
  }));
}
