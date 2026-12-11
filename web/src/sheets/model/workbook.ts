// Spreadsheet workbook over Yjs: reading by indices, operations (each one is a transaction and an
// undo step) and syncing with the formula engine.

import * as Y from "yjs";
import {
  Engine,
  formatValue,
  isError,
  makeLocale,
  moveFormula,
  renameSheetInFormula,
  dropSheetInFormula,
  shiftFormula,
  toDisplay,
  type FormatLocale,
  type FormulaLocale,
  type Scalar,
  type StructOp,
} from "../engine";
import { compare } from "../engine/functions/helpers";
import { parseInput } from "./input";
import { t as tr } from "./model.i18n";
import { sheetConventions } from "./locale";
import {
  DEFAULT_COL_W,
  DEFAULT_COLS,
  DEFAULT_ROW_H,
  DEFAULT_ROWS,
  type ChartSpec,
  type ColMeta,
  type CondFormat,
  type FilterCriterion,
  type FilterSpec,
  type IdRange,
  type Raw,
  type Rect,
  type RowMeta,
  type SheetInfo,
  type Style,
  type Validation,
} from "./types";

/** Origin of local transactions (the ones that can be undone). */
export const LOCAL = { sheets: "local" };
/** Origin of the results cache (not undone). */
export const CALC = { sheets: "calc" };

const idTag = Math.random().toString(36).slice(2, 6);
let idCounter = 0;
export const newId = () => `_${idTag}${(idCounter++).toString(36)}`;
export const ck = (rid: string, cid: string) => `${rid}:${cid}`;

type AnyMap = Y.Map<unknown>;

/** Creates a sheet's empty structure inside a transaction. */
export function createSheetMap(name: string, rows = DEFAULT_ROWS, cols = DEFAULT_COLS, ids?: { rows: string[]; cols: string[] }): AnyMap {
  const m = new Y.Map<unknown>();
  m.set("name", name);
  const ra = new Y.Array<string>();
  ra.push(ids?.rows ?? Array.from({ length: rows }, newId));
  const ca = new Y.Array<string>();
  ca.push(ids?.cols ?? Array.from({ length: cols }, newId));
  m.set("rows", ra);
  m.set("cols", ca);
  for (const k of ["cells", "styles", "rowMeta", "colMeta", "merges", "validations", "condFormats", "charts"]) m.set(k, new Y.Map());
  return m;
}

/** New workbook with one sheet (fixed ids: two people opening it empty at the same time create the same thing). */
export function initBlankWorkbook(doc: Y.Doc, origin: unknown = LOCAL) {
  doc.transact(() => {
    const order = doc.getArray<string>("sheetOrder");
    const sheets = doc.getMap<AnyMap>("sheets");
    if (order.length || sheets.size) return;
    const rows = Array.from({ length: DEFAULT_ROWS }, (_, i) => `r${i}`);
    const cols = Array.from({ length: DEFAULT_COLS }, (_, i) => `c${i}`);
    sheets.set("s1", createSheetMap(tr("sheet.defaultName", { n: 1 }), 0, 0, { rows, cols }));
    order.push(["s1"]);
    const settings = doc.getMap<unknown>("wbSettings");
    // New workbooks follow the interface language (function names and decimal separator, see
    // ./locale.ts). Users can change it in the locale settings.
    const conv = sheetConventions();
    if (!settings.has("lang")) settings.set("lang", conv.lang);
    if (!settings.has("decimal")) settings.set("decimal", conv.decimal);
  }, origin);
}

export class SheetView {
  rowIds: string[] = [];
  rowIdx = new Map<string, number>();
  colIds: string[] = [];
  colIdx = new Map<string, number>();
  private geom: { rowTop: Float64Array; colLeft: Float64Array; filterHidden: Set<number> } | null = null;
  private geomEngineVersion = -1;
  mergeRects: Rect[] = [];
  private mergesDirty = true;

  constructor(
    readonly model: WorkbookModel,
    readonly id: string,
    readonly map: AnyMap,
  ) {
    this.reindex();
  }

  get name() {
    return (this.map.get("name") as string) ?? "";
  }
  get color() {
    return this.map.get("color") as string | undefined;
  }
  get hidden() {
    return !!this.map.get("hidden");
  }
  get rows() {
    return this.map.get("rows") as Y.Array<string>;
  }
  get cols() {
    return this.map.get("cols") as Y.Array<string>;
  }
  get cells() {
    return this.map.get("cells") as Y.Map<Raw>;
  }
  get styles() {
    return this.map.get("styles") as Y.Map<Style>;
  }
  get rowMeta() {
    return this.map.get("rowMeta") as Y.Map<RowMeta>;
  }
  get colMeta() {
    return this.map.get("colMeta") as Y.Map<ColMeta>;
  }
  get merges() {
    return this.map.get("merges") as Y.Map<IdRange>;
  }
  get validations() {
    return this.map.get("validations") as Y.Map<Validation>;
  }
  get condFormats() {
    return this.map.get("condFormats") as Y.Map<CondFormat>;
  }
  get charts() {
    return this.map.get("charts") as Y.Map<ChartSpec>;
  }
  get frozenRows() {
    return (this.map.get("frozenRows") as number) ?? 0;
  }
  get frozenCols() {
    return (this.map.get("frozenCols") as number) ?? 0;
  }
  get filter() {
    return this.map.get("filter") as FilterSpec | undefined;
  }
  get rowCount() {
    return this.rowIds.length;
  }
  get colCount() {
    return this.colIds.length;
  }

  reindex() {
    this.rowIds = this.rows.toArray();
    this.colIds = this.cols.toArray();
    this.rowIdx = new Map(this.rowIds.map((id, i) => [id, i]));
    this.colIdx = new Map(this.colIds.map((id, i) => [id, i]));
    this.invalidate();
  }

  invalidate() {
    this.geom = null;
    this.mergesDirty = true;
  }

  key(r: number, c: number): string | null {
    const rid = this.rowIds[r];
    const cid = this.colIds[c];
    return rid && cid ? ck(rid, cid) : null;
  }

  /** Indices of a range by ids (null if some row or column no longer exists). */
  rectOf(r: IdRange): Rect | null {
    const r1 = this.rowIdx.get(r.r1);
    const r2 = this.rowIdx.get(r.r2);
    const c1 = this.colIdx.get(r.c1);
    const c2 = this.colIdx.get(r.c2);
    if (r1 === undefined || r2 === undefined || c1 === undefined || c2 === undefined) return null;
    return { r1: Math.min(r1, r2), c1: Math.min(c1, c2), r2: Math.max(r1, r2), c2: Math.max(c1, c2) };
  }

