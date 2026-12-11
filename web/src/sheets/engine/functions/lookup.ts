import { cellName, colName, quoteSheet } from "../address";
import { Arr, err, isError, isMatrix, isRef, type Matrix, type Scalar, type Value } from "../values";
import { bool, compare, hasWildcard, int, num, scalar, str, toMatrix, wildcardToRegex, type Ctx, type FnDef } from "./helpers";

/** Vector (row or column) of an array as an index → value function. */
function vector(m: Matrix): { n: number; at: (i: number) => Scalar } | null {
  if (m.rows === 1) return { n: m.cols, at: (i) => m.get(0, i) };
  if (m.cols === 1) return { n: m.rows, at: (i) => m.get(i, 0) };
  return null;
}

function exactMatcher(needle: Scalar, wildcards: boolean): (v: Scalar) => boolean {
  if (typeof needle === "string") {
    if (wildcards && hasWildcard(needle)) {
      const re = wildcardToRegex(needle);
      return (v) => typeof v === "string" && re.test(v);
    }
    const low = needle.toLowerCase();
    return (v) => typeof v === "string" && v.toLowerCase() === low;
  }
  return (v) => v !== null && typeof v === typeof needle && compare(v, needle) === 0;
}

/** Approximate match in ascending order: last ≤ (binary). */
function approxAsc(n: number, at: (i: number) => Scalar, needle: Scalar): number {
  let lo = 0;
  let hi = n - 1;
  let best = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const v = at(mid);
    if (v === null) {
      hi = mid - 1;
      continue;
    }
    const c = typeof v === typeof needle ? compare(v, needle) : typeof needle === "number" && typeof v !== "number" ? 1 : compare(v, needle);
    if (c <= 0) {
      if (typeof v === typeof needle) best = mid;
      lo = mid + 1;
    } else hi = mid - 1;
  }
  return best;
}

function approxDesc(n: number, at: (i: number) => Scalar, needle: Scalar): number {
  let best = -1;
  for (let i = 0; i < n; i++) {
    const v = at(i);
    if (v === null) continue;
    if (compare(v, needle) >= 0) best = i;
    else break;
  }
  return best;
}

function sub(m: Value, r1: number, c1: number, r2: number, c2: number): Value {
  if (isRef(m)) return m.subRef(r1, c1, r2, c2);
  const mm = toMatrix(m);
  const data: Scalar[][] = [];
  for (let r = r1; r <= r2; r++) {
    const row: Scalar[] = [];
    for (let c = c1; c <= c2; c++) row.push(mm.get(r, c));
    data.push(row);
  }
  return new Arr(data);
}

function xmatchIndex(ctx: Ctx, needle: Scalar, vec: { n: number; at: (i: number) => Scalar }, mode: number, search: number): number {
  const order = search === -1 || search === -2 ? Array.from({ length: vec.n }, (_, i) => vec.n - 1 - i) : Array.from({ length: vec.n }, (_, i) => i);
  if (mode === 0 || mode === 2) {
    const test = exactMatcher(needle, mode === 2);
    for (const i of order) if (test(vec.at(i))) return i;
    return -1;
  }
  // -1: exact or the next smaller; 1: exact or the next larger.
  let best = -1;
  let bestV: Scalar = null;
  for (const i of order) {
    const v = vec.at(i);
    if (v === null || typeof v !== typeof needle) continue;
    const c = compare(v, needle);
    if (c === 0) return i;
    if (mode === -1 && c < 0 && (best < 0 || compare(v, bestV) > 0)) {
      best = i;
      bestV = v;
    }
    if (mode === 1 && c > 0 && (best < 0 || compare(v, bestV) < 0)) {
      best = i;
      bestV = v;
    }
  }
  void ctx;
  return best;
}

