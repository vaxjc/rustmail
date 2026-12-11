// Motor de cálculo: almacén por hoja, grafo de dependencias, recálculo incremental en orden
// topológico, detección de ciclos (#CICLO!) y desbordamiento de matrices (#¡DESBORDAMIENTO!).

import { key, keyCol, keyRow, MAX_COLS, MAX_ROWS } from "./address";
import { formatValue } from "./format";
import { getFunction, resolveFunction } from "./functions";
import { broadcast, compare, scalar, toNum, toStr, type Ctx } from "./functions/helpers";
import { LOCALE_EN, tokenize, type RefInfo } from "./lexer";
import { parseFormula, ParseError, walkFns, walkRefs, type Node } from "./parser";
import { Arr, err, FormulaError, isError, isMatrix, isRef, RefValue, type Matrix, type Scalar, type Value } from "./values";

/** Lo que guarda una celda: número, texto, lógico o fórmula («=...», en forma canónica). */
export type Raw = number | string | boolean | null;

interface Area {
  sheet: string;
  r1: number;
  c1: number;
  r2: number;
  c2: number;
}

export interface FormulaCell {
  sheet: string;
  r: number;
  c: number;
  text: string;
  ast: Node | null;
  error?: FormulaError;
  areas: Area[];
  names: string[];
  /** Usa hojas que (aún) no existen. */
  unresolved: boolean;
  volatile: boolean;
  value: Scalar;
  /** Resultado matricial que desborda (incluye la celda ancla en [0][0]). */
  array: Matrix | null;
  spillRows: number;
  spillCols: number;
  /** Tamaño del desbordamiento que se intentó y quedó bloqueado. */
  blocked: { rows: number; cols: number } | null;
}

interface RangeDep {
  area: Area;
  f: FormulaCell;
}

const BLOCK = 64;
const BIG_BLOCKS = 32;

class SheetStore {
  cells = new Map<number, Raw>();
  formulas = new Map<number, FormulaCell>();
  /** Celda cubierta por un desbordamiento → ancla. */
  spill = new Map<number, number>();
  cellDeps = new Map<number, Set<FormulaCell>>();
  blockDeps = new Map<number, Set<RangeDep>>();
  bigDeps = new Set<RangeDep>();
  /** Fórmulas cuyo desbordamiento está bloqueado. */
  blocked = new Set<FormulaCell>();
  maxRow = -1;
  maxCol = -1;
  constructor(
    public id: string,
    public name: string,
  ) {}
  touch(r: number, c: number) {
    if (r > this.maxRow) this.maxRow = r;
    if (c > this.maxCol) this.maxCol = c;
  }
}

export interface EngineOptions {
  decimal?: "." | ",";
  lang?: "es" | "en";
  now?: () => Date;
}

type Pos = { s: SheetStore; k: number };

export class Engine {
  private sheets = new Map<string, SheetStore>();
  private order: string[] = [];
  private names = new Map<string, string>();
  private nameUsers = new Map<string, Set<FormulaCell>>();
  private unresolved = new Set<FormulaCell>();
  private volatiles = new Set<FormulaCell>();
  private pending: Pos[] = [];
  private pendingFormulas = new Set<FormulaCell>();
  private listeners = new Set<() => void>();
  decimal: "." | ",";
  lang: "es" | "en";
  now: () => Date;
  /** Sube con cada recálculo (para repintar). */
  version = 0;
  /** Estadísticas del último recálculo (pruebas y depuración). */
  lastRecalc = { evaluated: 0, cycles: 0, waves: 0 };

  constructor(opts: EngineOptions = {}) {
    this.decimal = opts.decimal ?? ",";
    this.lang = opts.lang ?? "es";
    this.now = opts.now ?? (() => new Date());
  }

