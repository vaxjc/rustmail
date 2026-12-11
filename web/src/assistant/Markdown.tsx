// Markdown mínimo y seguro para las respuestas del asistente: se construyen elementos de React (nunca HTML crudo).
// Admite párrafos, listas, encabezados, bloques de código, **negrita**, *cursiva*, `código` y enlaces http(s).

import { Fragment, type ReactNode } from "react";

// Los guiones bajos solo marcan cursiva fuera de palabras (no en nombres como find_free_time).
const INLINE = /(\*\*[^*\n]+\*\*|(?<!\w)__[^_\n]+__(?!\w)|`[^`\n]+`|\[[^\]\n]+\]\([^)\s]+\)|https?:\/\/[^\s<>()]+|\*[^*\s][^*\n]*\*|(?<!\w)_[^_\n]+_(?!\w))/g;

function safeHref(url: string): string | null {
  try {
    const u = new URL(url, window.location.origin);
    return u.protocol === "http:" || u.protocol === "https:" ? u.href : null;
  } catch {
    return null;
  }
}

function link(href: string, label: ReactNode, key: number): ReactNode {
  const safe = safeHref(href);
  if (!safe) return <Fragment key={key}>{label}</Fragment>;
  return (
    <a key={key} href={safe} target="_blank" rel="noopener noreferrer nofollow">
      {label}
    </a>
  );
}

function inline(text: string): ReactNode[] {
  const out: ReactNode[] = [];
  let last = 0;
  let k = 0;
  for (const m of text.matchAll(INLINE)) {
    const t = m[0];
    const i = m.index ?? 0;
    if (i > last) out.push(text.slice(last, i));
    if (t.startsWith("**") || t.startsWith("__")) out.push(<strong key={k++}>{inline(t.slice(2, -2))}</strong>);
    else if (t.startsWith("`")) out.push(<code key={k++}>{t.slice(1, -1)}</code>);
    else if (t.startsWith("[")) {
      const mm = /^\[([^\]]+)\]\(([^)\s]+)\)$/.exec(t);
      out.push(mm ? link(mm[2], mm[1], k++) : t);
    } else if (t.startsWith("http")) {
      // Sin el punto o la coma final que suele cerrar la frase.
      const trail = /[.,;:!?]+$/.exec(t)?.[0] ?? "";
      const url = trail ? t.slice(0, -trail.length) : t;
      out.push(link(url, url, k++));
      if (trail) out.push(trail);
    } else out.push(<em key={k++}>{inline(t.slice(1, -1))}</em>);
    last = i + t.length;
  }
  if (last < text.length) out.push(text.slice(last));
  return out;
}

type Block =
  | { kind: "p"; lines: string[] }
  | { kind: "ul" | "ol"; items: string[] }
  | { kind: "h"; text: string }
  | { kind: "code"; text: string };

function parse(src: string): Block[] {
  const blocks: Block[] = [];
  const lines = src.replace(/\r\n/g, "\n").split("\n");
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (line.trim().startsWith("```")) {
      const code: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith("```")) code.push(lines[i++]);
      i++;
      blocks.push({ kind: "code", text: code.join("\n") });
      continue;
    }
    if (!line.trim()) {
      i++;
      continue;
    }
    const h = /^#{1,6}\s+(.*)$/.exec(line.trim());
    if (h) {
      blocks.push({ kind: "h", text: h[1] });
      i++;
      continue;
    }
    const ul = /^\s*[-*•]\s+(.*)$/;
    const ol = /^\s*\d+[.)]\s+(.*)$/;
    if (ul.test(line) || ol.test(line)) {
      const kind = ul.test(line) ? "ul" : "ol";
      const re = kind === "ul" ? ul : ol;
      const items: string[] = [];
      while (i < lines.length && re.test(lines[i])) items.push(re.exec(lines[i++])![1]);
      blocks.push({ kind, items });
      continue;
    }
    const para: string[] = [];
    while (i < lines.length && lines[i].trim() && !ul.test(lines[i]) && !ol.test(lines[i]) && !lines[i].trim().startsWith("```") && !/^#{1,6}\s/.test(lines[i].trim())) {
      para.push(lines[i++]);
    }
    blocks.push({ kind: "p", lines: para });
  }
  return blocks;
}

export function Markdown({ text }: { text: string }) {
  return (
    <div className="ast-md">
      {parse(text).map((b, i) => {
        switch (b.kind) {
          case "code":
            return (
              <pre key={i}>
                <code>{b.text}</code>
              </pre>
            );
          case "h":
            return <p key={i} className="ast-md-h">{inline(b.text)}</p>;
          case "ul":
            return <ul key={i}>{b.items.map((it, j) => <li key={j}>{inline(it)}</li>)}</ul>;
          case "ol":
            return <ol key={i}>{b.items.map((it, j) => <li key={j}>{inline(it)}</li>)}</ol>;
          default:
            return (
              <p key={i}>
                {b.lines.map((l, j) => (
                  <Fragment key={j}>
                    {j > 0 && <br />}
                    {inline(l)}
                  </Fragment>
                ))}
              </p>
            );
        }
      })}
    </div>
  );
}
