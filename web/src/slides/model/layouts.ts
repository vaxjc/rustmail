// Diseños (patrones) de diapositiva: qué marcadores de posición trae cada uno y dónde.
import { bulletsToDelta, plainToDelta } from "./richtext";
import { themeById } from "./themes";
import {
  SLIDE_W,
  slideHeight,
  uid,
  type Deck,
  type Delta,
  type ImageElement,
  type LayoutId,
  type Outline,
  type OutlineSlide,
  type PageSize,
  type Placeholder,
  type ShapeElement,
  type Slide,
  type SlideElement,
  type TextElement,
  type Theme,
} from "./types";

export const LAYOUTS: { id: LayoutId; name: string }[] = [
  { id: "title", name: "Título" },
  { id: "title-body", name: "Título y cuerpo" },
  { id: "two-columns", name: "Dos columnas" },
  { id: "section", name: "Sección" },
  { id: "title-only", name: "Solo título" },
  { id: "blank", name: "En blanco" },
  { id: "image-caption", name: "Imagen con leyenda" },
];

export const layoutName = (id: LayoutId) => LAYOUTS.find((l) => l.id === id)?.name ?? id;

/** Texto gris que se ve en un marcador vacío mientras se edita (nunca al presentar). */
export const PLACEHOLDER_PROMPT: Record<Placeholder, string> = {
  title: "Haz clic para añadir un título",
  subtitle: "Haz clic para añadir un subtítulo",
  body: "Haz clic para añadir texto",
  body2: "Haz clic para añadir texto",
  caption: "Haz clic para añadir una leyenda",
  image: "Haz doble clic para añadir una imagen",
};

type Box = { x: number; y: number; w: number; h: number };

function text(placeholder: Placeholder, box: Box, style: Partial<TextElement>, z: number, delta: Delta = [{ insert: "\n" }]): TextElement {
  return { id: uid("e"), type: "text", placeholder, ...box, rot: 0, z, text: delta, ...style };
}

/** Marcadores de un diseño (vacíos). */
export function layoutElements(layout: LayoutId, size: PageSize): SlideElement[] {
  const H = slideHeight(size);
  const W = SLIDE_W;
  const titleTop = { x: 60, y: 30, w: W - 120, h: 86 };
  const bodyBox = { x: 60, y: 136, w: W - 120, h: H - 176 };
  const titleStyle: Partial<TextElement> = { fontSize: 32, font: "heading", color: "$title", valign: "bottom", bold: true };
  const bodyStyle: Partial<TextElement> = { fontSize: 20, font: "body", color: "$text", valign: "top" };
  switch (layout) {
    case "title":
      return [
        text("title", { x: 80, y: Math.round(H * 0.28), w: W - 160, h: Math.round(H * 0.24) }, { ...titleStyle, fontSize: 44 }, 1, [{ insert: "\n", attributes: { align: "center" } }]),
        text("subtitle", { x: 80, y: Math.round(H * 0.54), w: W - 160, h: 72 }, { ...bodyStyle, fontSize: 22, color: "$muted" }, 2, [{ insert: "\n", attributes: { align: "center" } }]),
      ];
    case "title-body":
      return [text("title", titleTop, titleStyle, 1), text("body", bodyBox, bodyStyle, 2, [{ insert: "\n", attributes: { list: "bullet" } }])];
    case "two-columns": {
      const colW = (W - 120 - 30) / 2;
      return [
        text("title", titleTop, titleStyle, 1),
        text("body", { ...bodyBox, w: colW }, bodyStyle, 2, [{ insert: "\n", attributes: { list: "bullet" } }]),
        text("body2", { ...bodyBox, x: 60 + colW + 30, w: colW }, bodyStyle, 3, [{ insert: "\n", attributes: { list: "bullet" } }]),
      ];
    }
    case "section":
      return [
        text("title", { x: 80, y: Math.round(H * 0.34), w: W - 160, h: 100 }, { ...titleStyle, fontSize: 40 }, 1),
        text("subtitle", { x: 80, y: Math.round(H * 0.34) + 108, w: W - 160, h: 56 }, { ...bodyStyle, fontSize: 20, color: "$muted" }, 2),
      ];
    case "title-only":
      return [text("title", titleTop, titleStyle, 1)];
    case "blank":
      return [];
    case "image-caption": {
      const img: ImageElement = { id: uid("e"), type: "image", placeholder: "image", x: 60, y: 36, w: W - 120, h: H - 150, rot: 0, z: 1, src: "", fit: "contain" };
      return [img, text("caption", { x: 60, y: H - 104, w: W - 120, h: 64 }, { ...bodyStyle, fontSize: 18, valign: "middle" }, 2, [{ insert: "\n", attributes: { align: "center" } }])];
    }
  }
}

export function newSlide(layout: LayoutId, size: PageSize): Slide {
  return { id: uid("s"), layout, elements: layoutElements(layout, size), notes: "", background: null, transition: null, skipped: false, section: null };
}

