// AI text ↔ editor HTML. The signature (data-rustmail-signature) and the quote
// (data-rustmail-quote) are never touched: only the user's text is rewritten.

import { escapeHtml, htmlToText, QUOTE_ATTR, SIG_ATTR } from "../../compose/html";

const PROTECTED = `[${SIG_ATTR}], [${QUOTE_ATTR}]`;
const BULLET = /^\s*(?:[-*•·]|\d+[.)])\s+/;

/** Plain text from the model → editor HTML (consecutive "- …" lines become a list). */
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

/** The user's text (without signature or quote), to send to the AI. */
export function editableText(html: string): string {
  const body = parse(html);
  body.querySelectorAll(PROTECTED).forEach((n) => n.remove());
  return htmlToText(body.innerHTML);
}

/** Replaces the user's text with `newHtml`, keeping the signature and the quote after it. */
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

/** Does the range touch the signature or the quote? (then the selection isn't rewritten). */
export function rangeTouchesProtected(range: Range, root: HTMLElement): boolean {
  return [...root.querySelectorAll(PROTECTED)].some((n) => range.intersectsNode(n));
}
