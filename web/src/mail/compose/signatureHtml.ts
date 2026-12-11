// DOM-free helpers for signature HTML: what the visual editor can edit, external
// image warnings and image checks before upload. The server sanitizes and validates
// everything again; this only avoids losing content and gives warnings in time.

import { t, type ComposeKey } from "../compose.i18n";

/** Tags the visual editor (contentEditable with bold, lists, links, quote and images) edits without breaking them. */
const VISUAL_TAGS = new Set([
  "a", "b", "strong", "i", "em", "u", "s", "strike", "span", "font", "div", "p", "br", "ul", "ol", "li", "blockquote", "img", "sub", "sup", "small",
]);

/** Structural tags with a name for the warning. */
const NAMES: Record<string, ComposeKey> = {
  table: "sig.block.tables", tbody: "sig.block.tables", thead: "sig.block.tables", tfoot: "sig.block.tables", tr: "sig.block.tables", td: "sig.block.tables",
  th: "sig.block.tables", col: "sig.block.tables", colgroup: "sig.block.tables", caption: "sig.block.tables",
  center: "sig.block.center", h1: "sig.block.headings", h2: "sig.block.headings", h3: "sig.block.headings", h4: "sig.block.headings", h5: "sig.block.headings",
  h6: "sig.block.headings", hr: "sig.block.hr", pre: "sig.block.pre",
};

/**
 * What the visual editor can't represent without risk of losing it (tables, headings, `<hr>`…).
 * Empty list → it can be edited in visual mode. Otherwise, the signature stays in HTML mode with a preview.
 */
export function visualUnsupported(html: string): string[] {
  const out = new Set<string>();
  // Without comments or the content of <style>/<script> (the server removes them anyway).
  const src = html.replace(/<!--[\s\S]*?-->/g, "").replace(/<(style|script)\b[\s\S]*?<\/\1\s*>/gi, "");
  for (const m of src.matchAll(/<\s*([a-zA-Z][a-zA-Z0-9-]*)/g)) {
    const tag = m[1].toLowerCase();
    if (!VISUAL_TAGS.has(tag)) out.add(NAMES[tag] ? t(NAMES[tag]) : `<${tag}>`);
  }
  return [...out];
}

/** Images with an http(s) `src`: they may not show and they notify the sender when opened. */
export function externalImageCount(html: string): number {
  let n = 0;
  for (const m of html.matchAll(/<img\b[^>]*>/gi)) if (/\ssrc\s*=\s*["']?\s*(https?:)?\/\//i.test(m[0]) && !/\/api\/mail\/signature-images\//.test(m[0])) n++;
  return n;
}

/** Warning shown when a signature has external images (in the active language). */
export function externalImagesWarning(): string {
  return t("sig.externalImages");
}

export const IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];
export const MAX_IMAGE_BYTES = 1024 * 1024;

/** Pre-check of an image file (the server looks at the actual content). `null` = OK. */
export function imageFileProblem(f: { type: string; size: number; name: string }): string | null {
  if (!IMAGE_TYPES.includes(f.type)) return t("sig.notImage", { name: f.name });
  if (f.size > MAX_IMAGE_BYTES) return t("sig.tooBig", { name: f.name });
  return null;
}

/** Quick sizes for a signature image (width in pixels; `null` = the original). `labelKey` is translated when rendering. */
export const IMAGE_SIZES: { labelKey: ComposeKey; width: number | null }[] = [
  { labelKey: "editor.size.small", width: 80 },
  { labelKey: "editor.size.medium", width: 160 },
  { labelKey: "editor.size.large", width: 300 },
  { labelKey: "editor.size.original", width: null },
];

/** Width a freshly uploaded image is inserted with. */
export function insertWidth(natural: number): number {
  return Math.min(natural, 300);
}

/** `<img>` ready to insert (URL from our server; alt escaped). */
export function imageTag(url: string, width: number, alt = ""): string {
  const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
  return `<img src="${esc(url)}" alt="${esc(alt)}" width="${width}">`;
}

/**
 * Clipboard HTML for "Import HTML": if an already formatted signature was pasted (copied from a
 * generator or another email client) instead of its code, the clipboard's `text/html` is used.
 */
export function pastedSignatureHtml(plain: string, html: string): string {
  const p = plain.trim();
  if (p.startsWith("<")) return p;
  if (!html.trim()) return p;
  // Clipboard fragment: only what's between the markers, without <html>/<body>.
  const frag = html.match(/<!--StartFragment-->([\s\S]*?)<!--EndFragment-->/);
  const body = frag ? frag[1] : (html.match(/<body[^>]*>([\s\S]*)<\/body>/i)?.[1] ?? html);
  return body.replace(/<meta[^>]*>/gi, "").trim();
}

export type SigMode = "visual" | "html";
export type SigEditState = { mode: SigMode; html: string; blocked: string[] };

/** Mode a signature opens in: HTML (with preview) if the visual editor would break it. */
export function initialSigState(html: string): SigEditState {
  const blocked = visualUnsupported(html);
  return { mode: blocked.length ? "html" : "visual", html, blocked };
}

/**
 * Mode switch. The HTML is never transformed when switching: going to "HTML" shows the same code and
 * going back to "Visual" is refused (and stays in HTML) if there are structures the editor can't edit.
 */
export function switchSigMode(_st: SigEditState, to: SigMode, currentHtml: string): SigEditState {
  if (to === "html") return { mode: "html", html: currentHtml, blocked: visualUnsupported(currentHtml) };
  const blocked = visualUnsupported(currentHtml);
  return blocked.length ? { mode: "html", html: currentHtml, blocked } : { mode: "visual", html: currentHtml, blocked: [] };
}
