// Templates: budget, to-do list, invoice, expense tracker and schedule.

import type { CellData, SheetData, WorkbookData } from "../io/build";
import type { Raw, Style } from "./types";
import { t as tr } from "./model.i18n";
import { sheetConventions } from "./locale";

const HEAD: Style = { b: true, bg: "#1a73e8", fc: "#ffffff", va: "middle" };
const TITLE: Style = { b: true, fs: 16 };
/** Currency and date formats for the templates, in the interface language's conventions. */
const money = () => sheetConventions().money;
const dateFmt = () => sheetConventions().date;
const thin = { s: "thin", c: "#bdc1c6" };
const BOX: Style = { bt: thin, bb: thin, bl: thin, br: thin };

function grid(rows: (Raw | null | { v: Raw; s?: Style })[][], base: Style = {}, at = { r: 0, c: 0 }): CellData[] {
  const out: CellData[] = [];
  rows.forEach((row, i) =>
    row.forEach((x, j) => {
      if (x === null) return;
      const cell = typeof x === "object" ? x : { v: x };
      const st = { ...base, ...(cell.s ?? {}) };
      out.push({ r: at.r + i, c: at.c + j, raw: cell.v === "" ? undefined : cell.v, style: Object.keys(st).length ? st : undefined });
    }),
  );
  return out;
}
const h = (v: string): { v: Raw; s: Style } => ({ v, s: HEAD });

/** Quoted text for a formula (doubled quotes). */
const formulaText = (s: string) => `"${s.replace(/"/g, '""')}"`;

export interface TemplateDef {
  id: string;
  /** Name in the interface language (translated when read). */
  readonly name: string;
  build: () => WorkbookData;
}

function budget(): WorkbookData {
  const income = tr("budget.income");
  const items: [string, string, number, number][] = [
    [income, tr("budget.salary"), 2100, 2100],
    [income, tr("budget.otherIncome"), 150, 90],
    [tr("budget.housing"), tr("budget.rent"), 750, 750],
    [tr("budget.housing"), tr("budget.utilities"), 120, 134.5],
    [tr("budget.food"), tr("budget.groceries"), 350, 382.2],
    [tr("budget.transport"), tr("budget.commute"), 90, 76],
    [tr("budget.leisure"), tr("budget.eatingOut"), 120, 158],
    [tr("budget.savings"), tr("budget.emergencyFund"), 300, 300],
  ];
  const cells: CellData[] = [
    { r: 0, c: 0, raw: tr("budget.title"), style: TITLE },
    ...grid([[h(tr("budget.category")), h(tr("budget.item")), h(tr("budget.planned")), h(tr("budget.actual")), h(tr("budget.difference"))]], {}, { r: 2, c: 0 }),
  ];
  items.forEach(([cat, con, p, real], i) => {
    const r = 3 + i;
    cells.push({ r, c: 0, raw: cat }, { r, c: 1, raw: con }, { r, c: 2, raw: p, style: { nf: money() } }, { r, c: 3, raw: real, style: { nf: money() } }, { r, c: 4, raw: `=D${r + 1}-C${r + 1}`, style: { nf: money() } });
  });
  const last = 3 + items.length;
  cells.push(
    { r: last + 1, c: 1, raw: income, style: { b: true } },
    { r: last + 1, c: 3, raw: `=SUMIF(A4:A${last},${formulaText(income)},D4:D${last})`, style: { nf: money(), b: true } },
    { r: last + 2, c: 1, raw: tr("budget.expenses"), style: { b: true } },
    { r: last + 2, c: 3, raw: `=SUMIF(A4:A${last},${formulaText("<>" + income)},D4:D${last})`, style: { nf: money(), b: true } },
    { r: last + 3, c: 1, raw: tr("budget.balance"), style: { b: true } },
    { r: last + 3, c: 3, raw: `=D${last + 2}-D${last + 3}`, style: { nf: money(), b: true, bt: { s: "medium", c: "#000000" } } },
  );
  const sheet: SheetData = {
    name: tr("budget.sheet"),
    cells,
    colWidths: { 0: 130, 1: 200, 2: 110, 3: 110, 4: 110 },
    frozenRows: 3,
    condFormats: [{ rect: { r1: 3, c1: 4, r2: last - 1, c2: 4 }, rule: { type: "cell", op: "lt", a: "0" }, style: { fc: "#c5221f" } }],
    charts: [{ type: "column", rect: { r1: 2, c1: 1, r2: last - 1, c2: 3 }, at: { r: 2, c: 6 }, headers: true, legend: true, w: 460, h: 280, title: tr("budget.chartTitle") }],
  };
  return { sheets: [sheet] };
}