/**
 * Cambia el diseño de una diapositiva conservando el contenido: el texto de cada marcador pasa al
 * marcador equivalente del diseño nuevo; lo que no tenga sitio se queda como elemento suelto.
 */
export function relayout(slide: Slide, layout: LayoutId, size: PageSize): Slide {
  const fresh = layoutElements(layout, size);
  const used = new Set<string>();
  const out: SlideElement[] = [];
  for (const el of fresh) {
    const prev = slide.elements.find((e) => e.placeholder === el.placeholder && !used.has(e.id)) ??
      (el.placeholder === "subtitle" ? slide.elements.find((e) => e.placeholder === "body" && !used.has(e.id)) : undefined) ??
      (el.placeholder === "body" ? slide.elements.find((e) => (e.placeholder === "subtitle" || e.placeholder === "caption") && !used.has(e.id)) : undefined);
    if (prev) {
      used.add(prev.id);
      if (el.type === "text" && (prev.type === "text" || prev.type === "shape")) out.push({ ...el, id: prev.id, text: prev.text });
      else if (el.type === "image" && prev.type === "image") out.push({ ...el, id: prev.id, src: prev.src, driveId: prev.driveId, alt: prev.alt });
      else out.push(el);
    } else out.push(el);
  }
  let z = out.length;
  for (const e of slide.elements) {
    if (used.has(e.id)) continue;
    // Los marcadores vacíos del diseño anterior desaparecen; el resto se conserva.
    const empty = e.placeholder && ((e.type === "text" && !e.text.some((op) => op.insert.trim())) || (e.type === "image" && !e.src));
    if (!empty) out.push({ ...e, placeholder: null, z: ++z });
  }
  return { ...slide, layout, elements: out };
}

/** Diapositiva a partir de un punto del esbozo (IA, MCP, plantillas). */
export function slideFromOutline(o: OutlineSlide, size: PageSize, first = false): Slide {
  const bullets = (o.bullets ?? []).map((b) => b.trim()).filter(Boolean);
  const layout: LayoutId = o.layout ?? (first ? "title" : bullets.length ? (bullets.length > 6 ? "two-columns" : "title-body") : "section");
  const s = newSlide(layout, size);
  s.notes = o.notes ?? "";
  s.elements = s.elements.map((e) => {
    if (e.type !== "text") return e;
    const align = e.text[0]?.attributes?.align;
    if (e.placeholder === "title") return { ...e, text: plainToDelta(o.title, align ? { align } : {}) };
    if (e.placeholder === "subtitle") return { ...e, text: plainToDelta(o.subtitle ?? bullets.join(" · "), align ? { align } : {}) };
    if (e.placeholder === "caption") return { ...e, text: plainToDelta(o.subtitle ?? bullets[0] ?? "", align ? { align } : {}) };
    if (e.placeholder === "body") return { ...e, text: bulletsToDelta(layout === "two-columns" ? bullets.slice(0, Math.ceil(bullets.length / 2)) : bullets) };
    if (e.placeholder === "body2") return { ...e, text: bulletsToDelta(bullets.slice(Math.ceil(bullets.length / 2))) };
    return e;
  });
  return s;
}

export function emptyDeck(themeId = "rustmail", size: PageSize = "16:9"): Deck {
  return { format: "rustmail-slides", version: 1, size, theme: themeById(themeId), slides: [newSlide("title", size)] };
}

export function deckFromOutline(outline: Outline, theme: Theme, size: PageSize = "16:9"): Deck {
  const slides: Slide[] = [];
  const first = outline.slides[0];
  // Si el esbozo no empieza por una portada, se añade una con el título.
  if (!first || (first.bullets?.length ?? 0) > 0 || first.title !== outline.title) {
    slides.push(slideFromOutline({ title: outline.title, subtitle: outline.subtitle ?? "", layout: "title" }, size, true));
  }
  outline.slides.forEach((o, i) => slides.push(slideFromOutline(o, size, slides.length === 0 && i === 0)));
  return { format: "rustmail-slides", version: 1, size, theme, slides };
}

/** Forma con valores por defecto para la barra de herramientas. */
export function newShape(shape: ShapeElement["shape"], x: number, y: number, z: number): ShapeElement {
  const line = shape === "line";
  return {
    id: uid("e"),
    type: "shape",
    shape,
    x,
    y,
    w: line ? 240 : shape === "arrow" ? 220 : 200,
    h: line ? 0 : shape === "arrow" ? 110 : 140,
    rot: 0,
    z,
    fill: line ? null : "$accent1",
    stroke: line ? "$text" : null,
    strokeWidth: line ? 3 : 0,
    endArrow: line ? true : undefined,
    text: [{ insert: "\n", attributes: { align: "center" } }],
    fontSize: 18,
    color: "#ffffff",
    valign: "middle",
  };
}
