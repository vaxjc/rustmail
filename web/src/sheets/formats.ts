// Formatos de importación y exportación de Hojas de cálculo (registro de la capa común, ver convert.ts).
// Se carga con el editor o, desde Drive, con registerLazyImport (lazy.ts).

import { registerExport, registerImport } from "../office";
import { exportDelimited, importDelimited } from "./io/csv";
import { workbookUpdate, type WorkbookData } from "./io/build";
import { printSheet } from "./io/print";
import type { WorkbookModel } from "./model/workbook";

const XLSX_MIME = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

export function previewOf(data: WorkbookData): string {
  const sh = data.sheets.find((s) => !s.hidden) ?? data.sheets[0];
  if (!sh) return "";
  const grid: string[][] = [];
  for (const c of sh.cells) {
    if (c.r >= 40 || c.c >= 10 || c.raw === undefined) continue;
    (grid[c.r] ??= [])[c.c] = typeof c.raw === "string" && c.raw.startsWith("=") ? "" : String(c.raw);
  }
  return Array.from(grid, (r) => Array.from(r ?? [], (x) => x ?? "").join("\t")).join("\n").slice(0, 1200);
}

type App = { model?: WorkbookModel; sheetId?: string } | undefined;

registerImport({
  kind: "sheet",
  id: "xlsx",
  label: "Microsoft Excel (.xlsx)",
  exts: [".xlsx", ".xlsm"],
  mimes: [XLSX_MIME, "application/vnd.ms-excel.sheet.macroEnabled.12"],
  import: async (file) => {
    const { importXlsx } = await import("./io/xlsx");
    const data = await importXlsx(await file.arrayBuffer());
    return { update: workbookUpdate(data), preview: previewOf(data) };
  },
});

registerImport({
  kind: "sheet",
  id: "csv",
  label: "Valores separados por comas (.csv, .tsv)",
  exts: [".csv", ".tsv", ".tab"],
  mimes: ["text/csv", "text/tab-separated-values", "application/csv"],
  import: async (file, name) => {
    const text = await file.text();
    const data = importDelimited(text, name, /\.(tsv|tab)$/i.test(name) ? "\t" : undefined);
    return { update: workbookUpdate(data), preview: previewOf(data) };
  },
});

registerExport({
  kind: "sheet",
  id: "xlsx",
  label: "Microsoft Excel (.xlsx)",
  ext: "xlsx",
  export: async ({ doc }) => {
    const { exportXlsx } = await import("./io/xlsx");
    return exportXlsx(doc);
  },
});

registerExport({
  kind: "sheet",
  id: "csv",
  label: "Valores separados por comas (.csv, hoja actual)",
  ext: "csv",
  export: async ({ doc, app }) => new Blob(["﻿" + exportDelimited(doc, (app as App)?.sheetId, ",")], { type: "text/csv;charset=utf-8" }),
});

registerExport({
  kind: "sheet",
  id: "tsv",
  label: "Valores separados por tabuladores (.tsv, hoja actual)",
  ext: "tsv",
  export: async ({ doc, app }) => new Blob([exportDelimited(doc, (app as App)?.sheetId, "\t")], { type: "text/tab-separated-values;charset=utf-8" }),
});

registerExport({
  kind: "sheet",
  id: "pdf",
  label: "PDF (imprimir la hoja actual)",
  ext: "pdf",
  export: async ({ app }) => {
    const a = app as App;
    if (a?.model && a.sheetId) printSheet(a.model, a.sheetId);
    return null;
  },
});
