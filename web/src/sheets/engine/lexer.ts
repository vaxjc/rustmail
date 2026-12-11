// Formula lexer. Keeps the original text of each token so the formula can be
// rewritten (translated to another locale, references moved) without
// losing the user's spaces.

import { colIndex, MAX_COLS, MAX_ROWS, quoteSheet, cellName, colName } from "./address";
import { ERROR_CODES, ERROR_ES, type ErrorCode } from "./values";

export interface FormulaLocale {
  /** Argument separator. */
  argSep: "," | ";";
  /** Decimal separator of numbers. */
  decimal: "." | ",";
  /** Language of function names. */
  names: "en" | "es";
}

export const LOCALE_EN: FormulaLocale = { argSep: ",", decimal: ".", names: "en" };
export const LOCALE_ES: FormulaLocale = { argSep: ";", decimal: ",", names: "es" };
/** Spanish with a decimal point (arguments are still separated by ";"). */
export const LOCALE_ES_DOT: FormulaLocale = { argSep: ";", decimal: ".", names: "es" };

export function makeLocale(names: "en" | "es", decimal: "." | ","): FormulaLocale {
  return { names, decimal, argSep: names === "es" || decimal === "," ? ";" : "," };
}

export interface RefPart {
  row: number;
  col: number;
  absRow: boolean;
  absCol: boolean;
}

export interface RefInfo {
  sheet?: string;
  kind: "cell" | "area" | "cols" | "rows";
  a: RefPart;
  b: RefPart;
  /** The reference points to something that no longer exists (#REF!). */
  invalid?: boolean;
}

export type Tok =
  | { t: "num"; s: string; v: number }
  | { t: "str"; s: string; v: string }
  | { t: "bool"; s: string; v: boolean }
  | { t: "err"; s: string; v: ErrorCode }
  | { t: "ref"; s: string; ref: RefInfo }
  | { t: "func"; s: string; name: string }
  | { t: "name"; s: string }
  | { t: "op"; s: string }
  | { t: "lp"; s: string }
  | { t: "rp"; s: string }
  | { t: "sep"; s: string }
  | { t: "lb"; s: string }
  | { t: "rb"; s: string }
  | { t: "arow"; s: string }
  | { t: "acol"; s: string }
  | { t: "ws"; s: string }
  | { t: "bad"; s: string };

const ERROR_LITERALS: [string, ErrorCode][] = [
  ...ERROR_CODES.map((c) => [c, c] as [string, ErrorCode]),
  ...ERROR_CODES.map((c) => [ERROR_ES[c], c] as [string, ErrorCode]),
  ["#VALOR!", "#VALUE!"],
  ["#NOMBRE?", "#NAME?"],
  ["#DIV/0!", "#DIV/0!"],
  ["#NULO!", "#NULL!"],
  ["#ND", "#N/A"],
].sort((a, b) => b[0].length - a[0].length) as [string, ErrorCode][];

const WORD_START = /[A-Za-z_\\ÁÉÍÓÚÜÑáéíóúüñ]/;
const WORD = /^[A-Za-z_\\ÁÉÍÓÚÜÑáéíóúüñ][A-Za-z0-9_.ÁÉÍÓÚÜÑáéíóúüñ]*/;
const AFTER_REF = "(?![A-Za-z0-9_.(!ÁÉÍÓÚÜÑáéíóúüñ])";
const CELL_RANGE = new RegExp(`^(\\$?)([A-Za-z]{1,3})(\\$?)(\\d+)(?::(\\$?)([A-Za-z]{1,3})(\\$?)(\\d+))?${AFTER_REF}`);
const COL_RANGE = new RegExp(`^(\\$?)([A-Za-z]{1,3}):(\\$?)([A-Za-z]{1,3})${AFTER_REF}`);
const ROW_RANGE = new RegExp(`^(\\$?)(\\d+):(\\$?)(\\d+)${AFTER_REF}`);

function part(absC: string, col: string | null, absR: string, row: string | null): RefPart | null {
  const c = col === null ? 0 : colIndex(col);
  const r = row === null ? 0 : parseInt(row, 10) - 1;
  if (c < 0 || c >= MAX_COLS || r < 0 || r >= MAX_ROWS) return null;
  return { col: c, row: r, absCol: absC === "$", absRow: absR === "$" };
}