export function lookupFunctions(): FnDef[] {
  return [
    {
      name: "VLOOKUP", es: "BUSCARV", cat: "lookup", args: ["lookup_value", "table_array", "col_index", "[is_sorted]"], min: 3, max: 4,
      impl: (ctx, [v, t, ci, ap]) => {
        const needle = scalar(v);
        if (isError(needle)) return needle;
        const tab = toMatrix(t);
        const col = int(ctx, ci);
        if (isError(col)) return col;
        if (col < 1) return err("#VALUE!");
        if (col > tab.cols) return err("#REF!");
        const approx = ap === undefined || ap === null ? true : bool(ctx, ap);
        if (isError(approx)) return approx;
        const at = (i: number) => tab.get(i, 0);
        let idx = -1;
        if (approx) idx = approxAsc(tab.rows, at, needle);
        else {
          const test = exactMatcher(needle, true);
          for (let i = 0; i < tab.rows; i++)
            if (test(at(i))) {
              idx = i;
              break;
            }
        }
        if (idx < 0) return err("#N/A");
        return tab.get(idx, col - 1);
      },
    },
    {
      name: "HLOOKUP", es: "BUSCARH", cat: "lookup", args: ["lookup_value", "table_array", "row_index", "[is_sorted]"], min: 3, max: 4,
      impl: (ctx, [v, t, ri, ap]) => {
        const needle = scalar(v);
        if (isError(needle)) return needle;
        const tab = toMatrix(t);
        const row = int(ctx, ri);
        if (isError(row)) return row;
        if (row < 1) return err("#VALUE!");
        if (row > tab.rows) return err("#REF!");
        const approx = ap === undefined || ap === null ? true : bool(ctx, ap);
        if (isError(approx)) return approx;
        const at = (i: number) => tab.get(0, i);
        let idx = -1;
        if (approx) idx = approxAsc(tab.cols, at, needle);
        else {
          const test = exactMatcher(needle, true);
          for (let i = 0; i < tab.cols; i++)
            if (test(at(i))) {
              idx = i;
              break;
            }
        }
        if (idx < 0) return err("#N/A");
        return tab.get(row - 1, idx);
      },
    },
    {
      name: "LOOKUP", es: "BUSCAR", cat: "lookup", args: ["lookup_value", "lookup_vector", "[result_vector]"], min: 2, max: 3,
      impl: (_ctx, [v, lv, rv]) => {
        const needle = scalar(v);
        if (isError(needle)) return needle;
        const lm = toMatrix(lv);
        const vec = vector(lm) ?? { n: lm.rows, at: (i: number) => lm.get(i, 0) };
        const idx = approxAsc(vec.n, vec.at, needle);
        if (idx < 0) return err("#N/A");
        if (rv === undefined) {
          if (lm.rows > 1 && lm.cols > 1) return lm.get(idx, lm.cols - 1);
          return vec.at(idx);
        }
        const r = vector(toMatrix(rv));
        if (!r) return err("#N/A");
        return idx < r.n ? r.at(idx) : err("#N/A");
      },
    },
    {
      name: "MATCH", es: "COINCIDIR", cat: "lookup", args: ["lookup_value", "lookup_array", "[match_type]"], min: 2, max: 3,
      impl: (ctx, [v, a, t]) => {
        const needle = scalar(v);
        if (isError(needle)) return needle;
        const vec = vector(toMatrix(a));
        if (!vec) return err("#N/A");
        const type = t === undefined || t === null ? 1 : num(ctx, t);
        if (isError(type)) return type;
        let idx = -1;
        if (type === 0) {
          const test = exactMatcher(needle, true);
          for (let i = 0; i < vec.n; i++)
            if (test(vec.at(i))) {
              idx = i;
              break;
            }
        } else if (type > 0) idx = approxAsc(vec.n, vec.at, needle);
        else idx = approxDesc(vec.n, vec.at, needle);
        return idx < 0 ? err("#N/A") : idx + 1;
      },
    },
    {
      name: "XMATCH", es: "COINCIDIRX", cat: "lookup", args: ["lookup_value", "lookup_array", "[match_mode]", "[search_mode]"], min: 2, max: 4,
      impl: (ctx, [v, a, m, s]) => {
        const needle = scalar(v);
        if (isError(needle)) return needle;
        const vec = vector(toMatrix(a));
        if (!vec) return err("#VALUE!");
        const mode = m === undefined || m === null ? 0 : int(ctx, m);
        const search = s === undefined || s === null ? 1 : int(ctx, s);
        if (isError(mode)) return mode;
        if (isError(search)) return search;
        const idx = xmatchIndex(ctx, needle, vec, mode, search);
        return idx < 0 ? err("#N/A") : idx + 1;
      },
    },
    {
      name: "XLOOKUP", es: "BUSCARX", cat: "lookup", args: ["lookup_value", "lookup_array", "return_array", "[if_not_found]", "[match_mode]", "[search_mode]"], min: 3, max: 6,
      impl: (ctx, [v, la, ra, nf, m, s]) => {
        const needle = scalar(v);
        if (isError(needle)) return needle;
        const lm = toMatrix(la);
        const vec = vector(lm);
        if (!vec) return err("#VALUE!");
        const mode = m === undefined || m === null ? 0 : int(ctx, m);
        const search = s === undefined || s === null ? 1 : int(ctx, s);
        if (isError(mode)) return mode;
        if (isError(search)) return search;
        const idx = xmatchIndex(ctx, needle, vec, mode, search);
        if (idx < 0) return nf === undefined ? err("#N/A") : (nf ?? null);
        const rm = toMatrix(ra);
        if (lm.cols === 1) {
          if (rm.rows !== lm.rows) return err("#VALUE!");
          return rm.cols === 1 ? rm.get(idx, 0) : sub(ra, idx, 0, idx, rm.cols - 1);
        }
        if (rm.cols !== lm.cols) return err("#VALUE!");
        return rm.rows === 1 ? rm.get(0, idx) : sub(ra, 0, idx, rm.rows - 1, idx);
      },
    },
    {
      name: "INDEX", es: "INDICE", cat: "lookup", args: ["array", "row_num", "[column_num]"], min: 2, max: 3,
      impl: (ctx, [a, r, c]) => {
        if (isError(a)) return a;
        const m = toMatrix(a);
        let row = r === undefined || r === null ? 0 : int(ctx, r);
        let col = c === undefined || c === null ? 0 : int(ctx, c);
        if (isError(row)) return row;
        if (isError(col)) return col;
        if (c === undefined && m.rows === 1 && m.cols > 1) {
          col = row;
          row = 1;
        }
        if (row < 0 || col < 0 || row > m.rows || col > m.cols) return err("#REF!");
        if (row === 0 && col === 0) return a;
        if (row === 0) return sub(a, 0, col - 1, m.rows - 1, col - 1);
        if (col === 0) {
          if (m.cols === 1) return sub(a, row - 1, 0, row - 1, 0);
          return sub(a, row - 1, 0, row - 1, m.cols - 1);
        }
        return sub(a, row - 1, col - 1, row - 1, col - 1);
      },
    },
    {
      name: "ROW", es: "FILA", cat: "lookup", args: ["[reference]"], min: 0, max: 1,
      impl: (ctx, [a]) => {
        if (a === undefined) return ctx.row + 1;
        if (!isRef(a)) return err("#VALUE!");
        if (a.rows === 1) return a.r1 + 1;
        return Arr.fromColumn(Array.from({ length: a.rows }, (_, i) => a.r1 + i + 1));
      },
    },
    {
      name: "COLUMN", es: "COLUMNA", cat: "lookup", args: ["[reference]"], min: 0, max: 1,
      impl: (ctx, [a]) => {
        if (a === undefined) return ctx.col + 1;
        if (!isRef(a)) return err("#VALUE!");
        if (a.cols === 1) return a.c1 + 1;
        return Arr.fromRow(Array.from({ length: a.cols }, (_, i) => a.c1 + i + 1));
      },
    },
    { name: "ROWS", es: "FILAS", cat: "lookup", args: ["array"], min: 1, max: 1, impl: (_ctx, [a]) => (isError(a) ? a : toMatrix(a).rows) },
    { name: "COLUMNS", es: "COLUMNAS", cat: "lookup", args: ["array"], min: 1, max: 1, impl: (_ctx, [a]) => (isError(a) ? a : toMatrix(a).cols) },
    {
      name: "OFFSET", es: "DESREF", cat: "lookup", args: ["reference", "rows", "columns", "[height]", "[width]"], min: 3, max: 5, volatile: true,
      impl: (ctx, [a, r, c, h, w]) => {
        if (!isRef(a)) return err("#VALUE!");
        const dr = int(ctx, r);
        const dc = int(ctx, c);
        if (isError(dr)) return dr;
        if (isError(dc)) return dc;
        const hh = h === undefined || h === null ? a.rows : int(ctx, h);
        const ww = w === undefined || w === null ? a.cols : int(ctx, w);
        if (isError(hh)) return hh;
        if (isError(ww)) return ww;
        if (hh < 1 || ww < 1) return err("#REF!");
        const r1 = a.r1 + dr;
        const c1 = a.c1 + dc;
        if (r1 < 0 || c1 < 0) return err("#REF!");
        return ctx.makeRef(ctx.sheetName(a.sheet), r1, c1, r1 + hh - 1, c1 + ww - 1);
      },
    },
    {
      name: "INDIRECT", es: "INDIRECTO", cat: "lookup", args: ["ref_text", "[a1]"], min: 1, max: 2, volatile: true,
      impl: (ctx, [t]) => {
        const s = str(ctx, t);
        if (isError(s)) return s;
        return ctx.parseRef(s);
      },
    },
    {
      name: "ADDRESS", es: "DIRECCION", cat: "lookup", args: ["row", "column", "[abs_type]", "[a1]", "[sheet]"], min: 2, max: 5, lift: [0, 1],
      impl: (ctx, [r, c, t, _a1, sh]) => {
        const row = int(ctx, r);
        const col = int(ctx, c);
        if (isError(row)) return row;
        if (isError(col)) return col;
        if (row < 1 || col < 1) return err("#VALUE!");
        const type = t === undefined || t === null ? 1 : int(ctx, t);
        if (isError(type)) return type;
        const absRow = type === 1 || type === 2;
        const absCol = type === 1 || type === 3;
        let s = cellName(row - 1, col - 1, absRow, absCol);
        if (sh !== undefined && sh !== null) {
          const name = str(ctx, sh);
          if (isError(name)) return name;
          s = `${quoteSheet(name)}!${s}`;
        }
        void colName;
        return s;
      },
    },
    {
      name: "TRANSPOSE", es: "TRANSPONER", cat: "array", args: ["array"], min: 1, max: 1,
      impl: (_ctx, [a]) => {
        if (isError(a)) return a;
        const m = toMatrix(a);
        const data: Scalar[][] = [];
        for (let c = 0; c < m.cols; c++) {
          const row: Scalar[] = [];
          for (let r = 0; r < m.rows; r++) row.push(m.get(r, c));
          data.push(row);
        }
        return new Arr(data);
      },
    },
  ];
}

export { isMatrix };
