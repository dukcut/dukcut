/** Helpers for ordinary JSON keyframes. All durations are in seconds. */
import type { Instance, Spring, Camera, CameraPath, Clip, Cubic3, Ease, Key, Plane, Point3, Track } from "./types.js";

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

/** Sample inverse arc length so short segments take less time than long ones. */
export function travel(segments: Cubic3[], duration: number,
  { rate = 30, smooth = false }: { rate?: number; smooth?: boolean } = {}): CameraPath {
  const times = samples(duration, rate);
  if (!segments.length || segments.length > 256) throw new Error("Expected 1–256 cubic segments");
  const lengths = [0];
  let previous = segments[0]![0], length = 0;
  const steps = Math.max(128, Math.ceil(times.length * 2 / segments.length));
  for (const [a, b, c, d] of segments) {
    if (a.some((v, k) => v !== previous[k])) throw new Error("Disconnected Bézier curves");
    for (let i = 1; i <= steps; i++) {
      const u = i / steps, s = 1 - u;
      const axis = (k: 0 | 1 | 2) => s ** 3 * a[k] + 3 * s * u * (s * b[k] + u * c[k]) + u ** 3 * d[k];
      const p: Point3 = [axis(0), axis(1), axis(2)];
      length += Math.hypot(...p.map((v, k) => v - previous[k]!));
      lengths.push(length);
      previous = p;
    }
  }
  if (!Number.isFinite(length) || !length) throw new Error("Expected a finite path with nonzero length");
  let i = 1;
  return { segments, progress: times.map(({ t, u }) => {
    if (u === 0 || u === 1) return { t, v: u };
    const at = length * (smooth ? u * u * (3 - 2 * u) : u);
    while (lengths[i]! < at) i++;
    const left = lengths[i - 1]!;
    return { t, v: (i - 1 + (at - left) / (lengths[i]! - left)) / (lengths.length - 1) };
  }) };
}

/** Project an overlay at a world coordinate using the scene's camera and local clock. */
export function pin([x, y, depth]: Point3, aspect: number, camera: Camera) {
  if (![x, y, depth, aspect].every(Number.isFinite) || aspect <= 0) throw new Error("Invalid pin");
  return { position: [2 * x / aspect, 2 * y] as Point, plane: { depth, camera } };
}

/** One continuous layer, from a screen position at the default camera to a world pin. */
export function sharedElement(from: { position: Point; scale?: number }, to: { world: Point3; scale?: number },
  options: { camera: Camera; aspect: number; start: number; end: number; ease?: Ease }) {
  const { start, end, ease = "in_out", camera, aspect } = options;
  if (!(start >= 0 && end > start && Number.isFinite(end))) throw new Error("Invalid transition interval");
  const target = pin(to.world, aspect, camera);
  const keys = <T>(a: T, b: T): Key<T>[] => [{ t: start, v: a, ease }, { t: end, v: b }];
  return { position: keys(from.position, target.position), scale: keys(from.scale ?? 1, to.scale ?? 1),
    plane: { depth: keys(0, target.plane.depth), camera } };
}

/** Stagger clips, or omit step to play them sequentially. */
export function sequence(start: number, clips: (Omit<Clip, "start" | "duration"> & {duration: number})[], step?: number): Clip[] {
  if (!Number.isFinite(start) || start < 0 || (step !== undefined && (!Number.isFinite(step) || step < 0)))
    throw new Error("Invalid sequence timing");
  return clips.map(clip => {
    if (!Number.isFinite(clip.duration) || clip.duration <= 0) throw new Error("Invalid duration");
    const timed = { ...clip, start };
    start += step ?? clip.duration;
    return timed;
  });
}

/** Turn timeline beats or onsets into local scalar keys. Close hits share
 * the space between them, with a single return to base between peaks. */
