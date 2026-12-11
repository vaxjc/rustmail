// Lightweight registration (imported by App.tsx): Drive can offer "Open with Spreadsheets" for .xlsx and .csv
// without loading the editor; the actual importer loads when used.
import { registerLazyImport } from "../office/convert";

registerLazyImport(
  "sheet",
  [".xlsx", ".xlsm", ".csv", ".tsv", ".tab"],
  ["application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "application/vnd.ms-excel.sheet.macroEnabled.12", "text/csv", "text/tab-separated-values", "application/csv"],
  () => import("./formats"),
);
