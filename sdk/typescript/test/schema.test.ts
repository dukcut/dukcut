// Checks that src/types.ts describes the same project format and edit
// operations as the binary's JSON Schemas (`dukcut schema` and
// `dukcut schema --ops`), and src/results.ts the same answers as
// `dukcut schema --answers`, which are the truth. Needs the dukcut binary,
// like sdk.test.ts.
//
// It walks both side by side from `Project`, `Op`, `Transcript` and
// `Answers`: every object reached in one is paired with the matching object
// in the other through property names, array items, map values and union
// members, so nothing here lists field names. Each pair must agree on the
// property names, on which are required (types.ts may require a property the
// schema gives a default), on the kinds of value (string, number, boolean,
// object, list, tuple, map, or any value at all) and on the strings an
// enumeration allows.

// @ts-ignore: provided by bun, which runs these tests.
import { expect, test } from "bun:test";
import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import ts from "typescript";

const bin = process.env.DUKCUT_BIN ?? join(import.meta.dirname, "../../../target/release/dukcut");
const typesFile = join(import.meta.dirname, "../src/types.ts");
const resultsFile = join(import.meta.dirname, "../src/results.ts");

type Schema = { [key: string]: any };

function schema(...args: string[]): Schema {
  return JSON.parse(execFileSync(bin, ["schema", ...args], { encoding: "utf8" }));
}

/** One side of a pair, reduced to what can be compared. */
interface Shape {
  kinds: Set<string>;
  /** Strings an enumeration allows, when the value is one. */
  literals?: Set<string>;
  /** It can also be any string, whatever `literals` says (TypeScript folds `string | "a"` into `string`). */
  anyString?: boolean;
  /** The objects it can be: one, or several told apart by a property such as `op`. */
  objects: Obj[];
  list?: () => Shape;
  tuple?: () => Shape[];
  map?: () => Shape;
}

interface Obj {
  name: string;
  /** `defaulted`: the schema gives a default, which the SDK may always write. */
  props: Map<string, { required: boolean; defaulted?: boolean; shape: () => Shape }>;
  /** False for an object that takes any property, which has nothing to compare. */
  closed: boolean;
}

// ---- JSON Schema side ----

