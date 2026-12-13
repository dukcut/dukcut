// UI geometry is in output pixels. Only the compiler converts to canvas units.
import { spawnSync } from "node:child_process";
import type { Color, Output, Project, Shadow, Text } from "./types.js";
import type { MeasureResult } from "./results.js";

export type Align = "start" | "center" | "end";
export interface Box {
  id: string;
  width?: number;
  height?: number;
  /** Share of a row's width after fixed children and gaps. Default 1. */
  grow?: number;
  padding?: number | [vertical: number, horizontal: number];
  gap?: number;
  align?: Align;
  justify?: Align | "between";
  background?: Color;
  radius?: number;
  border?: { color: Color; width: number };
  shadow?: Shadow;
  /** Delay relative to the parent, in seconds, on entry. */
  delay?: number;
}
export interface Label extends Box {
  kind: "label";
  content: string;
  /** Font size in pixels. Set minSize to shrink before wrapping. */
  size: number;
  minSize?: number;
  style?: Omit<Text, "content" | "max_width" | "size" | "style">;
}
export interface Group extends Box {
  kind: "column" | "row" | "grid";
  children: Node[];
  columns?: number;
  /** Vertical offset in pixels. Requires height and clips descendants. */
  scroll?: number | "end";
}
export type Node = Label | Group;
export const label = (id: string, content: string, size: number, options: Omit<Label, "kind" | "id" | "content" | "size"> = {}): Label =>
  ({ ...options, kind: "label", id, content, size });
export const column = (options: Box, children: Node[]): Group => ({ ...options, kind: "column", children });
export const row = (options: Box, children: Node[]): Group => ({ ...options, kind: "row", children });
export const grid = (options: Box, columns: number, children: Node[]): Group => ({ ...options, kind: "grid", columns, children });
export const scroll = (options: Box & { height: number }, offset: number | "end", children: Node[]): Group =>
  ({ ...column(options, children), scroll: offset });

export interface Options {
  bin?: string;
  /** Directory the generated project will live in, for relative font lookup. */
  cwd?: string;
  fonts?: string[];
}
export interface Rect { x: number; y: number; width: number; height: number }
export interface Item extends Rect {
  node: Node;
  delay: number;
  viewport?: string;
  text?: Rect & { value: Text };
}

function check(ok: boolean, id: string, reason: string): asserts ok {
  if (!ok) throw new Error(`UI "${id}": ${reason}`);
}
function positive(n: number) { return Number.isFinite(n) && n > 0; }
function offset(space: number, align?: Align | "between") {
  return align === "center" ? space / 2 : align === "end" ? space : 0;
}

// Measure a whole pass at once, using exactly the fonts and wrapping of render.
function measure(output: Output, options: Options, values: Text[]) {
  const project: Project = {
    version: 1, output, assets: {}, fonts: options.fonts,
    tracks: [{ id: "labels", kind: "video", clips: values.map((text, i) =>
      ({ id: "t" + i, start: i, duration: 1, text: { ...text, animate: undefined } })) }],
  };
  const result = spawnSync(options.bin ?? process.env.DUKCUT_BIN ?? "dukcut", ["--json", "measure", "-"], {
    input: JSON.stringify(project), encoding: "utf8", cwd: options.cwd, maxBuffer: 16 * 1024 * 1024,
  });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`dukcut measure failed: ${result.stdout || result.stderr}`);
  const answer: MeasureResult = JSON.parse(result.stdout);
  return new Map(answer.texts.map(t => [t.id, t]));
}

interface Cell {
  item: Item;
  px: number;
  py: number;
  lines: Cell[][];
}

