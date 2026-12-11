// Estado de la interfaz de la hoja (hoja activa, selección, edición) y órdenes del usuario.

import { cellName, colName, moveFormula, parseRange, rangeName, type Scalar } from "../engine";
import { editText, parseInput } from "../model/input";
import type { Rect, Style } from "../model/types";
import { WorkbookModel, type CellEntry, type SheetView } from "../model/workbook";
import { getInternalClip, parseDelimited, parseHTMLTable, setInternalClip, toHTML, toTSV, type ClipCell } from "./clipboard";

export interface Pos {
  r: number;
  c: number;
}

export interface Selection {
  ranges: Rect[];
  active: Pos;
  /** Esquina fija del último rango (para ampliar con Mayús). */
  anchor: Pos;
}

export interface EditState {
  r: number;
  c: number;
  sheet: string;
  text: string;
  /** «enter»: las flechas confirman y mueven; «edit»: mueven el cursor del texto. */
  mode: "enter" | "edit";
  /** El usuario está editando en la barra de fórmulas. */
  inBar: boolean;
  caret: number;
}

export const norm = (a: Pos, b: Pos): Rect => ({ r1: Math.min(a.r, b.r), c1: Math.min(a.c, b.c), r2: Math.max(a.r, b.r), c2: Math.max(a.c, b.c) });

export class SheetController {
  sheetId: string;
  sel: Selection = { ranges: [{ r1: 0, c1: 0, r2: 0, c2: 0 }], active: { r: 0, c: 0 }, anchor: { r: 0, c: 0 } };
  editing: EditState | null = null;
  readOnly = false;
  /** Rango marcado al copiar o cortar (hormigas). */
  clipMark: { sheet: string; rect: Rect; cut: boolean } | null = null;
  /** Rangos resaltados por la búsqueda. */
  findHit: { sheet: string; r: number; c: number } | null = null;
  private listeners = new Set<() => void>();
  version = 0;
  /** Pide al lienzo que muestre una celda. */
  scrollTo: ((p: Pos) => void) | null = null;
  /** Mensajes al usuario (validación, errores). */
  notify: (msg: string) => void = () => {};
  /** Hilos de comentarios por celda (clave «sheet!rid:cid»). */
  commentKeys = new Set<string>();

  constructor(readonly model: WorkbookModel) {
    this.sheetId = model.sheetList().find((s) => !s.hidden)?.id ?? model.sheetIds()[0];
    model.subscribe(() => {
      if (!model.view(this.sheetId)) this.sheetId = model.sheetList().find((s) => !s.hidden)?.id ?? model.sheetIds()[0];
      this.clampSelection();
      this.changed();
    });
  }

  subscribe(fn: () => void) {
    this.listeners.add(fn);
    return () => {
      this.listeners.delete(fn);
    };
  }

  changed() {
    this.version++;
    for (const l of this.listeners) l();
  }

  get view(): SheetView {
    return this.model.view(this.sheetId)!;
  }

  // ---------- Hojas ----------

  setSheet(id: string) {
    if (id === this.sheetId) return;
    // Escribiendo una fórmula se puede ir a otra hoja para señalar referencias.
    if (!(this.editing && this.editing.text.startsWith("="))) this.commitEdit();
    this.sheetId = id;
    this.sel = { ranges: [{ r1: 0, c1: 0, r2: 0, c2: 0 }], active: { r: 0, c: 0 }, anchor: { r: 0, c: 0 } };
    this.changed();
  }

  // ---------- Selección ----------

  get range(): Rect {
    return this.sel.ranges[this.sel.ranges.length - 1];
  }

  private clampSelection() {
    const v = this.model.view(this.sheetId);
    if (!v) return;
    const mr = Math.max(0, v.rowCount - 1);
    const mc = Math.max(0, v.colCount - 1);
    const cl = (p: Pos) => ({ r: Math.min(p.r, mr), c: Math.min(p.c, mc) });
    this.sel.active = cl(this.sel.active);
    this.sel.anchor = cl(this.sel.anchor);
    this.sel.ranges = this.sel.ranges.map((r) => ({ r1: Math.min(r.r1, mr), c1: Math.min(r.c1, mc), r2: Math.min(r.r2, mr), c2: Math.min(r.c2, mc) }));
  }

