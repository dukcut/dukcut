/** Responsive interface scenes compiled to ordinary version 1 project JSON. */
import type { Clip, Color, Ease, Key, Output, Project, Track } from "./types.js";
import { column, label, layout, row, scroll, type Box, type Node, type Options, type Rect } from "./layout.js";
export * from "./layout.js";

export interface State {
  /** Time the transition to this state starts, in seconds. First state starts at zero. */
  at: number;
  root: Node;
  transition?: number;
  ease?: Ease;
}
export interface Stop {
  at: number;
  /** Target in the layout active at the arrival time, or canvas pixels. */
  target: string | [number, number];
  click?: boolean;
  ease?: Ease;
}
export interface Cursor {
  stops: Stop[];
  size?: number;
  color?: Color;
  until?: number;
}
export interface Scene extends Options {
  output: Output;
  duration: number;
  states: State[];
  cursor?: Cursor;
}

/** Offset each child's entry and keep its own local delay. */
export function stagger(children: Node[], interval: number): Node[] {
  if (!Number.isFinite(interval) || interval < 0) throw new Error("Invalid stagger interval");
  return children.map((child, i) => ({ ...child, delay: (child.delay ?? 0) + i * interval }));
}

type Point = [number, number];
const center = (r: Rect): Point => [r.x + r.width / 2, r.y + r.height / 2];
const seconds = (n: number) => Math.round(n * 1e6) / 1e6;

/** Match stable ids between states. Each layer belongs to one state, so a
 * later screen may reorder or remove elements without changing earlier frames. */
