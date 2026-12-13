// bun sdk/typescript/examples/product.ts [es|en] [wide|tall|square] [payments.json] > project.json
import { readFileSync } from "node:fs";
import { ui } from "../src/index.js";

const copy = {
  es: {
    title: "Tus gastos, en orden.", question: "¿En qué gastamos este mes?",
    prompt: "Agrupa los pagos de abril por categoría.", send: "Revisar pagos",
    review: "Pagos de abril", categories: ["Oficina", "Equipo", "Viajes"],
    action: "Ver resumen", summary: "Resumen de abril", confirm: "Guardar cambios",
    saved: "Cambios guardados", done: "Todo al día.", count: "pagos clasificados",
  },
  en: {
    title: "Expenses, sorted.", question: "Where did our money go?",
    prompt: "Group our April payments by category.", send: "Review payments",
    review: "April payments", categories: ["Office", "Equipment", "Travel"],
    action: "View summary", summary: "April summary", confirm: "Save changes",
    saved: "Changes saved", done: "All caught up.", count: "payments sorted",
  },
};

const payments = [
  { name: "Lumen", category: 0, amount: 128 }, { name: "Norte", category: 1, amount: 249 },
  { name: "Metro", category: 2, amount: 32 }, { name: "Folio", category: 0, amount: 56 },
  { name: "Forma", category: 1, amount: 216 }, { name: "Vía", category: 2, amount: 84 },
];
const formats = { wide: [960, 540], tall: [540, 960], square: [720, 720] } as const;

export function product(locale: keyof typeof copy, format: keyof typeof formats, data = payments, bin?: string) {
  if (!Array.isArray(data) || !data.length || data.some(p => !p || typeof p.name !== "string" ||
      !p.name.trim() || !Number.isInteger(p.category) || p.category < 0 || p.category >= copy[locale].categories.length ||
      !Number.isSafeInteger(p.amount) || p.amount < 0)) {
    throw new Error("Expected payments with name, category (0–2) and amount in whole dollars");
  }
  const [width, height] = formats[format];
  const c = copy[locale];
  const u = Math.max(Math.min(width, height) / 32, height * 0.024);
  const ink = "#22203d", violet = "#583cc9", soft = "#f0effa", green = "#d6f7b6";
  const font = "DejaVu Sans", bold = "DejaVu Sans Bold";
  const { card, button, prompt, table } = ui.kit(u, { ink, accent: violet, soft, font, bold });
  const money = (n: number) => new Intl.NumberFormat(locale === "es" ? "es-MX" : "en-US",
    { style: "currency", currency: "USD", maximumFractionDigits: 0 }).format(n);
  const total = data.reduce((sum, payment) => sum + payment.amount, 0);
  const headline = (title: string) => ui.label("heading", title, 2.25 * u, {
    minSize: 1.4 * u, delay: 0.25,
    style: { color: ink, font: bold, letter_spacing: -0.04, animate: { in: { preset: "rise", duration: 0.8 } } },
  });
  const heading = (title: string) => ui.label("heading", title, 1.55 * u, {
    minSize: u, style: { color: ink, font: bold, letter_spacing: -0.035 },
  });
  const brand = ui.row({ id: "brand", gap: u * 0.5, align: "center" }, [
    ui.label("logo", "M", u, { width: 2.2 * u, height: 2.2 * u, background: violet, radius: 0.7 * u,
      style: { color: "#ffffff", font: bold, align: "center" } }),
    ui.label("name", "Menta", 1.15 * u, { style: { font: bold, color: ink } }),
  ]);
  const panel = (children: ui.Node[]) => card("panel", [brand, ...children], {
    width: Math.min(36 * u, width * 0.9), padding: u * 1.35, gap: u * 0.85,
    shadow: { opacity: 0.1, color: "#372e7a", blur: 0.025, offset: [0, 0.012] },
  });
  const rows = data.map(({ name, category, amount }, i) =>
    ({ id: String(i), cells: [name, c.categories[category]!, money(amount)] }));
  const review = (offset: number | "end") => panel([
    heading(c.review),
    ui.scroll({ id: "list", height: u * 10, radius: u * 0.4 }, offset, [
      table("payments", rows, [1, 1.3, 0.9]),
    ]),
    button("next", c.action),
  ]);
  const summary = (saved: boolean) => panel([
    heading(c.summary),
    ui.label("total", money(total), 2.5 * u, {
      style: { font: bold, digits: "tabular", color: violet, letter_spacing: -0.04 },
    }),
    ...ui.stagger(c.categories.map((name, i) => ui.row({ id: "cat" + i, align: "center", gap: u }, [
      ui.label("title" + i, name, u, { style: { font, color: ink } }),
      ui.label("sum" + i, money(data.filter(p => p.category === i).reduce((n, p) => n + p.amount, 0)),
        u, { style: { font: bold, align: "right", color: ink } }),
    ])), 0.14),
    saved ? ui.label("save", c.saved, u, { padding: u * 0.48, background: green, radius: 0.55 * u,
      style: { font: bold, color: ink, align: "center" } }) : button("save", c.confirm),
  ]);
  return ui.compile({
    output: { width, height, fps: 24, background: { kind: "radial", stops: ["#faf9ff", "#dfdcf6"] } },
    duration: 30, bin,
    states: [
      { at: 0, root: panel([headline(c.title)]) },
      { at: 4, root: panel([heading(c.question), prompt("prompt", c.prompt, 2.1), button("send", c.send)]) },
      { at: 9, root: review(0) },
      { at: 13, transition: 1.3, root: review("end") },
      { at: 18, root: summary(false) },
      { at: 23, root: summary(true) },
      { at: 26, root: panel([headline(c.done), ui.label("caption", data.length + " " + c.count, u,
        { style: { font, color: violet } })]) },
    ],
    cursor: { until: 23.5, stops: [
      { at: 6.5, target: [width * 0.88, height * 0.85] },
      { at: 8.65, target: "send", click: true },
      { at: 11, target: "list" }, { at: 15, target: "list" },
      { at: 17.65, target: "next", click: true },
      { at: 20, target: "total" }, { at: 22.65, target: "save", click: true },
    ] },
  });
}

if (import.meta.main) {
  const [, , locale = "es", format = "wide", file] = process.argv;
  if ((locale !== "es" && locale !== "en") || (format !== "wide" && format !== "tall" && format !== "square"))
    throw new Error("Expected [es|en] [wide|tall|square]");
  const data = file ? JSON.parse(readFileSync(file, "utf8")) : undefined;
  console.log(JSON.stringify(product(locale, format, data), null, 2));
}
