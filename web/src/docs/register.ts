// Registro ligero (se importa desde App.tsx): permite a Drive ofrecer «Abrir con Documentos» para estos
// archivos sin cargar el editor; el importador real está en ./formats y se carga al usarlo.
import { registerLazyImport } from "../office/convert";

registerLazyImport(
  "doc",
  [".docx", ".md", ".markdown", ".html", ".htm", ".txt"],
  ["application/vnd.openxmlformats-officedocument.wordprocessingml.document", "text/markdown", "text/html", "text/plain"],
  () => import("./formats"),
);
