// Señalar referencias con el ratón o las flechas mientras se escribe una fórmula.

import { quoteSheet, rangeName, refsForHighlight, type FormulaLocale } from "../engine";
import type { Rect } from "../model/types";
import type { WorkbookModel } from "../model/workbook";

export const REF_COLORS = ["#1a73e8", "#d93025", "#188038", "#9334e6", "#e37400", "#12b5cb", "#c5221f", "#b06000"];

/** ¿Se puede insertar una referencia en esta posición de la fórmula? */
export function canPointAt(text: string, caret: number, loc: FormulaLocale): boolean {
  if (!text.startsWith("=")) return false;
  const before = text.slice(0, caret).replace(/\s+$/, "");
  if (before === "=") return true;
  const last = before[before.length - 1];
  const ops = "(+-*/^&=<>:%" + loc.argSep + (loc.names === "es" ? "\\" : "");
  if (!ops.includes(last)) return false;
  // Dentro de comillas no.
  return (before.match(/"/g) ?? []).length % 2 === 0;
}

export interface PointState {
  start: number;
  end: number;
  anchor: { r: number; c: number };
  cur: { r: number; c: number };
}

export function refText(model: WorkbookModel, rect: Rect, sheetId: string, homeSheet: string): string {
  const name = rangeName(rect);
  if (sheetId === homeSheet) return name;
  return `${quoteSheet(model.view(sheetId)?.name ?? "")}!${name}`;
}

/** Referencias de la fórmula con su color, para resaltarlas en la hoja visible. */
export function highlightRefs(model: WorkbookModel, text: string, homeSheet: string, visibleSheet: string): { rect: Rect; color: string; start: number; end: number }[] {
  const loc = model.formulaLocale;
  const out: { rect: Rect; color: string; start: number; end: number }[] = [];
  let i = 0;
  for (const h of refsForHighlight(text, loc)) {
    const color = REF_COLORS[i++ % REF_COLORS.length];
    const sheetId = h.ref.sheet ? model.sheetByName(h.ref.sheet)?.id : homeSheet;
    if (sheetId !== visibleSheet) continue;
    const v = model.view(visibleSheet)!;
    const a = h.ref.a;
    const b = h.ref.b;
    let rect: Rect;
    if (h.ref.kind === "cols") rect = { r1: 0, r2: v.rowCount - 1, c1: Math.min(a.col, b.col), c2: Math.max(a.col, b.col) };
    else if (h.ref.kind === "rows") rect = { c1: 0, c2: v.colCount - 1, r1: Math.min(a.row, b.row), r2: Math.max(a.row, b.row) };
    else rect = { r1: Math.min(a.row, b.row), c1: Math.min(a.col, b.col), r2: Math.max(a.row, b.row), c2: Math.max(a.col, b.col) };
    out.push({ rect, color, start: h.start, end: h.end });
  }
  return out;
}
