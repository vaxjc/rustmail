// Common helpers for the functions: type conversion, criteria, comparison and range iteration.

import { Arr, err, FormulaError, isError, isMatrix, isRef, RefValue, type Matrix, type Scalar, type Value } from "../values";

export interface Ctx {
  /** Sheet (id) and cell where the formula is evaluated. */
  sheet: string;
  row: number;
  col: number;
  decimal: "." | ",";
  now(): Date;
  /** Reference to an area; unspecified `sheetName` = current sheet. */
  makeRef(sheetName: string | undefined, r1: number, c1: number, r2: number, c2: number): RefValue | FormulaError;
  /** Reference written as text (INDIRECT). */
  parseRef(text: string): RefValue | FormulaError;
  sheetName(id: string): string;
  sheetIndex(id: string): number;
  sheetCount(): number;
  isFormula(sheet: string, r: number, c: number): boolean;
  formulaText(sheet: string, r: number, c: number): string | null;
  /** Formats a number with a format code (TEXT). */
  format(v: number, fmt: string): string;
}

export type Thunk = () => Value;
export type Impl = (ctx: Ctx, args: Value[]) => Value;
export type LazyImpl = (ctx: Ctx, args: Thunk[]) => Value;

export type Category = "math" | "logic" | "text" | "lookup" | "date" | "stats" | "financial" | "array" | "info";

export interface FnSpec {
  /** Canonical (English) name. */
  name: string;
  /** Spanish name. */
  es: string;
  cat: Category;
  /** Arguments for the help, in the interface language: "name" or optional "[name]", "value2, ...". */
  readonly args: string[];
  /** Description for the help, in the interface language (read from the catalogue on every access). */
  readonly desc: string;
  min: number;
  max: number;
  impl?: Impl;
  lazy?: LazyImpl;
  /** Always recalculated (TODAY, RAND, INDIRECT...). */
  volatile?: boolean;
  /** Scalar arguments: if an array arrives, the function is applied to each element (spills). */
  lift?: boolean | number[];
}

/**
 * Function definition as the modules write it: `args` with the canonical English names
 * (`number1`, `[criteria_range2, ...]`) and no description; the registry translates them when read.
 */
export type FnDef = Omit<FnSpec, "desc">;

// ---------- Conversion ----------

export function parseNumberText(s: string, decimal: "." | ","): number | null {
  let t = s.trim();
  if (!t) return null;
  let pct = false;
  if (t.endsWith("%")) {
    pct = true;
    t = t.slice(0, -1).trim();
  }
  t = t.replace(/^[€$£]\s?|\s?[€$£]$/g, "");
  let neg = false;
  if (/^\(.*\)$/.test(t)) {
    neg = true;
    t = t.slice(1, -1);
  }
  if (decimal === ",") {
    if (!/^[+-]?(\d{1,3}(\.\d{3})+|\d+)(,\d+)?([eE][+-]?\d+)?$/.test(t) && !/^[+-]?\d*[.,]?\d+([eE][+-]?\d+)?$/.test(t)) return null;
    // "1.5" with a decimal comma: accepted as a decimal if it doesn't look like a thousands separator.
    const dotDecimal = /^[+-]?\d+\.\d+$/.test(t) && !/^[+-]?\d{1,3}\.\d{3}$/.test(t);
    if (!dotDecimal) t = t.replace(/\./g, "").replace(",", ".");
  } else {
    if (!/^[+-]?(\d{1,3}(,\d{3})+|\d+)?(\.\d+)?([eE][+-]?\d+)?$/.test(t) || !/\d/.test(t)) return null;
    t = t.replace(/,/g, "");
  }
  const v = Number(t);
  if (!isFinite(v)) return null;
  return (neg ? -v : v) / (pct ? 100 : 1);
}

export function toNum(ctx: Ctx, v: Scalar): number | FormulaError {
  if (typeof v === "number") return v;
  if (v === null) return 0;
  if (typeof v === "boolean") return v ? 1 : 0;
  if (isError(v)) return v;
  const n = parseNumberText(v, ctx.decimal);
  if (n !== null) return n;
  const d = parseDateText(v);
  if (d !== null) return d;
  return err("#VALUE!");
}

