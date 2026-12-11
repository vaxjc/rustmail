// Formatos de Presentaciones registrados en la capa común (Archivo › Descargar como, y «Abrir con
// Presentaciones» en Drive). Se carga con el editor o, desde Drive, solo al importar.
import { registerExport, registerImport } from "../office/convert";
import { deckText } from "./data/session";
import { srcToDataUrl } from "./data/assets";
import { exportPptx } from "./io/pptxExport";
import { importPptx } from "./io/pptxImport";
import { printDeck, slideToPng } from "./io/render";
import { assetUrl } from "./data/assets";
import { deckToUpdate, docToDeck } from "./model/ydoc";
import type { Deck } from "./model/types";

export const PPTX_MIME = "application/vnd.openxmlformats-officedocument.presentationml.presentation";

/** Lo que el editor da a los exportadores (`exportApp`). */
export type SlidesExportApp = { deckId: string; deck: Deck; currentSlide: string | null };

function appOf(ctx: { doc: import("yjs").Doc; app?: unknown }): SlidesExportApp {
  const a = ctx.app as SlidesExportApp | undefined;
  return a ?? { deckId: "", deck: docToDeck(ctx.doc), currentSlide: null };
}

registerExport({
  kind: "slides",
  id: "pptx",
  label: "Microsoft PowerPoint (.pptx)",
  ext: "pptx",
  export: async (ctx) => {
    const { deck, deckId } = appOf(ctx);
    return exportPptx(deck, ctx.title, (src) => srcToDataUrl(deckId, src));
  },
});

registerExport({
  kind: "slides",
  id: "pdf",
  label: "Documento PDF (.pdf)",
  ext: "pdf",
  export: async (ctx) => {
    const { deck, deckId } = appOf(ctx);
    await printDeck(deck, (src) => assetUrl(deckId, src), ctx.title);
    return null;
  },
});

registerExport({
  kind: "slides",
  id: "png",
  label: "Imagen PNG (diapositiva actual)",
  ext: "png",
  export: async (ctx) => {
    const { deck, deckId, currentSlide } = appOf(ctx);
    const slide = deck.slides.find((s) => s.id === currentSlide) ?? deck.slides[0];
    if (!slide) return null;
    return slideToPng(deck, slide, (src) => srcToDataUrl(deckId, src));
  },
});

registerExport({
  kind: "slides",
  id: "txt",
  label: "Texto sin formato (.txt)",
  ext: "txt",
  export: async (ctx) => new Blob([deckText(appOf(ctx).deck, true)], { type: "text/plain;charset=utf-8" }),
});

registerImport({
  kind: "slides",
  id: "pptx",
  label: "Microsoft PowerPoint (.pptx)",
  exts: [".pptx", ".ppsx", ".potx"],
  mimes: [PPTX_MIME, "application/vnd.openxmlformats-officedocument.presentationml.slideshow", "application/vnd.openxmlformats-officedocument.presentationml.template"],
  import: async (file) => {
    const { deck, warnings } = await importPptx(file);
    if (warnings.length) {
      try {
        sessionStorage.setItem("rustmail-slides-import-warnings", JSON.stringify(warnings));
      } catch {
        /* sin almacenamiento */
      }
    }
    return { update: deckToUpdate(deck), preview: deckText(deck).slice(0, 1200) };
  },
});
