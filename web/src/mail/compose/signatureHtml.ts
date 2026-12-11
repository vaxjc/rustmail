// Utilidades (sin DOM) para el HTML de las firmas: qué puede editar el editor visual, avisos de
// imágenes externas y comprobaciones de las imágenes antes de subirlas. El servidor vuelve a sanear
// y validar todo; esto solo evita perder contenido y da avisos a tiempo.

/** Etiquetas que el editor visual (contentEditable con negrita, listas, enlaces, cita e imágenes) edita sin romperlas. */
const VISUAL_TAGS = new Set([
  "a", "b", "strong", "i", "em", "u", "s", "strike", "span", "font", "div", "p", "br", "ul", "ol", "li", "blockquote", "img", "sub", "sup", "small",
]);

/** Etiquetas de estructura con nombre para el aviso. */
const NAMES: Record<string, string> = {
  table: "tablas", tbody: "tablas", thead: "tablas", tfoot: "tablas", tr: "tablas", td: "tablas", th: "tablas", col: "tablas", colgroup: "tablas", caption: "tablas",
  center: "centrado antiguo", h1: "títulos", h2: "títulos", h3: "títulos", h4: "títulos", h5: "títulos", h6: "títulos", hr: "líneas horizontales", pre: "texto preformateado",
};

/**
 * Lo que el editor visual no puede representar sin riesgo de perderlo (tablas, títulos, `<hr>`…).
 * Lista vacía → se puede editar en modo visual. Si no, la firma se queda en modo HTML con vista previa.
 */
export function visualUnsupported(html: string): string[] {
  const out = new Set<string>();
  // Sin comentarios ni el contenido de <style>/<script> (el servidor los quita igualmente).
  const src = html.replace(/<!--[\s\S]*?-->/g, "").replace(/<(style|script)\b[\s\S]*?<\/\1\s*>/gi, "");
  for (const m of src.matchAll(/<\s*([a-zA-Z][a-zA-Z0-9-]*)/g)) {
    const tag = m[1].toLowerCase();
    if (!VISUAL_TAGS.has(tag)) out.add(NAMES[tag] ?? `<${tag}>`);
  }
  return [...out];
}

/** Imágenes con `src` http(s): pueden no mostrarse y avisan al remitente cuando se abren. */
export function externalImageCount(html: string): number {
  let n = 0;
  for (const m of html.matchAll(/<img\b[^>]*>/gi)) if (/\ssrc\s*=\s*["']?\s*(https?:)?\/\//i.test(m[0]) && !/\/api\/mail\/signature-images\//.test(m[0])) n++;
  return n;
}

export const EXTERNAL_IMAGES_WARNING = "Las imágenes externas pueden no mostrarse y avisan al remitente cuando se abren; súbela mejor";

export const IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];
export const MAX_IMAGE_BYTES = 1024 * 1024;

/** Comprobación previa de un archivo de imagen (el servidor mira el contenido real). `null` = vale. */
export function imageFileProblem(f: { type: string; size: number; name: string }): string | null {
  if (!IMAGE_TYPES.includes(f.type)) return `«${f.name}» no es una imagen PNG, JPEG, GIF o WebP`;
  if (f.size > MAX_IMAGE_BYTES) return `«${f.name}» pasa de 1 MB`;
  return null;
}

/** Tamaños rápidos de una imagen de la firma (ancho en píxeles; `null` = el original). */
export const IMAGE_SIZES: { label: string; width: number | null }[] = [
  { label: "Pequeña", width: 80 },
  { label: "Mediana", width: 160 },
  { label: "Grande", width: 300 },
  { label: "Original", width: null },
];

/** Ancho con el que se inserta una imagen recién subida. */
export function insertWidth(natural: number): number {
  return Math.min(natural, 300);
}

/** `<img>` listo para insertar (URL de nuestro servidor; alt escapado). */
export function imageTag(url: string, width: number, alt = ""): string {
  const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
  return `<img src="${esc(url)}" alt="${esc(alt)}" width="${width}">`;
}

/**
 * HTML del portapapeles de «Importar HTML»: si se ha pegado una firma ya formateada (copiada de un
 * generador o de otro correo) en lugar de su código, se usa el `text/html` del portapapeles.
 */
export function pastedSignatureHtml(plain: string, html: string): string {
  const p = plain.trim();
  if (p.startsWith("<")) return p;
  if (!html.trim()) return p;
  // Fragmento del portapapeles: solo lo que va entre las marcas, sin <html>/<body>.
  const frag = html.match(/<!--StartFragment-->([\s\S]*?)<!--EndFragment-->/);
  const body = frag ? frag[1] : (html.match(/<body[^>]*>([\s\S]*)<\/body>/i)?.[1] ?? html);
  return body.replace(/<meta[^>]*>/gi, "").trim();
}

export type SigMode = "visual" | "html";
export type SigEditState = { mode: SigMode; html: string; blocked: string[] };

/** Modo con el que se abre una firma: HTML (con vista previa) si el editor visual la estropearía. */
export function initialSigState(html: string): SigEditState {
  const blocked = visualUnsupported(html);
  return { mode: blocked.length ? "html" : "visual", html, blocked };
}

/**
 * Cambio de modo. El HTML nunca se transforma al cambiar: pasar a «HTML» muestra el mismo código y
 * volver a «Visual» se niega (y se queda en HTML) si hay estructuras que el editor no sabe editar.
 */
export function switchSigMode(_st: SigEditState, to: SigMode, currentHtml: string): SigEditState {
  if (to === "html") return { mode: "html", html: currentHtml, blocked: visualUnsupported(currentHtml) };
  const blocked = visualUnsupported(currentHtml);
  return blocked.length ? { mode: "html", html: currentHtml, blocked } : { mode: "visual", html: currentHtml, blocked: [] };
}
