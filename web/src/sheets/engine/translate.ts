// Formula rewriting: locale settings (canonical ↔ visible), copy/fill
// (relative references), inserting/deleting rows and columns, renaming sheets.

import { MAX_COLS, MAX_ROWS } from "./address";
import { displayName, getFunction, isKnownEnglishOnly, resolveFunction } from "./functions";
import { LOCALE_EN, refText, tokenize, type FormulaLocale, type RefInfo, type Tok } from "./lexer";
import { ERROR_ES } from "./values";

function numText(t: Extract<Tok, { t: "num" }>, decimal: "." | ","): string {
  const s = t.s.replace(",", ".");
  return decimal === "," ? s.replace(".", ",") : s;
}

/** Joins the tokens into text for a locale. */
function render(toks: Tok[], loc: FormulaLocale): string {
  let out = "";
  let braces = 0;
  for (const t of toks) {
    switch (t.t) {
      case "num":
        out += numText(t, loc.decimal);
        break;
      case "str":
        out += `"${t.v.replace(/"/g, '""')}"`;
        break;
      case "bool":
        out += loc.names === "es" ? (t.v ? "VERDADERO" : "FALSO") : t.v ? "TRUE" : "FALSE";
        break;
      case "err":
        out += loc.names === "es" ? ERROR_ES[t.v] : t.v;
        break;
      case "ref":
        out += refText(t.ref, loc.names === "es" ? "#¡REF!" : "#REF!");
        break;
      case "func": {
        const canon = resolveFunction(t.name);
        out += getFunction(canon) ? displayName(canon, loc.names) : t.s.toUpperCase();
        break;
      }
      case "sep":
        out += loc.argSep;
        break;
      case "lb":
        braces++;
        out += "{";
        break;
      case "rb":
        braces--;
        out += "}";
        break;
      case "arow":
        out += ";";
        break;
      case "acol":
        out += loc.decimal === "," ? "\\" : ",";
        break;
      default:
        out += t.s;
    }
  }
  void braces;
  return out;
}

/**
 * Formula typed by the user → canonical form (English names, "," between arguments,
 * decimal point). Accepts Spanish names with ";" and English names with "," in any
 * locale: if the formula has no ";" and uses English functions, it's read as English.
 */
export function toCanonical(input: string, loc: FormulaLocale): string {
  if (!input.startsWith("=")) return input;
  const body = input.slice(1);
  let useLoc = loc;
  if (loc.decimal === "," || loc.argSep === ";") {
    const probe = tokenize(body, LOCALE_EN);
    const hasSemicolon = probe.some((t) => t.t === "sep" && t.s === ";");
    const englishFns = probe.some((t) => t.t === "func" && isKnownEnglishOnly(t.name));
    if (!hasSemicolon && englishFns) useLoc = LOCALE_EN;
  }
  return "=" + render(tokenize(body, useLoc), LOCALE_EN);
}

/** Canonical form → visible text in the locale. */
export function toDisplay(canonical: string, loc: FormulaLocale): string {
  if (!canonical.startsWith("=")) return canonical;
  if (loc.names === "en" && loc.decimal === "." && loc.argSep === ",") return canonical;
  return "=" + render(tokenize(canonical.slice(1), LOCALE_EN), loc);
}

function mapRefs(canonical: string, fn: (ref: RefInfo) => RefInfo | null): string {
  if (!canonical.startsWith("=")) return canonical;
  const toks = tokenize(canonical.slice(1), LOCALE_EN);
  let changed = false;
  for (const t of toks) {
    if (t.t !== "ref" || t.ref.invalid) continue;
    const r = fn(t.ref);
    if (r === t.ref) continue;
    changed = true;
    (t as { ref: RefInfo }).ref = r ?? { ...t.ref, invalid: true };
  }
  if (!changed) return canonical;
  return "=" + render(toks, LOCALE_EN);
}

/** Copy or fill: moves the relative parts of the references. */
export function moveFormula(canonical: string, dr: number, dc: number): string {
  if (!dr && !dc) return canonical;
  return mapRefs(canonical, (ref) => {
    const a = { ...ref.a };
    const b = { ...ref.b };
    if (ref.kind !== "cols") {
      if (!a.absRow) a.row += dr;
      if (!b.absRow) b.row += dr;
    }
    if (ref.kind !== "rows") {
      if (!a.absCol) a.col += dc;
      if (!b.absCol) b.col += dc;
    }
    if (a.row < 0 || b.row < 0 || a.col < 0 || b.col < 0 || a.row >= MAX_ROWS || b.row >= MAX_ROWS || a.col >= MAX_COLS || b.col >= MAX_COLS) return null;
    return { ...ref, a, b };
  });
}