  /** Amplía un rectángulo para cubrir enteras las celdas combinadas que toque. */
  expandMerges(rect: Rect): Rect {
    const merges = this.view.merged();
    if (!merges.length) return rect;
    let r = { ...rect };
    for (let changed = true, guard = 0; changed && guard < 20; guard++) {
      changed = false;
      for (const m of merges) {
        if (m.r1 <= r.r2 && m.r2 >= r.r1 && m.c1 <= r.c2 && m.c2 >= r.c1) {
          const n = { r1: Math.min(r.r1, m.r1), c1: Math.min(r.c1, m.c1), r2: Math.max(r.r2, m.r2), c2: Math.max(r.c2, m.c2) };
          if (n.r1 !== r.r1 || n.c1 !== r.c1 || n.r2 !== r.r2 || n.c2 !== r.c2) {
            r = n;
            changed = true;
          }
        }
      }
    }
    return r;
  }

  select(p: Pos, opts: { extend?: boolean; add?: boolean } = {}) {
    this.commitEdit();
    const v = this.view;
    p = { r: Math.max(0, Math.min(p.r, v.rowCount - 1)), c: Math.max(0, Math.min(p.c, v.colCount - 1)) };
    if (opts.extend) {
      const rect = this.expandMerges(norm(this.sel.anchor, p));
      this.sel.ranges[this.sel.ranges.length - 1] = rect;
      this.sel.active = { ...this.sel.active };
    } else if (opts.add) {
      this.sel.ranges.push(this.expandMerges({ r1: p.r, c1: p.c, r2: p.r, c2: p.c }));
      this.sel.active = p;
      this.sel.anchor = p;
    } else {
      const m = v.mergeAt(p.r, p.c);
      const target = m ? { r: m.r1, c: m.c1 } : p;
      this.sel = { ranges: [m ?? { r1: p.r, c1: p.c, r2: p.r, c2: p.c }], active: target, anchor: target };
    }
    this.scrollTo?.(p);
    this.changed();
  }

  selectRect(rect: Rect, active?: Pos) {
    this.commitEdit();
    const a = active ?? { r: rect.r1, c: rect.c1 };
    this.sel = { ranges: [rect], active: a, anchor: a };
    this.scrollTo?.(a);
    this.changed();
  }

  selectAll() {
    const v = this.view;
    this.selectRect({ r1: 0, c1: 0, r2: v.rowCount - 1, c2: v.colCount - 1 }, this.sel.active);
  }

  selectRows(r1: number, r2: number, opts: { add?: boolean } = {}) {
    const v = this.view;
    const rect = { r1: Math.min(r1, r2), r2: Math.max(r1, r2), c1: 0, c2: v.colCount - 1 };
    if (opts.add) {
      this.sel.ranges.push(rect);
      this.sel.active = { r: r1, c: this.sel.active.c };
      this.changed();
    } else this.sel = { ranges: [rect], active: { r: r1, c: 0 }, anchor: { r: r1, c: 0 } };
    this.changed();
  }

  selectCols(c1: number, c2: number, opts: { add?: boolean } = {}) {
    const v = this.view;
    const rect = { c1: Math.min(c1, c2), c2: Math.max(c1, c2), r1: 0, r2: v.rowCount - 1 };
    if (opts.add) this.sel.ranges.push(rect);
    else this.sel = { ranges: [rect], active: { r: 0, c: c1 }, anchor: { r: 0, c: c1 } };
    this.changed();
  }

