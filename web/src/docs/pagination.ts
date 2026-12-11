// Vista «diseño de impresión»: mide los bloques del documento y mete un separador de página (pie, hueco
// gris y encabezado) donde no caben, como en papel. No cambia el documento: son decoraciones.
// Los bloques más altos que una página (tablas enormes) no se parten.
import { Extension, type Editor } from "@tiptap/core";
import { Plugin, PluginKey } from "@tiptap/pm/state";
import { Decoration, DecorationSet, type EditorView } from "@tiptap/pm/view";

export type PageSize = "a4" | "letter";
export type PageLayout = {
  size: PageSize;
  /** Márgenes en milímetros. */
  margins: { top: number; right: number; bottom: number; left: number };
  pageless: boolean;
  header: string;
  footer: string;
  pageNumbers: boolean;
};

export const DEFAULT_LAYOUT: PageLayout = {
  size: "a4",
  margins: { top: 25, right: 25, bottom: 25, left: 25 },
  pageless: false,
  header: "",
  footer: "",
  pageNumbers: true,
};

const MM = 96 / 25.4;
export const GAP = 20;

export function pageSizePx(size: PageSize): { w: number; h: number } {
  return size === "letter" ? { w: Math.round(8.5 * 96), h: 11 * 96 } : { w: Math.round(210 * MM), h: Math.round(297 * MM) };
}

export function marginsPx(l: PageLayout) {
  return { top: Math.round(l.margins.top * MM), right: Math.round(l.margins.right * MM), bottom: Math.round(l.margins.bottom * MM), left: Math.round(l.margins.left * MM) };
}

/** Texto de encabezado/pie con {n} (página) y {total}. */
export function headerText(tpl: string, n: number, total: number): string {
  return tpl.replace(/\{n\}/g, String(n)).replace(/\{total\}/g, String(total));
}

type Break = { pos: number; height: number };
type PState = { breaks: Break[]; layout: PageLayout; decos: DecorationSet };
export const paginationKey = new PluginKey<PState>("pagination");

function footerLabel(l: PageLayout, n: number, total: number): string {
  if (l.footer) return headerText(l.footer, n, total);
  return l.pageNumbers ? String(n) : "";
}

function gapWidget(l: PageLayout, b: Break, index: number, total: number) {
  return () => {
    const m = marginsPx(l);
    const { w } = pageSizePx(l.size);
    const remaining = b.height - m.bottom - GAP - m.top;
    const el = document.createElement("div");
    el.className = "doc-page-gap";
    el.contentEditable = "false";
    el.setAttribute("aria-hidden", "true");
    el.style.height = `${b.height}px`;
    el.style.width = `${w}px`;
    el.style.marginLeft = `-${m.left}px`;
    const foot = document.createElement("div");
    foot.className = "doc-page-foot";
    foot.style.top = `${remaining}px`;
    foot.style.height = `${m.bottom}px`;
    foot.style.padding = `0 ${m.right}px 0 ${m.left}px`;
    foot.textContent = footerLabel(l, index + 1, total);
    const band = document.createElement("div");
    band.className = "doc-page-band";
    band.style.top = `${remaining + m.bottom}px`;
    band.style.height = `${GAP}px`;
    const head = document.createElement("div");
    head.className = "doc-page-head";
    head.style.top = `${remaining + m.bottom + GAP}px`;
    head.style.height = `${m.top}px`;
    head.style.padding = `0 ${m.right}px 0 ${m.left}px`;
    head.textContent = headerText(l.header, index + 2, total);
    el.append(foot, band, head);
    return el;
  };
}

function decorate(doc: Parameters<typeof DecorationSet.create>[0], breaks: Break[], layout: PageLayout): DecorationSet {
  const total = breaks.length + 1;
  return DecorationSet.create(
    doc,
    breaks.map((b, i) => Decoration.widget(b.pos, gapWidget(layout, b, i, total), { side: -1, key: `pg${i}:${b.height}:${total}:${layout.header}:${layout.footer}:${layout.pageNumbers}:${layout.size}` })),
  );
}

