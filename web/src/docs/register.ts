// Lightweight registration (imported from App.tsx): lets Drive offer "Open with Documents" for these
// files without loading the editor; the actual importer is in ./formats and loads when used.
import { registerLazyImport } from "../office/convert";

registerLazyImport(
  "doc",
  [".docx", ".md", ".markdown", ".html", ".htm", ".txt"],
  ["application/vnd.openxmlformats-officedocument.wordprocessingml.document", "text/markdown", "text/html", "text/plain"],
  () => import("./formats"),
);