  /** Filas (índices) completamente seleccionadas, o las filas que toca la selección. */
  selectedRows(): number[] {
    const set = new Set<number>();
    for (const r of this.sel.ranges) for (let i = r.r1; i <= r.r2; i++) set.add(i);
    return [...set].sort((a, b) => a - b);
  }
  selectedCols(): number[] {
    const set = new Set<number>();
    for (const r of this.sel.ranges) for (let i = r.c1; i <= r.c2; i++) set.add(i);
    return [...set].sort((a, b) => a - b);
  }
  isWholeRows(): boolean {
    const v = this.view;
    return this.sel.ranges.every((r) => r.c1 === 0 && r.c2 >= v.colCount - 1);
  }
  isWholeCols(): boolean {
    const v = this.view;
    return this.sel.ranges.every((r) => r.r1 === 0 && r.r2 >= v.rowCount - 1);
  }

  /** Movimiento con el teclado. */
  move(dr: number, dc: number, opts: { extend?: boolean; jump?: boolean } = {}) {
    const v = this.view;
    const from = opts.extend ? this.extendEnd() : this.sel.active;
    let { r, c } = from;
    if (opts.jump) {
      ({ r, c } = this.jumpEdge(from, dr, dc));
    } else {
      // Saltar filas/columnas ocultas y celdas combinadas.
      const m = v.mergeAt(r, c);
      if (m && !opts.extend) {
        if (dr > 0) r = m.r2;
        if (dc > 0) c = m.c2;
        if (dr < 0) r = m.r1;
        if (dc < 0) c = m.c1;
      }
      r += dr;
      c += dc;
      while (dr && r > 0 && r < v.rowCount - 1 && v.isRowHidden(r)) r += dr;
      while (dc && c > 0 && c < v.colCount - 1 && v.isColHidden(c)) c += dc;
    }
    r = Math.max(0, Math.min(r, v.rowCount - 1));
    c = Math.max(0, Math.min(c, v.colCount - 1));
    if (opts.extend) {
      this.extendTo({ r, c });
    } else this.select({ r, c });
  }

  private extendEnd(): Pos {
    const rect = this.range;
    const a = this.sel.anchor;
    return { r: rect.r1 === a.r ? rect.r2 : rect.r1, c: rect.c1 === a.c ? rect.c2 : rect.c1 };
  }

  extendTo(p: Pos) {
    this.sel.ranges[this.sel.ranges.length - 1] = this.expandMerges(norm(this.sel.anchor, p));
    this.scrollTo?.(p);
    this.changed();
  }

  /** Ctrl+flecha: borde del bloque de datos. */
  private jumpEdge(p: Pos, dr: number, dc: number): Pos {
    const v = this.view;
    const filled = (r: number, c: number) => {
      const val = v.value(r, c);
      return val !== null && val !== "";
    };
    let { r, c } = p;
    const maxR = v.rowCount - 1;
    const maxC = v.colCount - 1;
    const step = () => {
      r += dr;
      c += dc;
    };
    const inside = () => r >= 0 && c >= 0 && r <= maxR && c <= maxC;
    const startFilled = filled(r, c);
    step();
    if (!inside()) return p;
    if (startFilled && filled(r, c)) {
      while (inside() && filled(r, c)) step();
      r -= dr;
      c -= dc;
      return { r, c };
    }
    // Buscar la siguiente con datos (limitado a la zona usada para no recorrer millones).
    const used = v.usedBounds();
    while (inside() && !filled(r, c)) {
      if ((dr > 0 && r >= used.rows) || (dc > 0 && c >= used.cols)) return { r: dr ? maxR : r, c: dc ? maxC : c };
      step();
    }
    if (!inside()) return { r: Math.max(0, Math.min(r - dr, maxR)), c: Math.max(0, Math.min(c - dc, maxC)) };
    return { r, c };
  }