export function compile(scene: Scene): Project {
  const { output, states, duration, cursor } = scene;
  const { width: w, height: h } = output;
  if (states[0]?.at !== 0 || !Number.isFinite(duration) || duration <= 0) throw new Error("Start at zero and set a positive duration");
  const tracks: Track[] = [];
  function add(clip: Clip): string {
    const id = "ui" + tracks.length;
    tracks.push({ id, kind: "video", clips: [{ ...clip, id: id + "_clip" }] });
    return id;
  }
  const position = ([x, y]: Point): Point => [2 * x / w - 1, 2 * y / h - 1];
  const size = (r: Rect): Point => [r.width / w, r.height / h];
  const layouts = states.map((state, index) => {
    const length = (states[index + 1]?.at ?? duration) - state.at;
    if (!(length > 0) || !(state.transition === undefined || state.transition >= 0 && state.transition <= length))
      throw new Error(`Invalid state timing at ${state.at}`);
    return layout(output, state.root, scene);
  });

  for (const [index, state] of states.entries()) {
    const before = layouts[index - 1], current = layouts[index]!, after = layouts[index + 1];
    const end = states[index + 1]?.at ?? duration;
    const transition = state.transition ?? Math.min(0.4, end - state.at);
    const ease = state.ease ?? "in_out_cubic";
    function tween<T>(from: T, to: T): T | Key<T>[] {
      return !transition || JSON.stringify(from) === JSON.stringify(to) ? to :
        [{ t: 0, v: from, ease }, { t: transition, v: to }];
    }
    const mattes = new Map<string, () => string>();
    for (const [id, item] of current) {
      const { node, text, viewport } = item;
      const old = before?.get(id);
      // Never rasterize offscreen rows of a stationary list. Keep both
      // endpoints (and everything between) while the viewport scrolls.
      if (viewport && (!old || old.viewport === viewport)) {
        const view = current.get(viewport)!;
        const previous = before?.get(viewport) ?? view;
        const from = old ?? item;
        if ((item.y >= view.y + view.height && from.y >= previous.y + previous.height) ||
            (item.y + item.height <= view.y && from.y + from.height <= previous.y)) continue;
      }
      const start = seconds(state.at + (old ? 0 : item.delay));
      const length = seconds(end - start);
      if (length <= 0 || (!old && item.delay + transition > end - state.at + 1e-6))
        throw new Error(`UI "${id}": entry exceeds state duration`);
      const timing = { start, duration: length };
      const matte = viewport && (node.background || node.border || text)
        ? { track: mattes.get(viewport)!() } : undefined;
      const fade_out = after && !after.has(id) ? Math.min(0.2, length / 3, Math.max(0, length - transition)) || undefined : undefined;
      function move(rect: Rect, previous?: Rect) {
        const [x, y] = center(rect);
        return tween(position(previous ? center(previous) : [x, y + h * 0.024]), position([x, y]));
      }
      const background = node.background;
      if (background || node.border) {
        const prev = old?.node;
        add({
          ...timing, matte, position: move(item, old), shadow: node.shadow,
          fade_in: old ? undefined : transition || undefined, fade_out,
          shape: {
            size: tween(size(old ?? item), size(item)),
            radius: tween((prev?.radius ?? node.radius ?? 0) / h, (node.radius ?? 0) / h),
            color: tween(prev?.background ?? background ?? "#ffffff", background ?? "#ffffff"),
            fill_opacity: background ? 1 : 0,
            outline: node.border && node.border.width / h, outline_color: node.border?.color,
          },
        });
      }
      if (text) {
        const changed = old?.text?.value.content !== text.value.content;
        // Keep the aligned edge fixed when a replacement label has a
        // different width. Interpolating centers could cross the card edge.
        const previous = old?.text;
        const align = text.value.align;
        const from = previous && align !== "center" && previous.value.align === align
          ? { ...previous, width: text.width, x: previous.x + (align === "right" ? previous.width - text.width : 0) }
          : previous;
        add({
          ...timing, matte, position: move(text, from),
          text: changed ? text.value : { ...text.value, animate: undefined },
          fade_in: changed && !text.value.animate ? transition || undefined : undefined, fade_out,
        });
      }
      if (node.kind !== "label" && node.scroll !== undefined && node.children.length) {
        // An unreferenced matte would be drawn as a solid white rectangle.
        // Create it only when the first painted descendant needs one.
        let track: string | undefined;
        mattes.set(id, () => track ??= add({
          ...timing, position: move(item, old),
          shape: { size: tween(size(old ?? item), size(item)), radius: (node.radius ?? 0) / h },
        }));
      }
    }
  }

  if (cursor) {
    const { stops, size = Math.min(w, h) * 0.055, color = "#14233a", until = duration } = cursor;
    const start = stops[0]?.at;
    if (start === undefined || !(start >= 0 && until <= duration && until > start && Number.isFinite(size) && size > 0))
      throw new Error("Invalid cursor range or size");
    const positions: Key<Point>[] = [];
    const scales: Key<number>[] = [];
    for (const [i, stop] of stops.entries()) {
      const { at, target, click } = stop;
      const next = stops[i + 1]?.at ?? until;
      if (!(at < next && at < until) || (click && at + 0.24 > next + 1e-6)) throw new Error("Invalid cursor timing");
      const active = states.filter(state => state.at <= at).length - 1;
      const item = typeof target === "string" ? layouts[active]!.get(target) : undefined;
      if (typeof target === "string" && !item) throw new Error(`Missing cursor target "${target}" at ${at}`);
      const [x, y] = typeof target === "string" ? center(item!) : target;
      if (![x, y].every(Number.isFinite)) throw new Error("Invalid cursor coordinates");
      const t = seconds(at - start);
      // Path tip is at the upper left. Scale around it while clicking.
      const v = position([x + size / 2, y + size / 2]);
      positions.push({ t, v, ease: stop.ease ?? "in_out" });
      if (click) {
        positions.push({ t: seconds(t + 0.2), v, ease: stop.ease ?? "in_out" });
        scales.push({ t, v: 1 }, { t: seconds(t + 0.08), v: 0.78 }, { t: seconds(t + 0.2), v: 1 });
        add({
          start: at, duration: 0.24, position: position([x, y]), fade_out: 0.24,
          shape: { kind: "ellipse", size: [size / w, size / h], fill_opacity: 0, outline: size * 0.065 / h, outline_color: color },
          scale: [{ t: 0, v: 0.3, ease: "out" }, { t: 0.24, v: 1.45 }],
        });
      }
    }
    add({
      start, duration: seconds(until - start), position: positions, anchor: [-1, -1],
      scale: scales.length ? scales : 1,
      shape: { kind: "path", view: [0, 0, 32, 32], path: "M0 0 L26 17 L15 18 L22 29 L17 32 L10 20 L3 28 Z",
        size: [size / w, size / h], color, outline: size * 0.042 / h, outline_color: "#ffffff" },
    });
  }
  if (!tracks.length) throw new Error("UI has no visible layers");
  return { version: 1, output, assets: {}, tracks, fonts: scene.fonts };
}

