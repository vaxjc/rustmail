// CSV / TSV: importar (detecta el separador y el formato decimal) y exportar lo que se ve en la hoja.

import type * as Y from "yjs";
import { makeLocale } from "../engine";
import { parseInput } from "../model/input";
import { parseDelimited } from "../ui/clipboard";
import { readWorkbook, type CellData, type WorkbookData } from "./build";

export function detectDelimiter(text: string): string {
  const head = text.slice(0, 20000).split(/\r?\n/).slice(0, 20).join("\n");
  const count = (ch: string) => head.split(ch).length - 1;
  const tabs = count("\t");
  const semis = count(";");
  const commas = count(",");
  if (tabs >= semis && tabs >= commas && tabs > 0) return "\t";
  if (semis >= commas && semis > 0) return ";";
  return ",";
}

export function importDelimited(text: string, name: string, delim?: string): WorkbookData {
  const d = delim ?? detectDelimiter(text);
  // Con «;» lo habitual es la coma decimal (configuración española); con «,», el punto.
  const decimal = d === "," ? "." : ",";
  const loc = makeLocale(d === "," ? "en" : "es", decimal);
  const rows = parseDelimited(text.replace(/\r?\n$/, ""), d);
  const cells: CellData[] = [];
  rows.forEach((row, r) =>
    row.forEach((t, c) => {
      if (t === "") return;
      const p = parseInput(t, loc);
      if (p.raw === null) return;
      cells.push(p.nf ? { r, c, raw: p.raw, style: { nf: p.nf } } : { r, c, raw: p.raw });
    }),
  );
  return { sheets: [{ name: name.replace(/\.(csv|tsv|txt)$/i, "").slice(0, 100) || "Hoja 1", cells }], lang: "es", decimal: "," };
}

const quote = (s: string, d: string) => (s.includes(d) || /["\r\n]/.test(s) || /^\s|\s$/.test(s) ? `"${s.replace(/"/g, '""')}"` : s);

export function exportDelimited(doc: Y.Doc, sheetId: string | undefined, delim: string): string {
  const { sheets, model } = readWorkbook(doc);
  const sh = sheets.find((s) => s.id === sheetId) ?? sheets.find((s) => !s.hidden) ?? sheets[0];
  model.destroy();
  if (!sh) return "";
  const grid: string[][] = [];
  for (const c of sh.cells) {
    if (!c.text) continue;
    (grid[c.r] ??= [])[c.c] = c.text;
  }
  const width = grid.reduce((m, r) => Math.max(m, r ? r.length : 0), 0);
  const lines: string[] = [];
  for (let r = 0; r < grid.length; r++) {
    const row = grid[r] ?? [];
    const cells: string[] = [];
    for (let c = 0; c < width; c++) cells.push(quote(row[c] ?? "", delim));
    lines.push(cells.join(delim));
  }
  return lines.join("\r\n") + "\r\n";
}