function todo(): WorkbookData {
  const pending = tr("todo.pending");
  const inProgress = tr("todo.inProgress");
  const done = tr("todo.statusDone");
  const tasks: [string, string, string, number, boolean][] = [
    [tr("todo.sample1"), "Ana", inProgress, 46370, false],
    [tr("todo.sample2"), "Luis", pending, 46373, false],
    [tr("todo.sample3"), "Marta", done, 46360, true],
    [tr("todo.sample4"), "Ana", pending, 46380, false],
  ];
  const cells: CellData[] = [{ r: 0, c: 0, raw: tr("todo.title"), style: TITLE }, ...grid([[h(tr("todo.done")), h(tr("todo.task")), h(tr("todo.owner")), h(tr("todo.status")), h(tr("todo.due"))]], {}, { r: 2, c: 0 })];
  tasks.forEach(([task, who, st, d, checked], i) => {
    const r = 3 + i;
    cells.push({ r, c: 0, raw: checked }, { r, c: 1, raw: task }, { r, c: 2, raw: who }, { r, c: 3, raw: st }, { r, c: 4, raw: d, style: { nf: dateFmt() } });
  });
  for (let r = 3 + tasks.length; r < 23; r++) cells.push({ r, c: 0, raw: false });
  return {
    sheets: [
      {
        name: tr("todo.sheet"),
        cells,
        colWidths: { 0: 60, 1: 280, 2: 130, 3: 110, 4: 110 },
        frozenRows: 3,
        validations: [
          { rect: { r1: 3, c1: 0, r2: 22, c2: 0 }, rule: { type: "checkbox" } },
          { rect: { r1: 3, c1: 3, r2: 22, c2: 3 }, rule: { type: "list", values: [pending, inProgress, done], strict: true } },
        ],
        condFormats: [
          { rect: { r1: 3, c1: 0, r2: 22, c2: 4 }, rule: { type: "formula", f: "=$A4=TRUE" }, style: { st: true, fc: "#80868b" } },
          { rect: { r1: 3, c1: 3, r2: 22, c2: 3 }, rule: { type: "text", op: "eq", a: inProgress }, style: { bg: "#fce8b2" } },
        ],
      },
    ],
  };
}

function invoice(): WorkbookData {
  const cells: CellData[] = [
    { r: 0, c: 0, raw: tr("invoice.heading"), style: { b: true, fs: 20, fc: "#1a73e8" } },
    { r: 1, c: 0, raw: tr("invoice.company") },
    { r: 2, c: 0, raw: tr("invoice.taxId") },
    { r: 0, c: 3, raw: tr("invoice.number"), style: { b: true } },
    { r: 0, c: 4, raw: "2026-001" },
    { r: 1, c: 3, raw: tr("invoice.date"), style: { b: true } },
    { r: 1, c: 4, raw: "=TODAY()", style: { nf: dateFmt() } },
    { r: 2, c: 3, raw: tr("invoice.due"), style: { b: true } },
    { r: 2, c: 4, raw: "=E2+30", style: { nf: dateFmt() } },
    { r: 4, c: 0, raw: tr("invoice.client"), style: { b: true } },
    { r: 5, c: 0, raw: tr("invoice.clientName") },
    ...grid([[h(tr("invoice.item")), h(""), h(tr("invoice.quantity")), h(tr("invoice.price")), h(tr("invoice.amount"))]], {}, { r: 7, c: 0 }),
  ];
  const lines: [string, number, number][] = [
    [tr("invoice.consulting"), 10, 60],
    [tr("invoice.design"), 1, 450],
    [tr("invoice.maintenance"), 1, 90],
  ];
  for (let i = 0; i < 8; i++) {
    const r = 8 + i;
    const l = lines[i];
    if (l) cells.push({ r, c: 0, raw: l[0] }, { r, c: 2, raw: l[1] }, { r, c: 3, raw: l[2], style: { nf: money() } });
    cells.push({ r, c: 4, raw: `=IF(C${r + 1}="","",C${r + 1}*D${r + 1})`, style: { nf: money() } });
  }
  cells.push(
    { r: 17, c: 3, raw: tr("invoice.subtotal"), style: { b: true } },
    { r: 17, c: 4, raw: "=SUM(E9:E16)", style: { nf: money() } },
    { r: 18, c: 3, raw: tr("invoice.tax"), style: { b: true } },
    { r: 18, c: 4, raw: "=ROUND(E18*21%,2)", style: { nf: money() } },
    { r: 19, c: 3, raw: tr("invoice.total"), style: { b: true, fs: 12 } },
    { r: 19, c: 4, raw: "=E18+E19", style: { nf: money(), b: true, fs: 12, bt: { s: "medium", c: "#000000" } } },
    { r: 21, c: 0, raw: tr("invoice.payment"), style: { i: true, fc: "#5f6368" } },
  );
  const merges = Array.from({ length: 9 }, (_, i) => ({ r1: 7 + i, c1: 0, r2: 7 + i, c2: 1 }));
  for (const c of cells) if (c.r >= 8 && c.r <= 15) c.style = { ...(c.style ?? {}), ...BOX };
  return { sheets: [{ name: tr("invoice.sheet"), cells, merges, colWidths: { 0: 180, 1: 120, 2: 90, 3: 120, 4: 120 } }] };
}

