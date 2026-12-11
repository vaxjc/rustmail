// Texto de la IA ↔ HTML del editor. La firma (data-rustmail-signature) y la cita
// (data-rustmail-quote) nunca se tocan: solo se reescribe el texto del usuario.

import { escapeHtml, htmlToText, QUOTE_ATTR, SIG_ATTR } from "../../compose/html";

const PROTECTED = `[${SIG_ATTR}], [${QUOTE_ATTR}]`;
const BULLET = /^\s*(?:[-*•·]|\d+[.)])\s+/;

/** Texto plano del modelo → HTML del editor (las líneas «- …» seguidas pasan a lista). */
export function plainToHtml(text: string): string {
  const lines = text.replace(/\r/g, "").trim().split("\n");
  const out: string[] = [];
  let list: { ordered: boolean; items: string[] } | null = null;
  const flush = () => {
    if (!list) return;
    const tag = list.ordered ? "ol" : "ul";
    out.push(`<${tag}>${list.items.map((i) => `<li>${escapeHtml(i)}</li>`).join("")}</${tag}>`);
    list = null;
  };
  for (const l of lines) {
    const m = l.match(BULLET);
    if (m) {
      const ordered = /\d/.test(m[0]);
      if (list && list.ordered !== ordered) flush();
      list ??= { ordered, items: [] };
      list.items.push(l.slice(m[0].length));
      continue;
    }
    flush();
    out.push(l.trim() ? `<div>${escapeHtml(l)}</div>` : "<div><br></div>");
  }
  flush();
  return out.join("");
}

function parse(html: string): HTMLElement {
  return new DOMParser().parseFromString(`<body>${html}</body>`, "text/html").body;
}

const isProtected = (n: Node) => n instanceof Element && (n.matches(PROTECTED) || !!n.querySelector(PROTECTED));

/** El texto del usuario (sin firma ni cita), para mandarlo a la IA. */
export function editableText(html: string): string {
  const body = parse(html);
  body.querySelectorAll(PROTECTED).forEach((n) => n.remove());
  return htmlToText(body.innerHTML);
}

/** Sustituye el texto del usuario por `newHtml`, conservando la firma y la cita detrás. */
export function replaceEditable(html: string, newHtml: string): string {
  const body = parse(html);
  const nodes = [...body.childNodes];
  const stop = nodes.findIndex(isProtected);
  const keep = stop === -1 ? [] : nodes.slice(stop);
  const fresh = parse(newHtml);
  body.replaceChildren(...fresh.childNodes);
  if (keep.length) {
    const spacer = body.ownerDocument.createElement("div");
    spacer.innerHTML = "<br>";
    body.append(spacer, ...keep);
  }
  return body.innerHTML;
}

/** ¿El rango toca la firma o la cita? (entonces no se reescribe la selección). */
export function rangeTouchesProtected(range: Range, root: HTMLElement): boolean {
  return [...root.querySelectorAll(PROTECTED)].some((n) => range.intersectsNode(n));
}