  /** Intro/Tab dentro de una selección de varias celdas: recorre la selección. */
  advance(dr: number, dc: number) {
    const rect = this.range;
    const multi = rect.r2 > rect.r1 || rect.c2 > rect.c1;
    if (!multi) {
      this.move(dr, dc);
      return;
    }
    let { r, c } = this.sel.active;
    if (dr) {
      r += dr;
      if (r > rect.r2) {
        r = rect.r1;
        c = c + 1 > rect.c2 ? rect.c1 : c + 1;
      } else if (r < rect.r1) {
        r = rect.r2;
        c = c - 1 < rect.c1 ? rect.c2 : c - 1;
      }
    } else {
      c += dc;
      if (c > rect.c2) {
        c = rect.c1;
        r = r + 1 > rect.r2 ? rect.r1 : r + 1;
      } else if (c < rect.c1) {
        c = rect.c2;
        r = r - 1 < rect.r1 ? rect.r2 : r - 1;
      }
    }
    this.sel.active = { r, c };
    this.scrollTo?.({ r, c });
    this.changed();
  }

  /** Texto del cuadro de nombre («B3», «A1:C4»). */
  nameBoxText(): string {
    const rect = this.range;
    if (rect.r1 === rect.r2 && rect.c1 === rect.c2) return cellName(rect.r1, rect.c1);
    const v = this.view;
    if (rect.r1 === 0 && rect.r2 >= v.rowCount - 1) return rect.c1 === rect.c2 ? `${colName(rect.c1)}:${colName(rect.c1)}` : `${colName(rect.c1)}:${colName(rect.c2)}`;
    if (rect.c1 === 0 && rect.c2 >= v.colCount - 1) return `${rect.r1 + 1}:${rect.r2 + 1}`;
    return rangeName(rect);
  }

  /** Ir a una referencia o nombre escrito en el cuadro de nombre. */
  goTo(text: string): boolean {
    const t = text.trim();
    const named = this.model.names.get(t) ?? [...this.model.names.entries()].find(([k]) => k.toLowerCase() === t.toLowerCase())?.[1];
    const ref = parseRange(named ?? t);
    if (!ref) return false;
    if (ref.sheet) {
      const v = this.model.sheetByName(ref.sheet);
      if (!v) return false;
      this.setSheet(v.id);
    }
    const v = this.view;
    const rect = { r1: ref.r1, c1: ref.c1, r2: Math.min(ref.r2, v.rowCount - 1), c2: Math.min(ref.c2, v.colCount - 1) };
    if (rect.r1 >= v.rowCount || rect.c1 >= v.colCount) this.model.tx(() => this.model.ensureSize(v, rect.r1 + 1, rect.c1 + 1));
    this.selectRect(rect);
    return true;
  }

  // ---------- Edición ----------

  editTextOf(r: number, c: number): string {
    const v = this.view;
    return editText(v.raw(r, c), (f) => this.model.displayFormula(f), this.model.decimal, v.style(r, c).nf);
  }

  startEdit(opts: { text?: string; mode?: "enter" | "edit"; inBar?: boolean } = {}) {
    if (this.readOnly) return;
    const { r, c } = this.sel.active;
    const text = opts.text ?? this.editTextOf(r, c);
    this.editing = { r, c, sheet: this.sheetId, text, mode: opts.mode ?? (opts.text !== undefined ? "enter" : "edit"), inBar: !!opts.inBar, caret: text.length };
    this.scrollTo?.({ r, c });
    this.changed();
  }

  setEditText(text: string, caret?: number) {
    if (!this.editing) return;
    this.editing = { ...this.editing, text, caret: caret ?? text.length };
    this.changed();
  }

  cancelEdit() {
    const e = this.editing;
    if (!e) return;
    this.editing = null;
    if (this.sheetId !== e.sheet && this.model.view(e.sheet)) {
      this.sheetId = e.sheet;
      this.sel = { ranges: [{ r1: e.r, c1: e.c, r2: e.r, c2: e.c }], active: { r: e.r, c: e.c }, anchor: { r: e.r, c: e.c } };
    }
    this.changed();
  }

