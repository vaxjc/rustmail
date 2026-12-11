// "Flat" workbook (for import, export and templates) ↔ Y.Doc.

import * as Y from "yjs";
import type { ChartSpec, CondFormat, Raw, Rect, Style, ValidationRule } from "../model/types";
import { DEFAULT_COLS, DEFAULT_ROWS } from "../model/types";
import { ck, createSheetMap, newId, WorkbookModel } from "../model/workbook";
import { t } from "../i18n";
import { sheetConventions } from "../model/locale";

/** Formula language and decimal separator for a workbook that doesn't say: the interface language's. */
export function defaultWorkbookLocale(): { lang: "es" | "en"; decimal: "." | "," } {
  const { lang, decimal } = sheetConventions();
  return { lang, decimal };
}

export interface CellData {
  r: number;
  c: number;
  raw?: Raw;
  style?: Style;
}

export interface SheetData {
  name: string;
  cells: CellData[];
  colWidths?: Record<number, number>;
  rowHeights?: Record<number, number>;
  hiddenCols?: number[];
  hiddenRows?: number[];
  merges?: Rect[];
  frozenRows?: number;
  frozenCols?: number;
  color?: string;
  hidden?: boolean;
  validations?: { rect: Rect; rule: ValidationRule }[];
  condFormats?: (Omit<CondFormat, "range" | "order"> & { rect: Rect })[];
  charts?: (Omit<ChartSpec, "range" | "anchor"> & { rect: Rect; at: { r: number; c: number } })[];
  /** Minimum rows/columns. */
  rows?: number;
  cols?: number;
}

export interface WorkbookData {
  sheets: SheetData[];
  names?: Record<string, string>;
  lang?: "es" | "en";
  decimal?: "." | ",";
}

/** Writes the workbook into an empty Y.Doc. */
export function writeWorkbook(doc: Y.Doc, data: WorkbookData) {
  doc.transact(() => {
    const order = doc.getArray<string>("sheetOrder");
    const sheets = doc.getMap<Y.Map<unknown>>("sheets");
    const settings = doc.getMap<unknown>("wbSettings");
    const loc = defaultWorkbookLocale();
    settings.set("lang", data.lang ?? loc.lang);
    settings.set("decimal", data.decimal ?? loc.decimal);
    const used = new Set<string>();
    data.sheets.forEach((sd, i) => {
      let name = (sd.name || t("sheet.defaultName", { n: i + 1 })).replace(/[[\]*?/\\:]/g, "").slice(0, 100) || t("sheet.defaultName", { n: i + 1 });
      while (used.has(name.toLowerCase())) name += " (2)";
      used.add(name.toLowerCase());
      let maxR = 0;
      let maxC = 0;
      for (const c of sd.cells) {
        if (c.r > maxR) maxR = c.r;
        if (c.c > maxC) maxC = c.c;
      }
      const nRows = Math.max(sd.rows ?? 0, DEFAULT_ROWS, maxR + 1 + (sd.cells.length ? 100 : 0));
      const nCols = Math.max(sd.cols ?? 0, DEFAULT_COLS, maxC + 1);
      const rowIds = Array.from({ length: nRows }, newId);
      const colIds = Array.from({ length: nCols }, newId);
      const id = newId();
      const m = createSheetMap(name, 0, 0, { rows: rowIds, cols: colIds });
      sheets.set(id, m);
      order.push([id]);
      if (sd.color) m.set("color", sd.color);
      if (sd.hidden) m.set("hidden", true);
      if (sd.frozenRows) m.set("frozenRows", sd.frozenRows);
      if (sd.frozenCols) m.set("frozenCols", sd.frozenCols);
      const cells = m.get("cells") as Y.Map<Raw>;
      const styles = m.get("styles") as Y.Map<Style>;
      for (const c of sd.cells) {
        const k = ck(rowIds[c.r], colIds[c.c]);
        if (c.raw !== undefined && c.raw !== null && c.raw !== "") cells.set(k, c.raw);
        if (c.style && Object.keys(c.style).length) styles.set(k, c.style);
      }
      const colMeta = m.get("colMeta") as Y.Map<unknown>;
      const rowMeta = m.get("rowMeta") as Y.Map<unknown>;
      const colAcc = new Map<number, Record<string, unknown>>();
      const rowAcc = new Map<number, Record<string, unknown>>();
      for (const [c, w] of Object.entries(sd.colWidths ?? {})) if (Number(c) < nCols) colAcc.set(Number(c), { ...(colAcc.get(Number(c)) ?? {}), w: Math.round(w) });
      for (const c of sd.hiddenCols ?? []) if (c < nCols) colAcc.set(c, { ...(colAcc.get(c) ?? {}), hidden: true });
      for (const [r, h] of Object.entries(sd.rowHeights ?? {})) if (Number(r) < nRows) rowAcc.set(Number(r), { ...(rowAcc.get(Number(r)) ?? {}), h: Math.round(h) });
      for (const r of sd.hiddenRows ?? []) if (r < nRows) rowAcc.set(r, { ...(rowAcc.get(r) ?? {}), hidden: true });
      for (const [c, x] of colAcc) colMeta.set(colIds[c], x);
      for (const [r, x] of rowAcc) rowMeta.set(rowIds[r], x);
      const idr = (rect: Rect) => ({ r1: rowIds[rect.r1], c1: colIds[rect.c1], r2: rowIds[Math.min(rect.r2, nRows - 1)], c2: colIds[Math.min(rect.c2, nCols - 1)] });
      const merges = m.get("merges") as Y.Map<unknown>;
      for (const r of sd.merges ?? []) merges.set(newId(), idr(r));
      const vals = m.get("validations") as Y.Map<unknown>;
      for (const x of sd.validations ?? []) vals.set(newId(), { range: idr(x.rect), rule: x.rule });
      const cfs = m.get("condFormats") as Y.Map<unknown>;
      (sd.condFormats ?? []).forEach((x, i) => {
        const { rect, ...rest } = x;
        cfs.set(newId(), { ...rest, range: idr(rect), order: i });
      });
      const charts = m.get("charts") as Y.Map<unknown>;
      for (const x of sd.charts ?? []) {
        const { rect, at, ...rest } = x;
        charts.set(newId(), { ...rest, range: { ...idr(rect), s: id }, anchor: { r: rowIds[at.r], c: colIds[at.c], dx: 0, dy: 0 } });
      }
    });
    const names = doc.getMap<string>("names");
    for (const [n, r] of Object.entries(data.names ?? {})) names.set(n, r);
  });
}

