// PNG de una diapositiva (SVG con foreignObject pintado en un canvas) y PDF (impresión del navegador con
// una página por diapositiva).
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import { SLIDE_W, slideHeight, type Deck, type Slide } from "../model/types";
import { AssetContext, SlideView } from "../render/SlideView";

/** Reglas de estilo imprescindibles para pintar una diapositiva fuera de la aplicación. */
export const SLIDE_CSS = `
.sl-frame{position:relative;overflow:hidden}
.sl-slide{position:absolute;left:0;top:0;transform-origin:0 0;overflow:hidden}
.sl-el{box-sizing:border-box}
.sl-p{box-sizing:border-box}
.sl-p[data-marker]::before{content:attr(data-marker);position:absolute;left:var(--sl-ml,0);top:0}
.sl-video{width:100%;height:100%;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:8px;border-radius:6px;text-decoration:none}
.sl-video-label{font-size:18px}
.sl-table td{box-sizing:border-box}
`;

async function collectImages(slides: Slide[], resolve: (src: string) => Promise<string | null>): Promise<Map<string, string>> {
  const srcs = new Set<string>();
  for (const s of slides) {
    if (s.background?.kind === "image") srcs.add(s.background.src);
    for (const e of s.elements) if (e.type === "image" && e.src) srcs.add(e.src);
  }
  const map = new Map<string, string>();
  await Promise.all(
    [...srcs].map(async (src) => {
      const d = await resolve(src);
      if (d) map.set(src, d);
    }),
  );
  return map;
}

async function waitImages(node: HTMLElement) {
  const imgs = Array.from(node.querySelectorAll("img"));
  await Promise.all(imgs.map((i) => (i.complete ? Promise.resolve() : i.decode().catch(() => undefined))));
}

/** PNG de una diapositiva a `width` px de ancho. */
export async function slideToPng(deck: Deck, slide: Slide, resolve: (src: string) => Promise<string | null>, width = 1920): Promise<Blob> {
  const H = slideHeight(deck.size);
  const height = Math.round((width * H) / SLIDE_W);
  const images = await collectImages([slide], resolve);
  const host = document.createElement("div");
  host.style.cssText = "position:fixed;left:-20000px;top:0;pointer-events:none";
  document.body.appendChild(host);
  const root = createRoot(host);
  try {
    flushSync(() =>
      root.render(
        <AssetContext.Provider value={(src) => images.get(src) ?? ""}>
          <SlideView slide={slide} theme={deck.theme} size={deck.size} width={width} mode="print" />
        </AssetContext.Provider>,
      ),
    );
    await waitImages(host);
    const frame = host.firstElementChild as HTMLElement;
    const html = new XMLSerializer().serializeToString(frame);
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}"><foreignObject x="0" y="0" width="${width}" height="${height}"><div xmlns="http://www.w3.org/1999/xhtml"><style>${SLIDE_CSS}</style>${html}</div></foreignObject></svg>`;
    const url = URL.createObjectURL(new Blob([svg], { type: "image/svg+xml;charset=utf-8" }));
    try {
      const img = new Image();
      img.src = url;
      await img.decode();
      const canvas = document.createElement("canvas");
      canvas.width = width;
      canvas.height = height;
      const ctx = canvas.getContext("2d")!;
      ctx.drawImage(img, 0, 0, width, height);
      const blob = await new Promise<Blob | null>((res) => canvas.toBlob(res, "image/png"));
      if (!blob) throw new Error("No se pudo crear la imagen");
      return blob;
    } finally {
      URL.revokeObjectURL(url);
    }
  } finally {
    root.unmount();
    host.remove();
  }
}

/** Abre el diálogo de impresión con una página por diapositiva (para «Guardar como PDF»). */
export async function printDeck(deck: Deck, resolveUrl: (src: string) => string, title: string, includeSkipped = false): Promise<void> {
  const H = slideHeight(deck.size);
  const slides = deck.slides.filter((s) => includeSkipped || !s.skipped);
  const host = document.createElement("div");
  host.id = "sl-print-root";
  const style = document.createElement("style");
  style.textContent = `@page{size:${SLIDE_W / 96}in ${H / 96}in;margin:0}
@media screen{#sl-print-root{position:fixed;left:-20000px;top:0}}
@media print{body>*:not(#sl-print-root){display:none!important}#sl-print-root{display:block}#sl-print-root .sl-print-page{break-after:page;page-break-after:always;width:${SLIDE_W / 96}in;height:${H / 96}in;overflow:hidden}
#sl-print-root *{-webkit-print-color-adjust:exact;print-color-adjust:exact}}`;
  document.head.appendChild(style);
  document.body.appendChild(host);
  const root = createRoot(host);
  flushSync(() =>
    root.render(
      <AssetContext.Provider value={resolveUrl}>
        {slides.map((s) => (
          <div key={s.id} className="sl-print-page">
            <SlideView slide={s} theme={deck.theme} size={deck.size} width={SLIDE_W} mode="print" />
          </div>
        ))}
      </AssetContext.Provider>,
    ),
  );
  await waitImages(host);
  const oldTitle = document.title;
  document.title = title;
  const cleanup = () => {
    document.title = oldTitle;
    root.unmount();
    host.remove();
    style.remove();
    window.removeEventListener("afterprint", cleanup);
  };
  window.addEventListener("afterprint", cleanup);
  window.print();
  // Algunos navegadores no envían «afterprint»: se limpia igualmente.
  window.setTimeout(() => document.getElementById("sl-print-root") && cleanup(), 60_000);
}

export function downloadBlob(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 10_000);
}

export function safeFileName(name: string): string {
  return (name || "Presentación").replace(/[\\/:*?"<>|]+/g, " ").trim().slice(0, 120) || "Presentación";
}
