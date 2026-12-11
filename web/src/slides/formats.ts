// Presentations formats registered in the shared layer (File › Download as, and "Open with
// Presentations" in Drive). Loaded with the editor or, from Drive, only when importing.
import { registerExport, registerImport } from "../office/convert";
import { deckText } from "./data/session";
import { t } from "./i18n";
import { srcToDataUrl } from "./data/assets";
import { exportPptx } from "./io/pptxExport";
import { importPptx } from "./io/pptxImport";
import { printDeck, slideToPng } from "./io/render";
import { assetUrl } from "./data/assets";
import { deckToUpdate, docToDeck } from "./model/ydoc";
import type { Deck } from "./model/types";

export const PPTX_MIME = "application/vnd.openxmlformats-officedocument.presentationml.presentation";

/** What the editor gives the exporters (`exportApp`). */
export type SlidesExportApp = { deckId: string; deck: Deck; currentSlide: string | null };

function appOf(ctx: { doc: import("yjs").Doc; app?: unknown }): SlidesExportApp {
  const a = ctx.app as SlidesExportApp | undefined;
  return a ?? { deckId: "", deck: docToDeck(ctx.doc), currentSlide: null };
}

registerExport({
  kind: "slides",
  id: "pptx",
  label: "Presentation (.pptx)",
  ext: "pptx",
  export: async (ctx) => {
    const { deck, deckId } = appOf(ctx);
    return exportPptx(deck, ctx.title, (src) => srcToDataUrl(deckId, src));
  },
});

// Labels are getters so the "Download as" menu follows a language switch.
registerExport({
  kind: "slides",
  id: "pdf",
  get label() {
    return t("export.pdf");
  },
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
  get label() {
    return t("export.png");
  },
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
  get label() {
    return t("export.txt");
  },
  ext: "txt",
  export: async (ctx) => new Blob([deckText(appOf(ctx).deck, true)], { type: "text/plain;charset=utf-8" }),
});

registerImport({
  kind: "slides",
  id: "pptx",
  label: "Presentation (.pptx)",
  exts: [".pptx", ".ppsx", ".potx"],
  mimes: [PPTX_MIME, "application/vnd.openxmlformats-officedocument.presentationml.slideshow", "application/vnd.openxmlformats-officedocument.presentationml.template"],
  import: async (file) => {
    const { deck, warnings } = await importPptx(file);
    if (warnings.length) {
      try {
        sessionStorage.setItem("rustmail-slides-import-warnings", JSON.stringify(warnings));
      } catch {
        /* no storage */
      }
    }
    return { update: deckToUpdate(deck), preview: deckText(deck).slice(0, 1200) };
  },
});
