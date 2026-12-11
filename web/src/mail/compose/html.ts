// HTML helpers for Compose. HTML coming from the server is already sanitized; here foreign HTML is never
// inserted into the live document without going through the editor (and DOMParser doesn't run anything).

import type { Message } from "../../api";
import { formatNumber, formatTime, intlLocale } from "../../lib/i18n";
import { t } from "../compose.i18n";

export const SIG_ATTR = "data-rustmail-signature";
export const QUOTE_ATTR = "data-rustmail-quote";

/** Drafts saved before the name RustMail: their `data-orbita-*` markers become the current ones. */
export function normalizeLegacyMarks(html: string): string {
  return html.replace(/data-orbita-(signature|quote)/g, "data-rustmail-$1");
}

export function escapeHtml(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

/** Plain text → HTML with line breaks (and links untouched). */
export function textToHtml(text: string): string {
  return text
    .split("\n")
    .map((l) => (l ? `<div>${escapeHtml(l)}</div>` : "<div><br></div>"))
    .join("");
}

const BLOCKS = new Set(["P", "DIV", "LI", "TR", "H1", "H2", "H3", "H4", "H5", "H6", "BLOCKQUOTE", "UL", "OL", "TABLE", "PRE"]);

/** HTML → plain text for the `text/plain` alternative: blocks on lines, bulleted lists, quotes with "> ". */
export function htmlToText(html: string): string {
  const doc = new DOMParser().parseFromString(`<body>${html}</body>`, "text/html");
  const out: string[] = [];
  let line = "";
  const flush = () => {
    out.push(line);
    line = "";
  };
  const walk = (n: Node, quote: number, list: { ordered: boolean; n: number } | null) => {
    if (n.nodeType === Node.TEXT_NODE) {
      line += (n.textContent ?? "").replace(/\s+/g, " ");
      return;
    }
    if (n.nodeType !== Node.ELEMENT_NODE) return;
    const el = n as HTMLElement;
    const tag = el.tagName;
    if (tag === "BR") {
      flush();
      return;
    }
    if (tag === "STYLE" || tag === "SCRIPT" || tag === "HEAD") return;
    const block = BLOCKS.has(tag);
    if (block && line.trim()) flush();
    else if (block) line = "";
    const q = tag === "BLOCKQUOTE" ? quote + 1 : quote;
    let l = list;
    if (tag === "UL" || tag === "OL") l = { ordered: tag === "OL", n: 0 };
    if (tag === "LI" && list) {
      list.n += 1;
      line += list.ordered ? `${list.n}. ` : "• ";
    }
    if (tag === "A") {
      const href = el.getAttribute("href") ?? "";
      el.childNodes.forEach((c) => walk(c, q, l));
      const text = el.textContent?.trim() ?? "";
      if (href && !href.startsWith("mailto:") && href !== text) line += ` (${href})`;
      return;
    }
    const start = out.length;
    el.childNodes.forEach((c) => walk(c, q, l));
    if (block && line.trim()) flush();
    if (tag === "BLOCKQUOTE") {
      if (line) flush();
      for (let i = start; i < out.length; i++) out[i] = `> ${out[i]}`.trimEnd();
    }
  };
  doc.body.childNodes.forEach((c) => walk(c, 0, null));
  if (line) flush();
  return out
    .map((l) => l.replace(/ /g, " ").trimEnd())
    .join("\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

/** Does the HTML have no visible content (no text or images)? */
export function isBlankHtml(html: string): boolean {
  if (/<img\b/i.test(html)) return false;
  const doc = new DOMParser().parseFromString(`<body>${html}</body>`, "text/html");
  return !(doc.body.textContent ?? "").replace(/ /g, " ").trim();
}

/** Signature block with its marker, so it can be changed or removed later. */
export function signatureBlock(html: string): string {
  return `<div ${SIG_ATTR}="1">--&nbsp;<br>${html}</div>`;
}

function when(m: Message): string {
  return new Date((m.sent_at ?? m.received_at) * 1000).toLocaleString(intlLocale(), { dateStyle: "medium", timeStyle: "short" });
}

function who(m: Message): string {
  return m.from.name ? `${m.from.name} <${m.from.email}>` : m.from.email;
}

function bodyHtml(m: Message): string {
  return m.html_body ?? textToHtml(m.text_body ?? "");
}

/** Quote for a reply: "On … wrote:" and the original in a blockquote. */
export function replyQuote(m: Message): string {
  return `<div ${QUOTE_ATTR}="1"><div>${escapeHtml(t("quote.wrote", { date: when(m), who: who(m) }))}</div><blockquote style="margin:0 0 0 .8ex;border-left:1px solid #ccc;padding-left:1ex">${bodyHtml(m)}</blockquote></div>`;
}

/** Forward block with the original's header. */
export function forwardBlock(m: Message): string {
  const rows = [
    [t("fwd.from"), who(m)],
    [t("fwd.date"), when(m)],
    [t("fwd.subject"), m.subject ?? ""],
    [t("fwd.to"), m.to.join(", ")],
    ...(m.cc.length ? [["Cc", m.cc.join(", ")]] : []),
  ]
    .map(([k, v]) => `<div>${escapeHtml(k)}: ${escapeHtml(v)}</div>`)
    .join("");
  return `<div ${QUOTE_ATTR}="1"><div>${escapeHtml(t("fwd.header"))}</div>${rows}<br>${bodyHtml(m)}</div>`;
}

/** Initial body: empty line, signature (if any) and quote/forward (if any). */
export function initialBody(signatureHtml: string | null, quote = ""): string {
  const sig = signatureHtml ? `<div><br></div>${signatureBlock(signatureHtml)}` : "";
  return `<div><br></div>${sig}${quote ? `<div><br></div>${quote}` : ""}`;
}

/** Changes (or removes, with `null`) a body's signature: it goes before the quote or at the end. */
export function replaceSignature(bodyHtml: string, signatureHtml: string | null): string {
  const doc = new DOMParser().parseFromString(`<body>${bodyHtml}</body>`, "text/html");
  const body = doc.body;
  const old = body.querySelector(`[${SIG_ATTR}]`);
  if (!signatureHtml) {
    if (old) {
      // Also the empty separator before it.
      const prev = old.previousElementSibling;
      if (prev && prev.tagName === "DIV" && prev.innerHTML === "<br>") prev.remove();
      old.remove();
    }
    return body.innerHTML;
  }
  const tpl = doc.createElement("template");
  tpl.innerHTML = signatureBlock(signatureHtml);
  const block = tpl.content.firstElementChild!;
  if (old) {
    old.replaceWith(block);
  } else {
    const quote = body.querySelector(`[${QUOTE_ATTR}]`);
    const spacer = doc.createElement("div");
    spacer.innerHTML = "<br>";
    if (quote) {
      // The quote is preceded by an empty line; the signature, before that.
      const anchor = quote.previousElementSibling?.innerHTML === "<br>" ? quote.previousElementSibling : quote;
      anchor.before(spacer, block);
    } else body.append(spacer, block);
  }
  return body.innerHTML;
}

/** Human-readable bytes. */
export function sizeLabel(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${Math.max(1, Math.round(n / 1024))} KB`;
  return `${formatNumber(n / 1024 / 1024, { minimumFractionDigits: 1, maximumFractionDigits: 1 })} MB`;
}

/** Scheduled send date: "tomorrow, 8:00", "Mon, Dec 14, 8:00". */
export function scheduleLabel(unix: number, now = new Date()): string {
  const d = new Date(unix * 1000);
  const time = formatTime(d);
  const day = new Date(d);
  day.setHours(0, 0, 0, 0);
  const today = new Date(now);
  today.setHours(0, 0, 0, 0);
  const diff = Math.round((day.getTime() - today.getTime()) / 86400000);
  if (diff === 0) return t("schedule.today", { time });
  if (diff === 1) return t("schedule.tomorrow", { time });
  const opts: Intl.DateTimeFormatOptions = { weekday: "short", day: "numeric", month: "short" };
  if (d.getFullYear() !== now.getFullYear()) opts.year = "numeric";
  return `${d.toLocaleDateString(intlLocale(), opts)}, ${time}`;
}

/** Pasted or typed recipients: "Ana <ana@x.com>, b@y.com; c@z.com". */
export function parseAddresses(raw: string): { email: string; name: string | null }[] {
  const out: { email: string; name: string | null }[] = [];
  for (const part of raw.split(/[,;\n]+/)) {
    const p = part.trim();
    if (!p) continue;
    const m = p.match(/^\s*"?([^"<]*?)"?\s*<([^>]+)>\s*$/);
    if (m) out.push({ email: m[2].trim().toLowerCase(), name: m[1].trim() || null });
    else for (const w of p.split(/\s+/)) if (w) out.push({ email: w.toLowerCase(), name: null });
  }
  return out;
}
