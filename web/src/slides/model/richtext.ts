// Rich text in "delta" format: a list of `{insert, attributes}` runs. Character attributes
// (bold, colour…) go on the text; paragraph attributes (alignment, bullets…) on the "\n" that
// closes each paragraph. The text always ends in "\n". It's the same format Y.Text uses.
import { PARA_ATTRS, type Delta, type DeltaOp, type TextAttrs } from "./types";

export type Run = { text: string; attrs: TextAttrs };
export type Paragraph = { runs: Run[]; attrs: TextAttrs };

export function charAttrs(a: TextAttrs | undefined): TextAttrs {
  const out: TextAttrs = {};
  if (!a) return out;
  for (const [k, v] of Object.entries(a)) if (!(PARA_ATTRS as readonly string[]).includes(k) && v !== null && v !== undefined) (out as Record<string, unknown>)[k] = v;
  return out;
}

export function paraAttrs(a: TextAttrs | undefined): TextAttrs {
  const out: TextAttrs = {};
  if (!a) return out;
  for (const k of PARA_ATTRS) if (a[k] !== undefined && a[k] !== null) (out as Record<string, unknown>)[k] = a[k];
  return out;
}

const clean = (a: TextAttrs | undefined) => (a && Object.keys(a).length ? a : undefined);

/** Paragraphs of a delta (the last "\n" closes the last paragraph; if missing, it's assumed). */
export function paragraphs(delta: Delta): Paragraph[] {
  const out: Paragraph[] = [];
  let runs: Run[] = [];
  for (const op of delta) {
    if (typeof op.insert !== "string") continue;
    const parts = op.insert.split("\n");
    parts.forEach((part, i) => {
      if (part) runs.push({ text: part, attrs: charAttrs(op.attributes) });
      if (i < parts.length - 1) {
        out.push({ runs, attrs: paraAttrs(op.attributes) });
        runs = [];
      }
    });
  }
  if (runs.length) out.push({ runs, attrs: {} });
  if (!out.length) out.push({ runs: [], attrs: {} });
  return out;
}

export function fromParagraphs(ps: Paragraph[]): Delta {
  const out: Delta = [];
  for (const p of ps) {
    for (const r of p.runs) if (r.text) out.push({ insert: r.text, ...(clean(r.attrs) ? { attributes: { ...r.attrs } } : {}) });
    out.push({ insert: "\n", ...(clean(p.attrs) ? { attributes: { ...p.attrs } } : {}) });
  }
  return compact(out);
}

/** Merges adjacent runs with the same attributes (the same shape `Y.Text.toDelta()` gives). */
export function compact(delta: Delta): Delta {
  const out: Delta = [];
  for (const op of delta) {
    if (!op.insert) continue;
    const last = out[out.length - 1];
    if (last && sameAttrs(last.attributes, op.attributes)) {
      last.insert += op.insert;
    } else out.push({ insert: op.insert, ...(clean(op.attributes) ? { attributes: { ...op.attributes } } : {}) });
  }
  return out;
}

export function sameAttrs(a: TextAttrs | undefined, b: TextAttrs | undefined): boolean {
  const ka = Object.entries(a ?? {}).filter(([, v]) => v !== undefined && v !== null);
  const kb = Object.entries(b ?? {}).filter(([, v]) => v !== undefined && v !== null);
  if (ka.length !== kb.length) return false;
  return ka.every(([k, v]) => (b as Record<string, unknown>)[k] === v);
}

/** Plain text: one paragraph per line. */
export function plainText(delta: Delta): string {
  return paragraphs(delta)
    .map((p) => p.runs.map((r) => r.text).join(""))
    .join("\n");
}

export function plainToDelta(text: string, para: TextAttrs = {}, chars: TextAttrs = {}): Delta {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  return fromParagraphs(lines.map((l) => ({ runs: l ? [{ text: l, attrs: chars }] : [], attrs: para })));
}

export function bulletsToDelta(items: string[], list: "bullet" | "ordered" = "bullet"): Delta {
  const clean = items.map((s) => s.trim()).filter(Boolean);
  if (!clean.length) return [{ insert: "\n" }];
  return fromParagraphs(clean.map((t) => ({ runs: [{ text: t, attrs: {} }], attrs: { list } })));
}

export function isEmptyDelta(delta: Delta | undefined): boolean {
  return !delta || plainText(delta).trim() === "";
}

/** Ensures the delta ends in "\n" (an editor requirement). */
export function ensureTrailingNewline(delta: Delta): Delta {
  const d = delta.filter((op) => typeof op.insert === "string" && op.insert.length);
  const last = d[d.length - 1];
  if (!last || !last.insert.endsWith("\n")) d.push({ insert: "\n" });
  return d;
}

export function deltaLength(delta: Delta): number {
  return delta.reduce((n, op: DeltaOp) => n + op.insert.length, 0);
}