export function numToText(ctx: Ctx, n: number): string {
  if (!isFinite(n)) return "#NUM!";
  let s: string;
  if (Number.isInteger(n) && Math.abs(n) < 1e21) s = String(n);
  else {
    s = String(parseFloat(n.toPrecision(15)));
  }
  return ctx.decimal === "," ? s.replace(".", ",") : s;
}

export function toStr(ctx: Ctx, v: Scalar): string | FormulaError {
  if (typeof v === "string") return v;
  if (v === null) return "";
  if (typeof v === "boolean") return v ? "TRUE" : "FALSE";
  if (isError(v)) return v;
  return numToText(ctx, v);
}

export function toBool(ctx: Ctx, v: Scalar): boolean | FormulaError {
  if (typeof v === "boolean") return v;
  if (v === null) return false;
  if (typeof v === "number") return v !== 0;
  if (isError(v)) return v;
  const u = v.trim().toUpperCase();
  if (u === "TRUE" || u === "VERDADERO") return true;
  if (u === "FALSE" || u === "FALSO") return false;
  const n = parseNumberText(v, ctx.decimal);
  if (n !== null) return n !== 0;
  return err("#VALUE!");
}

/** Scalar value of an argument: single cell → its value; area → corner (if it couldn't spill). */
export function scalar(v: Value): Scalar {
  if (isMatrix(v)) {
    if (v.rows === 0 || v.cols === 0) return err("#CALC!");
    return v.get(0, 0);
  }
  return v;
}

export function num(ctx: Ctx, v: Value): number | FormulaError {
  return toNum(ctx, scalar(v));
}
export function str(ctx: Ctx, v: Value): string | FormulaError {
  return toStr(ctx, scalar(v));
}
export function bool(ctx: Ctx, v: Value): boolean | FormulaError {
  return toBool(ctx, scalar(v));
}

/** Integer (truncates), for "position" arguments. */
export function int(ctx: Ctx, v: Value): number | FormulaError {
  const n = num(ctx, v);
  return isError(n) ? n : Math.trunc(n);
}

export const isEmptyArg = (v: Value | undefined) => v === undefined;

export function toMatrix(v: Value): Matrix {
  if (isMatrix(v)) return v;
  return new Arr([[v]]);
}

/** Iterates over all values (by rows). */
export function* each(v: Value): Generator<Scalar> {
  if (isMatrix(v)) {
    for (let r = 0; r < v.rows; r++) for (let c = 0; c < v.cols; c++) yield v.get(r, c);
  } else yield v;
}

export function toArray(v: Value): Scalar[][] {
  const m = toMatrix(v);
  const out: Scalar[][] = [];
  for (let r = 0; r < m.rows; r++) {
    const row: Scalar[] = [];
    for (let c = 0; c < m.cols; c++) row.push(m.get(r, c));
    out.push(row);
  }
  return out;
}

/**
 * Numbers for aggregate functions (SUM, AVERAGE...): from ranges and arrays only
 * numbers count (text, booleans and empty cells are ignored); direct arguments are converted.
 * Returns an error if any of them is one.
 */
export function collectNums(ctx: Ctx, args: Value[], opts: { allA?: boolean } = {}): number[] | FormulaError {
  const out: number[] = [];
  for (const a of args) {
    if (a === undefined) continue;
    if (isMatrix(a)) {
      for (let r = 0; r < a.rows; r++)
        for (let c = 0; c < a.cols; c++) {
          const v = a.get(r, c);
          if (typeof v === "number") out.push(v);
          else if (isError(v)) return v;
          else if (opts.allA) {
            if (typeof v === "boolean") out.push(v ? 1 : 0);
            else if (typeof v === "string") out.push(0);
          }
        }
    } else {
      if (a === null) continue;
      const n = toNum(ctx, a);
      if (isError(n)) return n;
      out.push(n);
    }
  }
  return out;
}

// ---------- Comparison ----------