  /** Confirma la edición. Devuelve false si la validación estricta lo impide. */
  commitEdit(fillSelection = false): boolean {
    const e = this.editing;
    if (!e) return true;
    this.editing = null;
    const v = this.model.view(e.sheet);
    if (!v) return true;
    if (this.sheetId !== e.sheet) {
      // Se señalaron referencias en otra hoja: volver a la de la celda.
      this.sheetId = e.sheet;
      this.sel = { ranges: [{ r1: e.r, c1: e.c, r2: e.r, c2: e.c }], active: { r: e.r, c: e.c }, anchor: { r: e.r, c: e.c } };
    }
    const original = this.editTextOf(e.r, e.c);
    if (e.text === original && !fillSelection) {
      this.changed();
      return true;
    }
    const problem = this.validate(e.sheet, e.r, e.c, e.text);
    if (problem) {
      this.notify(problem);
      this.editing = e;
      this.changed();
      return false;
    }
    if (fillSelection) {
      const p = parseInput(e.text, this.model.formulaLocale);
      const entries: CellEntry[] = [];
      for (const rect of this.sel.ranges)
        for (let r = rect.r1; r <= rect.r2; r++)
          for (let c = rect.c1; c <= rect.c2; c++) {
            const raw = typeof p.raw === "string" && p.raw.startsWith("=") ? moveFormula(p.raw, r - e.r, c - e.c) : p.raw;
            entries.push({ r, c, raw });
          }
      this.model.setCells(e.sheet, entries);
    } else this.model.setInput(e.sheet, e.r, e.c, e.text);
    this.changed();
    return true;
  }

  /** Validación de datos estricta. */
  validate(sheet: string, r: number, c: number, text: string): string | null {
    const v = this.model.view(sheet);
    if (!v || text === "") return null;
    for (const val of v.validations.values()) {
      const rect = v.rectOf(val.range);
      if (!rect || r < rect.r1 || r > rect.r2 || c < rect.c1 || c > rect.c2) continue;
      const rule = val.rule;
      if (rule.type === "list" && rule.strict) {
        const opts = this.listOptions(sheet, rule);
        if (!opts.some((o) => o.toLowerCase() === text.toLowerCase())) return val.help || `«${text}» no está en la lista permitida`;
      }
      if (rule.type === "number" && rule.strict) {
        const p = parseInput(text, this.model.formulaLocale);
        const n = typeof p.raw === "number" ? p.raw : NaN;
        const ok =
          !Number.isNaN(n) &&
          (rule.op === "between" ? n >= rule.a && n <= (rule.b ?? rule.a) : rule.op === "gt" ? n > rule.a : rule.op === "lt" ? n < rule.a : rule.op === "gte" ? n >= rule.a : rule.op === "lte" ? n <= rule.a : n === rule.a);
        if (!ok) return val.help || "El valor no cumple la validación de datos";
      }
      if (rule.type === "textLength" && rule.strict && text.length > rule.max) return val.help || `Máximo ${rule.max} caracteres`;
    }
    return null;
  }

  listOptions(sheet: string, rule: { values?: string[]; source?: import("../model/types").IdRange }): string[] {
    if (rule.values) return rule.values;
    if (!rule.source) return [];
    const src = this.model.view(rule.source.s ?? sheet);
    const rect = src?.rectOf(rule.source);
    if (!src || !rect) return [];
    const out: string[] = [];
    for (let r = rect.r1; r <= rect.r2 && out.length < 500; r++)
      for (let c = rect.c1; c <= rect.c2; c++) {
        const t = src.display(r, c).text;
        if (t && !out.includes(t)) out.push(t);
      }
    return out;
  }

  /** Validación (si la hay) de una celda. */
  validationAt(r: number, c: number) {
    const v = this.view;
    for (const [id, val] of v.validations) {
      const rect = v.rectOf(val.range);
      if (rect && r >= rect.r1 && r <= rect.r2 && c >= rect.c1 && c <= rect.c2) return { id, val };
    }
    return null;
  }

  toggleCheckbox(r: number, c: number) {
    const v = this.view;
    const cur = v.value(r, c);
    this.model.setCells(this.sheetId, [{ r, c, raw: cur === true ? false : true }]);
  }

