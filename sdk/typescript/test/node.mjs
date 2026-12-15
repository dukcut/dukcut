// Verifies the built package (`dist/index.js`) under plain Node.js.
// Needs `bun run build` (or `npm run build`) and the dukcut binary.

import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdtemp, readFile, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { before, describe, test } from "node:test";
import { fileURLToPath } from "node:url";

import { Dukcut, DukcutError, project } from "../dist/index.js";

const here = dirname(fileURLToPath(import.meta.url));
const bin = process.env.DUKCUT_BIN ?? join(here, "../../../target/release/dukcut");
const dukcut = new Dukcut(bin);

describe("dukcut Node.js runtime", () => {
  let dir;

  before(async () => {
    dir = await mkdtemp(join(tmpdir(), "dukcut-node-"));
  });

  test("builds, validates, diffs, renders and reports errors in Node", async () => {
    const first = project({ width: 160, height: 90, fps: 30 })
      .style("title", { size: 0.12, color: "#ffffff" })
      .metadata({ title: "Node test" });
    first.track("v").shape({ size: [1, 1], color: "#204080" }, { id: "bg", duration: 1 });
    first.track("words").text("Hello", { id: "t1", style: "title", start: 0, duration: 1 });

    const firstPath = await first.save(join(dir, "v1.json"));
    const summary = await dukcut.validate(firstPath);
    assert.equal(summary.width, 160);
    assert.equal(summary.frames, 30);

    const second = project({ width: 160, height: 90, fps: 30 })
      .style("title", { size: 0.12, color: "#ffffff" })
      .metadata({ title: "Node test" });
    second.track("v").shape({ size: [1, 1], color: "#804020" }, { id: "bg", duration: 1 });
    second.track("words").text("Hello", { id: "t1", style: "title", start: 0, duration: 1 });
    const secondPath = await second.save(join(dir, "v2.json"));

    const diff = await dukcut.diff(firstPath, secondPath);
    assert.equal(diff.ok, true);
    assert.ok(diff.changes.length > 0);

    const events = [];
    const output = join(dir, "out.mp4");
    const rendered = await dukcut.render(firstPath, output, {
      onProgress: (event) => events.push(event.event),
    });
    assert.equal(rendered.frames, 30);
    assert.equal(existsSync(output), true);
    assert.equal(events[0], "started");

    // Errors come back as DukcutError with structured issues.
    const broken = project({ width: 160, height: 90, fps: 30 });
    broken.track("v").media("missing", { duration: 1 });
    const brokenPath = await broken.save(join(dir, "broken.json"));
    await assert.rejects(
      () => dukcut.validate(brokenPath),
      (err) => err instanceof DukcutError && err.issues.length > 0,
    );
  });

  test("lists and expands templates", async () => {
    const tplPath = join(dir, "card.template.json");
    await writeFile(
      tplPath,
      JSON.stringify({
        $vars: {
          title: { description: "Card title" },
          hold: { default: 1 },
        },
        version: 1,
        output: { width: 160, height: 90, fps: 30 },
        tracks: [
          {
            id: "v",
            kind: "video",
            clips: [{ id: "t", start: 0, duration: "{{hold}}", text: { content: "{{title}}" } }],
          },
        ],
      }),
    );

    const vars = await dukcut.templateVars(tplPath);
    assert.deepEqual(
      vars.variables.map((v) => [v.name, v.required]),
      [
        ["hold", false],
        ["title", true],
      ],
    );

    const made = await dukcut.template(tplPath, { set: { title: "123", hold: 2 } });
    assert.equal(made.projects.length, 1);
    assert.equal(made.projects[0].summary.frames, 60);
    assert.equal(made.projects[0].project.tracks[0].clips[0].text.content, "123");

    const schema = await dukcut.schema("answers");
    assert.equal(schema.title, "Answers");
  });

  test("sends large edit batches through stdin in Node", async () => {
    const build = project({ width: 160, height: 90, fps: 30 }).marker("batch", 0);
    build.track("v").shape({ size: [1, 1], color: "#204080" }, { duration: 1 });
    const path = await build.save(join(dir, "large-edit.json"));
    const ops = Array.from({ length: 4000 }, (_, i) => ({
      op: "set_marker",
      id: "batch",
      note: `Operación ${i}`,
    }));
    assert.ok(Buffer.byteLength(JSON.stringify(ops)) > 128 * 1024);

    await assert.rejects(
      () => dukcut.edit(path, ops, { idempotencyKey: "" }),
      (err) => err instanceof DukcutError && err.issues[0]?.code === "invalid_argument",
    );

    const result = await dukcut.edit(path, ops);
    assert.equal(result.saved, true);
    assert.deepEqual(JSON.parse(await readFile(path, "utf8")).markers, [
      { id: "batch", at: 0, note: "Operación 3999" },
    ]);
  });
});

test("the built UI module works with a measured, reusable button", async () => {
  const ui = await import("dukcut/ui");
  const { button } = ui.kit(18);
  const output = { width: 640, height: 360, fps: 24 };
  const boxes = ui.layout(output, button("submit", "Submit", { width: 200 }), { bin });
  assert.equal(boxes.get("submit").x, 220);
  assert.ok(boxes.get("submit").text.width > 0);
});