  onChange(fn: () => void) {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  // ---------- Hojas ----------

  addSheet(id: string, name: string, index = this.order.length) {
    if (this.sheets.has(id)) return;
    this.sheets.set(id, new SheetStore(id, name));
    this.order.splice(index, 0, id);
    this.retryUnresolved();
  }

  renameSheet(id: string, name: string) {
    const s = this.sheets.get(id);
    if (!s || s.name === name) return;
    s.name = name;
    // Las fórmulas que nombraban la hoja por su nombre anterior se re-resuelven.
    for (const st of this.sheets.values()) for (const f of st.formulas.values()) if (f.areas.some((a) => a.sheet === id) || f.unresolved) this.reRegister(f);
  }

  removeSheet(id: string) {
    const s = this.sheets.get(id);
    if (!s) return;
    for (const f of s.formulas.values()) this.unregister(f);
    this.sheets.delete(id);
    this.order = this.order.filter((x) => x !== id);
    for (const st of this.sheets.values()) for (const f of st.formulas.values()) if (f.areas.some((a) => a.sheet === id)) this.reRegister(f);
  }

  setOrder(ids: string[]) {
    this.order = ids.filter((id) => this.sheets.has(id));
  }

  sheetIds() {
    return [...this.order];
  }

  sheetIdByName(name: string): string | undefined {
    const low = name.toLowerCase();
    for (const s of this.sheets.values()) if (s.name.toLowerCase() === low) return s.id;
    return undefined;
  }

  sheetNameOf(id: string): string {
    return this.sheets.get(id)?.name ?? "";
  }

  usedRange(id: string): { rows: number; cols: number } {
    const s = this.sheets.get(id);
    return s ? { rows: s.maxRow + 1, cols: s.maxCol + 1 } : { rows: 0, cols: 0 };
  }

  // ---------- Nombres ----------

  defineName(name: string, refText: string) {
    const up = name.toUpperCase();
    this.names.set(up, refText);
    const users = this.nameUsers.get(up);
    if (users) for (const f of [...users]) this.reRegister(f);
  }

  removeName(name: string) {
    const up = name.toUpperCase();
    this.names.delete(up);
    const users = this.nameUsers.get(up);
    if (users) for (const f of [...users]) this.reRegister(f);
  }

  getNames(): [string, string][] {
    return [...this.names.entries()];
  }

  // ---------- Celdas ----------

  setCell(sheet: string, r: number, c: number, raw: Raw | undefined) {
    const s = this.sheets.get(sheet);
    if (!s) return;
    const k = key(r, c);
    const old = s.formulas.get(k);
    if (old) {
      this.unregister(old);
      s.blocked.delete(old);
      for (const fk of this.clearSpill(s, old)) this.pending.push({ s, k: fk });
      s.formulas.delete(k);
    }
    if (raw === null || raw === undefined || raw === "") s.cells.delete(k);
    else {
      s.cells.set(k, raw);
      s.touch(r, c);
      if (typeof raw === "string" && raw.startsWith("=") && raw.length > 1) {
        const f = this.makeFormula(s, r, c, raw);
        s.formulas.set(k, f);
        this.register(f);
        this.pendingFormulas.add(f);
      }
    }
    this.pending.push({ s, k });
  }

  /** Vacía una hoja y la vuelve a llenar (tras insertar o borrar filas o columnas). */
  loadSheet(sheet: string, cells: Iterable<[number, number, Raw]>) {
    const s = this.sheets.get(sheet);
    if (!s) return;
    for (const f of s.formulas.values()) this.unregister(f);
    const fresh = new SheetStore(s.id, s.name);
    this.sheets.set(sheet, fresh);
    // Las fórmulas de otras hojas que apuntaban aquí siguen registradas en el almacén viejo: re-registrar.
    for (const st of this.sheets.values()) {
      if (st === fresh) continue;
      for (const f of st.formulas.values()) if (f.areas.some((a) => a.sheet === sheet)) this.reRegister(f);
    }
    for (const [r, c, raw] of cells) {
      if (raw === null || raw === "") continue;
      const k = key(r, c);
      fresh.cells.set(k, raw);
      fresh.touch(r, c);
      if (typeof raw === "string" && raw.startsWith("=") && raw.length > 1) {
        const f = this.makeFormula(fresh, r, c, raw);
        fresh.formulas.set(k, f);
        this.register(f);
      }
    }
    this.markAllDirty();
  }

  getRaw(sheet: string, r: number, c: number): Raw {
    return this.sheets.get(sheet)?.cells.get(key(r, c)) ?? null;
  }

  isFormula(sheet: string, r: number, c: number): boolean {
    return !!this.sheets.get(sheet)?.formulas.has(key(r, c));
  }

  getFormula(sheet: string, r: number, c: number): FormulaCell | undefined {
    return this.sheets.get(sheet)?.formulas.get(key(r, c));
  }

  /** Valor calculado de una celda (incluidas las celdas cubiertas por un desbordamiento). */
  getValue(sheet: string, r: number, c: number): Scalar {
    const s = this.sheets.get(sheet);
    if (!s) return err("#REF!");
    return this.read(s, r, c);
  }

  /** Ancla del desbordamiento que cubre la celda (si la hay). */
  spillAnchor(sheet: string, r: number, c: number): { r: number; c: number } | null {
    const s = this.sheets.get(sheet);
    const a = s?.spill.get(key(r, c));
    return a === undefined ? null : { r: keyRow(a), c: keyCol(a) };
  }

  /** Recorre las celdas con contenido de una hoja. */
  *cellsOf(sheet: string): Generator<[number, number, Raw]> {
    const s = this.sheets.get(sheet);
    if (!s) return;
    for (const [k, v] of s.cells) yield [keyRow(k), keyCol(k), v];
  }

  /** Fórmulas de una hoja. */
  *formulasOf(sheet: string): Generator<FormulaCell> {
    const s = this.sheets.get(sheet);
    if (s) yield* s.formulas.values();
  }

  /** Evalúa una fórmula suelta como si estuviera en (r, c), sin registrarla (formato condicional). */
  evaluateAt(sheet: string, r: number, c: number, text: string): Scalar {
    let ast = this.adhoc.get(text);
    if (ast === undefined) {
      try {
        ast = parseFormula(text, LOCALE_EN, resolveFunction);
      } catch {
        ast = null;
      }
      if (this.adhoc.size > 500) this.adhoc.clear();
      this.adhoc.set(text, ast);
    }
    if (!ast) return err("#NAME?");
    const f = { sheet, r, c } as FormulaCell;
    try {
      let v = this.evalNode(ast, this.ctxFor(f));
      if (isRef(v)) v = v.get(0, 0);
      return isMatrix(v) ? v.get(0, 0) : v;
    } catch {
      return err("#VALUE!");
    }
  }
  private adhoc = new Map<string, Node | null>();

  private read(s: SheetStore, r: number, c: number): Scalar {
    const k = key(r, c);
    const f = s.formulas.get(k);
    if (f) return f.value;
    const a = s.spill.get(k);
    if (a !== undefined) {
      const af = s.formulas.get(a);
      if (af?.array) {
        const v = af.array.get(r - keyRow(a), c - keyCol(a));
        return v === null ? null : v;
      }
    }
    const raw = s.cells.get(k);
    if (raw === undefined) return null;
    if (typeof raw === "string" && raw.startsWith("'")) return raw.slice(1);
    return raw;
  }

  // ---------- Registro de dependencias ----------

  private makeFormula(s: SheetStore, r: number, c: number, text: string): FormulaCell {
    const f: FormulaCell = { sheet: s.id, r, c, text, ast: null, areas: [], names: [], unresolved: false, volatile: false, value: null, array: null, spillRows: 1, spillCols: 1, blocked: null };
    try {
      f.ast = parseFormula(text, LOCALE_EN, resolveFunction);
    } catch (e) {
      f.error = err(e instanceof ParseError ? "#NAME?" : "#VALUE!", e instanceof Error ? e.message : String(e));
      f.value = f.error;
    }
    return f;
  }

  private collect(f: FormulaCell) {
    f.areas = [];
    f.names = [];
    f.unresolved = false;
    f.volatile = false;
    if (!f.ast) return;
    walkRefs(
      f.ast,
      (ref) => {
        const a = this.areaOf(ref, f.sheet);
        if (a) f.areas.push(a);
        else f.unresolved = true;
      },
      (name) => {
        const up = name.toUpperCase();
        f.names.push(up);
        const text = this.names.get(up);
        if (!text) return;
        const ref = this.parseRefText(text);
        if (ref) {
          const a = this.areaOf(ref, f.sheet);
          if (a) f.areas.push(a);
        }
      },
    );
    walkFns(f.ast, (name) => {
      if (getFunction(name)?.volatile) f.volatile = true;
    });
  }

  private register(f: FormulaCell) {
    this.collect(f);
    for (const a of f.areas) this.addDep(a, f);
    for (const n of f.names) {
      let set = this.nameUsers.get(n);
      if (!set) this.nameUsers.set(n, (set = new Set()));
      set.add(f);
    }
    if (f.unresolved) this.unresolved.add(f);
    if (f.volatile) this.volatiles.add(f);
  }

  private unregister(f: FormulaCell) {
    for (const a of f.areas) this.removeDep(a, f);
    for (const n of f.names) this.nameUsers.get(n)?.delete(f);
    this.unresolved.delete(f);
    this.volatiles.delete(f);
  }

  private reRegister(f: FormulaCell) {
    this.unregister(f);
    this.register(f);
    this.pendingFormulas.add(f);
  }

  private retryUnresolved() {
    for (const f of [...this.unresolved]) this.reRegister(f);
  }

  private addDep(a: Area, f: FormulaCell) {
    const s = this.sheets.get(a.sheet);
    if (!s) return;
    if (a.r1 === a.r2 && a.c1 === a.c2) {
      const k = key(a.r1, a.c1);
      let set = s.cellDeps.get(k);
      if (!set) s.cellDeps.set(k, (set = new Set()));
      set.add(f);
      return;
    }
    const dep: RangeDep = { area: a, f };
    const b1 = Math.floor(a.r1 / BLOCK);
    const b2 = Math.floor(a.r2 / BLOCK);
    if (b2 - b1 >= BIG_BLOCKS) {
      s.bigDeps.add(dep);
      return;
    }
    for (let b = b1; b <= b2; b++) {
      let set = s.blockDeps.get(b);
      if (!set) s.blockDeps.set(b, (set = new Set()));
      set.add(dep);
    }
  }

  private removeDep(a: Area, f: FormulaCell) {
    const s = this.sheets.get(a.sheet);
    if (!s) return;
    if (a.r1 === a.r2 && a.c1 === a.c2) {
      const k = key(a.r1, a.c1);
      const set = s.cellDeps.get(k);
      if (set) {
        set.delete(f);
        if (!set.size) s.cellDeps.delete(k);
      }
      return;
    }
    const b1 = Math.floor(a.r1 / BLOCK);
    const b2 = Math.floor(a.r2 / BLOCK);
    if (b2 - b1 >= BIG_BLOCKS) {
      for (const d of s.bigDeps) if (d.f === f && d.area === a) s.bigDeps.delete(d);
      return;
    }
    for (let b = b1; b <= b2; b++) {
      const set = s.blockDeps.get(b);
      if (!set) continue;
      for (const d of set) if (d.f === f && d.area === a) set.delete(d);
      if (!set.size) s.blockDeps.delete(b);
    }
  }

  /** Fórmulas que dependen de una celda. */
  private dependents(s: SheetStore, r: number, c: number, out: (f: FormulaCell) => void) {
    const direct = s.cellDeps.get(key(r, c));
    if (direct) for (const f of direct) out(f);
    const block = s.blockDeps.get(Math.floor(r / BLOCK));
    if (block)
      for (const d of block) {
        const a = d.area;
        if (r >= a.r1 && r <= a.r2 && c >= a.c1 && c <= a.c2) out(d.f);
      }
    for (const d of s.bigDeps) {
      const a = d.area;
      if (r >= a.r1 && r <= a.r2 && c >= a.c1 && c <= a.c2) out(d.f);
    }
  }

  private areaOf(ref: RefInfo, current: string): Area | null {
    let sheet = current;
    if (ref.sheet !== undefined) {
      const id = this.sheetIdByName(ref.sheet);
      if (!id) return null;
      sheet = id;
    }
    if (ref.invalid) return null;
    const { a, b } = ref;
    if (ref.kind === "cols") return { sheet, r1: 0, r2: MAX_ROWS - 1, c1: Math.min(a.col, b.col), c2: Math.max(a.col, b.col) };
    if (ref.kind === "rows") return { sheet, c1: 0, c2: MAX_COLS - 1, r1: Math.min(a.row, b.row), r2: Math.max(a.row, b.row) };
    return { sheet, r1: Math.min(a.row, b.row), r2: Math.max(a.row, b.row), c1: Math.min(a.col, b.col), c2: Math.max(a.col, b.col) };
  }

  private parseRefText(text: string): RefInfo | null {
    const t = text.startsWith("=") ? text.slice(1) : text;
    const toks = tokenize(t.trim(), LOCALE_EN).filter((x) => x.t !== "ws");
    if (toks.length === 1 && toks[0].t === "ref") return toks[0].ref;
    return null;
  }

  // ---------- Recálculo ----------

  private markAllDirty() {
    for (const s of this.sheets.values()) for (const f of s.formulas.values()) this.pendingFormulas.add(f);
  }

  /** Recalcula todo (tras cargar el libro o cambiar la configuración regional). */
  recalcAll() {
    this.markAllDirty();
    this.recalc();
  }

  /** Procesa los cambios pendientes. Devuelve cuántas fórmulas se evaluaron. */
  recalc(): number {
    let total = 0;
    let waves = 0;
    let cycles = 0;
    let positions = this.pending;
    let seeds = new Set(this.pendingFormulas);
    for (const f of this.volatiles) seeds.add(f);
    this.pending = [];
    this.pendingFormulas.clear();
    while ((positions.length || seeds.size) && waves < 20) {
      waves++;
      const res = this.wave(positions, seeds);
      total += res.evaluated;
      cycles += res.cycles;
      positions = res.spillChanges;
      seeds = new Set();
    }
    this.lastRecalc = { evaluated: total, cycles, waves };
    this.version++;
    for (const l of this.listeners) l();
    return total;
  }

  private wave(positions: Pos[], seeds: Set<FormulaCell>) {
    const dirty = new Set<FormulaCell>();
    const succ = new Map<FormulaCell, Set<FormulaCell>>();
    const indeg = new Map<FormulaCell, number>();
    const selfLoop = new Set<FormulaCell>();
    const queue: { s: SheetStore; r: number; c: number; from: FormulaCell | null }[] = [];

    const visitFormula = (f: FormulaCell) => {
      if (dirty.has(f)) return;
      dirty.add(f);
      indeg.set(f, indeg.get(f) ?? 0);
      const s = this.sheets.get(f.sheet);
      if (!s) return;
      queue.push({ s, r: f.r, c: f.c, from: f });
      // Celdas de su desbordamiento (actual o bloqueado): quien las lea depende de f.
      const rows = Math.max(f.spillRows, f.blocked?.rows ?? 1);
      const cols = Math.max(f.spillCols, f.blocked?.cols ?? 1);
      if (rows > 1 || cols > 1)
        for (let i = 0; i < rows; i++) for (let j = 0; j < cols; j++) if (i || j) queue.push({ s, r: f.r + i, c: f.c + j, from: f });
    };

    for (const f of seeds) if (this.sheets.get(f.sheet)?.formulas.get(key(f.r, f.c)) === f) visitFormula(f);
    for (const p of positions) {
      const r = keyRow(p.k);
      const c = keyCol(p.k);
      const f = p.s.formulas.get(p.k);
      if (f) visitFormula(f);
      queue.push({ s: p.s, r, c, from: null });
      // Escribir dentro (o al lado) de un desbordamiento: el ancla debe recalcularse.
      const anchor = p.s.spill.get(p.k);
      if (anchor !== undefined) {
        const af = p.s.formulas.get(anchor);
        if (af) visitFormula(af);
      }
      for (const af of this.blockedAnchorsAt(p.s, r, c)) visitFormula(af);
    }

    for (let qi = 0; qi < queue.length; qi++) {
      const { s, r, c, from } = queue[qi];
      this.dependents(s, r, c, (d) => {
        if (from) {
          if (from === d) {
            selfLoop.add(d);
            return;
          }
          let set = succ.get(from);
          if (!set) succ.set(from, (set = new Set()));
          if (!set.has(d)) {
            set.add(d);
            indeg.set(d, (indeg.get(d) ?? 0) + 1);
          }
        }
        visitFormula(d);
      });
    }

    // Kahn + detección de ciclos con Tarjan sobre lo que quede.
    const ready: FormulaCell[] = [];
    for (const f of dirty) if ((indeg.get(f) ?? 0) === 0 && !selfLoop.has(f)) ready.push(f);
    const done = new Set<FormulaCell>();
    const spillChanges: Pos[] = [];
    let evaluated = 0;
    let cycles = 0;
    const release = (f: FormulaCell) => {
      const ss = succ.get(f);
      if (!ss) return;
      for (const d of ss) {
        const n = (indeg.get(d) ?? 0) - 1;
        indeg.set(d, n);
        if (n === 0 && !done.has(d) && !selfLoop.has(d)) ready.push(d);
      }
    };
    for (;;) {
      while (ready.length) {
        const f = ready.pop()!;
        if (done.has(f)) continue;
        done.add(f);
        this.evaluate(f, spillChanges);
        evaluated++;
        release(f);
      }
      if (done.size >= dirty.size) break;
      const rest = [...dirty].filter((f) => !done.has(f));
      const cyc = this.cyclic(rest, succ, selfLoop, done);
      if (!cyc.size) {
        // No debería pasar; evaluar lo pendiente en cualquier orden.
        for (const f of rest) {
          done.add(f);
          this.evaluate(f, spillChanges);
          evaluated++;
        }
        break;
      }
      for (const f of cyc) {
        done.add(f);
        cycles++;
        this.setCycle(f, spillChanges);
      }
      for (const f of cyc) release(f);
      // Lo que dependa solo de ciclos ya puede evaluarse (verá #CICLO!).
      for (const f of rest) if (!done.has(f) && (indeg.get(f) ?? 0) <= 0 && !selfLoop.has(f)) ready.push(f);
    }
    return { evaluated, cycles, spillChanges };
  }

  /** Miembros de componentes fuertemente conexos con ciclo (Tarjan iterativo). */
  private cyclic(nodes: FormulaCell[], succ: Map<FormulaCell, Set<FormulaCell>>, selfLoop: Set<FormulaCell>, done: Set<FormulaCell>): Set<FormulaCell> {
    const inSet = new Set(nodes);
    const index = new Map<FormulaCell, number>();
    const low = new Map<FormulaCell, number>();
    const onStack = new Set<FormulaCell>();
    const stack: FormulaCell[] = [];
    const out = new Set<FormulaCell>();
    let idx = 0;
    for (const start of nodes) {
      if (index.has(start)) continue;
      const work: { v: FormulaCell; it: Iterator<FormulaCell> }[] = [];
      const push = (v: FormulaCell) => {
        index.set(v, idx);
        low.set(v, idx);
        idx++;
        stack.push(v);
        onStack.add(v);
        work.push({ v, it: (succ.get(v) ?? new Set<FormulaCell>()).values() });
      };
      push(start);
      while (work.length) {
        const top = work[work.length - 1];
        const n = top.it.next();
        if (!n.done) {
          const w = n.value;
          if (!inSet.has(w) || done.has(w)) continue;
          if (!index.has(w)) push(w);
          else if (onStack.has(w)) low.set(top.v, Math.min(low.get(top.v)!, index.get(w)!));
          continue;
        }
        work.pop();
        if (work.length) {
          const parent = work[work.length - 1].v;
          low.set(parent, Math.min(low.get(parent)!, low.get(top.v)!));
        }
        if (low.get(top.v) === index.get(top.v)) {
          const comp: FormulaCell[] = [];
          let w: FormulaCell;
          do {
            w = stack.pop()!;
            onStack.delete(w);
            comp.push(w);
          } while (w !== top.v);
          if (comp.length > 1 || selfLoop.has(comp[0])) for (const x of comp) out.add(x);
        }
      }
    }
    return out;
  }

  private setCycle(f: FormulaCell, spillChanges: Pos[]) {
    const s = this.sheets.get(f.sheet)!;
    const changed = this.clearSpill(s, f);
    f.value = err("#CYCLE!");
    f.array = null;
    f.blocked = null;
    s.blocked.delete(f);
    for (const k of changed) spillChanges.push({ s, k });
  }

  /** Anclas cuyo desbordamiento bloqueado cubre (r, c). */
  private blockedAnchorsAt(s: SheetStore, r: number, c: number): FormulaCell[] {
    const out: FormulaCell[] = [];
    for (const f of s.blocked)
      if (f.blocked && r >= f.r && c >= f.c && r < f.r + f.blocked.rows && c < f.c + f.blocked.cols && (r !== f.r || c !== f.c)) out.push(f);
    return out;
  }

  /** Quita el desbordamiento de una fórmula; devuelve las claves liberadas. */
  private clearSpill(s: SheetStore, f: FormulaCell): number[] {
    const freed: number[] = [];
    if (f.spillRows > 1 || f.spillCols > 1) {
      const anchor = key(f.r, f.c);
      for (let i = 0; i < f.spillRows; i++)
        for (let j = 0; j < f.spillCols; j++) {
          if (!i && !j) continue;
          const k = key(f.r + i, f.c + j);
          if (s.spill.get(k) === anchor) {
            s.spill.delete(k);
            freed.push(k);
          }
        }
    }
    f.spillRows = 1;
    f.spillCols = 1;
    return freed;
  }

  private evaluate(f: FormulaCell, spillChanges: Pos[]) {
    const s = this.sheets.get(f.sheet);
    if (!s) return;
    let result: Value;
    if (f.error) result = f.error;
    else {
      try {
        const ctx = this.ctxFor(f);
        result = this.evalNode(f.ast!, ctx);
      } catch (e) {
        result = err("#VALUE!", e instanceof Error ? e.message : String(e));
      }
    }
    const prevRows = f.spillRows;
    const prevCols = f.spillCols;
    const prevArray = f.array;
    f.blocked = null;
    s.blocked.delete(f);
    if (isRef(result) && result.isCell) {
      const v = result.get(0, 0);
      result = v === null ? 0 : v;
    }
    if (isMatrix(result)) {
      const m = isRef(result) ? materialize(result) : result;
      if (m.rows === 0 || m.cols === 0) {
        this.clearSpillAndReport(s, f, spillChanges);
        f.value = err("#CALC!");
        f.array = null;
      } else if (m.rows === 1 && m.cols === 1) {
        this.clearSpillAndReport(s, f, spillChanges);
        const v = m.get(0, 0);
        f.value = v === null ? 0 : v;
        f.array = null;
      } else {
        // ¿Cabe? Todas las celdas (menos el ancla) deben estar vacías y libres.
        const anchor = key(f.r, f.c);
        let blocked = false;
        if (f.r + m.rows > MAX_ROWS || f.c + m.cols > MAX_COLS) blocked = true;
        for (let i = 0; i < m.rows && !blocked; i++)
          for (let j = 0; j < m.cols; j++) {
            if (!i && !j) continue;
            const k = key(f.r + i, f.c + j);
            if (s.cells.has(k)) {
              blocked = true;
              break;
            }
            const owner = s.spill.get(k);
            if (owner !== undefined && owner !== anchor) {
              blocked = true;
              break;
            }
          }
        const freed = this.clearSpill(s, f);
        if (blocked) {
          f.value = err("#SPILL!");
          f.array = null;
          f.blocked = { rows: m.rows, cols: m.cols };
          s.blocked.add(f);
          for (const k of freed) spillChanges.push({ s, k });
        } else {
          const newKeys = new Set<number>();
          for (let i = 0; i < m.rows; i++)
            for (let j = 0; j < m.cols; j++) {
              if (!i && !j) continue;
              const k = key(f.r + i, f.c + j);
              s.spill.set(k, anchor);
              newKeys.add(k);
            }
          f.spillRows = m.rows;
          f.spillCols = m.cols;
          f.array = m;
          const v0 = m.get(0, 0);
          f.value = v0 === null ? 0 : v0;
          s.touch(f.r + m.rows - 1, f.c + m.cols - 1);
          // Cambios de forma: avisar a quien lea las celdas liberadas o nuevas.
          if (prevRows !== m.rows || prevCols !== m.cols || !prevArray) {
            for (const k of freed) if (!newKeys.has(k)) spillChanges.push({ s, k });
            for (const k of newKeys) spillChanges.push({ s, k });
          }
        }
      }
    } else {
      this.clearSpillAndReport(s, f, spillChanges);
      f.value = result as Scalar;
      f.array = null;
    }
  }

  private clearSpillAndReport(s: SheetStore, f: FormulaCell, spillChanges: Pos[]) {
    for (const k of this.clearSpill(s, f)) spillChanges.push({ s, k });
  }

  // ---------- Evaluación ----------

  private ctxFor(f: FormulaCell): Ctx {
    const engine = this;
    return {
      sheet: f.sheet,
      row: f.r,
      col: f.c,
      decimal: this.decimal,
      now: this.now,
      makeRef: (sheetName, r1, c1, r2, c2) => {
        const id = sheetName === undefined ? f.sheet : engine.sheetIdByName(sheetName);
        if (!id) return err("#REF!");
        if (r1 < 0 || c1 < 0 || r2 >= MAX_ROWS || c2 >= MAX_COLS) return err("#REF!");
        return new RefValue(id, r1, c1, r2, c2, engine.reader);
      },
      parseRef: (text) => {
        const ref = engine.parseRefText(text);
        if (!ref) {
          const named = engine.names.get(text.trim().toUpperCase());
          if (named) {
            const r2 = engine.parseRefText(named);
            if (r2) return engine.refValue(r2, f.sheet);
          }
          return err("#REF!");
        }
        return engine.refValue(ref, f.sheet);
      },
      sheetName: (id) => engine.sheetNameOf(id),
      sheetIndex: (id) => engine.order.indexOf(id),
      sheetCount: () => engine.order.length,
      isFormula: (sh, r, c) => engine.isFormula(sh, r, c),
      formulaText: (sh, r, c) => engine.getFormula(sh, r, c)?.text ?? null,
      format: (v, fmt) => formatValue(v, canonicalFormat(fmt, engine.decimal), { decimal: engine.decimal, lang: engine.lang }).text,
    };
  }

  private reader = (sheet: string, r: number, c: number): Scalar => {
    const s = this.sheets.get(sheet);
    return s ? this.read(s, r, c) : err("#REF!");
  };

  private refValue(ref: RefInfo, current: string): RefValue | FormulaError {
    const a = this.areaOf(ref, current);
    if (!a) return err("#REF!");
    // Columnas o filas completas: se recortan a la zona usada de la hoja.
    const s = this.sheets.get(a.sheet)!;
    let { r2, c2 } = a;
    if (ref.kind === "cols") r2 = Math.max(a.r1, Math.min(r2, s.maxRow));
    if (ref.kind === "rows") c2 = Math.max(a.c1, Math.min(c2, s.maxCol));
    return new RefValue(a.sheet, a.r1, a.c1, r2, c2, this.reader);
  }

  private evalNode(n: Node, ctx: Ctx): Value {
    switch (n.k) {
      case "num":
        return n.v;
      case "str":
        return n.v;
      case "bool":
        return n.v;
      case "err":
        return err(n.v);
      case "empty":
        return null;
      case "ref":
        return this.refValue(n.ref, ctx.sheet);
      case "name": {
        const text = this.names.get(n.name.toUpperCase());
        if (text === undefined) return err("#NAME?");
        const ref = this.parseRefText(text);
        if (ref) return this.refValue(ref, ctx.sheet);
        try {
          return this.evalNode(parseFormula(text, LOCALE_EN, resolveFunction), ctx);
        } catch {
          return err("#NAME?");
        }
      }
      case "arr":
        return new Arr(n.rows.map((row) => row.map((x) => scalar(this.evalNode(x, ctx)))));
      case "fn":
        return this.callFn(n.name, n.args, ctx);
      case "un": {
        const a = deref(this.evalNode(n.a, ctx));
        if (n.op === "+") return a;
        return broadcast([a], ([x]) => {
          const v = toNum(ctx, x);
          if (isError(v)) return v;
          return n.op === "-" ? -v : v / 100;
        });
      }
      case "bin": {
        if (n.op === ":") {
          const a = this.evalNode(n.a, ctx);
          const b = this.evalNode(n.b, ctx);
          if (isError(a)) return a;
          if (isError(b)) return b;
          if (!isRef(a) || !isRef(b) || a.sheet !== b.sheet) return err("#VALUE!");
          return new RefValue(a.sheet, Math.min(a.r1, b.r1), Math.min(a.c1, b.c1), Math.max(a.r2, b.r2), Math.max(a.c2, b.c2), this.reader);
        }
        const a = deref(this.evalNode(n.a, ctx));
        const b = deref(this.evalNode(n.b, ctx));
        return broadcast([a, b], ([x, y]) => binop(ctx, n.op, x, y));
      }
    }
  }

  private callFn(name: string, argNodes: Node[], ctx: Ctx): Value {
    const spec = getFunction(name);
    if (!spec) return err("#NAME?", `Función desconocida: ${name}`);
    if (argNodes.length < spec.min || argNodes.length > spec.max) return err("#N/A", `Número de argumentos incorrecto en ${name}`);
    if (spec.lazy) {
      return spec.lazy(
        ctx,
        argNodes.map((a) => () => (a.k === "empty" ? null : this.evalNode(a, ctx))),
      );
    }
    const args: Value[] = argNodes.map((a) => (a.k === "empty" ? null : this.evalNode(a, ctx)));
    if (spec.lift) {
      const idx = spec.lift === true ? args.map((_, i) => i) : spec.lift;
      let any = false;
      for (const i of idx) {
        const v = args[i];
        if (isRef(v) && v.isCell) args[i] = v.get(0, 0);
        else if (isMatrix(v) && (v.rows > 1 || v.cols > 1)) any = true;
      }
      if (any) {
        return broadcast(
          args.map((v, i) => (idx.includes(i) ? v : new Arr([[null]]))),
          (vals) => {
            const real = vals.map((v, i) => (idx.includes(i) ? v : args[i]));
            return scalar(spec.impl!(ctx, real as Value[]));
          },
        );
      }
    }
    return spec.impl!(ctx, args);
  }
}

function deref(v: Value): Value {
  if (isRef(v) && v.isCell) return v.get(0, 0);
  return v;
}

function materialize(m: Matrix): Arr {
  const data: Scalar[][] = [];
  for (let r = 0; r < m.rows; r++) {
    const row: Scalar[] = [];
    for (let c = 0; c < m.cols; c++) {
      const v = m.get(r, c);
      row.push(v === null ? 0 : v);
    }
    data.push(row);
  }
  return new Arr(data);
}

function binop(ctx: Ctx, op: string, x: Scalar, y: Scalar): Scalar {
  if (isError(x)) return x;
  if (isError(y)) return y;
  switch (op) {
    case "&": {
      const a = toStr(ctx, x);
      const b = toStr(ctx, y);
      if (isError(a)) return a;
      if (isError(b)) return b;
      return a + b;
    }
    case "=":
      return compare(x, y) === 0 && sameKind(x, y);
    case "<>":
      return !(compare(x, y) === 0 && sameKind(x, y));
    case "<":
      return compare(x, y) < 0;
    case ">":
      return compare(x, y) > 0;
    case "<=":
      return compare(x, y) <= 0;
    case ">=":
      return compare(x, y) >= 0;
  }
  const a = toNum(ctx, x);
  const b = toNum(ctx, y);
  if (isError(a)) return a;
  if (isError(b)) return b;
  let r: number;
  switch (op) {
    case "+":
      r = a + b;
      break;
    case "-":
      r = a - b;
      break;
    case "*":
      r = a * b;
      break;
    case "/":
      if (b === 0) return err("#DIV/0!");
      r = a / b;
      break;
    case "^":
      if (a === 0 && b === 0) return err("#NUM!");
      r = Math.pow(a, b);
      break;
    default:
      return err("#VALUE!");
  }
  if (!isFinite(r) || Number.isNaN(r)) return err(b === 0 && op === "^" ? "#DIV/0!" : "#NUM!");
  // Limpia el ruido de coma flotante (0.1+0.2 = 0.3).
  return Math.abs(r) < 1e15 && r !== 0 ? parseFloat(r.toPrecision(15)) : r;
}

function sameKind(x: Scalar, y: Scalar): boolean {
  if (x === null || y === null) return true;
  return typeof x === typeof y;
}

/** Código de formato escrito con coma decimal («#.##0,00») → canónico («#,##0.00»). */
export function canonicalFormat(fmt: string, decimal: "." | ","): string {
  if (decimal !== ",") return fmt;
  let out = "";
  let q = false;
  for (let i = 0; i < fmt.length; i++) {
    const ch = fmt[i];
    if (ch === '"') q = !q;
    if (!q && ch === "\\") {
      out += ch + (fmt[i + 1] ?? "");
      i++;
      continue;
    }
    if (!q && ch === ".") out += ",";
    else if (!q && ch === ",") out += ".";
    else out += ch;
  }
  return out;
}
