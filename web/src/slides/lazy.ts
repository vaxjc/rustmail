// Lightweight registration (imported by App.tsx): Drive can offer "Open with Presentations" for .pptx without
// loading the editor; the actual importer loads when used.
import { registerLazyImport } from "../office/convert";

registerLazyImport(
  "slides",
  [".pptx", ".ppsx", ".potx"],
  [
    "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    "application/vnd.openxmlformats-officedocument.presentationml.slideshow",
    "application/vnd.openxmlformats-officedocument.presentationml.template",
  ],
  () => import("./formats"),
);
