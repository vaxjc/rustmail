// Formatos de número al estilo de las hojas de cálculo («#,##0.00», «0%», «dd/mm/yyyy», «[Red]»...).
// Los códigos se guardan en forma canónica (punto decimal, coma de miles); al mostrar se usan los
// separadores de la configuración regional.

import { ERROR_ES, isError, serialToDate, serialToTime, type Scalar } from "./values";

export interface FormatLocale {
  decimal: "." | ",";
  /** Idioma de nombres de meses/días, VERDADERO/FALSO y errores. */
  lang: "es" | "en";
}

export const FMT_ES: FormatLocale = { decimal: ",", lang: "es" };
export const FMT_EN: FormatLocale = { decimal: ".", lang: "en" };

export interface Formatted {
  text: string;
  color?: string;
}

const MONTHS = {
  es: ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"],
  en: ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
};
const DAYS = {
  es: ["domingo", "lunes", "martes", "miércoles", "jueves", "viernes", "sábado"],
  en: ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"],
};

const COLORS: Record<string, string> = {
  red: "#d93025",
  rojo: "#d93025",
  blue: "#1a73e8",
  azul: "#1a73e8",
  green: "#188038",
  verde: "#188038",
  black: "#202124",
  negro: "#202124",
  white: "#ffffff",
  blanco: "#ffffff",
  yellow: "#f9ab00",
  amarillo: "#f9ab00",
  magenta: "#c5221f",
  cyan: "#12b5cb",
};

type Item =
  | { k: "lit"; s: string }
  | { k: "num"; intZeros: number; intDigits: number; group: boolean; scale: number; decZeros: number; decDigits: number; decQ: number; hasPoint: boolean }
  | { k: "exp"; sign: "+" | "-"; digits: number }
  | { k: "text" }
  | { k: "date"; t: string };

interface Section {
  items: Item[];
  color?: string;
  cond?: { op: string; v: number };
  isDate: boolean;
  percent: number;
  elapsed: boolean;
  ampm: boolean;
  hasNum: boolean;
}

interface Compiled {
  sections: Section[];
  general: boolean;
}

const cache = new Map<string, Compiled>();

function splitSections(fmt: string): string[] {
  const out: string[] = [];
  let cur = "";
  let q = false;
  let br = false;
  for (let i = 0; i < fmt.length; i++) {
    const ch = fmt[i];
    if (ch === "\\" && !q) {
      cur += ch + (fmt[i + 1] ?? "");
      i++;
      continue;
    }
    if (ch === '"') q = !q;
    else if (!q && ch === "[") br = true;
    else if (!q && ch === "]") br = false;
    if (ch === ";" && !q && !br) {
      out.push(cur);
      cur = "";
      continue;
    }
    cur += ch;
  }
  out.push(cur);
  return out;
}