export function workbookUpdate(data: WorkbookData): Uint8Array {
  const doc = new Y.Doc();
  writeWorkbook(doc, data);
  const u = Y.encodeStateAsUpdate(doc);
  doc.destroy();
  return u;
}

/** Reads a workbook (with computed values) to export it. */
export interface ExportCell extends CellData {
  value: unknown;
  text: string;
}
export interface ExportSheet extends Omit<SheetData, "cells"> {
  id: string;
  cells: ExportCell[];
}

export function readWorkbook(doc: Y.Doc): { sheets: ExportSheet[]; names: Record<string, string>; model: WorkbookModel } {
  const model = new WorkbookModel(doc);
  model.canEdit = false;
  const sheets: ExportSheet[] = [];
  for (const info of model.sheetList()) {
    const v = model.view(info.id)!;
    const cells: ExportCell[] = [];
    const seen = new Set<string>();
    const push = (k: string) => {
      if (seen.has(k)) return;
      seen.add(k);
      const i = k.indexOf(":");
      const r = v.rowIdx.get(k.slice(0, i));
      const c = v.colIdx.get(k.slice(i + 1));
      if (r === undefined || c === undefined) return;
      const s = v.style(r, c);
      const d = v.display(r, c, s);
      cells.push({ r, c, raw: v.cells.get(k), style: Object.keys(s).length ? s : undefined, value: d.v, text: d.text });
    };
    for (const k of v.cells.keys()) push(k);
    for (const k of v.styles.keys()) push(k);
    cells.sort((a, b) => a.r - b.r || a.c - b.c);
    const colWidths: Record<number, number> = {};
    const hiddenCols: number[] = [];
    for (const [cid, m] of v.colMeta) {
      const c = v.colIdx.get(cid);
      if (c === undefined) continue;
      if (m.w) colWidths[c] = m.w;
      if (m.hidden) hiddenCols.push(c);
    }
    const rowHeights: Record<number, number> = {};
    const hiddenRows: number[] = [];
    for (const [rid, m] of v.rowMeta) {
      const r = v.rowIdx.get(rid);
      if (r === undefined) continue;
      if (m.h) rowHeights[r] = m.h;
      if (m.hidden) hiddenRows.push(r);
    }
    const validations: SheetData["validations"] = [];
    for (const x of v.validations.values()) {
      const rect = v.rectOf(x.range);
      if (rect) validations.push({ rect, rule: x.rule });
    }
    sheets.push({
      id: info.id,
      name: info.name,
      color: info.color,
      hidden: info.hidden,
      cells,
      colWidths,
      rowHeights,
      hiddenCols,
      hiddenRows,
      merges: v.merged().slice(),
      frozenRows: v.frozenRows,
      frozenCols: v.frozenCols,
      validations,
      rows: v.rowCount,
      cols: v.colCount,
    });
  }
  return { sheets, names: Object.fromEntries(model.names.entries()), model };
}