  idRange(rect: Rect): IdRange {
    return { r1: this.rowIds[rect.r1], c1: this.colIds[rect.c1], r2: this.rowIds[rect.r2], c2: this.colIds[rect.c2] };
  }

  raw(r: number, c: number): Raw | undefined {
    const k = this.key(r, c);
    return k ? this.cells.get(k) : undefined;
  }

  ownStyle(r: number, c: number): Style | undefined {
    const k = this.key(r, c);
    return k ? this.styles.get(k) : undefined;
  }

  style(r: number, c: number): Style {
    const rid = this.rowIds[r];
    const cid = this.colIds[c];
    if (!rid || !cid) return {};
    const cs = this.styles.get(ck(rid, cid));
    const rs = this.rowMeta.get(rid)?.style;
    const cls = this.colMeta.get(cid)?.style;
    if (!rs && !cls) return cs ?? {};
    return { ...cls, ...rs, ...cs };
  }

  value(r: number, c: number): Scalar {
    return this.model.engine.getValue(this.id, r, c);
  }

  display(r: number, c: number, style?: Style) {
    const v = this.value(r, c);
    const st = style ?? this.style(r, c);
    return { v, ...formatValue(v, st.nf, this.model.fmtLocale) };
  }

  // ---------- Geometry ----------

  private ensureGeom() {
    const ev = this.model.engine.version;
    if (this.geom && (!this.filter || this.geomEngineVersion === ev)) return this.geom;
    const filterHidden = this.computeFilterHidden();
    const n = this.rowIds.length;
    const rowTop = new Float64Array(n + 1);
    let y = 0;
    for (let i = 0; i < n; i++) {
      rowTop[i] = y;
      const m = this.rowMeta.get(this.rowIds[i]);
      if (!(m?.hidden || filterHidden.has(i))) y += m?.h ?? DEFAULT_ROW_H;
    }
    rowTop[n] = y;
    const nc = this.colIds.length;
    const colLeft = new Float64Array(nc + 1);
    let x = 0;
    for (let i = 0; i < nc; i++) {
      colLeft[i] = x;
      const m = this.colMeta.get(this.colIds[i]);
      if (!m?.hidden) x += m?.w ?? DEFAULT_COL_W;
    }
    colLeft[nc] = x;
    this.geom = { rowTop, colLeft, filterHidden };
    this.geomEngineVersion = ev;
    return this.geom;
  }

  rowTop(r: number) {
    const g = this.ensureGeom();
    return g.rowTop[Math.max(0, Math.min(r, this.rowIds.length))];
  }
  colLeft(c: number) {
    const g = this.ensureGeom();
    return g.colLeft[Math.max(0, Math.min(c, this.colIds.length))];
  }
  rowHeight(r: number) {
    return this.rowTop(r + 1) - this.rowTop(r);
  }
  colWidth(c: number) {
    return this.colLeft(c + 1) - this.colLeft(c);
  }
  totalHeight() {
    return this.rowTop(this.rowIds.length);
  }
  totalWidth() {
    return this.colLeft(this.colIds.length);
  }
  isRowHidden(r: number) {
    return this.rowHeight(r) === 0;
  }
  isColHidden(c: number) {
    return this.colWidth(c) === 0;
  }
  isFilterHidden(r: number) {
    return this.ensureGeom().filterHidden.has(r);
  }
  /** Row at the y coordinate (binary search). */
  rowAt(y: number): number {
    const t = this.ensureGeom().rowTop;
    let lo = 0;
    let hi = this.rowIds.length - 1;
    if (hi < 0) return 0;
    if (y >= t[hi + 1]) return hi;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (t[mid] <= y) lo = mid;
      else hi = mid - 1;
    }
    // Skip hidden rows (height 0).
    while (lo < this.rowIds.length - 1 && t[lo + 1] === t[lo]) lo++;
    return lo;
  }
  colAt(x: number): number {
    const t = this.ensureGeom().colLeft;
    let lo = 0;
    let hi = this.colIds.length - 1;
    if (hi < 0) return 0;
    if (x >= t[hi + 1]) return hi;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (t[mid] <= x) lo = mid;
      else hi = mid - 1;
    }
    while (lo < this.colIds.length - 1 && t[lo + 1] === t[lo]) lo++;
    return lo;
  }

  private computeFilterHidden(): Set<number> {
    const out = new Set<number>();
    const f = this.filter;
    if (!f) return out;
    const rect = this.rectOf(f.range);
    if (!rect) return out;
    const crits = Object.entries(f.crit)
      .map(([cid, c]) => ({ c: this.colIdx.get(cid), crit: c, hidden: new Set(c.hidden ?? []) }))
      .filter((x) => x.c !== undefined) as { c: number; crit: FilterCriterion; hidden: Set<string> }[];
    if (!crits.length) return out;
    for (let r = rect.r1 + 1; r <= rect.r2; r++) {
      for (const { c, crit, hidden } of crits) {
        const d = this.display(r, c);
        if (hidden.size && hidden.has(d.text)) {
          out.add(r);
          break;
        }
        if (crit.cond && !condOk(crit.cond, d.v, d.text)) {
          out.add(r);
          break;
        }
      }
    }
    return out;
  }

  // ---------- Merges ----------

  merged(): Rect[] {
    if (this.mergesDirty) {
      this.mergeRects = [];
      for (const r of this.merges.values()) {
        const rect = this.rectOf(r);
        if (rect && (rect.r2 > rect.r1 || rect.c2 > rect.c1)) this.mergeRects.push(rect);
      }
      this.mergesDirty = false;
    }
    return this.mergeRects;
  }

  mergeAt(r: number, c: number): Rect | null {
    for (const m of this.merged()) if (r >= m.r1 && r <= m.r2 && c >= m.c1 && c <= m.c2) return m;
    return null;
  }

  /** Last row and column with content. */
  usedBounds(): { rows: number; cols: number } {
    return this.model.engine.usedRange(this.id);
  }
}