/** Tries to read a reference (without sheet) at the start of `s`. */
function matchRef(s: string): { len: number; ref: Omit<RefInfo, "sheet"> } | null {
  let m = CELL_RANGE.exec(s);
  if (m) {
    const a = part(m[1], m[2], m[3], m[4]);
    if (!a) return null;
    if (m[6] !== undefined) {
      const b = part(m[5], m[6], m[7], m[8]);
      if (!b) return null;
      return { len: m[0].length, ref: { kind: "area", a, b } };
    }
    return { len: m[0].length, ref: { kind: "cell", a, b: { ...a } } };
  }
  m = COL_RANGE.exec(s);
  if (m) {
    const a = part(m[1], m[2], "", null);
    const b = part(m[3], m[4], "", null);
    if (!a || !b) return null;
    return { len: m[0].length, ref: { kind: "cols", a, b } };
  }
  m = ROW_RANGE.exec(s);
  if (m) {
    const a = part("", null, m[1], m[2]);
    const b = part("", null, m[3], m[4]);
    if (!a || !b) return null;
    return { len: m[0].length, ref: { kind: "rows", a, b } };
  }
  return null;
}

/** Splits a formula (without the leading "=") into tokens, according to the locale settings. */
export function tokenize(src: string, loc: FormulaLocale): Tok[] {
  const out: Tok[] = [];
  let i = 0;
  let braces = 0;
  const n = src.length;
  const decimalComma = loc.decimal === ",";
  while (i < n) {
    const ch = src[i];
    const rest = src.slice(i);
    // Whitespace
    if (ch === " " || ch === "\n" || ch === "\t" || ch === "\r") {
      let j = i + 1;
      while (j < n && /\s/.test(src[j])) j++;
      out.push({ t: "ws", s: src.slice(i, j) });
      i = j;
      continue;
    }
    // Text
    if (ch === '"') {
      let j = i + 1;
      let v = "";
      while (j < n) {
        if (src[j] === '"') {
          if (src[j + 1] === '"') {
            v += '"';
            j += 2;
            continue;
          }
          break;
        }
        v += src[j++];
      }
      if (j >= n) {
        out.push({ t: "bad", s: src.slice(i) });
        break;
      }
      out.push({ t: "str", s: src.slice(i, j + 1), v });
      i = j + 1;
      continue;
    }
    // Literal errors
    if (ch === "#") {
      const up = rest.toUpperCase();
      const hit = ERROR_LITERALS.find(([lit]) => up.startsWith(lit.toUpperCase()));
      if (hit) {
        out.push({ t: "err", s: rest.slice(0, hit[0].length), v: hit[1] });
        i += hit[0].length;
        continue;
      }
      out.push({ t: "bad", s: ch });
      i++;
      continue;
    }
    // Arrays
    if (ch === "{") {
      braces++;
      out.push({ t: "lb", s: ch });
      i++;
      continue;
    }
    if (ch === "}") {
      braces = Math.max(0, braces - 1);
      out.push({ t: "rb", s: ch });
      i++;
      continue;
    }
    if (ch === "(") {
      out.push({ t: "lp", s: ch });
      i++;
      continue;
    }
    if (ch === ")") {
      out.push({ t: "rp", s: ch });
      i++;
      continue;
    }
    // Quoted sheet: 'My sheet'!A1
    if (ch === "'") {
      let j = i + 1;
      let name = "";
      while (j < n) {
        if (src[j] === "'") {
          if (src[j + 1] === "'") {
            name += "'";
            j += 2;
            continue;
          }
          break;
        }
        name += src[j++];
      }
      if (src[j] === "'" && src[j + 1] === "!") {
        const after = src.slice(j + 2);
        const m = matchRef(after);
        if (m) {
          out.push({ t: "ref", s: src.slice(i, j + 2 + m.len), ref: { ...m.ref, sheet: name } });
          i = j + 2 + m.len;
          continue;
        }
        const em = /^#REF!|^#¡REF!/i.exec(after);
        if (em) {
          out.push({ t: "ref", s: src.slice(i, j + 2 + em[0].length), ref: { sheet: name, kind: "cell", a: { row: 0, col: 0, absRow: false, absCol: false }, b: { row: 0, col: 0, absRow: false, absCol: false }, invalid: true } });
          i = j + 2 + em[0].length;
          continue;
        }
      }
      out.push({ t: "bad", s: src.slice(i, Math.min(n, j + 1)) });
      i = Math.min(n, j + 1);
      continue;
    }
    // Separators inside constant arrays
    if (braces > 0) {
      if (ch === ";") {
        out.push({ t: "arow", s: ch });
        i++;
        continue;
      }
      if (ch === "\\" || (ch === "," && !(decimalComma && /\d/.test(src[i + 1] ?? "") && /\d/.test(src[i - 1] ?? "")))) {
        out.push({ t: "acol", s: ch });
        i++;
        continue;
      }
    }
    // Numbers (or row ranges like 1:3)
    const prev = lastSolid(out);
    const operandStart = !prev || ["op", "lp", "sep", "arow", "acol", "lb"].includes(prev.t);
    if (/\d/.test(ch) || ((ch === "." || (ch === "," && decimalComma)) && operandStart && /\d/.test(src[i + 1] ?? ""))) {
      const rr = /\d/.test(ch) ? matchRef(rest) : null;
      if (rr && rr.ref.kind === "rows") {
        out.push({ t: "ref", s: rest.slice(0, rr.len), ref: rr.ref });
        i += rr.len;
        continue;
      }
      const re = decimalComma ? /^(\d*)(?:([.,])(\d+))?(?:[eE]([+-]?\d+))?/ : /^(\d*)(?:(\.)(\d*))?(?:[eE]([+-]?\d+))?/;
      const m = re.exec(rest)!;
      let len = m[0].length;
      // "1," with a decimal comma: the comma is a separator if no digit follows it (the expression already requires it).
      if (len === 0) len = 1;
      const text = rest.slice(0, len);
      const v = parseFloat(text.replace(",", "."));
      out.push({ t: "num", s: text, v: isNaN(v) ? 0 : v });
      i += len;
      continue;
    }
    // Operators
    if (rest.startsWith("<>") || rest.startsWith("<=") || rest.startsWith(">=")) {
      out.push({ t: "op", s: rest.slice(0, 2) });
      i += 2;
      continue;
    }
    if ("+-*/^&=<>%:".includes(ch)) {
      out.push({ t: "op", s: ch });
      i++;
      continue;
    }
    if (ch === ";" || ch === ",") {
      out.push({ t: "sep", s: ch });
      i++;
      continue;
    }
    // References, names and functions
    if (ch === "$" || WORD_START.test(ch)) {
      const m0 = matchRef(rest);
      if (m0) {
        out.push({ t: "ref", s: rest.slice(0, m0.len), ref: m0.ref });
        i += m0.len;
        continue;
      }
      const w = WORD.exec(rest);
      if (w) {
        const word = w[0];
        const after = rest.slice(word.length);
        // Unquoted sheet: Sheet1!A1
        if (after.startsWith("!")) {
          const m = matchRef(after.slice(1));
          if (m) {
            out.push({ t: "ref", s: rest.slice(0, word.length + 1 + m.len), ref: { ...m.ref, sheet: word } });
            i += word.length + 1 + m.len;
            continue;
          }
          const em = /^#REF!|^#¡REF!/i.exec(after.slice(1));
          if (em) {
            const z = { row: 0, col: 0, absRow: false, absCol: false };
            out.push({ t: "ref", s: rest.slice(0, word.length + 1 + em[0].length), ref: { sheet: word, kind: "cell", a: z, b: { ...z }, invalid: true } });
            i += word.length + 1 + em[0].length;
            continue;
          }
        }
        if (/^\s*\(/.test(after)) {
          out.push({ t: "func", s: word, name: word.toUpperCase() });
        } else {
          const up = word.toUpperCase();
          if (up === "TRUE" || up === "VERDADERO") out.push({ t: "bool", s: word, v: true });
          else if (up === "FALSE" || up === "FALSO") out.push({ t: "bool", s: word, v: false });
          else out.push({ t: "name", s: word });
        }
        i += word.length;
        continue;
      }
    }
    out.push({ t: "bad", s: ch });
    i++;
  }
  return out;
}

function lastSolid(toks: Tok[]): Tok | undefined {
  for (let k = toks.length - 1; k >= 0; k--) if (toks[k].t !== "ws") return toks[k];
  return undefined;
}

function refPartText(p: RefPart, kind: RefInfo["kind"]): string {
  if (kind === "cols") return `${p.absCol ? "$" : ""}${colName(p.col)}`;
  if (kind === "rows") return `${p.absRow ? "$" : ""}${p.row + 1}`;
  return cellName(p.row, p.col, p.absRow, p.absCol);
}

/** Text of a reference (uppercase, with the sheet if it has one). */
export function refText(ref: RefInfo, errorText = "#REF!"): string {
  const sheet = ref.sheet !== undefined ? `${quoteSheet(ref.sheet)}!` : "";
  if (ref.invalid) return ref.sheet !== undefined ? `${sheet}${errorText}` : errorText;
  const a = refPartText(ref.a, ref.kind);
  if (ref.kind === "cell") return sheet + a;
  return `${sheet}${a}:${refPartText(ref.b, ref.kind)}`;
}