  // ---------- Borrar, rellenar ----------

  clearSelection(what: "values" | "formats" | "all" = "values") {
    if (this.readOnly) return;
    this.model.clear(this.sheetId, this.sel.ranges, what);
  }

  /** Rellena `target` a partir de `src` (asa de relleno): series numéricas, fechas o copia. */
  fill(src: Rect, target: Rect) {
    if (this.readOnly) return;
    const v = this.view;
    const entries: CellEntry[] = [];
    const down = target.r2 > src.r2;
    const up = target.r1 < src.r1;
    const right = target.c2 > src.c2;
    const vertical = down || up;
    const lines = vertical ? src.c2 - src.c1 + 1 : src.r2 - src.r1 + 1;
    for (let i = 0; i < lines; i++) {
      // Valores de origen en la dirección del relleno.
      const seq: { r: number; c: number }[] = [];
      if (vertical) for (let r = src.r1; r <= src.r2; r++) seq.push({ r, c: src.c1 + i });
      else for (let c = src.c1; c <= src.c2; c++) seq.push({ r: src.r1 + i, c });
      const raws = seq.map((p) => v.raw(p.r, p.c));
      const nums = raws.map((x) => (typeof x === "number" ? x : null));
      const allNum = nums.every((x) => x !== null);
      // Serie: números (paso = diferencia media) o texto con número final («Semana 1»).
      let step = 0;
      if (allNum && nums.length >= 2) step = ((nums[nums.length - 1] as number) - (nums[0] as number)) / (nums.length - 1);
      else if (allNum && nums.length === 1) step = 0;
      const textSeries = raws.map((x) => (typeof x === "string" && !x.startsWith("=") ? /^(.*?)(\d+)$/.exec(x) : null));
      const allTextNum = textSeries.every((m) => m) && seq.length >= 1 && textSeries.length > 0 && raws.length >= 2;
      const count = vertical ? (down ? target.r2 - src.r2 : src.r1 - target.r1) : right ? target.c2 - src.c2 : src.c1 - target.c1;
      const n = seq.length;
      for (let k = 1; k <= count; k++) {
        const forward = down || right;
        const srcIdx = forward ? (k - 1) % n : n - 1 - ((k - 1) % n);
        const sp = seq[srcIdx];
        const dst = vertical ? { r: forward ? src.r2 + k : src.r1 - k, c: sp.c } : { r: sp.r, c: forward ? src.c2 + k : src.c1 - k };
        const raw = raws[srcIdx];
        let out: CellEntry["raw"] = raw ?? null;
        if (typeof raw === "string" && raw.startsWith("=")) out = moveFormula(raw, dst.r - sp.r, dst.c - sp.c);
        else if (allNum && nums.length >= 2) {
          const base = forward ? (nums[n - 1] as number) : (nums[0] as number);
          out = parseFloat((base + (forward ? step : -step) * k).toPrecision(15));
        } else if (allTextNum) {
          const last = textSeries[forward ? n - 1 : 0]!;
          const nStep = n >= 2 ? (Number(textSeries[n - 1]![2]) - Number(textSeries[0]![2])) / (n - 1) || 1 : 1;
          const num = Number(last[2]) + (forward ? nStep : -nStep) * k;
          out = `${last[1]}${num < 0 ? num : String(num).padStart(last[2].length, "0")}`;
        }
        entries.push({ r: dst.r, c: dst.c, raw: out, style: v.ownStyle(sp.r, sp.c) ?? null });
      }
    }
    this.model.setCells(this.sheetId, entries);
    this.selectRect({ r1: Math.min(src.r1, target.r1), c1: Math.min(src.c1, target.c1), r2: Math.max(src.r2, target.r2), c2: Math.max(src.c2, target.c2) }, this.sel.active);
  }