/** Order: numbers < text < booleans; text case-insensitive. Empty = 0 or "". */
export function compare(a: Scalar, b: Scalar): number {
  if (a === null) a = typeof b === "string" ? "" : typeof b === "boolean" ? false : 0;
  if (b === null) b = typeof a === "string" ? "" : typeof a === "boolean" ? false : 0;
  const ta = typeRank(a);
  const tb = typeRank(b);
  if (ta !== tb) return ta - tb;
  if (typeof a === "number" && typeof b === "number") return a < b ? -1 : a > b ? 1 : 0;
  if (typeof a === "string" && typeof b === "string") {
    const x = a.toLowerCase();
    const y = b.toLowerCase();
    return x < y ? -1 : x > y ? 1 : 0;
  }
  if (typeof a === "boolean" && typeof b === "boolean") return (a ? 1 : 0) - (b ? 1 : 0);
  return 0;
}

function typeRank(v: Scalar): number {
  if (typeof v === "number") return 1;
  if (typeof v === "string") return 2;
  if (typeof v === "boolean") return 3;
  return 4;
}

export function equalsLoose(a: Scalar, b: Scalar): boolean {
  return compare(a, b) === 0;
}

// ---------- Wildcards and criteria ----------

export function wildcardToRegex(pattern: string, whole = true): RegExp {
  let re = "";
  for (let i = 0; i < pattern.length; i++) {
    const ch = pattern[i];
    if (ch === "~" && i + 1 < pattern.length) {
      re += escapeRe(pattern[++i]);
    } else if (ch === "*") re += "[\\s\\S]*";
    else if (ch === "?") re += "[\\s\\S]";
    else re += escapeRe(ch);
  }
  return new RegExp(whole ? `^${re}$` : re, "i");
}

const escapeRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
export const hasWildcard = (s: string) => /(^|[^~])[*?]/.test(s);

/** Criterion for SUMIF, COUNTIF...: ">5", "<>x", "=a*", 5, TRUE. */
export function makeCriteria(ctx: Ctx, crit: Scalar): (v: Scalar) => boolean {
  if (isError(crit)) return (v) => isError(v) && v.code === crit.code;
  if (typeof crit === "number") return (v) => (typeof v === "number" ? v === crit : typeof v === "string" ? parseNumberText(v, ctx.decimal) === crit : false);
  if (typeof crit === "boolean") return (v) => v === crit;
  if (crit === null) return (v) => v === null || v === "";
  const m = /^(<=|>=|<>|<|>|=)?([\s\S]*)$/.exec(crit)!;
  const op = m[1] ?? "";
  const rhsText = m[2];
  const rhsNum = parseNumberText(rhsText, ctx.decimal) ?? parseDateText(rhsText);
  const upper = rhsText.toUpperCase();
  const rhsBool = upper === "TRUE" || upper === "VERDADERO" ? true : upper === "FALSE" || upper === "FALSO" ? false : null;
  if (op === "" || op === "=") {
    if (rhsText === "") return op === "=" ? (v) => v === null || v === "" : (v) => v === null || v === "";
    if (rhsNum !== null) return (v) => typeof v === "number" && v === rhsNum;
    if (rhsBool !== null) return (v) => v === rhsBool;
    if (hasWildcard(rhsText)) {
      const re = wildcardToRegex(rhsText);
      return (v) => typeof v === "string" && re.test(v);
    }
    const low = rhsText.replace(/~([*?~])/g, "$1").toLowerCase();
    return (v) => typeof v === "string" && v.toLowerCase() === low;
  }
  if (op === "<>") {
    if (rhsText === "") return (v) => !(v === null || v === "");
    if (rhsNum !== null) return (v) => !(typeof v === "number" && v === rhsNum);
    if (rhsBool !== null) return (v) => v !== rhsBool;
    if (hasWildcard(rhsText)) {
      const re = wildcardToRegex(rhsText);
      return (v) => !(typeof v === "string" && re.test(v));
    }
    const low = rhsText.toLowerCase();
    return (v) => !(typeof v === "string" && v.toLowerCase() === low);
  }
  const cmp = (c: number) => (op === "<" ? c < 0 : op === ">" ? c > 0 : op === "<=" ? c <= 0 : c >= 0);
  if (rhsNum !== null) return (v) => typeof v === "number" && cmp(v - rhsNum);
  return (v) => typeof v === "string" && cmp(compare(v, rhsText));
}