export interface Theme {
  ink: Color;
  muted: Color;
  accent: Color;
  paper: Color;
  onAccent: Color;
  soft: Color;
  font?: string;
  bold?: string;
}

/** A small set of composable widgets. unit is the body font size in pixels. */
export function kit(unit: number, theme: Partial<Theme> = {}) {
  const t: Theme = { ink: "#142b33", muted: "#485e65", accent: "#116451", paper: "#ffffff",
    onAccent: "#ffffff", soft: "#e1f3eb", ...theme };
  const button = (id: string, title: string, box: Partial<Omit<Box, "id">> = {}) =>
    label(id, title, unit, { padding: [unit * 0.48, unit], radius: unit * 0.55, background: t.accent,
      style: { font: t.bold ?? t.font, color: t.onAccent, align: "center" }, ...box });
  const card = (id: string, children: Node[], options: Omit<Box, "id"> = {}) =>
    column({ id, padding: unit, gap: unit * 0.65, radius: unit, background: t.paper, ...options }, children);
  const prompt = (id: string, content: string, duration = 1.5) =>
    label(id, content, unit, { padding: unit * 0.7, radius: unit * 0.6, background: t.soft,
      style: { color: t.ink, font: t.font, animate: { cursor: true, in: { preset: "typewriter", duration } } } });
  const table = (id: string, rows: { id: string; cells: string[] }[], weights: number[]) =>
    column({ id, gap: unit * 0.25 }, rows.map(({ id: key, cells }, i) => {
      if (!cells.length || cells.length !== weights.length) throw new Error(`Invalid table row "${key}"`);
      return row({ id: id + "_" + key, padding: unit * 0.45, gap: unit * 0.35, align: "center",
        background: i % 2 ? t.paper : t.soft, radius: unit * 0.3 }, cells.map((value, j) =>
        label(id + "_" + key + "_" + j, value, unit, { grow: weights[j], minSize: unit * 0.8,
          style: { color: j ? t.muted : t.ink, font: t.font, digits: "tabular", align: j ? "right" : "left" } })));
    }));
  /** New messages reveal in place and push older bubbles up when the viewport fills. */
  const chat = (box: Box & { width: number; height: number }, messages: {
    id: string; content: string; side: "left" | "right";
  }[]) => {
    const px = Array.isArray(box.padding) ? box.padding[1] : box.padding ?? 0;
    return scroll({ gap: unit * 0.5, ...box }, "end", messages.map(({ id, content, side }) =>
      column({ id, align: side === "right" ? "end" : "start" }, [
        label(id + "_bubble", content, unit, {
          width: (box.width - 2 * px) * 0.8, radius: unit * 0.75, padding: [unit * 0.45, unit * 0.7],
          background: side === "right" ? t.accent : t.soft,
          style: { color: side === "right" ? t.onAccent : t.ink, font: t.font },
        }),
      ])));
  };
  return { button, card, prompt, table, chat };
}