export interface StructOp {
  /** Sheet (name) where rows/columns are inserted or deleted. */
  sheet: string;
  axis: "row" | "col";
  /** Index (0-based) and count: positive = insert, negative = delete. */
  at: number;
  count: number;
}

/** Adjusts references after inserting or deleting rows or columns. `home` = the formula's sheet. */
export function shiftFormula(canonical: string, home: string, op: StructOp): string {
  const target = op.sheet.toLowerCase();
  return mapRefs(canonical, (ref) => {
    const sheet = (ref.sheet ?? home).toLowerCase();
    if (sheet !== target) return ref;
    const isRow = op.axis === "row";
    if (isRow && ref.kind === "cols") return ref;
    if (!isRow && ref.kind === "rows") return ref;
    const get = (p: RefInfo["a"]) => (isRow ? p.row : p.col);
    const set = (p: RefInfo["a"], v: number) => (isRow ? { ...p, row: v } : { ...p, col: v });
    let lo = Math.min(get(ref.a), get(ref.b));
    let hi = Math.max(get(ref.a), get(ref.b));
    const swap = get(ref.a) > get(ref.b);
    if (op.count > 0) {
      if (lo >= op.at) lo += op.count;
      if (hi >= op.at) hi += op.count;
    } else {
      const n = -op.count;
      const end = op.at + n; // exclusive
      if (lo >= op.at && hi < end) return null;
      const nlo = lo < op.at ? lo : lo >= end ? lo - n : op.at;
      const nhi = hi < op.at ? hi : hi >= end ? hi - n : op.at - 1;
      lo = nlo;
      hi = nhi;
      if (hi < lo) return null;
    }
    if (lo === Math.min(get(ref.a), get(ref.b)) && hi === Math.max(get(ref.a), get(ref.b))) return ref;
    const a = set(ref.a, swap ? hi : lo);
    const b = set(ref.b, swap ? lo : hi);
    return { ...ref, a, b };
  });
}

/** Renames a sheet in the references. */
export function renameSheetInFormula(canonical: string, oldName: string, newName: string): string {
  const low = oldName.toLowerCase();
  return mapRefs(canonical, (ref) => (ref.sheet !== undefined && ref.sheet.toLowerCase() === low ? { ...ref, sheet: newName } : ref));
}

/** Marks references to a deleted sheet as #REF!. */
export function dropSheetInFormula(canonical: string, name: string): string {
  const low = name.toLowerCase();
  return mapRefs(canonical, (ref) => (ref.sheet !== undefined && ref.sheet.toLowerCase() === low ? null : ref));
}

/** References in a (visible) formula text with their position, to colour them while editing. */
export function refsForHighlight(text: string, loc: FormulaLocale): { start: number; end: number; ref: RefInfo }[] {
  if (!text.startsWith("=")) return [];
  const toks = tokenize(text.slice(1), loc);
  const out: { start: number; end: number; ref: RefInfo }[] = [];
  let pos = 1;
  for (const t of toks) {
    if (t.t === "ref" && !t.ref.invalid) out.push({ start: pos, end: pos + t.s.length, ref: t.ref });
    pos += t.s.length;
  }
  return out;
}

/** Function and argument the cursor is in (for the argument help). */
export function fnAtCursor(text: string, cursor: number, loc: FormulaLocale): { name: string; argIndex: number } | null {
  if (!text.startsWith("=")) return null;
  const toks = tokenize(text.slice(1, cursor), loc);
  const stack: { name: string | null; arg: number }[] = [];
  for (let i = 0; i < toks.length; i++) {
    const t = toks[i];
    if (t.t === "lp") {
      const prev = toks.slice(0, i).reverse().find((x) => x.t !== "ws");
      stack.push({ name: prev && prev.t === "func" ? prev.name : null, arg: 0 });
    } else if (t.t === "rp") stack.pop();
    else if (t.t === "sep" && stack.length) stack[stack.length - 1].arg++;
  }
  for (let i = stack.length - 1; i >= 0; i--) if (stack[i].name) return { name: resolveFunction(stack[i].name!), argIndex: stack[i].arg };
  return null;
}

/** Word being typed at the end (to autocomplete functions). */
export function partialFunctionAt(text: string, cursor: number): { start: number; word: string } | null {
  if (!text.startsWith("=")) return null;
  const before = text.slice(0, cursor);
  const m = /([A-Za-zÁÉÍÓÚÜÑáéíóúüñ_][A-Za-z0-9_.ÁÉÍÓÚÜÑáéíóúüñ]*)$/.exec(before);
  if (!m) return null;
  const start = cursor - m[1].length;
  const prev = before[start - 1];
  if (prev && /[A-Za-z0-9_$!'"]/.test(prev)) return null;
  // Not inside a quoted string.
  const quotes = (before.slice(0, start).match(/"/g) ?? []).length;
  if (quotes % 2) return null;
  return { start, word: m[1] };
}
