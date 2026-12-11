// Geometría en pantalla de la rejilla: encabezados, paneles inmovilizados y desplazamiento.

import type { Rect } from "../model/types";
import type { SheetView } from "../model/workbook";

export const HEADER_H = 24;
export const MIN_HEADER_W = 46;

export interface ScreenRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export type Hit =
  | { area: "corner" }
  | { area: "col"; c: number; resize?: number }
  | { area: "row"; r: number; resize?: number }
  | { area: "cell"; r: number; c: number; x: number; y: number }
  | { area: "none" };

/** Fotografía de la geometría para un fotograma. */
export class Layout {
  readonly headerW: number;
  readonly fr: number;
  readonly fc: number;
  /** Alto/ancho de la zona inmovilizada (en px de contenido). */
  readonly frozenH: number;
  readonly frozenW: number;
  /** Origen en pantalla del área desplazable. */
  readonly bodyX: number;
  readonly bodyY: number;

  constructor(
    readonly v: SheetView,
    readonly width: number,
    readonly height: number,
    readonly scrollX: number,
    readonly scrollY: number,
    readonly zoom = 1,
  ) {
    const digits = String(v.rowCount).length;
    this.headerW = Math.max(MIN_HEADER_W, 14 + digits * 8);
    this.fr = Math.min(v.frozenRows, v.rowCount);
    this.fc = Math.min(v.frozenCols, v.colCount);
    this.frozenH = v.rowTop(this.fr);
    this.frozenW = v.colLeft(this.fc);
    this.bodyX = this.headerW + this.frozenW;
    this.bodyY = HEADER_H + this.frozenH;
  }

  /** x en pantalla del borde izquierdo de la columna c. */
  colX(c: number): number {
    const v = this.v;
    if (c < this.fc) return this.headerW + v.colLeft(c);
    return this.bodyX + v.colLeft(c) - this.frozenW - this.scrollX;
  }
  rowY(r: number): number {
    const v = this.v;
    if (r < this.fr) return HEADER_H + v.rowTop(r);
    return this.bodyY + v.rowTop(r) - this.frozenH - this.scrollY;
  }

  cellRect(r: number, c: number): ScreenRect {
    return { x: this.colX(c), y: this.rowY(r), w: this.v.colWidth(c), h: this.v.rowHeight(r) };
  }

  /** Rectángulo en pantalla de un rango (puede cruzar el borde del panel inmovilizado). */
  rangeRect(rect: Rect): ScreenRect {
    const x1 = this.colX(rect.c1);
    const y1 = this.rowY(rect.r1);
    const x2 = this.colX(rect.c2) + this.v.colWidth(rect.c2);
    const y2 = this.rowY(rect.r2) + this.v.rowHeight(rect.r2);
    return { x: x1, y: y1, w: x2 - x1, h: y2 - y1 };
  }

  /** Filas visibles del área desplazable. */
  visibleRows(): [number, number] {
    const v = this.v;
    const top = this.frozenH + this.scrollY;
    const r0 = Math.max(this.fr, v.rowAt(top));
    const r1 = v.rowAt(top + (this.height - this.bodyY));
    return [r0, Math.max(r0, r1)];
  }
  visibleCols(): [number, number] {
    const v = this.v;
    const left = this.frozenW + this.scrollX;
    const c0 = Math.max(this.fc, v.colAt(left));
    const c1 = v.colAt(left + (this.width - this.bodyX));
    return [c0, Math.max(c0, c1)];
  }

  /** Celda bajo un punto (también fuera de la vista: se limita a la hoja). */
  cellAt(x: number, y: number): { r: number; c: number } {
    const v = this.v;
    let r: number;
    let c: number;
    if (y < this.bodyY && this.fr > 0 && y >= HEADER_H) r = v.rowAt(y - HEADER_H);
    else r = v.rowAt(Math.max(0, y - this.bodyY + this.frozenH + this.scrollY));
    if (x < this.bodyX && this.fc > 0 && x >= this.headerW) c = v.colAt(x - this.headerW);
    else c = v.colAt(Math.max(0, x - this.bodyX + this.frozenW + this.scrollX));
    if (y < HEADER_H) r = this.fr > 0 ? 0 : v.rowAt(this.frozenH + this.scrollY);
    if (x < this.headerW) c = this.fc > 0 ? 0 : v.colAt(this.frozenW + this.scrollX);
    return { r, c };
  }

  hit(x: number, y: number): Hit {
    const v = this.v;
    if (x < this.headerW && y < HEADER_H) return { area: "corner" };
    if (y < HEADER_H) {
      const { c } = this.cellAt(x, HEADER_H + 1);
      const left = this.colX(c);
      const right = left + v.colWidth(c);
      if (Math.abs(x - right) <= 4) return { area: "col", c, resize: c };
      if (Math.abs(x - left) <= 3 && c > 0) {
        // Borde izquierdo = borde derecho de la columna visible anterior.
        let p = c - 1;
        while (p > 0 && v.isColHidden(p)) p--;
        return { area: "col", c, resize: p };
      }
      return { area: "col", c };
    }
    if (x < this.headerW) {
      const { r } = this.cellAt(this.headerW + 1, y);
      const top = this.rowY(r);
      const bottom = top + v.rowHeight(r);
      if (Math.abs(y - bottom) <= 3) return { area: "row", r, resize: r };
      if (Math.abs(y - top) <= 2 && r > 0) {
        let p = r - 1;
        while (p > 0 && v.isRowHidden(p)) p--;
        return { area: "row", r, resize: p };
      }
      return { area: "row", r };
    }
    const { r, c } = this.cellAt(x, y);
    return { area: "cell", r, c, x, y };
  }

  /** Desplazamiento necesario para que la celda se vea entera (null si ya se ve). */
  scrollFor(r: number, c: number): { x: number; y: number } {
    const v = this.v;
    let sx = this.scrollX;
    let sy = this.scrollY;
    if (r >= this.fr) {
      const top = v.rowTop(r) - this.frozenH;
      const bottom = top + v.rowHeight(r);
      const viewH = this.height - this.bodyY;
      if (top < sy) sy = top;
      else if (bottom > sy + viewH) sy = Math.min(top, bottom - viewH);
    }
    if (c >= this.fc) {
      const left = v.colLeft(c) - this.frozenW;
      const right = left + v.colWidth(c);
      const viewW = this.width - this.bodyX;
      if (left < sx) sx = left;
      else if (right > sx + viewW) sx = Math.min(left, right - viewW);
    }
    return { x: Math.max(0, sx), y: Math.max(0, sy) };
  }
}
