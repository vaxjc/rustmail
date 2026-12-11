// Portapapeles: TSV y tablas HTML (desde y hacia otras hojas de cálculo) y copia interna con fórmulas.

import type { Raw, Style } from "../model/types";

export interface ClipCell {
  raw?: Raw;
  style?: Style;
  text: string;
}

export interface InternalClip {
  id: string;
  sheet: string;
  r1: number;
  c1: number;
  cells: ClipCell[][];
  cut: boolean;
}

let internal: InternalClip | null = null;

export function setInternalClip(c: InternalClip | null) {
  internal = c;
}
export function getInternalClip() {
  return internal;
}

/** Texto TSV (comillas si la celda tiene tabuladores, saltos o comillas). */
export function toTSV(rows: string[][]): string {
  return rows.map((r) => r.map((t) => (/[\t\n"]/.test(t) ? `"${t.replace(/"/g, '""')}"` : t)).join("\t")).join("\n");
}

/** Analiza TSV/CSV con comillas (rápido, sin expresiones regulares por celda). */
export function parseDelimited(text: string, delim = "\t"): string[][] {
  const out: string[][] = [];
  let row: string[] = [];
  let i = 0;
  const n = text.length;
  if (text.charCodeAt(0) === 0xfeff) i = 1;
  let field = "";
  let quoted = false;
  let atStart = true;
  while (i < n) {
    const ch = text[i];
    if (quoted) {
      if (ch === '"') {
        if (text[i + 1] === '"') {
          field += '"';
          i += 2;
          continue;
        }
        quoted = false;
        i++;
        continue;
      }
      field += ch;
      i++;
      continue;
    }
    if (ch === '"' && atStart) {
      quoted = true;
      atStart = false;
      i++;
      continue;
    }
    if (ch === delim) {
      row.push(field);
      field = "";
      atStart = true;
      i++;
      continue;
    }
    if (ch === "\n" || ch === "\r") {
      row.push(field);
      out.push(row);
      row = [];
      field = "";
      atStart = true;
      if (ch === "\r" && text[i + 1] === "\n") i++;
      i++;
      continue;
    }
    field += ch;
    atStart = false;
    i++;
  }
  if (field !== "" || row.length) {
    row.push(field);
    out.push(row);
  }
  return out;
}

const escapeHtml = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

function styleCss(s?: Style): string {
  if (!s) return "";
  const p: string[] = [];
  if (s.b) p.push("font-weight:bold");
  if (s.i) p.push("font-style:italic");
  if (s.u || s.st) p.push(`text-decoration:${[s.u ? "underline" : "", s.st ? "line-through" : ""].join(" ").trim()}`);
  if (s.fc) p.push(`color:${s.fc}`);
  if (s.bg) p.push(`background-color:${s.bg}`);
  if (s.ff) p.push(`font-family:${s.ff}`);
  if (s.fs) p.push(`font-size:${s.fs}pt`);
  if (s.ha) p.push(`text-align:${s.ha}`);
  return p.join(";");
}

export function toHTML(cells: ClipCell[][], clipId: string): string {
  const rows = cells
    .map((r) => `<tr>${r.map((c) => `<td style="${styleCss(c.style)}">${escapeHtml(c.text).replace(/\n/g, "<br>")}</td>`).join("")}</tr>`)
    .join("");
  return `<meta charset="utf-8"><table data-rustmail-clip="${clipId}" style="border-collapse:collapse">${rows}</table>`;
}

export interface PastedCell {
  text: string;
  style?: Style;
}

function colorToHex(c: string): string | undefined {
  if (!c) return undefined;
  if (c.startsWith("#")) return c;
  const m = /rgba?\((\d+),\s*(\d+),\s*(\d+)(?:,\s*([\d.]+))?\)/.exec(c);
  if (!m) return undefined;
  if (m[4] !== undefined && parseFloat(m[4]) === 0) return undefined;
  return "#" + [m[1], m[2], m[3]].map((x) => Number(x).toString(16).padStart(2, "0")).join("");
}

/** Tabla HTML del portapapeles (otras hojas de cálculo) → celdas con algo de estilo. */
export function parseHTMLTable(html: string): { clipId: string | null; rows: PastedCell[][] } | null {
  if (!/<table/i.test(html)) return null;
  const doc = new DOMParser().parseFromString(html, "text/html");
  const table = doc.querySelector("table");
  if (!table) return null;
  const clipId = table.getAttribute("data-rustmail-clip");
  const out: PastedCell[][] = [];
  const occupied: boolean[][] = [];
  const trs = Array.from(table.querySelectorAll("tr"));
  trs.forEach((tr, ri) => {
    out[ri] ??= [];
    occupied[ri] ??= [];
    let ci = 0;
    for (const td of Array.from(tr.querySelectorAll("td,th"))) {
      while (occupied[ri][ci]) ci++;
      const el = td as HTMLElement;
      const text = (el.innerText ?? el.textContent ?? "").replace(/ /g, " ");
      const brText = Array.from(el.childNodes).some((n) => n.nodeName === "BR") ? el.innerHTML.replace(/<br\s*\/?>/gi, "\n").replace(/<[^>]+>/g, "") : null;
      const st: Style = {};
      const css = el.style;
      if (css.fontWeight === "bold" || Number(css.fontWeight) >= 600 || el.querySelector("b,strong") || td.tagName === "TH") st.b = true;
      if (css.fontStyle === "italic" || el.querySelector("i,em")) st.i = true;
      if (/underline/.test(css.textDecoration)) st.u = true;
      if (/line-through/.test(css.textDecoration)) st.st = true;
      const fc = colorToHex(css.color);
      if (fc && fc !== "#000000") st.fc = fc;
      const bg = colorToHex(css.backgroundColor);
      if (bg && bg !== "#ffffff") st.bg = bg;
      if (css.textAlign === "center" || css.textAlign === "right" || css.textAlign === "left") st.ha = css.textAlign;
      out[ri][ci] = { text: decodeEntities(brText ?? text).trim() === "" ? "" : decodeEntities(brText ?? text), style: Object.keys(st).length ? st : undefined };
      const rs = Math.max(1, Number(td.getAttribute("rowspan")) || 1);
      const cs = Math.max(1, Number(td.getAttribute("colspan")) || 1);
      for (let a = 0; a < rs; a++) {
        occupied[ri + a] ??= [];
        for (let b = 0; b < cs; b++) occupied[ri + a][ci + b] = true;
      }
      ci += cs;
    }
  });
  const width = Math.max(0, ...out.map((r) => r.length));
  return { clipId, rows: out.map((r) => Array.from({ length: width }, (_, i) => r[i] ?? { text: "" })) };
}

function decodeEntities(s: string): string {
  if (!s.includes("&")) return s;
  const t = document.createElement("textarea");
  t.innerHTML = s;
  return t.value;
}