export function layout(output: Output, root: Node, options: Options = {}): Map<string, Item> {
  check(positive(output.width) && positive(output.height), root.id, "invalid output dimensions");
  const items = new Map<string, Item>();
  const labels: { node: Label; item: Item; width: number; size: number }[] = [];

  // First assign widths from outside in. Rows divide remaining space by weight.
  function build(node: Node, available: number, delay: number, viewport?: string): Cell {
    const { id, padding = 0, gap = 0, width = available } = node;
    const [py, px] = typeof padding === "number" ? [padding, padding] : padding;
    check(!!id && !items.has(id), id, "expected a unique, nonempty id");
    check([py, px, gap, node.delay ?? 0, node.radius ?? 0].every(v => Number.isFinite(v) && v >= 0),
      id, "expected nonnegative spacing, radius and delay");
    const inner = width - 2 * px;
    check(positive(inner) && width <= available + 1e-6 && positive(node.grow ?? 1) && positive(node.height ?? 1),
      id, "invalid dimensions or insufficient space");
    const item: Item = { node, x: 0, y: 0, width, height: 0, delay: delay + (node.delay ?? 0), viewport };
    items.set(id, item);
    const cell: Cell = { item, px, py, lines: [] };
    if (node.kind === "label") {
      check(positive(node.size) && positive(node.minSize ?? node.size) && (node.minSize ?? node.size) <= node.size,
        id, "invalid font size range");
      labels.push({ node, item, width: inner, size: node.size });
      return cell;
    }
    if (node.scroll !== undefined) {
      check(!viewport && !!node.height && (node.scroll === "end" || Number.isFinite(node.scroll) && node.scroll >= 0),
        id, "scroll needs a fixed height, nonnegative offset and no enclosing viewport");
      viewport = id;
    }
    const count = node.kind === "grid" ? node.columns! : node.kind === "row" ? node.children.length || 1 : 1;
    check(Number.isInteger(count) && count > 0, id, "invalid column count");
    for (let i = 0; i < node.children.length; i += count) {
      const children = node.children.slice(i, i + count);
      const free = inner - gap * (count - 1);
      const fixed = children.reduce((sum, c) => sum + (c.width ?? 0), 0);
      const weight = children.reduce((sum, c) => sum + (c.width === undefined ? c.grow ?? 1 : 0), 0);
      check(node.kind === "grid" || fixed <= free + 1e-6, id, "children exceed available width");
      cell.lines.push(children.map(c => build(c, node.kind === "grid" ? free / count :
        c.width ?? (free - fixed) * (c.grow ?? 1) / weight, item.delay, viewport)));
    }
    return cell;
  }

  const tree = build(root, output.width, 0);
  // A wide first pass gives the natural width for labels with shrink-to-fit.
  // Sprite bounds include a two-pixel margin on each side and round up
  // to even dimensions. Reserve those pixels inside the wrapping width.
  function pass(batch: typeof labels, natural: boolean) {
    const values = batch.map(({ node, size, width }): Text => ({
      color: "#17232c", align: "left", ...node.style, content: node.content,
      size: size / output.height, max_width: natural ? 4 : Math.max(1, width - 6) / output.width,
    }));
    const sizes = measure(output, options, values);
    batch.forEach((entry, i) => {
      const { node, item, width } = entry;
      const size = sizes.get("t" + i);
      check(!!size, node.id, "missing text measurement");
      if (natural) {
        entry.size = Math.max(node.minSize!, Math.min(node.size, node.size * (width - 6) / size.width));
      } else {
        check(size.width <= width + 1, node.id, "text exceeds available width");
        item.text = { x: 0, y: 0, width: size.width, height: size.height, value: values[i]! };
      }
    });
  }
  const fitting = labels.filter(l => l.node.minSize !== undefined);
  if (fitting.length) pass(fitting, true);
  if (labels.length) pass(labels, false);

  // Heights flow from the leaves up. Position children relative to their parent.
  function arrange(cell: Cell): number {
    const { item, px, py, lines } = cell;
    const { node } = item;
    const gap = node.gap ?? 0;
    const heights = lines.map(line => line.reduce((h, child) => Math.max(h, arrange(child)), 0));
    const content = item.text?.height ?? heights.reduce((sum, h) => sum + h, 0) + gap * Math.max(0, lines.length - 1);
    item.height = node.height ?? content + py * 2;
    const extra = item.height - py * 2 - content;
    const scroll = node.kind === "label" ? undefined : node.scroll;
    check(positive(item.height) && (scroll !== undefined || extra >= -1e-6), node.id, "content exceeds height or empty box has no height");
    if (item.text) {
      const align = item.text.value.align;
      item.text.x = px + offset(item.width - 2 * px - item.text.width, align === "right" ? "end" : align === "center" ? "center" : "start");
      item.text.y = py + extra / 2;
    }
    const vertical = node.kind !== "row";
    const overflow = Math.max(0, -extra);
    const shift = scroll === "end" ? overflow : Math.min(scroll ?? 0, overflow);
    let y = py + (scroll !== undefined ? -shift : vertical ? offset(extra, node.justify) : 0);
    for (const [i, line] of lines.entries()) {
      const h = vertical ? heights[i]! : item.height - 2 * py;
      const free = item.width - 2 * px - line.reduce((sum, c) => sum + c.item.width, 0) - gap * (line.length - 1);
      let x = px + (vertical ? 0 : offset(free, node.justify));
      for (const child of line) {
        const slot = node.kind === "grid" ? (item.width - 2 * px + gap) / node.columns! - gap :
          vertical ? item.width - 2 * px : child.item.width;
        child.item.x = x + offset(slot - child.item.width, node.align);
        child.item.y = y + offset(h - child.item.height, node.kind === "row" ? node.align : undefined);
        x += slot + gap + (!vertical && node.justify === "between" && line.length > 1 ? free / (line.length - 1) : 0);
      }
      y += h + gap + (vertical && node.justify === "between" && lines.length > 1 && scroll === undefined ? extra / (lines.length - 1) : 0);
    }
    return item.height;
  }
  arrange(tree);
  check(tree.item.height <= output.height + 1e-6, root.id, "layout is taller than the canvas");
  function place({ item, lines }: Cell, x: number, y: number) {
    item.x += x;
    item.y += y;
    if (item.text) { item.text.x += item.x; item.text.y += item.y; }
    for (const line of lines) for (const child of line) place(child, item.x, item.y);
  }
  place(tree, (output.width - tree.item.width) / 2, (output.height - tree.item.height) / 2);
  return items;
}