function fromSchema(root: Schema, node: Schema, name = "schema"): Shape {
  const shape: Shape = { kinds: new Set(), objects: [] };
  const visit = (node: Schema | boolean, name: string) => {
    if (node === false) return;
    // `true`, or a schema that says nothing about the value: any JSON value.
    const keywords = ["$ref", "anyOf", "oneOf", "allOf", "enum", "const", "type"];
    if (node === true || !keywords.some((key) => key in node)) {
      shape.kinds.add("any");
      return;
    }
    if (node.$ref) {
      const ref = node.$ref as string;
      const def = ref.replace(/^#\/(\$defs|definitions)\//, "");
      const target = ref === "#" ? root : (root.$defs ?? root.definitions)[def];
      return visit(target, ref === "#" ? name : def);
    }
    for (const key of ["anyOf", "oneOf"]) for (const part of node[key] ?? []) visit({ ...node, [key]: undefined, ...part }, name);
    if (node.anyOf || node.oneOf) return;
    for (const part of node.allOf ?? []) visit(part, name);
    const strings = [...(node.enum ?? []), ...(node.const !== undefined ? [node.const] : [])].filter((v) => typeof v === "string");
    if (strings.length) {
      shape.kinds.add("string");
      shape.literals ??= new Set();
      for (const s of strings) shape.literals.add(s);
      return;
    }
    const types: string[] = [node.type ?? []].flat();
    for (const type of types) {
      if (type === "null") continue;
      if (type === "integer" || type === "number") shape.kinds.add("number");
      else if (type === "string" || type === "boolean") {
        shape.kinds.add(type);
        if (type === "string") shape.anyString = true;
      }
      else if (type === "array") {
        const fixed = node.prefixItems ?? (node.minItems !== undefined && node.minItems === node.maxItems && node.items ? Array(node.minItems).fill(node.items) : undefined);
        if (fixed) {
          shape.kinds.add("tuple");
          shape.tuple = () => fixed.map((item: Schema, i: number) => fromSchema(root, item, `${name}[${i}]`));
        } else {
          shape.kinds.add("list");
          shape.list = () => fromSchema(root, node.items ?? true, `${name}[]`);
        }
      } else if (type === "object") {
        if (node.properties) {
          shape.kinds.add("object");
          const required = new Set<string>(node.required ?? []);
          const props = new Map(
            Object.entries(node.properties as Record<string, Schema>).map(([key, value]) => [
              key,
              { required: required.has(key), defaulted: "default" in value, shape: () => fromSchema(root, value, `${name}.${key}`) },
            ]),
          );
          shape.objects.push({ name, props, closed: true });
        } else if (node.additionalProperties && node.additionalProperties !== true) {
          shape.kinds.add("map");
          shape.map = () => fromSchema(root, node.additionalProperties, `${name}{}`);
        } else {
          shape.kinds.add("object");
          shape.objects.push({ name, props: new Map(), closed: false });
        }
      }
    }
  };
  visit(node, name);
  return shape;
}

// ---- TypeScript side ----

const program = ts.createProgram([typesFile, resultsFile], {
  strict: true,
  noEmit: true,
  skipLibCheck: true,
  module: ts.ModuleKind.NodeNext,
  moduleResolution: ts.ModuleResolutionKind.NodeNext,
  types: [],
});
const checker = program.getTypeChecker();

function declared(name: string, file = typesFile): ts.Type {
  const source = program.getSourceFile(file)!;
  const symbol = checker.getExportsOfModule(checker.getSymbolAtLocation(source)!).find((s) => s.name === name);
  if (!symbol) throw new Error(`${file} declares no ${name}`);
  return checker.getDeclaredTypeOfSymbol(symbol);
}

function typeName(type: ts.Type, fallback: string): string {
  const symbol = type.aliasSymbol ?? type.getSymbol();
  return symbol && !symbol.name.startsWith("__") ? checker.typeToString(type) : fallback;
}

function fromType(type: ts.Type, name: string): Shape {
  const shape: Shape = { kinds: new Set(), objects: [] };
  const parts = type.isUnion() ? type.types : [type];
  for (const part of parts) {
    const flags = part.flags;
    if (flags & (ts.TypeFlags.Undefined | ts.TypeFlags.Null | ts.TypeFlags.Void)) continue;
    if (flags & (ts.TypeFlags.Any | ts.TypeFlags.Unknown)) shape.kinds.add("any");
    else if (part.isStringLiteral()) {
      shape.kinds.add("string");
      (shape.literals ??= new Set()).add(part.value);
    } else if (flags & ts.TypeFlags.StringLike) shape.kinds.add("string");
    else if (flags & ts.TypeFlags.NumberLike) shape.kinds.add("number");
    else if (flags & ts.TypeFlags.BooleanLike) shape.kinds.add("boolean");
    else if (checker.isTupleType(part)) {
      shape.kinds.add("tuple");
      shape.tuple = () => checker.getTypeArguments(part as ts.TypeReference).map((item, i) => fromType(item, `${name}[${i}]`));
    } else if (checker.isArrayType(part)) {
      shape.kinds.add("list");
      const item = checker.getTypeArguments(part as ts.TypeReference)[0]!;
      shape.list = () => fromType(item, `${typeName(item, name)}[]`);
    } else if (flags & ts.TypeFlags.Object) {
      const index = checker.getIndexInfoOfType(part, ts.IndexKind.String);
      const props = checker.getPropertiesOfType(part);
      if (index && props.length === 0) {
        shape.kinds.add("map");
        shape.map = () => fromType(index.type, `${typeName(index.type, name)}{}`);
        continue;
      }
      shape.kinds.add("object");
      const objName = typeName(part, name);
      shape.objects.push({
        name: objName,
        closed: true,
        props: new Map(
          props.map((prop) => [
            prop.name,
            {
              required: !(prop.flags & ts.SymbolFlags.Optional),
              shape: () => {
                const type = checker.getTypeOfSymbol(prop);
                // `unknown` stays itself: without null it would be `{}`, an object.
                return fromType(type.flags & ts.TypeFlags.Unknown ? type : checker.getNonNullableType(type), `${objName}.${prop.name}`);
              },
            },
          ]),
        ),
      });
    } else shape.kinds.add(`unsupported (${checker.typeToString(part)})`);
  }
  return shape;
}

// ---- Comparison ----

/** The property whose single string value tells the objects of a union apart, as `op` does. */
function discriminant(objs: Obj[], at: string, problems: string[]): string | undefined {
  if (objs.length < 2) return undefined;
  const candidates = [...objs[0]!.props.keys()].filter((key) =>
    objs.every((obj) => {
      const literals = obj.props.get(key)?.shape().literals;
      return literals?.size === 1;
    }),
  );
  if (candidates.length !== 1) problems.push(`${at}: cannot tell the ${objs.length} object variants apart`);
  return candidates[0];
}

function tag(obj: Obj, key: string): string {
  return [...obj.props.get(key)!.shape().literals!][0]!;
}

function compare(rust: Shape, sdk: Shape, at: string, problems: string[], seen = new Set<string>()) {
  const kinds = (shape: Shape) => [...shape.kinds].sort().join(" | ") || "nothing";
  if (kinds(rust) !== kinds(sdk)) {
    problems.push(`${at}: the schema allows ${kinds(rust)} but types.ts ${kinds(sdk)}`);
  }
  if (rust.kinds.has("string") && sdk.kinds.has("string")) {
    const own = (shape: Shape) => (shape.anyString ? undefined : shape.literals);
    rust = { ...rust, literals: own(rust) };
    sdk = { ...sdk, literals: own(sdk) };
    const list = (set?: Set<string>) => (set ? [...set].sort().map((s) => JSON.stringify(s)).join(", ") : "any string");
    const missing = [...(rust.literals ?? [])].filter((s) => sdk.literals && !sdk.literals.has(s));
    const extra = [...(sdk.literals ?? [])].filter((s) => rust.literals && !rust.literals.has(s));
    if (!rust.literals !== !sdk.literals || missing.length || extra.length) {
      problems.push(`${at}: the schema allows ${list(rust.literals)} but types.ts ${list(sdk.literals)}`);
    }
  }
  if (rust.list && sdk.list) compare(rust.list(), sdk.list(), `${at}[]`, problems, seen);
  if (rust.map && sdk.map) compare(rust.map(), sdk.map(), `${at}{}`, problems, seen);
  if (rust.tuple && sdk.tuple) {
    const [a, b] = [rust.tuple(), sdk.tuple()];
    if (a.length !== b.length) problems.push(`${at}: the schema has ${a.length} elements but types.ts ${b.length}`);
    else a.forEach((item, i) => compare(item, b[i]!, `${at}[${i}]`, problems, seen));
  }

  // Pair the objects: one each, or by discriminant value.
  const [ro, so] = [rust.objects, sdk.objects];
  if (ro.some((o) => !o.closed) || !ro.length || !so.length) return;
  const pairs: { r: Obj; s: Obj; label: string; path: string }[] = [];
  if (ro.length === 1 && so.length === 1) {
    const [r, s] = [ro[0]!, so[0]!];
    pairs.push({ r, s, label: r.name === s.name ? s.name : `${s.name} (schema ${r.name})`, path: at });
  } else if (ro.length === 1 || so.length === 1) {
    problems.push(`${at}: the schema has ${ro.length} kinds of object here but types.ts ${so.length}`);
  } else {
    const key = discriminant(ro, `${at} (schema)`, problems);
    const sdkKey = discriminant(so, `${at} (types.ts)`, problems);
    if (!key || !sdkKey) return;
    if (key !== sdkKey) {
      problems.push(`${at}: variants are told apart by "${key}" in the schema but "${sdkKey}" in types.ts`);
      return;
    }
    const sdkByTag = new Map(so.map((o) => [tag(o, key), o]));
    for (const r of ro) {
      const value = tag(r, key);
      const s = sdkByTag.get(value);
      sdkByTag.delete(value);
      if (s) pairs.push({ r, s, label: `${s.name} ${key} "${value}"`, path: `${at}[${key}="${value}"]` });
      else problems.push(`${at}: ${key} "${value}" is in the schema but not in types.ts`);
    }
    for (const value of sdkByTag.keys()) problems.push(`${at}: ${key} "${value}" is in types.ts but not in the schema`);
  }
  for (const { r, s, label, path } of pairs) {
    // Each pair of types once, which also ends recursion through a type that contains itself.
    const visit = `${r.name}|${label}`;
    if (seen.has(visit)) continue;
    seen.add(visit);
    for (const [key, prop] of r.props) {
      const other = s.props.get(key);
      if (!other) {
        problems.push(`${label}: "${key}" is in the schema but missing from types.ts (at ${path})`);
        continue;
      }
      // types.ts may require what the schema defaults: the builder always
      // writes `tracks`, and the SDK never reads a project back.
      if (prop.required !== other.required && !(other.required && prop.defaulted)) {
        const word = (required: boolean) => (required ? "required" : "optional");
        problems.push(`${label}: "${key}" is ${word(prop.required)} in the schema but ${word(other.required)} in types.ts (at ${path})`);
      }
      compare(prop.shape(), other.shape(), `${path}.${key}`, problems, seen);
    }
    for (const key of s.props.keys()) {
      if (!r.props.has(key)) problems.push(`${label}: "${key}" is in types.ts but not in the schema (at ${path})`);
    }
  }
}

test("types.ts declares the project format of `dukcut schema`", () => {
  const root = schema();
  const problems: string[] = [];
  compare(fromSchema(root, root, "Project"), fromType(declared("Project"), "Project"), "Project", problems);
  expect(problems).toEqual([]);
});

test("types.ts declares the edit operations of `dukcut schema --ops`", () => {
  const root = schema("--ops");
  expect(root.type).toBe("array");
  const problems: string[] = [];
  compare(fromSchema(root, root.items, "Op"), fromType(declared("Op"), "Op"), "Op", problems);
  expect(problems).toEqual([]);
});

test("types.ts declares the transcript format of `dukcut schema --transcript`", () => {
  const root = schema("--transcript");
  const problems: string[] = [];
  compare(fromSchema(root, root, "Transcript"), fromType(declared("Transcript"), "Transcript"), "Transcript", problems);
  expect(problems).toEqual([]);
});

test("results.ts declares the answers of `dukcut schema --answers`", () => {
  const root = schema("--answers");
  const problems: string[] = [];
  compare(fromSchema(root, root, "Answers"), fromType(declared("Answers", resultsFile), "Answers"), "Answers", problems);
  expect(problems).toEqual([]);
});

test("field lookups in the manual resolve against the installed schema", () => {
  const docs = join(import.meta.dirname, "../../../docs");
  const defs = schema().$defs;
  for (const file of readdirSync(docs).filter((name) => name.endsWith(".md"))) {
    const page = readFileSync(join(docs, file), "utf8");
    for (const line of page.split("\n").filter((line) => line.startsWith("dukcut schema | jq "))) {
      const lookup = /^dukcut schema \| jq '\.\["\$defs"\]\.(\w+)'$/.exec(line);
      if (!lookup || !Object.hasOwn(defs, lookup[1]!)) throw new Error(file + " " + line);
    }
  }
});