export function beatPulse(events: readonly { time: number; strength: number }[], options: {
  start?: number; duration: number; base?: number; peak?: number; attack?: number; release?: number;
}): Key<number>[] {
  const { start = 0, duration, base = 1, peak = 1.15, attack = 0.05, release = 0.24 } = options;
  if (![start, duration, base, peak, attack, release, start + duration].every(Number.isFinite)
    || start < 0 || duration <= 0 || attack <= 0 || release <= 0)
    throw new Error("Invalid pulse timing or range");
  const hits = new Map<number, number>();
  for (const { time, strength } of events) {
    if (!Number.isFinite(time) || !(strength >= 0 && strength <= 1))
      throw new Error("Expected finite beat times and strengths from 0 to 1");
    if (time >= start && time < start + duration && strength > 0)
      hits.set(time - start, Math.max(hits.get(time - start) ?? 0, strength));
  }
  const sorted = [...hits].sort(([a], [b]) => a - b);
  const keys: Key<number>[] = [];
  const add = (t: number, v: number, ease: Ease) => {
    if (keys.at(-1)?.t === t) keys.pop();
    keys.push({ t, v, ease });
  };
  add(0, base, "linear");
  sorted.forEach(([t, strength], i) => {
    const prev = sorted[i - 1]?.[0], next = sorted[i + 1]?.[0];
    const left = prev === undefined ? 0 : (prev + t) / 2;
    const right = next === undefined ? duration : (t + next) / 2;
    add(Math.max(left, t - attack), base, "in_sine");
    add(t, base + strength * (peak - base), "out_cubic");
    add(Math.min(right, t + release), base, "linear");
  });
  if (!sorted.length) add(duration, base, "linear");
  return keys;
}

export interface Silhouette {
  path: string;
  color: string;
  position: Point;
  size: Point;
  rotation?: number;
}

/** Carry a single filled silhouette between two poses in a common SVG view. */
export function morph(from: Silhouette, to: Silhouette, options: {
  id: string; start: number; duration: number; view: [number, number, number, number];
  ease?: Ease; holdIn?: number; holdOut?: number;
}): Clip {
  const { id, start, duration, view, ease = "in_out_cubic", holdIn = 0, holdOut = 0 } = options;
  if (![start, duration, holdIn, holdOut, ...view].every(Number.isFinite) || start < 0
    || holdIn < 0 || holdOut < 0 || holdIn + holdOut >= duration || view[2] <= 0 || view[3] <= 0)
    throw new Error("Invalid morph timing or view");
  for (const pose of [from, to]) {
    if (!pose.path.trim() || !pose.color.match(/^#[0-9a-f]{6}$/i)
      || ![...pose.position, ...pose.size, pose.rotation ?? 0].every(Number.isFinite)
      || pose.size.some(v => v <= 0)) throw new Error("Invalid silhouette");
  }
  const keys = <T>(a: T, b: T): Key<T>[] => [
    { t: holdIn, v: a, ease }, { t: duration - holdOut, v: b },
  ];
  return { id, start, duration, position: keys(from.position, to.position),
    rotation: keys(from.rotation ?? 0, to.rotation ?? 0),
    shape: { kind: "path", path: from.path, morph_to: to.path, morph_auto: true,
      view, morph: keys(0, 1), size: keys(from.size, to.size), color: keys(from.color, to.color) } };
}

/** Move copies from one formation into another with staggered spring releases.
 * Ordering determines both correspondence and release order. */
export function formation(from: Point3[], to: Point3[], options: Partial<Omit<Spring, "from">> & {
  stagger?: number;
} = {}): Instance[] {
  const { delay = 0, stagger = 0.04, frequency = 1.5, damping = 0.55 } = options;
  if (from.length !== to.length || !from.length || from.length > 4096 ||
    ![...from, ...to].every(p => p.length === 3 && p.every(v => Math.abs(v) <= 1e6)))
    throw new Error("Expected two matching formations of 1–4096 finite points");
  if (!(frequency > 0 && frequency <= 120 && damping >= 0 && damping <= 1 &&
    Math.abs(delay) <= 86400 && Math.abs(delay + stagger * (to.length - 1)) <= 86400))
    throw new Error("Invalid spring or release timing");
  return to.map((offset, i) => ({
    offset: [...offset], spring: { from: [...from[i]!], delay: delay + i * stagger, frequency, damping },
  }));
}