  /** Ctrl+D / Ctrl+R: copia la primera fila/columna de la selección. */
  fillDownRight(dir: "down" | "right") {
    const rect = this.range;
    if (dir === "down" && rect.r2 > rect.r1) this.fillCopy({ ...rect, r2: rect.r1 }, rect);
    else if (dir === "down" && rect.r1 > 0) this.fillCopy({ ...rect, r1: rect.r1 - 1, r2: rect.r1 - 1 }, rect);
    if (dir === "right" && rect.c2 > rect.c1) this.fillCopy({ ...rect, c2: rect.c1 }, rect);
    else if (dir === "right" && rect.c1 > 0) this.fillCopy({ ...rect, c1: rect.c1 - 1, c2: rect.c1 - 1 }, rect);
  }

  private fillCopy(src: Rect, target: Rect) {
    const v = this.view;
    const entries: CellEntry[] = [];
    for (let r = target.r1; r <= target.r2; r++)
      for (let c = target.c1; c <= target.c2; c++) {
        const sr = src.r1 + ((r - target.r1) % (src.r2 - src.r1 + 1));
        const sc = src.c1 + ((c - target.c1) % (src.c2 - src.c1 + 1));
        if (sr === r && sc === c) continue;
        const raw = v.raw(sr, sc);
        entries.push({ r, c, raw: typeof raw === "string" && raw.startsWith("=") ? moveFormula(raw, r - sr, c - sc) : (raw ?? null), style: v.ownStyle(sr, sc) ?? null });
      }
    this.model.setCells(this.sheetId, entries);
  }

  // ---------- Portapapeles ----------

  /** Copia la selección: devuelve texto y HTML para el portapapeles del sistema. */
  copy(cut = false): { text: string; html: string } | null {
    const rect = this.range;
    const v = this.view;
    const used = v.usedBounds();
    const r2 = Math.min(rect.r2, Math.max(rect.r1, used.rows - 1));
    const c2 = Math.min(rect.c2, Math.max(rect.c1, used.cols - 1));
    const cells: ClipCell[][] = [];
    for (let r = rect.r1; r <= r2; r++) {
      if (v.isFilterHidden(r)) continue;
      const row: ClipCell[] = [];
      for (let c = rect.c1; c <= c2; c++) {
        const style = v.style(r, c);
        const d = v.display(r, c, style);
        row.push({ raw: v.raw(r, c), style: v.ownStyle(r, c), text: d.text });
      }
      cells.push(row);
    }
    const id = Math.random().toString(36).slice(2);
    setInternalClip({ id, sheet: this.sheetId, r1: rect.r1, c1: rect.c1, cells, cut });
    this.clipMark = { sheet: this.sheetId, rect: { r1: rect.r1, c1: rect.c1, r2, c2 }, cut };
    this.changed();
    return { text: toTSV(cells.map((r) => r.map((c) => c.text))), html: toHTML(cells, id) };
  }

