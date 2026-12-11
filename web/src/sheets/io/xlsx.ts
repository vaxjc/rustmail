// Import and export .xlsx with exceljs (MIT): formulas, values, formats, merges, multiple sheets,
// column widths, row heights, frozen panes, dropdown lists and defined names.

import type * as Y from "yjs";
import type ExcelJSNS from "exceljs";
import { colName, dateToSerial, moveFormula, parseCell, parseRange, quoteSheet, rangeName } from "../engine";
import type { Border, Raw, Style } from "../model/types";
import { defaultWorkbookLocale, readWorkbook, type CellData, type SheetData, type WorkbookData } from "./build";
import { t } from "../i18n";

type ExcelJS = typeof ExcelJSNS;
async function excel(): Promise<ExcelJS> {
  const mod = (await import("exceljs")) as unknown as { default?: ExcelJS } & ExcelJS;
  return mod.default ?? mod;
}

/** Width in pixels ↔ Excel width (characters of the default font). */
const pxToChars = (px: number) => Math.max(1, Math.round(((px - 5) / 7) * 100) / 100);
const charsToPx = (ch: number) => Math.round(ch * 7 + 5);
const ptToPx = (pt: number) => Math.round((pt * 4) / 3);
const pxToPt = (px: number) => Math.round(px * 0.75 * 100) / 100;

const argb = (hex?: string) => (hex ? "FF" + hex.replace("#", "").toUpperCase().padStart(6, "0").slice(-6) : undefined);
const fromArgb = (c?: { argb?: string } | Partial<{ argb: string }>) => {
  const a = c?.argb;
  if (!a || a.length < 6) return undefined;
  return "#" + a.slice(-6).toLowerCase();
};

/** Functions that carry the "_xlfn." prefix in .xlsx. */
const XLFN = new Set(
  "XLOOKUP XMATCH FILTER SORT SORTBY UNIQUE SEQUENCE RANDARRAY TEXTJOIN CONCAT IFS SWITCH MAXIFS MINIFS TEXTBEFORE TEXTAFTER TOCOL TOROW IFNA DAYS ISOWEEKNUM STDEV.S STDEV.P VAR.S VAR.P MODE.SNGL RANK.EQ RANK.AVG PERCENTILE.INC PERCENTILE.EXC CEILING.MATH FLOOR.MATH NUMBERVALUE UNICHAR UNICODE XOR FORMULATEXT ISFORMULA SHEET SHEETS".split(" "),
);