function expenses(): WorkbookData {
  const [food, transport, leisure, health, housing, other] = (["food", "transport", "leisure", "health", "housing", "other"] as const).map((k) => tr(`expenses.${k}`));
  const [card, cash, mobile, transfer] = (["card", "cash", "mobile", "transfer"] as const).map((k) => tr(`expenses.${k}`));
  const rows: [number, string, string, number, string][] = [
    [46357, tr("expenses.groceries"), food, 64.3, card],
    [46358, tr("expenses.fuel"), transport, 55, card],
    [46360, tr("expenses.cinema"), leisure, 18, cash],
    [46362, tr("expenses.pharmacy"), health, 12.4, card],
    [46365, tr("expenses.dinner"), leisure, 42, mobile],
    [46366, tr("expenses.groceries"), food, 81.75, card],
  ];
  const cells: CellData[] = [{ r: 0, c: 0, raw: tr("expenses.title"), style: TITLE }, ...grid([[h(tr("expenses.date")), h(tr("expenses.item")), h(tr("expenses.category")), h(tr("expenses.amount")), h(tr("expenses.payment"))]], {}, { r: 2, c: 0 })];
  rows.forEach(([d, con, cat, imp, pay], i) => {
    const r = 3 + i;
    cells.push({ r, c: 0, raw: d, style: { nf: dateFmt() } }, { r, c: 1, raw: con }, { r, c: 2, raw: cat }, { r, c: 3, raw: imp, style: { nf: money() } }, { r, c: 4, raw: pay });
  });
  const cats = [food, transport, leisure, health, housing, other];
  cells.push(...grid([[h(tr("expenses.category")), h(tr("expenses.total"))]], {}, { r: 2, c: 6 }));
  cats.forEach((c, i) => {
    cells.push({ r: 3 + i, c: 6, raw: c }, { r: 3 + i, c: 7, raw: `=SUMIF($C$4:$C$500,G${4 + i},$D$4:$D$500)`, style: { nf: money() } });
  });
  cells.push({ r: 10, c: 6, raw: tr("expenses.total"), style: { b: true } }, { r: 10, c: 7, raw: "=SUM(H4:H9)", style: { b: true, nf: money() } });
  return {
    sheets: [
      {
        name: tr("expenses.sheet"),
        cells,
        frozenRows: 3,
        colWidths: { 0: 100, 1: 200, 2: 130, 3: 100, 4: 100, 6: 130, 7: 110 },
        validations: [
          { rect: { r1: 3, c1: 2, r2: 499, c2: 2 }, rule: { type: "list", values: cats, strict: false } },
          { rect: { r1: 3, c1: 4, r2: 499, c2: 4 }, rule: { type: "list", values: [card, cash, mobile, transfer] } },
        ],
        charts: [{ type: "pie", rect: { r1: 2, c1: 6, r2: 8, c2: 7 }, at: { r: 12, c: 6 }, headers: true, legend: true, w: 380, h: 280, title: tr("expenses.chartTitle") }],
      },
    ],
  };
}

function schedule(): WorkbookData {
  const days = (["monday", "tuesday", "wednesday", "thursday", "friday"] as const).map((d) => tr(`schedule.${d}`));
  const cells: CellData[] = [{ r: 0, c: 0, raw: tr("schedule.title"), style: TITLE }, ...grid([[h(tr("schedule.time")), ...days.map(h)]], { ha: "center" }, { r: 2, c: 0 })];
  for (let i = 0; i < 12; i++) {
    const r = 3 + i;
    cells.push({ r, c: 0, raw: (8 + i) / 24, style: { nf: "hh:mm", b: true, ha: "center", bg: "#f1f3f4" } });
    for (let c = 1; c <= 5; c++) cells.push({ r, c, style: { ...BOX, ha: "center", wrap: "wrap" } });
  }
  const set = (r: number, c: number, v: string, bg: string) => {
    const cell = cells.find((x) => x.r === r && x.c === c);
    if (cell) {
      cell.raw = v;
      cell.style = { ...(cell.style ?? {}), bg };
    }
  };
  set(4, 1, tr("schedule.teamMeeting"), "#c6dafc");
  set(6, 3, tr("schedule.training"), "#b7e1cd");
  set(9, 5, tr("schedule.weeklyReview"), "#fce8b2");
  return { sheets: [{ name: tr("schedule.sheet"), cells, frozenRows: 3, frozenCols: 1, colWidths: { 0: 70, 1: 150, 2: 150, 3: 150, 4: 150, 5: 150 }, rowHeights: Object.fromEntries(Array.from({ length: 12 }, (_, i) => [3 + i, 32])) }] };
}

export const TEMPLATES: TemplateDef[] = [
  { id: "blank", get name() { return tr("template.blank"); }, build: () => ({ sheets: [{ name: tr("sheet.defaultName", { n: 1 }), cells: [] }] }) },
  { id: "budget", get name() { return tr("template.budget"); }, build: budget },
  { id: "todo", get name() { return tr("template.todo"); }, build: todo },
  { id: "invoice", get name() { return tr("template.invoice"); }, build: invoice },
  { id: "expenses", get name() { return tr("template.expenses"); }, build: expenses },
  { id: "schedule", get name() { return tr("template.schedule"); }, build: schedule },
];
