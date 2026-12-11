// Rich text operations on a Y.Text (delta format with paragraph attributes on "\n").
import type * as Y from "yjs";
import { charAttrs, paraAttrs } from "./richtext";
import { PARA_ATTRS, type TextAttrs } from "./types";

type Op = { insert: unknown; attributes?: Record<string, unknown> };

function ops(t: Y.Text): { text: string; attrs: TextAttrs }[] {
  return (t.toDelta() as Op[]).filter((o) => typeof o.insert === "string").map((o) => ({ text: o.insert as string, attrs: (o.attributes ?? {}) as TextAttrs }));
}

/** Attributes (character and paragraph) of the character at `index`. */
export function attrsAtIndex(t: Y.Text, index: number): TextAttrs {
  let pos = 0;
  for (const o of ops(t)) {
    if (index < pos + o.text.length) return o.attrs;
    pos += o.text.length;
  }
  return {};
}

/** Index of the "\n" closing the paragraph that contains `index`. */
export function paragraphEnd(t: Y.Text, index: number): number {
  const s = t.toString();
  const i = s.indexOf("\n", Math.max(0, index));
  return i < 0 ? s.length : i;
}

export function paragraphStart(t: Y.Text, index: number): number {
  const s = t.toString();
  return index <= 0 ? 0 : s.lastIndexOf("\n", index - 1) + 1;
}

/** Paragraph attributes of the paragraph containing `index`. */
export function paraAttrsAt(t: Y.Text, index: number): TextAttrs {
  return paraAttrs(attrsAtIndex(t, paragraphEnd(t, index)));
}

/** Attributes used when typing at `index` (those of the previous character within the same paragraph). */
export function typingAttrs(t: Y.Text, index: number): TextAttrs {
  const s = t.toString();
  if (index > 0 && s[index - 1] !== "\n") return charAttrs(attrsAtIndex(t, index - 1));
  if (index < s.length && s[index] !== "\n") return charAttrs(attrsAtIndex(t, index));
  return {};
}

/** Attributes common to the whole range (for the format bar state). */
export function commonAttrs(t: Y.Text, start: number, end: number): TextAttrs {
  if (end <= start) return { ...typingAttrs(t, start), ...paraAttrsAt(t, start) };
  let pos = 0;
  let common: TextAttrs | null = null;
  for (const o of ops(t)) {
    const a = pos;
    const b = pos + o.text.length;
    pos = b;
    if (b <= start || a >= end) continue;
    const slice = o.text.slice(Math.max(0, start - a), Math.min(o.text.length, end - a));
    if (!slice.replace(/\n/g, "")) continue;
    const c = charAttrs(o.attrs);
    if (!common) common = { ...c };
    else for (const k of Object.keys(common) as (keyof TextAttrs)[]) if (common[k] !== c[k]) delete common[k];
  }
  return { ...(common ?? {}), ...paraAttrsAt(t, start) };
}

/** Inserts text (may contain "\n": new paragraphs inherit the current paragraph's attributes). */
export function insertText(t: Y.Text, index: number, text: string, chars: TextAttrs) {
  const para = paraAttrsAt(t, index);
  const parts = text.replace(/\r\n?/g, "\n").split("\n");
  let pos = index;
  parts.forEach((part, i) => {
    if (part) {
      t.insert(pos, part, nullify(chars, false));
      pos += part.length;
    }
    if (i < parts.length - 1) {
      t.insert(pos, "\n", nullify(para, true));
      pos += 1;
    }
  });
  return pos;
}

/** Explicit attributes: those that don't apply are set to null so formatting isn't inherited from the previous character. */
function nullify(a: TextAttrs, para: boolean): Record<string, unknown> {
  const keys = para ? PARA_ATTRS : (["b", "i", "u", "s", "color", "size", "font", "link"] as const);
  const out: Record<string, unknown> = {};
  for (const k of keys) out[k] = (a as Record<string, unknown>)[k] ?? null;
  return out;
}

export function formatChars(t: Y.Text, start: number, end: number, attrs: TextAttrs) {
  if (end <= start) return;
  // The "\n"s aren't touched (they carry the paragraph attributes).
  const s = t.toString();
  let i = start;
  while (i < end) {
    if (s[i] === "\n") {
      i++;
      continue;
    }
    let j = i;
    while (j < end && s[j] !== "\n") j++;
    t.format(i, j - i, attrs as Record<string, unknown>);
    i = j;
  }
}

/** Applies paragraph attributes to every paragraph the range touches. */
export function formatParas(t: Y.Text, start: number, end: number, attrs: TextAttrs) {
  const s = t.toString();
  let p = paragraphEnd(t, start);
  const last = paragraphEnd(t, Math.max(start, end - (end > start && s[end - 1] === "\n" ? 1 : 0)));
  for (;;) {
    if (p >= s.length) break;
    t.format(p, 1, attrs as Record<string, unknown>);
    if (p >= last) break;
    p = s.indexOf("\n", p + 1);
    if (p < 0) break;
  }
}

/** General formatting: splits character and paragraph attributes. */
export function applyFormat(t: Y.Text, start: number, end: number, attrs: TextAttrs) {
  const para: Record<string, unknown> = {};
  const chars: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(attrs)) ((PARA_ATTRS as readonly string[]).includes(k) ? para : chars)[k] = v ?? null;
  if (Object.keys(chars).length) formatChars(t, start, end, chars as TextAttrs);
  if (Object.keys(para).length) formatParas(t, start, end, para as TextAttrs);
}

/** Start of the previous word / end of the next one (for deleting by words). */
export function wordBoundary(s: string, index: number, dir: -1 | 1): number {
  let i = index;
  if (dir < 0) {
    while (i > 0 && /\s/.test(s[i - 1]) && s[i - 1] !== "\n") i--;
    while (i > 0 && !/\s/.test(s[i - 1])) i--;
    return i === index ? Math.max(0, index - 1) : i;
  }
  while (i < s.length && /\s/.test(s[i]) && s[i] !== "\n") i++;
  while (i < s.length && !/\s/.test(s[i])) i++;
  return i === index ? Math.min(s.length, index + 1) : i;
}