  /** Pega desde el portapapeles. `valuesOnly` = pegar solo valores. */
  paste(data: { text?: string; html?: string }, valuesOnly = false) {
    if (this.readOnly) return;
    const at = { r: this.range.r1, c: this.range.c1 };
    const internal = getInternalClip();
    // Tablas HTML enormes (p. ej. 50 000 filas): el TSV es mucho más rápido de analizar.
    const htmlOk = data.html && (data.html.length < 1_500_000 || (internal && data.html.includes(`data-rustmail-clip="${internal.id}"`)));
    const parsedHtml = htmlOk && data.html ? (internal && data.html.includes(`data-rustmail-clip="${internal.id}"`) ? { clipId: internal.id, rows: [] } : parseHTMLTable(data.html)) : null;
    const entries: CellEntry[] = [];
    if (internal && parsedHtml?.clipId === internal.id) {
      const rows = internal.cells.length;
      const cols = internal.cells[0]?.length ?? 0;
      // Pegar repetido si la selección es múltiplo del tamaño copiado.
      const rect = this.range;
      const reps = { r: Math.max(1, Math.floor((rect.r2 - rect.r1 + 1) / rows)), c: Math.max(1, Math.floor((rect.c2 - rect.c1 + 1) / cols)) };
      for (let rr = 0; rr < reps.r; rr++)
        for (let cc = 0; cc < reps.c; cc++)
          internal.cells.forEach((row, i) =>
            row.forEach((cell, j) => {
              const r = at.r + rr * rows + i;
              const c = at.c + cc * cols + j;
              let raw = cell.raw ?? null;
              if (valuesOnly) {
                const val = this.model.view(internal.sheet)?.value(internal.r1 + i, internal.c1 + j);
                raw = val === null || val === undefined || typeof val === "object" ? (raw && typeof raw === "string" && raw.startsWith("=") ? null : raw) : (val as Scalar as string | number | boolean);
              } else if (typeof raw === "string" && raw.startsWith("=") && !internal.cut) raw = moveFormula(raw, r - (internal.r1 + i), c - (internal.c1 + j));
              entries.push(valuesOnly ? { r, c, raw } : { r, c, raw, style: cell.style ?? null });
            }),
          );
      if (internal.cut && !valuesOnly) {
        const src = this.model.view(internal.sheet);
        if (src) {
          const clearRect = { r1: internal.r1, c1: internal.c1, r2: internal.r1 + rows - 1, c2: internal.c1 + cols - 1 };
          const dest = { r1: at.r, c1: at.c, r2: at.r + rows - 1, c2: at.c + cols - 1 };
          this.model.tx(() => {
            const clears: CellEntry[] = [];
            for (let r = clearRect.r1; r <= clearRect.r2; r++)
              for (let c = clearRect.c1; c <= clearRect.c2; c++) {
                const inDest = internal.sheet === this.sheetId && r >= dest.r1 && r <= dest.r2 && c >= dest.c1 && c <= dest.c2;
                if (!inDest) clears.push({ r, c, raw: null, style: null });
              }
            this.model.setCells(internal.sheet, clears, { noTx: true });
            this.model.setCells(this.sheetId, entries, { noTx: true });
          });
          setInternalClip(null);
          this.clipMark = null;
          this.selectRect(dest);
          return;
        }
      }
      this.model.setCells(this.sheetId, entries);
      this.selectRect({ r1: at.r, c1: at.c, r2: at.r + rows * reps.r - 1, c2: at.c + cols * reps.c - 1 });
      return;
    }
    let rows: { text: string; style?: Style }[][];
    if (parsedHtml && parsedHtml.rows.length) rows = parsedHtml.rows;
    else if (data.text !== undefined) {
      const t = data.text.replace(/\r?\n$/, "");
      rows = parseDelimited(t, "\t").map((r) => r.map((text) => ({ text })));
    } else return;
    const loc = this.model.formulaLocale;
    const maxCols = rows.reduce((m, r) => Math.max(m, r.length), 0);
    for (let i = 0; i < rows.length; i++) {
      const row = rows[i];
      for (let j = 0; j < row.length; j++) {
        const cell = row[j];
        const p = parseInput(cell.text, loc);
        const style: Style | undefined = cell.style || p.nf ? { ...(cell.style ?? {}), ...(p.nf ? { nf: p.nf } : {}) } : undefined;
        entries.push(valuesOnly || !style ? { r: at.r + i, c: at.c + j, raw: p.raw } : { r: at.r + i, c: at.c + j, raw: p.raw, style });
      }
    }
    this.model.setCells(this.sheetId, entries);
    this.selectRect({ r1: at.r, c1: at.c, r2: at.r + rows.length - 1, c2: at.c + Math.max(0, maxCols - 1) });
  }

  // ---------- Formato ----------

  styleOfActive(): Style {
    return this.view.style(this.sel.active.r, this.sel.active.c);
  }

  patchStyle(patch: Partial<Style> | ((s: Style) => Style)) {
    if (this.readOnly) return;
    this.model.patchStyle(this.sheetId, this.sel.ranges, patch);
  }

  toggleStyle(key: "b" | "i" | "u" | "st") {
    const on = !this.styleOfActive()[key];
    this.patchStyle({ [key]: on ? true : undefined });
  }
}
