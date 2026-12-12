// @ts-ignore: provided by bun, which runs these tests.
import { expect, test } from "bun:test";
import { Dukcut } from "../src/index.js";

test("frame and sheet forward explicit zeroes and leave omitted options out", async () => {
  const sdk = new Dukcut();
  const calls: (string | number)[][] = [];
  sdk.run = async (args) => {
    calls.push(args);
    return {};
  };

  await sdk.frame("p", 0, "f", { width: 0, variant: "wide" });
  await sdk.frame("p", 0, "f");
  await sdk.sheet("p", "s", { count: 0, columns: 0, width: 0, range: [0, 2] });
  await sdk.sheet("p", "s", { cuts: true, variant: "wide" });

  await sdk.frame("p", 1, "f.png", { width: undefined });
  await sdk.sheet("p", "s.png", { count: undefined, columns: undefined, width: undefined });
  expect(calls).toEqual([
    ["frame", "p", "--at", 0, "-o", "f", "--width", 0, "--variant", "wide"],
    ["frame", "p", "--at", 0, "-o", "f"],
    ["sheet", "p", "-o", "s", "--count", 0, "--columns", 0, "--width", 0, "--range", "0:2"],
    ["sheet", "p", "-o", "s", "--variant", "wide", "--cuts"],
    ["frame", "p", "--at", 1, "-o", "f.png"],
    ["sheet", "p", "-o", "s.png"],
  ]);
});
