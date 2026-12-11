// Registro ligero (lo importa App.tsx): Drive puede ofrecer «Abrir con Hojas de cálculo» para .xlsx y .csv
// sin cargar el editor; el importador real se carga al usarlo.
import { registerLazyImport } from "../office/convert";

registerLazyImport(
  "sheet",
  [".xlsx", ".xlsm", ".csv", ".tsv", ".tab"],
  ["application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "application/vnd.ms-excel.sheet.macroEnabled.12", "text/csv", "text/tab-separated-values", "application/csv"],
  () => import("./formats"),
);
