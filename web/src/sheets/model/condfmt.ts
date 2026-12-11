// Formato condicional: qué estilo extra lleva cada celda según sus reglas.

import { isError, moveFormula, parseNumberText, type Scalar } from "../engine";
import { compare } from "../engine/functions/helpers";
import type { CondFormat, Rect, Style } from "./types";
import type { SheetView } from "./workbook";

interface Active {
  rect: Rect;
  cf: CondFormat;
  /** Para escalas de color: mínimo, punto medio y máximo. */
  scale?: { lo: number; mid: number; hi: number; cLo: number[]; cMid?: number[]; cHi: number[] };
  dup?: Map<string, number>;
}

const hex = (c: string) => {
  const m = /^#?([0-9a-f]{6})$/i.exec(c.trim());
  const n = m ? parseInt(m[1], 16) : 0xffffff;
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
};
const mix = (a: number[], b: number[], t: number) => "#" + a.map((x, i) => Math.round(x + (b[i] - x) * t).toString(16).padStart(2, "0")).join("");

/** Evaluador de reglas de una hoja (se rehace cuando cambia el libro). */
export class CondEvaluator {
  private list: Active[] = [];
  readonly empty: boolean;

  constructor(private v: SheetView) {
    const cfs = [...v.condFormats.values()].sort((a, b) => a.order - b.order);
    for (const cf of cfs) {
      const rect = v.rectOf(cf.range);
      if (!rect) continue;
      const a: Active = { rect, cf };
      if (cf.rule.type === "scale") {
        // Mín/máx reales del rango (las celdas usadas).
        let lo = Infinity;
        let hi = -Infinity;
        const used = v.usedBounds();
        for (let r = rect.r1; r <= Math.min(rect.r2, used.rows - 1); r++)
          for (let c = rect.c1; c <= Math.min(rect.c2, used.cols - 1); c++) {
            const x = v.value(r, c);
            if (typeof x === "number") {
              if (x < lo) lo = x;
              if (x > hi) hi = x;
            }
          }
        if (lo !== Infinity) a.scale = { lo, hi, mid: (lo + hi) / 2, cLo: hex(cf.rule.min), cMid: cf.rule.mid ? hex(cf.rule.mid) : undefined, cHi: hex(cf.rule.max) };
      }
      if (cf.rule.type === "duplicate") {
        const counts = new Map<string, number>();
        const used = v.usedBounds();
        for (let r = rect.r1; r <= Math.min(rect.r2, used.rows - 1); r++)
          for (let c = rect.c1; c <= Math.min(rect.c2, used.cols - 1); c++) {
            const x = v.value(r, c);
            if (x === null || x === "" || isError(x)) continue;
            const k = String(x).toLowerCase();
            counts.set(k, (counts.get(k) ?? 0) + 1);
          }
        a.dup = counts;
      }
      this.list.push(a);
    }
    this.empty = this.list.length === 0;
  }

  /** Estilo adicional de una celda, o null. */
  styleAt(r: number, c: number): Partial<Style> | null {
    if (this.empty) return null;
    let out: Partial<Style> | null = null;
    for (const a of this.list) {
      const { rect } = a;
      if (r < rect.r1 || r > rect.r2 || c < rect.c1 || c > rect.c2) continue;
      const st = this.match(a, r, c);
      if (st) out = { ...st, ...(out ?? {}) };
    }
    return out;
  }

  private match(a: Active, r: number, c: number): Partial<Style> | null {
    const v = this.v;
    const rule = a.cf.rule;
    const val = v.value(r, c);
    switch (rule.type) {
      case "blank":
        return val === null || val === "" ? a.cf.style : null;
      case "notBlank":
        return val !== null && val !== "" ? a.cf.style : null;
      case "duplicate": {
        if (val === null || val === "" || isError(val)) return null;
        return (a.dup?.get(String(val).toLowerCase()) ?? 0) > 1 ? a.cf.style : null;
      }
      case "text": {
        if (val === null) return null;
        const t = v.display(r, c).text.toLowerCase();
        const q = rule.a.toLowerCase();
        const ok = rule.op === "contains" ? t.includes(q) : rule.op === "notContains" ? !t.includes(q) : rule.op === "starts" ? t.startsWith(q) : rule.op === "ends" ? t.endsWith(q) : t === q;
        return ok ? a.cf.style : null;
      }
      case "cell": {
        if (val === null || val === "" || isError(val)) return null;
        const A = this.operand(rule.a, r, c, a.rect);
        const cmp = (x: Scalar) => compare(val, x);
        let ok = false;
        switch (rule.op) {
          case "gt":
            ok = cmp(A) > 0;
            break;
          case "lt":
            ok = cmp(A) < 0;
            break;
          case "gte":
            ok = cmp(A) >= 0;
            break;
          case "lte":
            ok = cmp(A) <= 0;
            break;
          case "eq":
            ok = cmp(A) === 0;
            break;
          case "neq":
            ok = cmp(A) !== 0;
            break;
          case "between": {
            const B = this.operand(rule.b ?? rule.a, r, c, a.rect);
            ok = cmp(A) >= 0 && cmp(B) <= 0;
            break;
          }
        }
        return ok ? a.cf.style : null;
      }
      case "formula": {
        const f = rule.f.startsWith("=") ? rule.f : `=${rule.f}`;
        // La fórmula está escrita para la esquina superior izquierda: se desplaza a la celda.
        const res = v.model.engine.evaluateAt(v.id, r, c, shift(f, r - a.rect.r1, c - a.rect.c1));
        return res === true || (typeof res === "number" && res !== 0) ? a.cf.style : null;
      }
      case "scale": {
        if (typeof val !== "number" || !a.scale) return null;
        const s = a.scale;
        if (s.hi === s.lo) return { bg: mix(s.cLo, s.cHi, 0.5) };
        if (s.cMid) {
          if (val <= s.mid) return { bg: mix(s.cLo, s.cMid, (val - s.lo) / (s.mid - s.lo || 1)) };
          return { bg: mix(s.cMid, s.cHi, (val - s.mid) / (s.hi - s.mid || 1)) };
        }
        return { bg: mix(s.cLo, s.cHi, (val - s.lo) / (s.hi - s.lo)) };
      }
    }
    return null;
  }

  private operand(text: string, r: number, c: number, rect: Rect): Scalar {
    const t = text.trim();
    if (t.startsWith("=")) return this.v.model.engine.evaluateAt(this.v.id, r, c, shift(t, r - rect.r1, c - rect.c1));
    const n = parseNumberText(t, this.v.model.decimal);
    if (n !== null) return n;
    return t;
  }
}

const shiftCache = new Map<string, string>();
function shift(f: string, dr: number, dc: number): string {
  if (!dr && !dc) return f;
  const k = `${dr},${dc},${f}`;
  let s = shiftCache.get(k);
  if (s === undefined) {
    s = moveFormula(f, dr, dc);
    if (shiftCache.size > 20000) shiftCache.clear();
    shiftCache.set(k, s);
  }
  return s;
}