function compileSection(src: string): Section {
  const sec: Section = { items: [], isDate: false, percent: 0, elapsed: false, ampm: false, hasNum: false };
  const lit = (s: string) => {
    const last = sec.items[sec.items.length - 1];
    if (last && last.k === "lit") last.s += s;
    else sec.items.push({ k: "lit", s });
  };
  let i = 0;
  const n = src.length;
  const lower = src.toLowerCase();
  // ¿Es de fecha? (letras de fecha fuera de comillas)
  {
    let q = false;
    for (let j = 0; j < n; j++) {
      const ch = src[j];
      if (ch === "\\") {
        j++;
        continue;
      }
      if (ch === '"') q = !q;
      if (q) continue;
      if (ch === "[") {
        const end = src.indexOf("]", j);
        const inner = src.slice(j + 1, end).toLowerCase();
        if (/^(h+|m+|s+)$/.test(inner)) sec.isDate = true;
        j = end < 0 ? n : end;
        continue;
      }
      if ("dyhsa".includes(lower[j]) && !(lower[j] === "a" && /^am\/pm|^a\/p/.test(lower.slice(j)))) {
        if (lower[j] === "a" && lower[j + 1] !== "a") continue;
        sec.isDate = true;
      }
      if (lower[j] === "m" && !/[0#?]/.test(src)) sec.isDate = true;
    }
  }
  while (i < n) {
    const ch = src[i];
    const lc = lower[i];
    if (ch === '"') {
      const end = src.indexOf('"', i + 1);
      lit(src.slice(i + 1, end < 0 ? n : end));
      i = end < 0 ? n : end + 1;
      continue;
    }
    if (ch === "\\") {
      lit(src[i + 1] ?? "");
      i += 2;
      continue;
    }
    if (ch === "_") {
      lit(" ");
      i += 2;
      continue;
    }
    if (ch === "*") {
      i += 2;
      continue;
    }
    if (ch === "[") {
      const end = src.indexOf("]", i);
      const inner = src.slice(i + 1, end < 0 ? n : end);
      i = end < 0 ? n : end + 1;
      const il = inner.toLowerCase();
      if (COLORS[il]) sec.color = COLORS[il];
      else if (/^color\d+$/.test(il)) continue;
      else if (/^(h+|m+|s+)$/.test(il)) {
        sec.elapsed = true;
        sec.items.push({ k: "date", t: `[${il}]` });
      } else if (inner.startsWith("$")) {
        const sym = inner.slice(1).split("-")[0];
        lit(sym);
      } else {
        const m = /^(<=|>=|<>|<|>|=)(-?\d+(?:\.\d+)?)$/.exec(inner);
        if (m) sec.cond = { op: m[1], v: parseFloat(m[2]) };
      }
      continue;
    }
    if (ch === "@") {
      sec.items.push({ k: "text" });
      i++;
      continue;
    }
    if (sec.isDate) {
      if (lower.startsWith("am/pm", i)) {
        sec.ampm = true;
        sec.items.push({ k: "date", t: "AM/PM" });
        i += 5;
        continue;
      }
      if (lower.startsWith("a/p", i)) {
        sec.ampm = true;
        sec.items.push({ k: "date", t: "A/P" });
        i += 3;
        continue;
      }
      if ("ydmhsa".includes(lc)) {
        let j = i;
        while (j < n && lower[j] === lc) j++;
        let t = lower.slice(i, j);
        if (lc === "a") t = t.replace(/a/g, "y");
        sec.items.push({ k: "date", t });
        i = j;
        continue;
      }
      if (ch === "." && src[i + 1] === "0") {
        let j = i + 1;
        while (j < n && src[j] === "0") j++;
        sec.items.push({ k: "date", t: `.${"0".repeat(j - i - 1)}` });
        i = j;
        continue;
      }
      lit(ch);
      i++;
      continue;
    }
    if ("0#?".includes(ch) || (ch === "." && /[0#?]/.test(src[i + 1] ?? "")) || (ch === "," && /[0#?]/.test(src[i - 1] ?? "") && /[0#?,.]/.test(src[i + 1] ?? ""))) {
      if (sec.hasNum) {
        lit(ch);
        i++;
        continue;
      }
      let j = i;
      while (j < n && "0#?,.".includes(src[j])) j++;
      const pat = src.slice(i, j);
      const dot = pat.indexOf(".");
      let intPart = dot >= 0 ? pat.slice(0, dot) : pat;
      const decPart = dot >= 0 ? pat.slice(dot + 1).replace(/,/g, "") : "";
      let scale = 0;
      while (intPart.endsWith(",")) {
        scale++;
        intPart = intPart.slice(0, -1);
      }
      const group = intPart.includes(",");
      const ip = intPart.replace(/,/g, "");
      sec.items.push({
        k: "num",
        intZeros: (ip.match(/0/g) ?? []).length + (ip.match(/\?/g) ?? []).length,
        intDigits: ip.length,
        group,
        scale,
        decZeros: (decPart.match(/0/g) ?? []).length,
        decQ: (decPart.match(/\?/g) ?? []).length,
        decDigits: decPart.length,
        hasPoint: dot >= 0,
      });
      sec.hasNum = true;
      i = j;
      const em = /^[eE]([+-])(0+)/.exec(src.slice(i));
      if (em) {
        sec.items.push({ k: "exp", sign: em[1] as "+" | "-", digits: em[2].length });
        i += em[0].length;
      }
      continue;
    }
    if (ch === "%") {
      sec.percent++;
      lit("%");
      i++;
      continue;
    }
    lit(ch);
    i++;
  }
  return sec;
}

function compile(fmt: string): Compiled {
  let c = cache.get(fmt);
  if (c) return c;
  const general = !fmt || fmt.toLowerCase() === "general";
  c = { general, sections: general ? [] : splitSections(fmt).map(compileSection) };
  cache.set(fmt, c);
  return c;
}

function groupDigits(s: string, sep: string): string {
  return s.replace(/\B(?=(\d{3})+(?!\d))/g, sep);
}

/** Número en formato «General»: hasta 11 caracteres significativos. */
export function formatGeneral(n: number, loc: FormatLocale): string {
  if (!isFinite(n)) return loc.lang === "es" ? ERROR_ES["#NUM!"] : "#NUM!";
  let s: string;
  const a = Math.abs(n);
  if (a !== 0 && (a >= 1e11 || a < 1e-9)) {
    s = n.toExponential(5).replace(/\.?0+e/, "e").replace("e", "E");
    s = s.replace(/E\+?(-?)(\d)$/, "E+$1$2").replace("E+-", "E-");
    if (!/E[+-]\d\d/.test(s)) s = s.replace(/E([+-])(\d)$/, "E$10$2");
  } else if (Number.isInteger(n)) s = String(n);
  else {
    const intLen = Math.floor(a).toString().length;
    const dec = Math.max(0, 10 - intLen);
    s = n.toFixed(dec).replace(/\.?0+$/, "");
    if (s === "-0") s = "0";
  }
  return loc.decimal === "," ? s.replace(".", ",") : s;
}

function formatNumberItems(sec: Section, value: number, loc: FormatLocale, signed: boolean): string {
  let v = value * Math.pow(100, sec.percent);
  const numItem = sec.items.find((x) => x.k === "num") as Extract<Item, { k: "num" }> | undefined;
  const expItem = sec.items.find((x) => x.k === "exp") as Extract<Item, { k: "exp" }> | undefined;
  if (numItem) v /= Math.pow(1000, numItem.scale);
  const neg = v < 0;
  let a = Math.abs(v);
  let numText = "";
  let expText = "";
  if (numItem) {
    let exponent = 0;
    if (expItem && a !== 0) {
      exponent = Math.floor(Math.log10(a));
      const intDigits = Math.max(1, numItem.intDigits);
      exponent -= intDigits - 1;
      a = a / Math.pow(10, exponent);
    }
    const decimals = numItem.decDigits;
    let fixed = a.toFixed(decimals);
    if (expItem && parseFloat(fixed) >= Math.pow(10, Math.max(1, numItem.intDigits))) {
      exponent++;
      a /= 10;
      fixed = a.toFixed(decimals);
    }
    let [ip, fp = ""] = fixed.split(".");
    // Decimales opcionales («#»): quitar ceros finales por encima de los obligatorios.
    const minDec = numItem.decZeros + numItem.decQ;
    while (fp.length > minDec && fp.endsWith("0")) fp = fp.slice(0, -1);
    if (fp.length < decimals && numItem.decQ) fp = fp.padEnd(minDec, " ");
    if (ip === "0" && numItem.intZeros === 0) ip = "";
    if (ip.length < numItem.intZeros) ip = ip.padStart(numItem.intZeros, "0");
    if (numItem.group) ip = groupDigits(ip, loc.decimal === "," ? "." : ",");
    const dec = loc.decimal;
    numText = ip + (fp.length || (numItem.hasPoint && numItem.decZeros > 0) ? dec + fp : "");
    if (numItem.hasPoint && !fp.length && numItem.decDigits > 0 && numItem.decZeros === 0) numText = ip + (ip ? "" : "0");
    if (!numText) numText = "0";
    if (expItem) {
      const es = String(Math.abs(exponent)).padStart(expItem.digits, "0");
      expText = `E${exponent < 0 ? "-" : expItem.sign === "+" ? "+" : ""}${es}`;
    }
  }
  let out = "";
  for (const it of sec.items) {
    if (it.k === "lit") out += it.s;
    else if (it.k === "num") out += numText;
    else if (it.k === "exp") out += expText;
  }
  if (!numItem) out = out || "";
  // Solo signo si no hay sección negativa propia y el número redondeado no es cero.
  if (signed && neg && numText && /[1-9]/.test(numText)) out = "-" + out;
  return out;
}

function formatDate(sec: Section, serial: number, loc: FormatLocale): string {
  const { y, m, d, wd } = serialToDate(serial);
  const t = serialToTime(serial);
  let out = "";
  const items = sec.items;
  for (let i = 0; i < items.length; i++) {
    const it = items[i];
    if (it.k === "lit") {
      out += it.s;
      continue;
    }
    if (it.k !== "date") continue;
    const tok = it.t;
    // «m» es minuto si va tras horas o antes de segundos.
    const isMinute = (j: number) => {
      for (let k = j - 1; k >= 0; k--) {
        const p = items[k];
        if (p.k === "date") return p.t.startsWith("h") || p.t.startsWith("[h");
      }
      for (let k = j + 1; k < items.length; k++) {
        const p = items[k];
        if (p.k === "date") return p.t.startsWith("s");
      }
      return false;
    };
    switch (tok[0]) {
      case "y":
        out += tok.length <= 2 ? String(y % 100).padStart(2, "0") : String(y);
        break;
      case "d":
        if (tok.length === 1) out += d;
        else if (tok.length === 2) out += String(d).padStart(2, "0");
        else if (tok.length === 3) out += DAYS[loc.lang][wd].slice(0, 3);
        else out += DAYS[loc.lang][wd];
        break;
      case "m":
        if (tok.length <= 2 && isMinute(i)) out += tok.length === 1 ? t.mi : String(t.mi).padStart(2, "0");
        else if (tok.length === 1) out += m;
        else if (tok.length === 2) out += String(m).padStart(2, "0");
        else if (tok.length === 3) out += MONTHS[loc.lang][m - 1].slice(0, 3);
        else if (tok.length === 5) out += MONTHS[loc.lang][m - 1][0];
        else out += MONTHS[loc.lang][m - 1];
        break;
      case "h": {
        let h = t.h;
        if (sec.ampm) h = h % 12 || 12;
        out += tok.length === 1 ? h : String(h).padStart(2, "0");
        break;
      }
      case "s":
        out += tok.length === 1 ? t.s : String(t.s).padStart(2, "0");
        break;
      case ".":
        out += (loc.decimal === "," ? "," : ".") + String(Math.floor(t.ms)).padStart(3, "0").slice(0, tok.length - 1);
        break;
      case "[": {
        const total = serial * 86400;
        if (tok.startsWith("[h")) out += String(Math.floor(total / 3600)).padStart(tok.length - 2, "0");
        else if (tok.startsWith("[m")) out += String(Math.floor(total / 60)).padStart(tok.length - 2, "0");
        else out += String(Math.floor(total)).padStart(tok.length - 2, "0");
        break;
      }
      case "A":
        out += tok === "AM/PM" ? (t.h < 12 ? "AM" : "PM") : t.h < 12 ? "A" : "P";
        break;
      default:
        break;
    }
  }
  return out;
}

function condMatch(c: { op: string; v: number }, n: number) {
  switch (c.op) {
    case "<":
      return n < c.v;
    case ">":
      return n > c.v;
    case "<=":
      return n <= c.v;
    case ">=":
      return n >= c.v;
    case "=":
      return n === c.v;
    case "<>":
      return n !== c.v;
  }
  return false;
}

export function boolText(b: boolean, loc: FormatLocale) {
  return loc.lang === "es" ? (b ? "VERDADERO" : "FALSO") : b ? "TRUE" : "FALSE";
}

/** Texto que se muestra para un valor con un formato. */
export function formatValue(v: Scalar, fmt: string | undefined, loc: FormatLocale): Formatted {
  if (v === null) return { text: "" };
  if (isError(v)) return { text: loc.lang === "es" ? ERROR_ES[v.code] : v.code };
  if (typeof v === "boolean") return { text: boolText(v, loc) };
  const c = compile(fmt ?? "");
  if (typeof v === "string") {
    const textSec = c.sections.length >= 4 ? c.sections[3] : c.sections.find((s) => s.items.some((i) => i.k === "text"));
    if (!textSec) return { text: v };
    let out = "";
    for (const it of textSec.items) out += it.k === "lit" ? it.s : it.k === "text" ? v : "";
    return { text: out, color: textSec.color };
  }
  if (c.general) return { text: formatGeneral(v, loc) };
  let sec: Section;
  let signed = true;
  const s = c.sections;
  if (s.some((x) => x.cond)) {
    sec = s.find((x) => x.cond && condMatch(x.cond, v)) ?? s.find((x) => !x.cond) ?? s[0];
    signed = !sec.cond || v < 0;
  } else if (v < 0 && s.length >= 2) {
    sec = s[1];
    signed = false;
  } else if (v === 0 && s.length >= 3) sec = s[2];
  else sec = s[0];
  if (sec.items.length === 1 && sec.items[0].k === "text") return { text: formatGeneral(v, loc) };
  if (sec.isDate) {
    if (v < 0 && !sec.elapsed) return { text: "#".repeat(8) };
    return { text: formatDate(sec, v, loc), color: sec.color };
  }
  if (!sec.hasNum && !sec.items.some((i) => i.k === "lit")) return { text: formatGeneral(v, loc), color: sec.color };
  if (!sec.hasNum) {
    // Sin marcadores de número: solo literales (p. ej. "cero").
    return { text: sec.items.map((i) => (i.k === "lit" ? i.s : "")).join(""), color: sec.color };
  }
  return { text: formatNumberItems(sec, v, loc, signed), color: sec.color };
}

/** ¿El formato es de fecha u hora? */
export function isDateFormat(fmt: string | undefined): boolean {
  if (!fmt) return false;
  const c = compile(fmt);
  return c.sections.length > 0 && c.sections[0].isDate;
}

/** Formatos predefinidos (códigos canónicos). */
export const PRESET_FORMATS = {
  general: "General",
  number: "#,##0.00",
  integer: "#,##0",
  currency: '#,##0.00 "€"',
  currencyUsd: '"$"#,##0.00',
  accounting: '#,##0.00 "€";[Red]-#,##0.00 "€"',
  percent: "0.00%",
  percentInt: "0%",
  scientific: "0.00E+00",
  date: "dd/mm/yyyy",
  longDate: 'dddd, d "de" mmmm "de" yyyy',
  time: "hh:mm:ss",
  shortTime: "hh:mm",
  dateTime: "dd/mm/yyyy hh:mm:ss",
  duration: "[h]:mm:ss",
  text: "@",
} as const;

/** Cambia el número de decimales de un formato (botones «aumentar/disminuir decimales»). */
export function adjustDecimals(fmt: string | undefined, delta: number, sample: number): string {
  let f = !fmt || fmt.toLowerCase() === "general" ? "" : fmt;
  if (!f) {
    // Partir de los decimales que se ven ahora.
    const s = formatGeneral(sample, FMT_EN);
    const dec = s.includes(".") && !s.includes("E") ? s.split(".")[1].length : 0;
    const n = Math.max(0, dec + delta);
    return n ? `0.${"0".repeat(n)}` : "0";
  }
  return splitSections(f)
    .map((sec) => {
      if (/[dyhs]/i.test(sec.replace(/"[^"]*"/g, "")) && !/[0#]/.test(sec)) return sec;
      const m = /([#0?,]*[#0?])(?:\.([#0?]*))?/.exec(sec.replace(/"[^"]*"/g, (x) => "\u0000".repeat(x.length)));
      if (!m) return sec;
      const start = m.index;
      const end = start + m[0].length;
      const cur = m[2]?.length ?? 0;
      const n = Math.max(0, cur + delta);
      const rep = m[1] + (n ? "." + "0".repeat(n) : "");
      return sec.slice(0, start) + rep + sec.slice(end);
    })
    .join(";");
}
