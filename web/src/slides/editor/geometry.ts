// Geometría del lienzo: cajas, guías de alineación (ajuste), alinear y distribuir.
import type { SlideElement } from "../model/types";

export type Box = { x: number; y: number; w: number; h: number };

export function bbox(els: Pick<SlideElement, "x" | "y" | "w" | "h">[]): Box | null {
  if (!els.length) return null;
  const x = Math.min(...els.map((e) => e.x));
  const y = Math.min(...els.map((e) => e.y));
  const r = Math.max(...els.map((e) => e.x + e.w));
  const b = Math.max(...els.map((e) => e.y + e.h));
  return { x, y, w: r - x, h: b - y };
}

/** Caja que ocupa un elemento girado (para la selección por arrastre). */
export function rotatedBox(e: Box & { rot?: number }): Box {
  if (!e.rot) return e;
  const a = (e.rot * Math.PI) / 180;
  const cx = e.x + e.w / 2;
  const cy = e.y + e.h / 2;
  const w = Math.abs(e.w * Math.cos(a)) + Math.abs(e.h * Math.sin(a));
  const h = Math.abs(e.w * Math.sin(a)) + Math.abs(e.h * Math.cos(a));
  return { x: cx - w / 2, y: cy - h / 2, w, h };
}

export function intersects(a: Box, b: Box) {
  return a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y;
}

export type Guide = { axis: "x" | "y"; pos: number; from: number; to: number };

/**
 * Ajuste al mover: compara bordes y centros de la caja que se mueve con los de la diapositiva y los
 * demás elementos. Devuelve el desplazamiento corregido y las guías que hay que dibujar.
 */
export function snapMove(box: Box, others: Box[], slideW: number, slideH: number, tol: number): { dx: number; dy: number; guides: Guide[] } {
  const xs = [
    { v: 0, from: 0, to: slideH },
    { v: slideW / 2, from: 0, to: slideH },
    { v: slideW, from: 0, to: slideH },
  ];
  const ys = [
    { v: 0, from: 0, to: slideW },
    { v: slideH / 2, from: 0, to: slideW },
    { v: slideH, from: 0, to: slideW },
  ];
  for (const o of others) {
    for (const v of [o.x, o.x + o.w / 2, o.x + o.w]) xs.push({ v, from: Math.min(o.y, box.y), to: Math.max(o.y + o.h, box.y + box.h) });
    for (const v of [o.y, o.y + o.h / 2, o.y + o.h]) ys.push({ v, from: Math.min(o.x, box.x), to: Math.max(o.x + o.w, box.x + box.w) });
  }
  const mine = (a: number, l: number) => [a, a + l / 2, a + l];
  let best: { d: number; dx: number; g: Guide[] } = { d: tol + 1, dx: 0, g: [] };
  for (const m of mine(box.x, box.w))
    for (const c of xs) {
      const d = Math.abs(c.v - m);
      if (d <= tol && d < best.d) best = { d, dx: c.v - m, g: [{ axis: "x", pos: c.v, from: c.from, to: c.to }] };
      else if (d <= tol && d === best.d) best.g.push({ axis: "x", pos: c.v, from: c.from, to: c.to });
    }
  let bestY: { d: number; dy: number; g: Guide[] } = { d: tol + 1, dy: 0, g: [] };
  for (const m of mine(box.y, box.h))
    for (const c of ys) {
      const d = Math.abs(c.v - m);
      if (d <= tol && d < bestY.d) bestY = { d, dy: c.v - m, g: [{ axis: "y", pos: c.v, from: c.from, to: c.to }] };
      else if (d <= tol && d === bestY.d) bestY.g.push({ axis: "y", pos: c.v, from: c.from, to: c.to });
    }
  return { dx: best.d <= tol ? best.dx : 0, dy: bestY.d <= tol ? bestY.dy : 0, guides: [...(best.d <= tol ? best.g : []), ...(bestY.d <= tol ? bestY.g : [])] };
}

/** Ajuste de un borde al redimensionar (solo el valor que se mueve). */
export function snapValue(v: number, candidates: number[], tol: number): { v: number; hit: number | null } {
  let best: number | null = null;
  for (const c of candidates) if (Math.abs(c - v) <= tol && (best === null || Math.abs(c - v) < Math.abs(best - v))) best = c;
  return best === null ? { v, hit: null } : { v: best, hit: best };
}

export type AlignHow = "left" | "hcenter" | "right" | "top" | "vcenter" | "bottom";

/** Alinea varios elementos entre sí (o con la diapositiva si solo hay uno). */
export function align(els: SlideElement[], how: AlignHow, slideW: number, slideH: number): Record<string, Partial<SlideElement>> {
  const ref = els.length > 1 ? bbox(els)! : { x: 0, y: 0, w: slideW, h: slideH };
  const out: Record<string, Partial<SlideElement>> = {};
  for (const e of els) {
    if (e.locked) continue;
    switch (how) {
      case "left":
        out[e.id] = { x: Math.round(ref.x) };
        break;
      case "hcenter":
        out[e.id] = { x: Math.round(ref.x + ref.w / 2 - e.w / 2) };
        break;
      case "right":
        out[e.id] = { x: Math.round(ref.x + ref.w - e.w) };
        break;
      case "top":
        out[e.id] = { y: Math.round(ref.y) };
        break;
      case "vcenter":
        out[e.id] = { y: Math.round(ref.y + ref.h / 2 - e.h / 2) };
        break;
      case "bottom":
        out[e.id] = { y: Math.round(ref.y + ref.h - e.h) };
        break;
    }
  }
  return out;
}

/** Reparte el espacio libre por igual entre 3 o más elementos. */
export function distribute(els: SlideElement[], axis: "h" | "v"): Record<string, Partial<SlideElement>> {
  const out: Record<string, Partial<SlideElement>> = {};
  if (els.length < 3) return out;
  const key = axis === "h" ? "x" : "y";
  const len = axis === "h" ? "w" : "h";
  const sorted = [...els].sort((a, b) => a[key] - b[key]);
  const first = sorted[0];
  const last = sorted[sorted.length - 1];
  const total = sorted.reduce((s, e) => s + e[len], 0);
  const gap = (last[key] + last[len] - first[key] - total) / (sorted.length - 1);
  let pos = first[key];
  for (const e of sorted) {
    if (!e.locked) out[e.id] = { [key]: Math.round(pos) } as Partial<SlideElement>;
    pos += e[len] + gap;
  }
  return out;
}

/** Gira un punto alrededor de un centro (grados). */
export function rotatePoint(px: number, py: number, cx: number, cy: number, deg: number): [number, number] {
  const a = (deg * Math.PI) / 180;
  const dx = px - cx;
  const dy = py - cy;
  return [cx + dx * Math.cos(a) - dy * Math.sin(a), cy + dx * Math.sin(a) + dy * Math.cos(a)];
}