function condOk(cond: NonNullable<FilterCriterion["cond"]>, v: Scalar, text: string): boolean {
  const n = typeof v === "number" ? v : NaN;
  const target = cond.v ?? "";
  const tn = Number(target.replace(",", "."));
  switch (cond.op) {
    case "gt":
      return n > tn;
    case "lt":
      return n < tn;
    case "eq":
      return Number.isNaN(tn) ? text.toLowerCase() === target.toLowerCase() : n === tn;
    case "neq":
      return Number.isNaN(tn) ? text.toLowerCase() !== target.toLowerCase() : n !== tn;
    case "contains":
      return text.toLowerCase().includes(target.toLowerCase());
    case "notContains":
      return !text.toLowerCase().includes(target.toLowerCase());
    case "blank":
      return text === "";
    case "notBlank":
      return text !== "";
  }
  return true;
}

export interface CellEntry {
  r: number;
  c: number;
  raw?: Raw | null;
  style?: Style | null;
}

export class WorkbookModel {
  readonly engine: Engine;
  readonly order: Y.Array<string>;
  readonly sheets: Y.Map<AnyMap>;
  readonly names: Y.Map<string>;
  readonly settings: Y.Map<unknown>;
  readonly calc: Y.Map<unknown>;
  readonly undo: Y.UndoManager;
  private views = new Map<string, SheetView>();
  private listeners = new Set<() => void>();
  /** Goes up with every workbook change (structure, styles, values). */
  version = 0;
  canEdit = true;
  private calcTimer: ReturnType<typeof setTimeout> | null = null;
  private destroyed = false;

  constructor(readonly doc: Y.Doc) {
    this.order = doc.getArray<string>("sheetOrder");
    this.sheets = doc.getMap<AnyMap>("sheets");
    this.names = doc.getMap<string>("names");
    this.settings = doc.getMap<unknown>("wbSettings");
    this.calc = doc.getMap<unknown>("calc");
    this.engine = new Engine({ decimal: this.decimal, lang: this.lang });
    this.loadAll();
    this.undo = new Y.UndoManager([this.order, this.sheets, this.names, this.settings], { trackedOrigins: new Set([LOCAL]), captureTimeout: 0 });
    this.sheets.observeDeep(this.onSheets);
    this.order.observe(this.onOrder);
    this.names.observe(this.onNames);
    this.settings.observe(this.onSettings);
    this.engine.onChange(() => this.scheduleCalcCache());
  }

  destroy() {
    this.destroyed = true;
    this.sheets.unobserveDeep(this.onSheets);
    this.order.unobserve(this.onOrder);
    this.names.unobserve(this.onNames);
    this.settings.unobserve(this.onSettings);
    this.undo.destroy();
    if (this.calcTimer) globalThis.clearTimeout(this.calcTimer);
  }