function toXlsxFormula(canonical: string): string {
  // Without "=" and with prefixes for modern functions (outside strings).
  let out = "";
  const s = canonical.slice(1);
  let i = 0;
  while (i < s.length) {
    if (s[i] === '"') {
      const j = s.indexOf('"', i + 1);
      let end = j < 0 ? s.length : j + 1;
      while (s[end] === '"') {
        const k = s.indexOf('"', end + 1);
        end = k < 0 ? s.length : k + 1;
      }
      out += s.slice(i, end);
      i = end;
      continue;
    }
    const m = /^[A-Za-z_][A-Za-z0-9_.]*(?=\()/.exec(s.slice(i));
    if (m && (i === 0 || !/[A-Za-z0-9_.!]/.test(s[i - 1]))) {
      out += (XLFN.has(m[0].toUpperCase()) ? "_xlfn." : "") + m[0];
      i += m[0].length;
      continue;
    }
    out += s[i++];
  }
  return out;
}

const fromXlsxFormula = (f: string) => "=" + f.replace(/_xlfn\.|_xlws\./gi, "").replace(/^=/, "");

function borderOut(b?: Border): Partial<ExcelJSNS.Border> | undefined {
  if (!b) return undefined;
  const style = ({ thin: "thin", medium: "medium", thick: "thick", dashed: "dashed", dotted: "dotted", double: "double" } as Record<string, ExcelJSNS.BorderStyle>)[b.s] ?? "thin";
  return { style, color: { argb: argb(b.c) } };
}
function borderIn(b?: Partial<ExcelJSNS.Border>): Border | undefined {
  if (!b?.style) return undefined;
  const s = b.style === "thick" ? "thick" : b.style.startsWith("medium") ? "medium" : b.style === "double" ? "double" : b.style === "dotted" || b.style === "hair" ? "dotted" : b.style.includes("ash") ? "dashed" : "thin";
  return { s, c: fromArgb(b.color) ?? "#000000" };
}

// ---------- Export ----------

export async function exportXlsx(doc: Y.Doc): Promise<Blob> {
  const ExcelJS = await excel();
  const { sheets, names, model } = readWorkbook(doc);
  const wb = new ExcelJS.Workbook();
  wb.creator = "RustMail";
  wb.created = new Date();
  for (const sh of sheets) {
    const ws = wb.addWorksheet(sh.name.slice(0, 31), {
      state: sh.hidden ? "hidden" : "visible",
      properties: { tabColor: sh.color ? { argb: argb(sh.color)! } : undefined } as ExcelJSNS.WorksheetProperties,
      views: sh.frozenRows || sh.frozenCols ? [{ state: "frozen", xSplit: sh.frozenCols ?? 0, ySplit: sh.frozenRows ?? 0 }] : [],
    });
    for (const [c, w] of Object.entries(sh.colWidths ?? {})) ws.getColumn(Number(c) + 1).width = pxToChars(w);
    for (const c of sh.hiddenCols ?? []) ws.getColumn(c + 1).hidden = true;
    for (const [r, h] of Object.entries(sh.rowHeights ?? {})) ws.getRow(Number(r) + 1).height = pxToPt(h);
    for (const r of sh.hiddenRows ?? []) ws.getRow(r + 1).hidden = true;
    for (const c of sh.cells) {
      const cell = ws.getCell(c.r + 1, c.c + 1);
      const raw = c.raw;
      if (typeof raw === "string" && raw.startsWith("=")) {
        const v = c.value;
        const result = typeof v === "number" || typeof v === "string" || typeof v === "boolean" ? v : undefined;
        cell.value = { formula: toXlsxFormula(raw), result } as ExcelJSNS.CellFormulaValue;
      } else if (typeof raw === "string") cell.value = raw.startsWith("'") ? raw.slice(1) : raw;
      else if (raw !== undefined) cell.value = raw;
      const s = c.style;
      if (!s) continue;
      if (s.b || s.i || s.u || s.st || s.fc || s.ff || s.fs) cell.font = { bold: s.b, italic: s.i, underline: s.u, strike: s.st, color: s.fc ? { argb: argb(s.fc) } : undefined, name: s.ff, size: s.fs };
      if (s.bg) cell.fill = { type: "pattern", pattern: "solid", fgColor: { argb: argb(s.bg) } };
      if (s.ha || s.va || s.wrap || s.rot)
        cell.alignment = { horizontal: s.ha, vertical: s.va === "middle" ? "middle" : s.va, wrapText: s.wrap === "wrap" ? true : undefined, textRotation: s.rot };
      if (s.nf) cell.numFmt = s.nf;
      if (s.bt || s.bb || s.bl || s.br) cell.border = { top: borderOut(s.bt), bottom: borderOut(s.bb), left: borderOut(s.bl), right: borderOut(s.br) };
    }
    for (const m of sh.merges ?? []) {
      try {
        ws.mergeCells(m.r1 + 1, m.c1 + 1, m.r2 + 1, m.c2 + 1);
      } catch {
        /* overlapping merge: skipped */
      }
    }
    for (const val of sh.validations ?? []) {
      const rule = val.rule;
      let dv: ExcelJSNS.DataValidation | null = null;
      if (rule.type === "list") {
        let formula: string | null = null;
        if (rule.values) formula = `"${rule.values.join(",").replace(/"/g, "")}"`;
        else if (rule.source) {
          const sv = model.view(rule.source.s ?? sh.id);
          const rect = sv?.rectOf(rule.source);
          if (sv && rect) formula = `${quoteSheet(sv.name)}!${rangeName(rect).replace(/([A-Z]+)(\d+)/g, "$$$1$$$2")}`;
        }
        if (formula) dv = { type: "list", allowBlank: true, formulae: [formula], showErrorMessage: !!rule.strict };
      } else if (rule.type === "number") {
        const op = ({ between: "between", gt: "greaterThan", lt: "lessThan", gte: "greaterThanOrEqual", lte: "lessThanOrEqual", eq: "equal" } as const)[rule.op];
        dv = { type: "decimal", operator: op, allowBlank: true, formulae: rule.op === "between" ? [rule.a, rule.b ?? rule.a] : [rule.a], showErrorMessage: !!rule.strict };
      } else if (rule.type === "textLength") dv = { type: "textLength", operator: "lessThanOrEqual", allowBlank: true, formulae: [rule.max], showErrorMessage: !!rule.strict };
      if (!dv) continue;
      const rect = val.rect;
      const r2 = Math.min(rect.r2, rect.r1 + 2000);
      for (let r = rect.r1; r <= r2; r++) for (let c = rect.c1; c <= Math.min(rect.c2, rect.c1 + 50); c++) ws.getCell(r + 1, c + 1).dataValidation = dv;
    }
  }
  for (const [n, ref] of Object.entries(names)) {
    try {
      wb.definedNames.add(ref, n);
    } catch {
      /* name Excel doesn't accept */
    }
  }
  model.destroy();
  const buf = await wb.xlsx.writeBuffer();
  return new Blob([buf], { type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" });
}

// ---------- Import ----------

function cellRaw(v: ExcelJSNS.CellValue, at: { r: number; c: number }, masters: Map<string, { f: string; r: number; c: number }>): { raw?: Raw; dateLike?: boolean } {
  if (v === null || v === undefined) return {};
  if (typeof v === "number" || typeof v === "boolean") return { raw: v };
  if (typeof v === "string") return { raw: v.startsWith("=") ? "'" + v : v };
  if (v instanceof Date) {
    const ms = v.getTime();
    const day = Math.floor(ms / 86400000);
    const d = new Date(day * 86400000);
    const serial = dateToSerial(d.getUTCFullYear(), d.getUTCMonth() + 1, d.getUTCDate()) + (ms - day * 86400000) / 86400000;
    return { raw: serial, dateLike: true };
  }
  const o = v as unknown as Record<string, unknown>;
  if (typeof o.formula === "string") {
    const f = fromXlsxFormula(o.formula);
    masters.set(`${at.r}:${at.c}`, { f, r: at.r, c: at.c });
    return { raw: f };
  }
  if (typeof o.sharedFormula === "string") {
    const m = parseCell(o.sharedFormula);
    const master = m ? masters.get(`${m.row}:${m.col}`) : undefined;
    if (master) return { raw: moveFormula(master.f, at.r - master.r, at.c - master.c) };
    const res = o.result;
    return typeof res === "number" || typeof res === "string" || typeof res === "boolean" ? { raw: res } : {};
  }
  if (Array.isArray(o.richText)) return { raw: (o.richText as { text: string }[]).map((t) => t.text).join("") };
  if (typeof o.text === "string") return { raw: o.text };
  if (typeof o.error === "string") return { raw: o.error };
  return {};
}

export async function importXlsx(buffer: ArrayBuffer): Promise<WorkbookData> {
  const ExcelJS = await excel();
  const wb = new ExcelJS.Workbook();
  await wb.xlsx.load(buffer);
  const out: WorkbookData = { sheets: [], names: {}, ...defaultWorkbookLocale() };
  wb.eachSheet((ws) => {
    const sd: SheetData = { name: ws.name, cells: [], colWidths: {}, rowHeights: {}, hiddenCols: [], hiddenRows: [], merges: [], validations: [] };
    if (ws.state && ws.state !== "visible") sd.hidden = true;
    const tab = fromArgb((ws.properties as { tabColor?: { argb?: string } }).tabColor);
    if (tab) sd.color = tab;
    const view = ws.views?.[0] as { state?: string; xSplit?: number; ySplit?: number } | undefined;
    if (view?.state === "frozen") {
      sd.frozenRows = view.ySplit || 0;
      sd.frozenCols = view.xSplit || 0;
    }
    const nCols = ws.columnCount;
    for (let c = 1; c <= nCols; c++) {
      const col = ws.getColumn(c);
      if (col.width) sd.colWidths![c - 1] = charsToPx(col.width);
      if (col.hidden) sd.hiddenCols!.push(c - 1);
    }
    const masters = new Map<string, { f: string; r: number; c: number }>();
    ws.eachRow({ includeEmpty: false }, (row, rn) => {
      const r = rn - 1;
      if (row.height) sd.rowHeights![r] = ptToPx(row.height);
      if (row.hidden) sd.hiddenRows!.push(r);
      row.eachCell({ includeEmpty: false }, (cell, cn) => {
        const c = cn - 1;
        if (cell.isMerged && cell.master !== cell) return;
        const { raw, dateLike } = cellRaw(cell.value, { r, c }, masters);
        const st: Style = {};
        const f = cell.font;
        if (f) {
          if (f.bold) st.b = true;
          if (f.italic) st.i = true;
          if (f.underline) st.u = true;
          if (f.strike) st.st = true;
          const fc = fromArgb(f.color);
          if (fc && fc !== "#000000") st.fc = fc;
          if (f.name && f.name !== "Calibri" && f.name !== "Arial") st.ff = f.name;
          if (f.size && f.size !== 11 && f.size !== 10) st.fs = f.size;
        }
        const fill = cell.fill as ExcelJSNS.FillPattern | undefined;
        if (fill?.type === "pattern" && fill.pattern === "solid") {
          const bg = fromArgb(fill.fgColor);
          if (bg) st.bg = bg;
        }
        const al = cell.alignment;
        if (al) {
          if (al.horizontal === "left" || al.horizontal === "center" || al.horizontal === "right") st.ha = al.horizontal;
          if (al.vertical === "top" || al.vertical === "middle") st.va = al.vertical;
          if (al.wrapText) st.wrap = "wrap";
        }
        if (cell.numFmt && cell.numFmt !== "General") st.nf = cell.numFmt;
        else if (dateLike) st.nf = "dd/mm/yyyy";
        const b = cell.border;
        if (b) {
          const bt = borderIn(b.top);
          const bb = borderIn(b.bottom);
          const bl = borderIn(b.left);
          const br = borderIn(b.right);
          if (bt) st.bt = bt;
          if (bb) st.bb = bb;
          if (bl) st.bl = bl;
          if (br) st.br = br;
        }
        const cd: CellData = { r, c };
        if (raw !== undefined) cd.raw = raw;
        if (Object.keys(st).length) cd.style = st;
        if (cd.raw !== undefined || cd.style) sd.cells.push(cd);
      });
    });
    const merges = (ws.model as unknown as { merges?: string[] }).merges ?? [];
    for (const m of merges) {
      const pr = parseRange(m);
      if (pr) sd.merges!.push({ r1: pr.r1, c1: pr.c1, r2: pr.r2, c2: pr.c2 });
    }
    // Dropdown lists (grouped by rule).
    const dvModel = (ws as unknown as { dataValidations?: { model?: Record<string, ExcelJSNS.DataValidation> } }).dataValidations?.model ?? {};
    for (const [addr, dv] of Object.entries(dvModel)) {
      if (dv.type !== "list" || !dv.formulae?.length) continue;
      const pr = parseRange(addr.split(" ")[0]);
      if (!pr) continue;
      const f = String(dv.formulae[0]);
      const rect = { r1: pr.r1, c1: pr.c1, r2: pr.r2, c2: pr.c2 };
      if (f.startsWith('"')) sd.validations!.push({ rect, rule: { type: "list", values: f.replace(/^"|"$/g, "").split(",").map((x) => x.trim()).filter(Boolean), strict: !!dv.showErrorMessage } });
    }
    out.sheets.push(sd);
  });
  // Defined names.
  const dn = (wb.definedNames as unknown as { model?: { name: string; ranges: string[] }[] }).model ?? [];
  for (const n of dn) if (n.ranges?.[0] && !n.name.startsWith("_xlnm")) out.names![n.name] = n.ranges[0];
  if (!out.sheets.length) out.sheets.push({ name: t("sheet.defaultName", { n: 1 }), cells: [] });
  return out;
}

export const _test = { toXlsxFormula, fromXlsxFormula, colName };