// ---------- Dates as text ----------

const MONTHS_ES = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
const MONTHS_EN = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/** Date or time written as text → serial number (null if it doesn't look like one). Day first (dd/mm/yyyy). */
export function parseDateText(s: string, dayFirst = true): number | null {
  const t = s.trim();
  let m = /^(\d{4})-(\d{1,2})-(\d{1,2})(?:[ T](\d{1,2}):(\d{2})(?::(\d{2}))?)?$/.exec(t);
  if (m) return mk(+m[1], +m[2], +m[3], m[4], m[5], m[6]);
  m = /^(\d{1,2})[/.-](\d{1,2})[/.-](\d{2,4})(?:\s+(\d{1,2}):(\d{2})(?::(\d{2}))?)?$/.exec(t);
  if (m) {
    let y = +m[3];
    if (m[3].length <= 2) y += y < 30 ? 2000 : 1900;
    const [d, mo] = dayFirst ? [+m[1], +m[2]] : [+m[2], +m[1]];
    return mk(y, mo, d, m[4], m[5], m[6]);
  }
  m = /^(\d{1,2})[\s-]+([A-Za-zé]{3,})\.?[\s-]+(\d{2,4})$/.exec(t);
  if (m) {
    const mon = m[2].slice(0, 3).toLowerCase();
    let mo = MONTHS_ES.indexOf(mon);
    if (mo < 0) mo = MONTHS_EN.indexOf(mon);
    if (mo < 0) return null;
    let y = +m[3];
    if (m[3].length <= 2) y += y < 30 ? 2000 : 1900;
    return mk(y, mo + 1, +m[1]);
  }
  m = /^(\d{1,2}):(\d{2})(?::(\d{2}))?\s*([AaPp][Mm])?$/.exec(t);
  if (m) {
    let h = +m[1];
    if (m[4]) {
      const pm = m[4].toLowerCase() === "pm";
      if (h === 12) h = pm ? 12 : 0;
      else if (pm) h += 12;
    }
    if (h > 23 || +m[2] > 59 || (m[3] && +m[3] > 59)) return null;
    return (h * 3600 + +m[2] * 60 + (m[3] ? +m[3] : 0)) / 86400;
  }
  return null;
}

function mk(y: number, mo: number, d: number, h?: string, mi?: string, se?: string): number | null {
  if (mo < 1 || mo > 12 || d < 1 || d > 31) return null;
  const dt = new Date(Date.UTC(y, mo - 1, d));
  if (dt.getUTCMonth() !== mo - 1) return null;
  const serial = Math.round((dt.getTime() - Date.UTC(1899, 11, 30)) / 86400000);
  const frac = h ? (+h * 3600 + +(mi ?? 0) * 60 + +(se ?? 0)) / 86400 : 0;
  return serial + frac;
}

// ---------- Array helpers ----------

/** Applies a function to each element (broadcasting size-1 dimensions). */
export function broadcast(args: Value[], fn: (vals: Scalar[]) => Scalar): Value {
  let rows = 1;
  let cols = 1;
  let any = false;
  for (const a of args) {
    if (isMatrix(a)) {
      any = true;
      rows = Math.max(rows, a.rows);
      cols = Math.max(cols, a.cols);
    }
  }
  if (!any) return fn(args as Scalar[]);
  const data: Scalar[][] = [];
  for (let r = 0; r < rows; r++) {
    const row: Scalar[] = [];
    for (let c = 0; c < cols; c++) {
      const vals = args.map((a) => {
        if (!isMatrix(a)) return a;
        const rr = a.rows === 1 ? 0 : r;
        const cc = a.cols === 1 ? 0 : c;
        if (rr >= a.rows || cc >= a.cols) return err("#N/A");
        return a.get(rr, cc);
      });
      row.push(fn(vals));
    }
    data.push(row);
  }
  return new Arr(data);
}

export function firstError(...vals: unknown[]): FormulaError | null {
  for (const v of vals) if (isError(v)) return v;
  return null;
}

export { isError, isMatrix, isRef, err, Arr };
