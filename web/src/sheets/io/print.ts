// Imprimir / guardar como PDF (tabla HTML de la hoja en un marco oculto) y vista previa en texto para Drive.

import { isError } from "../engine";
import type { Border, Style } from "../model/types";
import type { WorkbookModel } from "../model/workbook";

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

function borderCss(b?: Border) {
  if (!b) return "";
  const w = b.s === "thick" ? 3 : b.s === "medium" ? 2 : b.s === "double" ? 3 : 1;
  const st = b.s === "dashed" ? "dashed" : b.s === "dotted" ? "dotted" : b.s === "double" ? "double" : "solid";
  return `${w}px ${st} ${b.c || "#000"}`;
}

function css(s: Style, isNum: boolean): string {
  const p: string[] = [];
  if (s.b) p.push("font-weight:bold");
  if (s.i) p.push("font-style:italic");
  if (s.u || s.st) p.push(`text-decoration:${s.u ? "underline " : ""}${s.st ? "line-through" : ""}`);
  if (s.fc) p.push(`color:${s.fc}`);
  if (s.bg) p.push(`background:${s.bg}`);
  if (s.ff) p.push(`font-family:${s.ff}`);
  if (s.fs) p.push(`font-size:${s.fs}pt`);
  p.push(`text-align:${s.ha ?? (isNum ? "right" : "left")}`);
  p.push(`vertical-align:${s.va === "top" ? "top" : s.va === "middle" ? "middle" : "bottom"}`);
  if (s.wrap === "wrap") p.push("white-space:pre-wrap");
  if (s.bt) p.push(`border-top:${borderCss(s.bt)}`);
  if (s.bb) p.push(`border-bottom:${borderCss(s.bb)}`);
  if (s.bl) p.push(`border-left:${borderCss(s.bl)}`);
  if (s.br) p.push(`border-right:${borderCss(s.br)}`);
  return p.join(";");
}

/** Tabla HTML del área usada de una hoja. */
export function sheetHtml(model: WorkbookModel, sheetId: string, maxRows = 20000): string {
  const v = model.view(sheetId);
  if (!v) return "";
  const used = v.usedBounds();
  const rows = Math.min(used.rows, maxRows);
  const cols = used.cols;
  const merges = v.merged();
  const covered = new Set<string>();
  const spans = new Map<string, { rs: number; cs: number }>();
  for (const m of merges) {
    spans.set(`${m.r1}:${m.c1}`, { rs: m.r2 - m.r1 + 1, cs: m.c2 - m.c1 + 1 });
    for (let r = m.r1; r <= m.r2; r++) for (let c = m.c1; c <= m.c2; c++) if (r !== m.r1 || c !== m.c1) covered.add(`${r}:${c}`);
  }
  let html = `<table><colgroup>`;
  for (let c = 0; c < cols; c++) if (!v.isColHidden(c)) html += `<col style="width:${v.colWidth(c)}px">`;
  html += `</colgroup>`;
  for (let r = 0; r < rows; r++) {
    if (v.isRowHidden(r)) continue;
    html += `<tr style="height:${v.rowHeight(r)}px">`;
    for (let c = 0; c < cols; c++) {
      if (v.isColHidden(c) || covered.has(`${r}:${c}`)) continue;
      const s = v.style(r, c);
      const d = v.display(r, c, s);
      const sp = spans.get(`${r}:${c}`);
      const attrs = sp ? ` rowspan="${sp.rs}" colspan="${sp.cs}"` : "";
      const color = d.color ? `;color:${d.color}` : isError(d.v) ? ";color:#d93025" : "";
      html += `<td${attrs} style="${css(s, typeof d.v === "number")}${color}">${esc(typeof d.v === "boolean" && !d.text ? "" : d.text)}</td>`;
    }
    html += `</tr>`;
  }
  return html + `</table>`;
}

export function printSheet(model: WorkbookModel, sheetId: string) {
  const v = model.view(sheetId);
  if (!v) return;
  const frame = document.createElement("iframe");
  frame.setAttribute("aria-hidden", "true");
  frame.style.cssText = "position:fixed;right:0;bottom:0;width:0;height:0;border:0;visibility:hidden";
  document.body.appendChild(frame);
  const doc = frame.contentDocument!;
  doc.open();
  doc.write(`<!doctype html><html lang="es"><head><meta charset="utf-8"><title>${esc(v.name)}</title><style>
    @page { margin: 12mm; }
    body { font: 10pt Arial, sans-serif; color: #000; margin: 0; }
    table { border-collapse: collapse; table-layout: fixed; }
    td { padding: 1px 4px; overflow: hidden; white-space: pre; border: 0.5px solid #d0d0d0; }
    h1 { font-size: 12pt; margin: 0 0 6px; }
  </style></head><body><h1>${esc(v.name)}</h1>${sheetHtml(model, sheetId)}</body></html>`);
  doc.close();
  const done = () => window.setTimeout(() => frame.remove(), 1000);
  frame.contentWindow!.addEventListener("afterprint", done);
  window.setTimeout(() => {
    frame.contentWindow!.focus();
    frame.contentWindow!.print();
    window.setTimeout(done, 60000);
  }, 100);
}

/** Texto de vista previa (primeras filas de la primera hoja visible). */
export function workbookPreview(model: WorkbookModel): string {
  const first = model.sheetList().find((s) => !s.hidden);
  if (!first) return "";
  const v = model.view(first.id)!;
  const used = v.usedBounds();
  const lines: string[] = [];
  let total = 0;
  for (let r = 0; r < Math.min(used.rows, 40) && total < 1200; r++) {
    const cells: string[] = [];
    for (let c = 0; c < Math.min(used.cols, 10); c++) cells.push(v.display(r, c).text);
    while (cells.length && !cells[cells.length - 1]) cells.pop();
    const line = cells.join("\t");
    lines.push(line);
    total += line.length + 1;
  }
  while (lines.length && !lines[lines.length - 1]) lines.pop();
  return lines.join("\n");
}