  subscribe(fn: () => void) {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private emit() {
    this.version++;
    for (const l of this.listeners) l();
  }

  // ---------- Locale settings ----------

  get lang(): "es" | "en" {
    return (this.settings.get("lang") as "es" | "en") ?? "es";
  }
  get decimal(): "." | "," {
    return (this.settings.get("decimal") as "." | ",") ?? ",";
  }
  get formulaLocale(): FormulaLocale {
    return makeLocale(this.lang, this.decimal);
  }
  get fmtLocale(): FormatLocale {
    return { decimal: this.decimal, lang: this.lang };
  }
  displayFormula(canonical: string) {
    return toDisplay(canonical, this.formulaLocale);
  }

  setLocale(lang: "es" | "en", decimal: "." | ",") {
    this.tx(() => {
      this.settings.set("lang", lang);
      this.settings.set("decimal", decimal);
    });
  }

  // ---------- Loading and syncing with the engine ----------

  private loadAll() {
    const ids = this.sheetIds();
    for (const id of ids) {
      const m = this.sheets.get(id);
      if (!m) continue;
      const v = new SheetView(this, id, m);
      this.views.set(id, v);
      this.engine.addSheet(id, v.name);
    }
    for (const v of this.views.values()) this.engine.loadSheet(v.id, this.cellsOf(v));
    for (const [n, ref] of this.names) this.engine.defineName(n, ref);
    this.engine.recalcAll();
  }

  private *cellsOf(v: SheetView): Generator<[number, number, Raw]> {
    for (const [k, raw] of v.cells) {
      const i = k.indexOf(":");
      const r = v.rowIdx.get(k.slice(0, i));
      const c = v.colIdx.get(k.slice(i + 1));
      if (r !== undefined && c !== undefined) yield [r, c, raw];
    }
  }

  private onSheets = (events: Y.YEvent<Y.AbstractType<unknown>>[]) => {
    const reload = new Set<string>();
    const cellEvents: { v: SheetView; keys: Set<string> }[] = [];
    let structural = false;
    for (const ev of events) {
      const path = ev.path;
      if (path.length === 0) {
        // Sheets added or deleted.
        structural = true;
        for (const [id, change] of (ev as Y.YMapEvent<unknown>).changes.keys) {
          if (change.action === "delete") {
            this.views.delete(id);
            this.engine.removeSheet(id);
          } else {
            const m = this.sheets.get(id);
            if (!m) continue;
            const v = new SheetView(this, id, m);
            this.views.set(id, v);
            this.engine.addSheet(id, v.name, Math.max(0, this.sheetIds().indexOf(id)));
            reload.add(id);
          }
        }
        continue;
      }
      const sheetId = String(path[0]);
      const v = this.views.get(sheetId);
      if (!v) continue;
      if (path.length === 1) {
        const keys = (ev as Y.YMapEvent<unknown>).keysChanged;
        if (keys.has("name")) this.engine.renameSheet(sheetId, v.name);
        v.invalidate();
        continue;
      }
      const field = String(path[1]);
      if (field === "rows" || field === "cols") {
        reload.add(sheetId);
        continue;
      }
      if (field === "cells" && path.length === 2) cellEvents.push({ v, keys: (ev as Y.YMapEvent<unknown>).keysChanged });
      else v.invalidate();
    }
    for (const id of reload) {
      const v = this.views.get(id);
      if (!v) continue;
      v.reindex();
      this.engine.loadSheet(id, this.cellsOf(v));
    }
    for (const { v, keys } of cellEvents) {
      if (reload.has(v.id)) continue;
      for (const k of keys) {
        const i = k.indexOf(":");
        const r = v.rowIdx.get(k.slice(0, i));
        const c = v.colIdx.get(k.slice(i + 1));
        if (r === undefined || c === undefined) continue;
        const raw = v.cells.get(k);
        this.engine.setCell(v.id, r, c, raw === undefined ? null : raw);
      }
      v.invalidate();
    }
    if (structural) this.engine.setOrder(this.sheetIds());
    this.engine.recalc();
    this.emit();
  };

  private onOrder = () => {
    this.engine.setOrder(this.sheetIds());
    this.emit();
  };

  private onNames = (ev: Y.YMapEvent<string>) => {
    for (const k of ev.keysChanged) {
      const ref = this.names.get(k);
      if (ref === undefined) this.engine.removeName(k);
      else this.engine.defineName(k, ref);
    }
    this.engine.recalc();
    this.emit();
  };

  private onSettings = () => {
    this.engine.decimal = this.decimal;
    this.engine.lang = this.lang;
    for (const v of this.views.values()) v.invalidate();
    this.engine.recalcAll();
    this.emit();
  };

  /** Saves formula results in `calc` (for whoever reads the workbook without an engine, e.g. MCP). */
  private scheduleCalcCache() {
    if (!this.canEdit || this.destroyed) return;
    if (this.calcTimer) globalThis.clearTimeout(this.calcTimer);
    this.calcTimer = globalThis.setTimeout(() => {
      this.calcTimer = null;
      if (!this.destroyed) this.writeCalcCache();
    }, 2500);
  }

  writeCalcCache() {
    const want = new Map<string, unknown>();
    for (const v of this.views.values()) {
      for (const f of this.engine.formulasOf(v.id)) {
        if (f.volatile) continue;
        const k = v.key(f.r, f.c);
        if (!k) continue;
        const val = f.value;
        want.set(`${v.id}!${k}`, isError(val) ? { e: val.code } : val === null ? "" : val);
        if (f.array && (f.spillRows > 1 || f.spillCols > 1)) {
          for (let i = 0; i < f.spillRows; i++)
            for (let j = 0; j < f.spillCols; j++) {
              if (!i && !j) continue;
              const sk = v.key(f.r + i, f.c + j);
              if (!sk) continue;
              const sv = f.array.get(i, j);
              want.set(`${v.id}!${sk}`, isError(sv) ? { e: sv.code } : sv === null ? "" : sv);
            }
        }
      }
    }
    const sets: [string, unknown][] = [];
    for (const [k, val] of want) {
      const cur = this.calc.get(k);
      if (!sameCached(cur, val)) sets.push([k, val]);
    }
    const dels: string[] = [];
    for (const k of this.calc.keys()) if (!want.has(k)) dels.push(k);
    if (!sets.length && !dels.length) return;
    this.doc.transact(() => {
      for (const [k, val] of sets) this.calc.set(k, val);
      for (const k of dels) this.calc.delete(k);
    }, CALC);
  }

  // ---------- Reading ----------

  sheetIds(): string[] {
    const seen = new Set<string>();
    const out: string[] = [];
    for (const id of this.order.toArray()) {
      if (seen.has(id) || !this.sheets.has(id)) continue;
      seen.add(id);
      out.push(id);
    }
    // Sheets that aren't in the order (e.g. concurrent insertion): at the end.
    for (const id of this.sheets.keys()) if (!seen.has(id)) out.push(id);
    return out;
  }

  sheetList(): SheetInfo[] {
    return this.sheetIds().map((id) => {
      const v = this.view(id)!;
      return { id, name: v.name, color: v.color, hidden: v.hidden };
    });
  }

  view(id: string): SheetView | undefined {
    let v = this.views.get(id);
    if (!v) {
      const m = this.sheets.get(id);
      if (!m) return undefined;
      v = new SheetView(this, id, m);
      this.views.set(id, v);
    }
    return v;
  }

  sheetByName(name: string): SheetView | undefined {
    const low = name.toLowerCase();
    for (const id of this.sheetIds()) {
      const v = this.view(id)!;
      if (v.name.toLowerCase() === low) return v;
    }
    return undefined;
  }

  // ---------- Transactions ----------

  tx(fn: () => void) {
    this.doc.transact(fn, LOCAL);
    this.undo.stopCapturing();
  }

  undoLast() {
    this.undo.undo();
  }
  redoLast() {
    this.undo.redo();
  }

  /** Ensures the sheet has at least `rows` rows and `cols` columns. */
  ensureSize(v: SheetView, rows: number, cols: number) {
    if (rows > v.rows.length) v.rows.push(Array.from({ length: rows - v.rows.length }, newId));
    if (cols > v.cols.length) v.cols.push(Array.from({ length: cols - v.cols.length }, newId));
    if (rows > v.rowIds.length || cols > v.colIds.length) v.reindex();
  }

  // ---------- Cells ----------

  /** Writes what the user types (with automatic date, %, currency format). */
  setInput(sheet: string, r: number, c: number, text: string) {
    const v = this.view(sheet);
    if (!v) return;
    const p = parseInput(text, this.formulaLocale);
    this.tx(() => {
      this.ensureSize(v, r + 1, c + 1);
      const k = v.key(r, c)!;
      if (p.raw === null) v.cells.delete(k);
      else v.cells.set(k, p.raw);
      if (p.nf) {
        const st = v.style(r, c);
        if (!st.nf) v.styles.set(k, { ...(v.styles.get(k) ?? {}), nf: p.nf });
      }
    });
  }

  /** Writes many cells (paste, fill, import). `raw: null` clears; `style: null` removes the style. */
  setCells(sheet: string, entries: CellEntry[], opts: { noTx?: boolean } = {}) {
    const v = this.view(sheet);
    if (!v || !entries.length) return;
    const run = () => {
      let maxR = 0;
      let maxC = 0;
      for (const e of entries) {
        if (e.r > maxR) maxR = e.r;
        if (e.c > maxC) maxC = e.c;
      }
      this.ensureSize(v, maxR + 1, maxC + 1);
      const cells = v.cells;
      const styles = v.styles;
      for (const e of entries) {
        const k = ck(v.rowIds[e.r], v.colIds[e.c]);
        if (e.raw !== undefined) {
          if (e.raw === null || e.raw === "") {
            if (cells.has(k)) cells.delete(k);
          } else if (cells.get(k) !== e.raw) cells.set(k, e.raw);
        }
        if (e.style !== undefined) {
          if (e.style === null || !Object.keys(e.style).length) {
            if (styles.has(k)) styles.delete(k);
          } else styles.set(k, e.style);
        }
      }
    };
    if (opts.noTx) run();
    else this.tx(run);
  }

  /** Clears content and/or format of ranges. */
  clear(sheet: string, rects: Rect[], what: "all" | "values" | "formats" = "values") {
    const v = this.view(sheet);
    if (!v) return;
    this.tx(() => {
      for (const rect of rects) {
        const area = (rect.r2 - rect.r1 + 1) * (rect.c2 - rect.c1 + 1);
        const keys: string[] = [];
        if (area > v.cells.size + v.styles.size) {
          // Huge range (whole columns or rows): iterate over what's there.
          for (const map of what === "formats" ? [v.styles] : what === "values" ? [v.cells] : [v.cells, v.styles])
            for (const k of map.keys()) {
              const i = k.indexOf(":");
              const r = v.rowIdx.get(k.slice(0, i));
              const c = v.colIdx.get(k.slice(i + 1));
              if (r !== undefined && c !== undefined && r >= rect.r1 && r <= rect.r2 && c >= rect.c1 && c <= rect.c2) keys.push(k);
            }
        } else {
          for (let r = rect.r1; r <= Math.min(rect.r2, v.rowCount - 1); r++)
            for (let c = rect.c1; c <= Math.min(rect.c2, v.colCount - 1); c++) keys.push(ck(v.rowIds[r], v.colIds[c]));
        }
        for (const k of keys) {
          if (what !== "formats" && v.cells.has(k)) v.cells.delete(k);
          if (what !== "values" && v.styles.has(k)) v.styles.delete(k);
        }
        if (what !== "values") {
          // Whole rows or columns: their style too.
          if (rect.c1 === 0 && rect.c2 >= v.colCount - 1)
            for (let r = rect.r1; r <= rect.r2 && r < v.rowCount; r++) {
              const m = v.rowMeta.get(v.rowIds[r]);
              if (m?.style) v.rowMeta.set(v.rowIds[r], { ...m, style: undefined });
            }
          if (rect.r1 === 0 && rect.r2 >= v.rowCount - 1)
            for (let c = rect.c1; c <= rect.c2 && c < v.colCount; c++) {
              const m = v.colMeta.get(v.colIds[c]);
              if (m?.style) v.colMeta.set(v.colIds[c], { ...m, style: undefined });
            }
        }
      }
    });
  }

  /** Applies a style change to ranges. Whole rows or columns are stored on the row/column. */
  patchStyle(sheet: string, rects: Rect[], patch: Partial<Style> | ((s: Style) => Style)) {
    const v = this.view(sheet);
    if (!v) return;
    const apply = (s: Style | undefined): Style => {
      const base = { ...(s ?? {}) };
      const out = typeof patch === "function" ? patch(base) : { ...base, ...patch };
      for (const k of Object.keys(out) as (keyof Style)[]) if (out[k] === undefined) delete out[k];
      return out;
    };
    this.tx(() => {
      for (const rect of rects) {
        const wholeRows = rect.c1 === 0 && rect.c2 >= v.colCount - 1;
        const wholeCols = rect.r1 === 0 && rect.r2 >= v.rowCount - 1;
        if (wholeCols && !wholeRows) {
          for (let c = rect.c1; c <= rect.c2 && c < v.colCount; c++) {
            const cid = v.colIds[c];
            const m = v.colMeta.get(cid) ?? {};
            v.colMeta.set(cid, { ...m, style: apply(m.style) });
          }
          // Cells with their own style in those columns too.
          for (const [k, s] of v.styles) {
            const cid = k.slice(k.indexOf(":") + 1);
            const c = v.colIdx.get(cid);
            if (c !== undefined && c >= rect.c1 && c <= rect.c2) v.styles.set(k, apply(s));
          }
          continue;
        }
        if (wholeRows) {
          for (let r = rect.r1; r <= rect.r2 && r < v.rowCount; r++) {
            const rid = v.rowIds[r];
            const m = v.rowMeta.get(rid) ?? {};
            v.rowMeta.set(rid, { ...m, style: apply(m.style) });
          }
          for (const [k, s] of v.styles) {
            const r = v.rowIdx.get(k.slice(0, k.indexOf(":")));
            if (r !== undefined && r >= rect.r1 && r <= rect.r2) v.styles.set(k, apply(s));
          }
          continue;
        }
        this.ensureSize(v, rect.r2 + 1, rect.c2 + 1);
        for (let r = rect.r1; r <= rect.r2; r++)
          for (let c = rect.c1; c <= rect.c2; c++) {
            const k = ck(v.rowIds[r], v.colIds[c]);
            const next = apply(v.styles.get(k));
            if (Object.keys(next).length) v.styles.set(k, next);
            else if (v.styles.has(k)) v.styles.delete(k);
          }
      }
    });
  }

  /** Borders of a range: "all", "outer", "inner", "top", "bottom", "left", "right", "none". */
  setBorders(sheet: string, rect: Rect, mode: string, border: { s: string; c: string }) {
    const v = this.view(sheet);
    if (!v) return;
    this.tx(() => {
      this.ensureSize(v, rect.r2 + 1, rect.c2 + 1);
      for (let r = rect.r1; r <= rect.r2; r++)
        for (let c = rect.c1; c <= rect.c2; c++) {
          const k = ck(v.rowIds[r], v.colIds[c]);
          const s: Style = { ...(v.styles.get(k) ?? {}) };
          const top = r === rect.r1;
          const bottom = r === rect.r2;
          const left = c === rect.c1;
          const right = c === rect.c2;
          const b = { ...border };
          switch (mode) {
            case "none":
              delete s.bt;
              delete s.bb;
              delete s.bl;
              delete s.br;
              break;
            case "all":
              s.bt = s.bb = s.bl = s.br = b;
              break;
            case "outer":
              if (top) s.bt = b;
              if (bottom) s.bb = b;
              if (left) s.bl = b;
              if (right) s.br = b;
              break;
            case "inner":
              if (!top) s.bt = b;
              if (!bottom) s.bb = b;
              if (!left) s.bl = b;
              if (!right) s.br = b;
              break;
            case "horizontal":
              if (!top) s.bt = b;
              if (!bottom) s.bb = b;
              break;
            case "vertical":
              if (!left) s.bl = b;
              if (!right) s.br = b;
              break;
            case "top":
              if (top) s.bt = b;
              break;
            case "bottom":
              if (bottom) s.bb = b;
              break;
            case "left":
              if (left) s.bl = b;
              break;
            case "right":
              if (right) s.br = b;
              break;
          }
          if (Object.keys(s).length) v.styles.set(k, s);
          else v.styles.delete(k);
        }
    });
  }

  // ---------- Rows and columns ----------

  /** Rewrites every formula and name after inserting or deleting (inside the transaction). */
  private rewriteFormulas(fn: (text: string, home: string) => string) {
    for (const id of this.sheetIds()) {
      const v = this.view(id)!;
      const updates: [string, string][] = [];
      for (const f of this.engine.formulasOf(id)) {
        const k = v.key(f.r, f.c);
        if (!k) continue;
        const next = fn(f.text, v.name);
        if (next !== f.text) updates.push([k, next]);
      }
      for (const [k, t] of updates) v.cells.set(k, t);
      for (const [cid, cf] of v.condFormats) {
        if (cf.rule.type !== "formula") continue;
        const next = fn(cf.rule.f, v.name);
        if (next !== cf.rule.f) v.condFormats.set(cid, { ...cf, rule: { ...cf.rule, f: next } });
      }
    }
    for (const [n, ref] of this.names) {
      const next = fn(ref.startsWith("=") ? ref : `=${ref}`, "").slice(1);
      if (next !== ref) this.names.set(n, next);
    }
  }

  insertRows(sheet: string, at: number, count: number) {
    this.insertLines(sheet, "row", at, count);
  }
  insertCols(sheet: string, at: number, count: number) {
    this.insertLines(sheet, "col", at, count);
  }
  deleteRows(sheet: string, at: number, count: number) {
    this.deleteLines(sheet, "row", at, count);
  }
  deleteCols(sheet: string, at: number, count: number) {
    this.deleteLines(sheet, "col", at, count);
  }

  private insertLines(sheet: string, axis: "row" | "col", at: number, count: number) {
    const v = this.view(sheet);
    if (!v || count <= 0) return;
    const op: StructOp = { sheet: v.name, axis, at, count };
    this.tx(() => {
      this.rewriteFormulas((t, home) => shiftFormula(t, home, op));
      const arr = axis === "row" ? v.rows : v.cols;
      arr.insert(Math.min(at, arr.length), Array.from({ length: count }, newId));
      // Copy the row/column style from the previous one (as spreadsheets do).
      const ids = axis === "row" ? v.rowIds : v.colIds;
      const prev = ids[at - 1];
      const meta = (axis === "row" ? v.rowMeta : v.colMeta) as Y.Map<RowMeta>;
      const pm = prev ? meta.get(prev) : undefined;
      if (pm?.style) {
        const fresh = arr.slice(at, at + count);
        for (const id of fresh) meta.set(id, { style: pm.style });
      }
    });
  }

  private deleteLines(sheet: string, axis: "row" | "col", at: number, count: number) {
    const v = this.view(sheet);
    if (!v || count <= 0) return;
    const total = axis === "row" ? v.rowCount : v.colCount;
    if (at >= total) return;
    count = Math.min(count, total - at);
    if (count >= total) return; // at least one row/column
    const op: StructOp = { sheet: v.name, axis, at, count: -count };
    const ids = (axis === "row" ? v.rowIds : v.colIds).slice(at, at + count);
    const dead = new Set(ids);
    const allIds = axis === "row" ? v.rowIds : v.colIds;
    const survivorAfter = (i: number) => allIds[at + count + 0] ?? allIds[at - 1] ?? allIds[i];
    const survivorBefore = () => allIds[at - 1] ?? allIds[at + count];
    this.tx(() => {
      this.rewriteFormulas((t, home) => shiftFormula(t, home, op));
      for (const map of [v.cells, v.styles] as Y.Map<unknown>[]) {
        const del: string[] = [];
        for (const k of map.keys()) {
          const i = k.indexOf(":");
          const part = axis === "row" ? k.slice(0, i) : k.slice(i + 1);
          if (dead.has(part)) del.push(k);
        }
        for (const k of del) map.delete(k);
      }
      const meta = axis === "row" ? v.rowMeta : v.colMeta;
      for (const id of ids) if (meta.has(id)) meta.delete(id);
      // Ranges stored by ids: move deleted ends or remove the object if it disappears entirely.
      const fix = (r: IdRange): IdRange | null => {
        const [a, b] = axis === "row" ? (["r1", "r2"] as const) : (["c1", "c2"] as const);
        const rect = v.rectOf(r);
        if (!rect) return r;
        const lo = axis === "row" ? rect.r1 : rect.c1;
        const hi = axis === "row" ? rect.r2 : rect.c2;
        if (lo >= at && hi < at + count) return null;
        const out = { ...r };
        if (dead.has(r[a]) || dead.has(r[b])) {
          const loId = lo >= at && lo < at + count ? survivorAfter(lo) : allIds[lo];
          const hiId = hi >= at && hi < at + count ? survivorBefore() : allIds[hi];
          out[a] = loId;
          out[b] = hiId;
        }
        return out;
      };
      for (const key of ["merges", "validations", "condFormats", "charts"] as const) {
        const map = v.map.get(key) as Y.Map<{ range?: IdRange } & IdRange>;
        for (const [k, obj] of [...map.entries()]) {
          if (key === "merges") {
            const nr = fix(obj as IdRange);
            if (!nr) map.delete(k);
            else if (JSON.stringify(nr) !== JSON.stringify(obj)) map.set(k, nr as never);
          } else if (key === "charts") {
            const ch = obj as unknown as ChartSpec;
            const anchorId = axis === "row" ? ch.anchor.r : ch.anchor.c;
            if (dead.has(anchorId)) map.set(k, { ...ch, anchor: { ...ch.anchor, [axis === "row" ? "r" : "c"]: survivorBefore() } } as never);
            if (ch.range.s === v.id) {
              const nr = fix(ch.range);
              if (!nr) map.delete(k);
              else if (JSON.stringify(nr) !== JSON.stringify(ch.range)) map.set(k, { ...(map.get(k) as unknown as ChartSpec), range: { ...nr, s: v.id } } as never);
            }
          } else {
            const nr = fix(obj.range!);
            if (!nr) map.delete(k);
            else if (JSON.stringify(nr) !== JSON.stringify(obj.range)) map.set(k, { ...obj, range: nr } as never);
          }
        }
      }
      const filter = v.filter;
      if (filter) {
        const nr = fix(filter.range);
        if (!nr) v.map.delete("filter");
        else {
          const crit = { ...filter.crit };
          if (axis === "col") for (const id of ids) delete crit[id];
          v.map.set("filter", { ...filter, range: nr, crit });
        }
      }
      const arr = axis === "row" ? v.rows : v.cols;
      arr.delete(at, count);
      // Adjust frozen panes.
      const frozenKey = axis === "row" ? "frozenRows" : "frozenCols";
      const fz = (v.map.get(frozenKey) as number) ?? 0;
      if (fz > at) v.map.set(frozenKey, Math.max(at, fz - count));
    });
  }

  setRowHeights(sheet: string, rows: number[], h: number | undefined) {
    const v = this.view(sheet);
    if (!v) return;
    this.tx(() => {
      for (const r of rows) {
        const id = v.rowIds[r];
        if (!id) continue;
        const m = { ...(v.rowMeta.get(id) ?? {}) };
        if (h === undefined) delete m.h;
        else m.h = Math.max(4, Math.round(h));
        v.rowMeta.set(id, m);
      }
    });
  }

  setColWidths(sheet: string, cols: number[], w: number | undefined) {
    const v = this.view(sheet);
    if (!v) return;
    this.tx(() => {
      for (const c of cols) {
        const id = v.colIds[c];
        if (!id) continue;
        const m = { ...(v.colMeta.get(id) ?? {}) };
        if (w === undefined) delete m.w;
        else m.w = Math.max(4, Math.round(w));
        v.colMeta.set(id, m);
      }
    });
  }

  setHidden(sheet: string, axis: "row" | "col", idx: number[], hidden: boolean) {
    const v = this.view(sheet);
    if (!v) return;
    this.tx(() => {
      for (const i of idx) {
        const id = axis === "row" ? v.rowIds[i] : v.colIds[i];
        if (!id) continue;
        const meta = (axis === "row" ? v.rowMeta : v.colMeta) as Y.Map<RowMeta>;
        const m = { ...(meta.get(id) ?? {}) };
        if (hidden) m.hidden = true;
        else delete m.hidden;
        meta.set(id, m);
      }
    });
  }

  setFrozen(sheet: string, rows: number | undefined, cols: number | undefined) {
    const v = this.view(sheet);
    if (!v) return;
    this.tx(() => {
      if (rows !== undefined) v.map.set("frozenRows", Math.max(0, rows));
      if (cols !== undefined) v.map.set("frozenCols", Math.max(0, cols));
    });
  }

  // ---------- Merge ----------

  merge(sheet: string, rect: Rect, mode: "all" | "rows" | "cols" = "all") {
    const v = this.view(sheet);
    if (!v) return;
    this.tx(() => {
      this.ensureSize(v, rect.r2 + 1, rect.c2 + 1);
      this.unmergeIn(v, rect);
      const parts: Rect[] = [];
      if (mode === "all") parts.push(rect);
      else if (mode === "rows") for (let r = rect.r1; r <= rect.r2; r++) parts.push({ r1: r, r2: r, c1: rect.c1, c2: rect.c2 });
      else for (let c = rect.c1; c <= rect.c2; c++) parts.push({ r1: rect.r1, r2: rect.r2, c1: c, c2: c });
      for (const p of parts) {
        if (p.r1 === p.r2 && p.c1 === p.c2) continue;
        // Only the top-left value is kept.
        for (let r = p.r1; r <= p.r2; r++)
          for (let c = p.c1; c <= p.c2; c++) {
            if (r === p.r1 && c === p.c1) continue;
            const k = ck(v.rowIds[r], v.colIds[c]);
            if (v.cells.has(k)) v.cells.delete(k);
          }
        v.merges.set(newId(), v.idRange(p));
      }
    });
  }

  private unmergeIn(v: SheetView, rect: Rect) {
    for (const [k, r] of [...v.merges.entries()]) {
      const m = v.rectOf(r);
      if (!m || (m.r1 <= rect.r2 && m.r2 >= rect.r1 && m.c1 <= rect.c2 && m.c2 >= rect.c1)) v.merges.delete(k);
    }
  }

  unmerge(sheet: string, rect: Rect) {
    const v = this.view(sheet);
    if (!v) return;
    this.tx(() => this.unmergeIn(v, rect));
  }

  // ---------- Sort ----------

  /** Sorts a range's rows by columns (absolute indices). */
  sortRange(sheet: string, rect: Rect, keys: { c: number; dir: 1 | -1 }[], header = false) {
    const v = this.view(sheet);
    if (!v) return;
    const r0 = rect.r1 + (header ? 1 : 0);
    if (r0 >= rect.r2) return;
    const rows: number[] = [];
    for (let r = r0; r <= rect.r2; r++) rows.push(r);
    const val = (r: number, c: number) => v.value(r, c);
    rows.sort((a, b) => {
      for (const k of keys) {
        const x = val(a, k.c);
        const y = val(b, k.c);
        const xe = x === null || x === "";
        const ye = y === null || y === "";
        if (xe && ye) continue;
        if (xe) return 1;
        if (ye) return -1;
        const c = compare(isError(x) ? null : x, isError(y) ? null : y);
        if (c) return c * k.dir;
      }
      return a - b;
    });
    const entries: CellEntry[] = [];
    rows.forEach((src, i) => {
      const dst = r0 + i;
      if (src === dst) return;
      for (let c = rect.c1; c <= rect.c2; c++) {
        const raw = v.raw(src, c);
        const text = typeof raw === "string" && raw.startsWith("=") ? moveFormula(raw, dst - src, 0) : raw;
        entries.push({ r: dst, c, raw: text ?? null, style: v.ownStyle(src, c) ?? null });
      }
    });
    this.setCells(sheet, entries);
  }

  // ---------- Filter ----------

  setFilter(sheet: string, rect: Rect | null) {
    const v = this.view(sheet);
    if (!v) return;
    this.tx(() => {
      if (!rect) v.map.delete("filter");
      else v.map.set("filter", { range: v.idRange(rect), crit: {} } satisfies FilterSpec);
    });
  }

  setFilterCriterion(sheet: string, col: number, crit: FilterCriterion | null) {
    const v = this.view(sheet);
    const f = v?.filter;
    if (!v || !f) return;
    const cid = v.colIds[col];
    const next = { ...f.crit };
    if (!crit || (!crit.hidden?.length && !crit.cond)) delete next[cid];
    else next[cid] = crit;
    this.tx(() => v.map.set("filter", { ...f, crit: next }));
  }

  // ---------- Validation, conditional formatting, charts ----------

  putObject(sheet: string, kind: "validations" | "condFormats" | "charts", id: string | null, value: Validation | CondFormat | ChartSpec | null): string {
    const v = this.view(sheet);
    const key = id ?? newId();
    if (!v) return key;
    this.tx(() => {
      const map = v.map.get(kind) as Y.Map<unknown>;
      if (value === null) map.delete(key);
      else map.set(key, value);
    });
    return key;
  }

  // ---------- Sheets ----------

  private uniqueName(base: string): string {
    const taken = new Set(this.sheetList().map((s) => s.name.toLowerCase()));
    if (!taken.has(base.toLowerCase())) return base;
    for (let i = 2; ; i++) {
      const n = `${base} ${i}`;
      if (!taken.has(n.toLowerCase())) return n;
    }
  }

  nextSheetName(): string {
    const taken = new Set(this.sheetList().map((s) => s.name.toLowerCase()));
    for (let i = this.sheetIds().length + 1; ; i++) {
      const name = tr("sheet.defaultName", { n: i });
      if (!taken.has(name.toLowerCase())) return name;
    }
  }

  addSheet(name?: string, index?: number): string {
    const id = newId();
    this.tx(() => {
      this.sheets.set(id, createSheetMap(this.uniqueName(name ?? this.nextSheetName())));
      const ids = this.order.toArray();
      this.order.insert(index === undefined ? ids.length : Math.min(index, ids.length), [id]);
    });
    return id;
  }

  renameSheet(id: string, name: string): string | null {
    const v = this.view(id);
    const clean = name.trim().replace(/[[\]*?/\\:]/g, "").slice(0, 100);
    if (!v || !clean) return tr("sheet.nameEmpty");
    if (this.sheetList().some((s) => s.id !== id && s.name.toLowerCase() === clean.toLowerCase())) return tr("sheet.nameTaken");
    const old = v.name;
    if (old === clean) return null;
    this.tx(() => {
      v.map.set("name", clean);
      this.rewriteFormulas((t) => renameSheetInFormula(t, old, clean));
    });
    return null;
  }

  deleteSheet(id: string): boolean {
    const visible = this.sheetList().filter((s) => !s.hidden);
    if (this.sheetIds().length <= 1 || (visible.length <= 1 && visible[0]?.id === id)) return false;
    const v = this.view(id);
    if (!v) return false;
    const name = v.name;
    this.tx(() => {
      this.sheets.delete(id);
      const arr = this.order.toArray();
      for (let i = arr.length - 1; i >= 0; i--) if (arr[i] === id) this.order.delete(i, 1);
      this.rewriteFormulas((t) => dropSheetInFormula(t, name));
    });
    return true;
  }

  duplicateSheet(id: string): string | null {
    const v = this.view(id);
    if (!v) return null;
    const nid = newId();
    this.tx(() => {
      const rowMap = new Map(v.rowIds.map((r) => [r, newId()]));
      const colMap = new Map(v.colIds.map((c) => [c, newId()]));
      const m = createSheetMap(this.uniqueName(tr("sheet.copyOf", { name: v.name })), 0, 0, { rows: [...rowMap.values()], cols: [...colMap.values()] });
      const remapKey = (k: string) => {
        const i = k.indexOf(":");
        const r = rowMap.get(k.slice(0, i));
        const c = colMap.get(k.slice(i + 1));
        return r && c ? ck(r, c) : null;
      };
      const remapRange = (r: IdRange): IdRange => ({ ...r, r1: rowMap.get(r.r1) ?? r.r1, r2: rowMap.get(r.r2) ?? r.r2, c1: colMap.get(r.c1) ?? r.c1, c2: colMap.get(r.c2) ?? r.c2 });
      this.sheets.set(nid, m);
      const cells = m.get("cells") as Y.Map<Raw>;
      for (const [k, raw] of v.cells) {
        const nk = remapKey(k);
        if (nk) cells.set(nk, raw);
      }
      const styles = m.get("styles") as Y.Map<Style>;
      for (const [k, s] of v.styles) {
        const nk = remapKey(k);
        if (nk) styles.set(nk, s);
      }
      const rm = m.get("rowMeta") as Y.Map<RowMeta>;
      for (const [k, x] of v.rowMeta) if (rowMap.has(k)) rm.set(rowMap.get(k)!, x);
      const cm = m.get("colMeta") as Y.Map<ColMeta>;
      for (const [k, x] of v.colMeta) if (colMap.has(k)) cm.set(colMap.get(k)!, x);
      const mg = m.get("merges") as Y.Map<IdRange>;
      for (const r of v.merges.values()) mg.set(newId(), remapRange(r));
      const vd = m.get("validations") as Y.Map<Validation>;
      for (const x of v.validations.values()) vd.set(newId(), { ...x, range: remapRange(x.range) });
      const cf = m.get("condFormats") as Y.Map<CondFormat>;
      for (const x of v.condFormats.values()) cf.set(newId(), { ...x, range: remapRange(x.range) });
      const chs = m.get("charts") as Y.Map<ChartSpec>;
      for (const x of v.charts.values())
        chs.set(newId(), {
          ...x,
          range: x.range.s === v.id ? { ...remapRange(x.range), s: nid } : x.range,
          anchor: { ...x.anchor, r: rowMap.get(x.anchor.r) ?? x.anchor.r, c: colMap.get(x.anchor.c) ?? x.anchor.c },
        });
      for (const k of ["frozenRows", "frozenCols", "color"]) if (v.map.has(k)) m.set(k, v.map.get(k));
      const idx = this.order.toArray().indexOf(id);
      this.order.insert(idx + 1, [nid]);
    });
    return nid;
  }

  moveSheet(id: string, toIndex: number) {
    const ids = this.order.toArray();
    const from = ids.indexOf(id);
    if (from < 0 || from === toIndex) return;
    this.tx(() => {
      this.order.delete(from, 1);
      this.order.insert(Math.max(0, Math.min(toIndex, this.order.length)), [id]);
    });
  }

  setSheetProp(id: string, key: "color" | "hidden", value: string | boolean | undefined) {
    const v = this.view(id);
    if (!v) return;
    if (key === "hidden" && value && this.sheetList().filter((s) => !s.hidden).length <= 1) return;
    this.tx(() => {
      if (value === undefined || value === false || value === "") v.map.delete(key);
      else v.map.set(key, value);
    });
  }

  // ---------- Names ----------

  defineName(name: string, ref: string | null) {
    this.tx(() => {
      if (ref === null) this.names.delete(name);
      else this.names.set(name, ref);
    });
  }
}

function sameCached(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (a && b && typeof a === "object" && typeof b === "object") return (a as { e?: string }).e === (b as { e?: string }).e;
  return false;
}
