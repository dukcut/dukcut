// @ts-ignore: provided by bun, which runs these tests.
import { expect, test } from "bun:test";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Dukcut, ui } from "../src/index.js";
import { product } from "../examples/product.js";

const bin = process.env.DUKCUT_BIN ?? join(import.meta.dirname, "../../../target/release/dukcut");
const cli = new Dukcut(bin);
const dir = mkdtempSync(join(tmpdir(), "dukcut-ui-"));
const output = { width: 640, height: 360, fps: 24 };
const rect = (id: string, height: number, width?: number) =>
  ui.column({ id, height, width, background: "#123456" }, []);

test("weighted rows and incomplete grids keep their gaps, alignment and cell widths", () => {
  const root = ui.column({ id: "root", width: 520, padding: [10, 20], gap: 8 }, [
    ui.row({ id: "row", gap: 10, align: "center" }, [
      rect("a", 40, 60), rect("b", 20), { ...rect("c", 20), grow: 3 },
    ]),
    ui.grid({ id: "grid", gap: 20 }, 2, [rect("d", 25), rect("e", 45), rect("f", 35)]),
  ]);
  const boxes = ui.layout(output, root);
  expect(boxes.get("b")!.width).toBe(100);
  expect(boxes.get("c")!.width).toBe(300);
  expect(boxes.get("b")!.y - boxes.get("a")!.y).toBe(10);
  expect(boxes.get("f")!.width).toBe(230);
  expect(boxes.get("f")!.x).toBe(80);
  expect(boxes.get("f")!.y - boxes.get("d")!.y).toBe(65);
  expect(boxes.get("root")!.height).toBe(168);
});

test("wrapped, styled and fitted labels use the renderer's dimensions", async () => {
  const title = "Revisar los pagos de abril";
  const root = ui.column({ id: "panel", width: 230, gap: 5 }, [
    ui.label("wrap", title, 24, { style: { align: "right", letter_spacing: 0.05 } }),
    ui.label("fit", title, 24, { minSize: 10 }),
  ]);
  const boxes = ui.layout(output, root, { bin });
  const wrap = boxes.get("wrap")!.text!, fit = boxes.get("fit")!.text!;
  expect(wrap.height).toBeGreaterThan(fit.height);
  expect(fit.value.size!).toBeLessThan(24 / output.height);
  expect(wrap.x + wrap.width).toBe(435);
  const project = ui.compile({ output, duration: 3, states: [{ at: 0, root }], bin });
  const file = join(dir, "text.json");
  writeFileSync(file, JSON.stringify(project));
  const measured = await cli.measure(file);
  expect(measured.map(({ width, height }) => [width, height])).toEqual([[wrap.width, wrap.height], [fit.width, fit.height]]);
}, 20000);

test("state changes interpolate geometry and color, scroll under a matte and click a named target", async () => {
  const list = (offset: number) => ui.scroll({ id: "list", height: 60, width: 200 }, offset, [
    rect("one", 60), rect("two", 60), rect("three", 60),
  ]);
  const panel = (offset: number) => ui.column({ id: "panel", align: "center" }, [
    list(offset), { ...rect("action", 40, offset ? 160 : 120), background: offset ? "#ff0000" : "#003300" },
  ]);
  const project = ui.compile({ output, duration: 4, states: [
    { at: 0, root: panel(0) }, { at: 2, root: panel(500), transition: 0.5 },
  ], cursor: { stops: [{ at: 0, target: [0, 0] }, { at: 3, target: "action", click: true }] } });
  const clips = project.tracks.flatMap(t => t.clips);
  expect(clips.filter(c => c.matte && c.start === 0)).toHaveLength(1);
  expect(clips.filter(c => c.matte && c.start === 2)).toHaveLength(3);
  const action = clips.find(c => c.start === 2 && Array.isArray(c.shape?.color))!;
  expect(action.shape!.size).toEqual([{ t: 0, v: [120 / 640, 40 / 360], ease: "in_out_cubic" }, { t: 0.5, v: [0.25, 40 / 360] }]);
  expect(clips.some(c => c.shape?.kind === "ellipse" && c.start === 3)).toBe(true);
  const file = join(dir, "scroll.json");
  writeFileSync(file, JSON.stringify(project));
  expect((await cli.validate(file)).frames).toBe(96);
  await cli.run(["frame", file, "--at", 2.25, "-o", join(dir, "scroll.png")]);
});

test("invalid layouts and cursor timings fail before export", () => {
  expect(() => ui.layout(output, ui.row({ id: "a" }, [rect("a", 20)]))).toThrow("unique");
  expect(() => ui.layout(output, ui.row({ id: "r" }, [rect("too", 10, 800)]))).toThrow("width");
  expect(() => ui.layout(output, ui.grid({ id: "g" }, 0, []))).toThrow("column count");
  expect(() => ui.layout(output, ui.column({ id: "c", height: 10 }, [rect("t", 20)]))).toThrow("height");
  const scene = { output, duration: 1, states: [{ at: 0, root: rect("target", 20) }] };
  expect(() => ui.compile({ ...scene, cursor: { stops: [{ at: 0, target: "missing" }] } })).toThrow("Missing cursor");
  expect(() => ui.compile({ ...scene, cursor: { stops: [{ at: 0.9, target: "target", click: true }] } })).toThrow("timing");
});

for (const [locale, format] of [["es", "wide"], ["en", "tall"], ["es", "square"]] as const) {
  test(`product walkthrough: ${locale} ${format}`, async () => {
    const file = join(dir, format + ".json");
    writeFileSync(file, JSON.stringify(product(locale, format, undefined, bin)));
    expect((await cli.validate(file)).frames).toBe(720);
  }, 30000);
}

test("short states keep fades within their clips and empty groups never paint an unused matte", async () => {
  const scene = ui.compile({ output, duration: 1, states: [
    { at: 0, root: rect("first", 40) },
    { at: 0.25, root: ui.column({ id: "root" }, [
      ui.scroll({ id: "blank", height: 60 }, 0, [ui.column({ id: "empty", height: 50 }, [])]),
      rect("last", 40),
    ]) },
  ] });
  expect(scene.tracks).toHaveLength(2);
  const file = join(dir, "short.json");
  writeFileSync(file, JSON.stringify(scene));
  expect((await cli.validate(file)).frames).toBe(24);
});

test("payment data is checked before layout", () => {
  expect(() => product("en", "wide", [{ name: "Store", amount: 12, category: 99 }], bin)).toThrow("category");
});

test("a conversation pins the last message to the viewport and aligns bubbles by side", () => {
  const { chat } = ui.kit(18);
  const root = chat({ id: "chat", width: 400, height: 100 }, [
    { id: "first", content: "Can you help?", side: "right" },
    { id: "second", content: "Which month?", side: "left" },
    { id: "third", content: "April", side: "right" },
  ]);
  const boxes = ui.layout(output, root, { bin });
  const view = boxes.get("chat")!, last = boxes.get("third_bubble")!;
  expect(last.y + last.height).toBeCloseTo(view.y + view.height);
  expect(last.x + last.width).toBeCloseTo(view.x + view.width);
  expect(boxes.get("first")!.y).toBeLessThan(view.y);
  expect(boxes.get("second_bubble")!.x).toBe(view.x);
});
