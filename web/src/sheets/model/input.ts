// Lo que escribe el usuario en una celda → valor guardado (y formato automático si procede).

import { parseDateText, parseNumberText, toCanonical, type FormulaLocale } from "../engine";
import type { Raw } from "./types";

export interface ParsedInput {
  raw: Raw | null;
  /** Formato que conviene aplicar si la celda no tiene uno (fecha, porcentaje, moneda). */
  nf?: string;
}

export function parseInput(text: string, loc: FormulaLocale): ParsedInput {
  if (text === "") return { raw: null };
  if (text.startsWith("=") && text.length > 1) return { raw: toCanonical(text, loc) };
  if (text.startsWith("'")) return { raw: text };
  const t = text.trim();
  if (!t) return { raw: text };
  const up = t.toUpperCase();
  if (up === "VERDADERO" || up === "TRUE") return { raw: true };
  if (up === "FALSO" || up === "FALSE") return { raw: false };
  // Porcentaje
  const pm = /^([+-]?[\d.,]+)\s*%$/.exec(t);
  if (pm) {
    const n = parseNumberText(pm[1], loc.decimal);
    if (n !== null) {
      const dec = pm[1].split(loc.decimal)[1]?.length ?? 0;
      return { raw: n / 100, nf: dec ? `0.${"0".repeat(Math.min(dec, 6))}%` : "0%" };
    }
  }
  // Moneda
  const cm = /^(?:([€$£])\s?([+-]?[\d.,]+)|([+-]?[\d.,]+)\s?([€$£]))$/.exec(t);
  if (cm) {
    const sym = cm[1] ?? cm[4];
    const n = parseNumberText(cm[2] ?? cm[3], loc.decimal);
    if (n !== null) return { raw: n, nf: sym === "€" ? '#,##0.00 "€"' : `"${sym}"#,##0.00` };
  }
  const n = parseNumberText(t, loc.decimal);
  if (n !== null && !/^0\d/.test(t.replace(/^[+-]/, ""))) {
    // «1.234» con coma decimal son miles: formato con separador.
    const grouped = loc.decimal === "," ? /^\d{1,3}(\.\d{3})+(,\d+)?$/.test(t) : /^\d{1,3}(,\d{3})+(\.\d+)?$/.test(t);
    return grouped ? { raw: n, nf: t.includes(loc.decimal) ? "#,##0.00" : "#,##0" } : { raw: n };
  }
  const d = parseDateText(t, true);
  if (d !== null) {
    const hasTime = /\d:\d/.test(t);
    const hasDate = /[/-]|\d\s+[A-Za-z]/.test(t);
    if (hasDate && hasTime) return { raw: d, nf: "dd/mm/yyyy hh:mm" };
    if (hasTime) return { raw: d, nf: /\d:\d\d:\d/.test(t) ? "hh:mm:ss" : "hh:mm" };
    return { raw: d, nf: "dd/mm/yyyy" };
  }
  return { raw: text };
}

/** Texto para editar una celda (lo contrario de parseInput). */
export function editText(raw: Raw | null | undefined, displayFormula: (f: string) => string, decimal: "." | ",", nf?: string): string {
  if (raw === null || raw === undefined) return "";
  if (typeof raw === "boolean") return raw ? "VERDADERO" : "FALSO";
  if (typeof raw === "number") {
    if (nf && /[dyhs]/i.test(nf.replace(/"[^"]*"/g, "")) && !/[0#]/.test(nf)) return dateEditText(raw, nf, decimal);
    if (nf && nf.includes("%")) return numText(raw * 100, decimal) + "%";
    return numText(raw, decimal);
  }
  if (raw.startsWith("=")) return displayFormula(raw);
  return raw;
}

function numText(n: number, decimal: "." | ","): string {
  let s = Number.isInteger(n) ? String(n) : String(parseFloat(n.toPrecision(15)));
  if (decimal === ",") s = s.replace(".", ",");
  return s;
}

function dateEditText(serial: number, nf: string, decimal: "." | ","): string {
  const ms = Date.UTC(1899, 11, 30) + Math.round(serial * 86400000);
  const d = new Date(ms);
  const p = (x: number) => String(x).padStart(2, "0");
  const date = `${p(d.getUTCDate())}/${p(d.getUTCMonth() + 1)}/${d.getUTCFullYear()}`;
  const time = `${p(d.getUTCHours())}:${p(d.getUTCMinutes())}${d.getUTCSeconds() ? `:${p(d.getUTCSeconds())}` : ""}`;
  const hasDate = /[dy]/i.test(nf.replace(/"[^"]*"/g, "")) || (/m/i.test(nf) && !/h/i.test(nf));
  const hasTime = /[hs]/i.test(nf.replace(/"[^"]*"/g, ""));
  void decimal;
  if (hasDate && hasTime) return `${date} ${time}`;
  if (hasTime) return time;
  return date;
}
