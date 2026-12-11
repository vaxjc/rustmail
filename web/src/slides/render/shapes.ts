// SVG paths of the shapes, in the coordinate system of the element's box (w × h).
import { t, type SlidesKey } from "../i18n";
import type { ShapeKind } from "../model/types";

export const SHAPES: { id: ShapeKind; nameKey: SlidesKey }[] = [
  { id: "rect", nameKey: "shape.rect" },
  { id: "rounded", nameKey: "shape.rounded" },
  { id: "ellipse", nameKey: "shape.ellipse" },
  { id: "triangle", nameKey: "shape.triangle" },
  { id: "diamond", nameKey: "shape.diamond" },
  { id: "arrow", nameKey: "shape.arrow" },
  { id: "star", nameKey: "shape.star" },
  { id: "callout", nameKey: "shape.callout" },
  { id: "line", nameKey: "shape.line" },
];

/** Display name of a shape (in the active language). */
export const shapeName = (kind: ShapeKind) => {
  const s = SHAPES.find((x) => x.id === kind);
  return s ? t(s.nameKey) : kind;
};

const f = (n: number) => Math.round(n * 100) / 100;

export function shapePath(kind: ShapeKind, w: number, h: number): string {
  switch (kind) {
    case "rect":
      return `M0,0 H${f(w)} V${f(h)} H0 Z`;
    case "rounded": {
      const r = Math.min(w, h) * 0.16;
      return `M${f(r)},0 H${f(w - r)} A${f(r)},${f(r)} 0 0 1 ${f(w)},${f(r)} V${f(h - r)} A${f(r)},${f(r)} 0 0 1 ${f(w - r)},${f(h)} H${f(r)} A${f(r)},${f(r)} 0 0 1 0,${f(h - r)} V${f(r)} A${f(r)},${f(r)} 0 0 1 ${f(r)},0 Z`;
    }
    case "ellipse": {
      const rx = w / 2;
      const ry = h / 2;
      return `M0,${f(ry)} A${f(rx)},${f(ry)} 0 1 0 ${f(w)},${f(ry)} A${f(rx)},${f(ry)} 0 1 0 0,${f(ry)} Z`;
    }
    case "triangle":
      return `M${f(w / 2)},0 L${f(w)},${f(h)} L0,${f(h)} Z`;
    case "diamond":
      return `M${f(w / 2)},0 L${f(w)},${f(h / 2)} L${f(w / 2)},${f(h)} L0,${f(h / 2)} Z`;
    case "arrow": {
      const hl = Math.min(w * 0.45, h);
      return `M0,${f(h * 0.25)} L${f(w - hl)},${f(h * 0.25)} L${f(w - hl)},0 L${f(w)},${f(h / 2)} L${f(w - hl)},${f(h)} L${f(w - hl)},${f(h * 0.75)} L0,${f(h * 0.75)} Z`;
    }
    case "star": {
      const cx = w / 2;
      const cy = h / 2;
      const pts: string[] = [];
      for (let i = 0; i < 10; i++) {
        const r = i % 2 === 0 ? 1 : 0.4;
        const a = -Math.PI / 2 + (i * Math.PI) / 5;
        pts.push(`${f(cx + Math.cos(a) * (w / 2) * r)},${f(cy + Math.sin(a) * (h / 2) * r)}`);
      }
      return `M${pts.join(" L")} Z`;
    }
    case "callout": {
      const b = h * 0.78;
      const r = Math.min(w, b) * 0.12;
      return `M${f(r)},0 H${f(w - r)} Q${f(w)},0 ${f(w)},${f(r)} V${f(b - r)} Q${f(w)},${f(b)} ${f(w - r)},${f(b)} H${f(w * 0.36)} L${f(w * 0.16)},${f(h)} L${f(w * 0.2)},${f(b)} H${f(r)} Q0,${f(b)} 0,${f(b - r)} V${f(r)} Q0,0 ${f(r)},0 Z`;
    }
    case "line":
      return `M0,0 L${f(w)},${f(h)}`;
  }
}

/** Text area inside the shape (some shapes don't use the whole box). */
export function shapeTextInset(kind: ShapeKind, w: number, h: number): { top: number; left: number; right: number; bottom: number } {
  switch (kind) {
    case "ellipse":
      return { top: h * 0.15, bottom: h * 0.15, left: w * 0.15, right: w * 0.15 };
    case "triangle":
      return { top: h * 0.45, bottom: 0, left: w * 0.22, right: w * 0.22 };
    case "diamond":
      return { top: h * 0.25, bottom: h * 0.25, left: w * 0.25, right: w * 0.25 };
    case "star":
      return { top: h * 0.3, bottom: h * 0.2, left: w * 0.28, right: w * 0.28 };
    case "callout":
      return { top: 0, bottom: h * 0.22, left: 0, right: 0 };
    case "arrow":
      return { top: h * 0.25, bottom: h * 0.25, left: 0, right: Math.min(w * 0.45, h) * 0.5 };
    default:
      return { top: 0, bottom: 0, left: 0, right: 0 };
  }
}
