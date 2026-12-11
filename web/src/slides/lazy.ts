// Registro ligero (lo importa App.tsx): Drive puede ofrecer «Abrir con Presentaciones» para .pptx sin
// cargar el editor; el importador real se carga al usarlo.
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
