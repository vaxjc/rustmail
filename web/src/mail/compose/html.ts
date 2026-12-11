// Utilidades de HTML para Redactar. El HTML que llega del servidor ya está saneado; aquí nunca se
// inserta en el documento vivo HTML ajeno sin pasar por el editor (y DOMParser no ejecuta nada).

import type { Message } from "../../api";

export const SIG_ATTR = "data-rustmail-signature";
export const QUOTE_ATTR = "data-rustmail-quote";

/** Borradores guardados antes de llamarse RustMail: sus marcas `data-orbita-*` pasan a las actuales. */
export function normalizeLegacyMarks(html: string): string {
  return html.replace(/data-orbita-(signature|quote)/g, "data-rustmail-$1");
}

export function escapeHtml(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

/** Texto plano → HTML con saltos de línea (y enlaces sin tocar). */
export function textToHtml(text: string): string {
  return text
    .split("\n")
    .map((l) => (l ? `<div>${escapeHtml(l)}</div>` : "<div><br></div>"))
    .join("");
}

const BLOCKS = new Set(["P", "DIV", "LI", "TR", "H1", "H2", "H3", "H4", "H5", "H6", "BLOCKQUOTE", "UL", "OL", "TABLE", "PRE"]);

/** HTML → texto plano para la alternativa `text/plain`: bloques en líneas, listas con viñeta, citas con «> ». */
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

/** ¿El HTML no tiene contenido visible (ni texto ni imágenes)? */
export function isBlankHtml(html: string): boolean {
  if (/<img\b/i.test(html)) return false;
  const doc = new DOMParser().parseFromString(`<body>${html}</body>`, "text/html");
  return !(doc.body.textContent ?? "").replace(/ /g, " ").trim();
}

/** Bloque de firma con su marca, para poder cambiarla o quitarla después. */
export function signatureBlock(html: string): string {
  return `<div ${SIG_ATTR}="1">--&nbsp;<br>${html}</div>`;
}

function when(m: Message): string {
  return new Date((m.sent_at ?? m.received_at) * 1000).toLocaleString("es", { dateStyle: "medium", timeStyle: "short" });
}

function who(m: Message): string {
  return m.from.name ? `${m.from.name} <${m.from.email}>` : m.from.email;
}

function bodyHtml(m: Message): string {
  return m.html_body ?? textToHtml(m.text_body ?? "");
}

/** Cita de una respuesta: «El … escribió:» y el original en un blockquote. */
export function replyQuote(m: Message): string {
  return `<div ${QUOTE_ATTR}="1"><div>El ${escapeHtml(when(m))}, ${escapeHtml(who(m))} escribió:</div><blockquote style="margin:0 0 0 .8ex;border-left:1px solid #ccc;padding-left:1ex">${bodyHtml(m)}</blockquote></div>`;
}

/** Bloque de reenvío con la cabecera del original. */
export function forwardBlock(m: Message): string {
  const rows = [
    ["De", who(m)],
    ["Fecha", when(m)],
    ["Asunto", m.subject ?? ""],
    ["Para", m.to.join(", ")],
    ...(m.cc.length ? [["Cc", m.cc.join(", ")]] : []),
  ]
    .map(([k, v]) => `<div>${k}: ${escapeHtml(v)}</div>`)
    .join("");
  return `<div ${QUOTE_ATTR}="1"><div>---------- Mensaje reenviado ----------</div>${rows}<br>${bodyHtml(m)}</div>`;
}

/** Cuerpo inicial: línea vacía, firma (si hay) y cita/reenvío (si hay). */
export function initialBody(signatureHtml: string | null, quote = ""): string {
  const sig = signatureHtml ? `<div><br></div>${signatureBlock(signatureHtml)}` : "";
  return `<div><br></div>${sig}${quote ? `<div><br></div>${quote}` : ""}`;
}

/** Cambia (o quita, con `null`) la firma de un cuerpo: va antes de la cita o al final. */
export function replaceSignature(bodyHtml: string, signatureHtml: string | null): string {
  const doc = new DOMParser().parseFromString(`<body>${bodyHtml}</body>`, "text/html");
  const body = doc.body;
  const old = body.querySelector(`[${SIG_ATTR}]`);
  if (!signatureHtml) {
    if (old) {
      // También el separador vacío que la precede.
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
      // La cita va precedida de una línea vacía; la firma, antes.
      const anchor = quote.previousElementSibling?.innerHTML === "<br>" ? quote.previousElementSibling : quote;
      anchor.before(spacer, block);
    } else body.append(spacer, block);
  }
  return body.innerHTML;
}

/** Bytes legibles. */
export function sizeLabel(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${Math.max(1, Math.round(n / 1024))} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

/** Fecha del envío programado: «mañana, 8:00», «lun, 14 dic, 8:00». */
export function scheduleLabel(unix: number, now = new Date()): string {
  const d = new Date(unix * 1000);
  const time = d.toLocaleTimeString("es", { hour: "2-digit", minute: "2-digit" });
  const day = new Date(d);
  day.setHours(0, 0, 0, 0);
  const today = new Date(now);
  today.setHours(0, 0, 0, 0);
  const diff = Math.round((day.getTime() - today.getTime()) / 86400000);
  if (diff === 0) return `hoy, ${time}`;
  if (diff === 1) return `mañana, ${time}`;
  const opts: Intl.DateTimeFormatOptions = { weekday: "short", day: "numeric", month: "short" };
  if (d.getFullYear() !== now.getFullYear()) opts.year = "numeric";
  return `${d.toLocaleDateString("es", opts)}, ${time}`;
}

/** Destinatarios pegados o escritos: «Ana <ana@x.com>, b@y.com; c@z.com». */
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