function measure(view: EditorView, st: PState): Break[] {
  const l = st.layout;
  if (l.pageless) return [];
  const m = marginsPx(l);
  const { h } = pageSizePx(l.size);
  const contentH = h - m.top - m.bottom;
  const gapStuff = m.bottom + GAP + m.top;
  const blocks: { pos: number; top: number; height: number; isBreak: boolean }[] = [];
  let shift = 0;
  let bi = 0;
  view.state.doc.forEach((node, offset) => {
    const dom = view.nodeDOM(offset) as HTMLElement | null;
    if (!dom || !(dom instanceof HTMLElement)) return;
    while (bi < st.breaks.length && st.breaks[bi].pos <= offset) shift += st.breaks[bi++].height;
    blocks.push({ pos: offset, top: dom.offsetTop - shift, height: dom.offsetHeight, isBreak: node.type.name === "pageBreak" });
  });
  const out: Break[] = [];
  let pageStart = 0;
  let forced = false;
  for (let i = 0; i < blocks.length; i++) {
    const b = blocks[i];
    const end = b.top + b.height;
    if ((forced || end - pageStart > contentH) && b.top > pageStart) {
      out.push({ pos: b.pos, height: Math.max(0, Math.round(pageStart + contentH - b.top)) + gapStuff });
      pageStart = b.top;
    }
    forced = b.isBreak;
  }
  return out;
}

function same(a: Break[], b: Break[]) {
  return a.length === b.length && a.every((x, i) => x.pos === b[i].pos && Math.abs(x.height - b[i].height) < 2);
}

export const Pagination = Extension.create({
  name: "pagination",
  addProseMirrorPlugins() {
    return [
      new Plugin<PState>({
        key: paginationKey,
        state: {
          init: (_c, state) => ({ breaks: [], layout: DEFAULT_LAYOUT, decos: DecorationSet.create(state.doc, []) }),
          apply(tr, v) {
            const meta = tr.getMeta(paginationKey) as Partial<PState> | undefined;
            if (meta) {
              const next = { ...v, ...meta };
              return { ...next, decos: decorate(tr.doc, next.breaks, next.layout) };
            }
            if (!tr.docChanged) return v;
            const breaks = v.breaks.map((b) => ({ ...b, pos: tr.mapping.map(b.pos) }));
            return { ...v, breaks, decos: v.decos.map(tr.mapping, tr.doc) };
          },
        },
        props: {
          decorations(state) {
            return paginationKey.getState(state)?.decos;
          },
        },
        view(view) {
          let frame = 0;
          const run = () => {
            frame = 0;
            if (!view.dom.isConnected) return;
            const st = paginationKey.getState(view.state);
            if (!st) return;
            const breaks = measure(view, st);
            if (!same(breaks, st.breaks)) view.dispatch(view.state.tr.setMeta(paginationKey, { breaks }).setMeta("addToHistory", false));
          };
          const schedule = () => {
            if (!frame) frame = requestAnimationFrame(run);
          };
          schedule();
          const ro = new ResizeObserver(schedule);
          ro.observe(view.dom);
          // Las imágenes cambian de alto al cargar.
          const onLoad = () => schedule();
          view.dom.addEventListener("load", onLoad, true);
          return {
            update: (v, prev) => {
              if (v.state.doc !== prev.doc || paginationKey.getState(v.state)?.layout !== paginationKey.getState(prev)?.layout) schedule();
            },
            destroy: () => {
              if (frame) cancelAnimationFrame(frame);
              ro.disconnect();
              view.dom.removeEventListener("load", onLoad, true);
            },
          };
        },
      }),
    ];
  },
});

export function setLayout(editor: Editor, layout: PageLayout) {
  if (editor.isDestroyed) return;
  editor.view.dispatch(editor.state.tr.setMeta(paginationKey, { layout, breaks: layout.pageless ? [] : paginationKey.getState(editor.state)?.breaks ?? [] }).setMeta("addToHistory", false));
}

export function pageCount(editor: Editor): number {
  return (paginationKey.getState(editor.state)?.breaks.length ?? 0) + 1;
}

/** Hoja de estilos de impresión para el tamaño y márgenes del documento (con @page). */
export function printCss(l: PageLayout): string {
  const size = l.size === "letter" ? "letter" : "A4";
  const esc = (s: string) => s.replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/\n/g, " ");
  const head = l.header ? `@top-center { content: "${esc(l.header).replace(/\{n\}/g, '" counter(page) "').replace(/\{total\}/g, '" counter(pages) "')}"; font: 10pt sans-serif; color: #555; }` : "";
  const footTpl = l.footer || (l.pageNumbers ? "{n}" : "");
  const foot = footTpl ? `@bottom-center { content: "${esc(footTpl).replace(/\{n\}/g, '" counter(page) "').replace(/\{total\}/g, '" counter(pages) "')}"; font: 10pt sans-serif; color: #555; }` : "";
  return `@page { size: ${size}; margin: ${l.margins.top}mm ${l.margins.right}mm ${l.margins.bottom}mm ${l.margins.left}mm; ${head} ${foot} }`;
}
