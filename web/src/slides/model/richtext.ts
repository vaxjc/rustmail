// Texto enriquecido en formato «delta»: una lista de trozos `{insert, attributes}`. Los atributos de
// carácter (negrita, color…) van en el texto; los de párrafo (alineación, viñetas…) en el «\n» que
// cierra cada párrafo. El texto siempre termina en «\n». Es el mismo formato que usa Y.Text.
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

/** Párrafos de un delta (el último «\n» cierra el último párrafo; si falta, se da por puesto). */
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

/** Une trozos contiguos con los mismos atributos (la misma forma que da `Y.Text.toDelta()`). */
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

/** Texto plano: un párrafo por línea. */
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

/** Garantiza que el delta termina en «\n» (requisito del editor). */
export function ensureTrailingNewline(delta: Delta): Delta {
  const d = delta.filter((op) => typeof op.insert === "string" && op.insert.length);
  const last = d[d.length - 1];
  if (!last || !last.insert.endsWith("\n")) d.push({ insert: "\n" });
  return d;
}

export function deltaLength(delta: Delta): number {
  return delta.reduce((n, op: DeltaOp) => n + op.insert.length, 0);
}
