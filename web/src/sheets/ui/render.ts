// Pintado de la rejilla en un <canvas>: solo lo visible (sirve igual para 100 que para 1 000 000 de filas).

import { colName, isError } from "../engine";
import type { CondEvaluator } from "../model/condfmt";
import { DEFAULT_FONT, DEFAULT_FONT_SIZE, type Border, type Rect, type Style } from "../model/types";
import type { SheetView } from "../model/workbook";
import { HEADER_H, type Layout } from "./layout";

export interface PeerMark {
  name: string;
  color: string;
  rect: Rect;
  active: { r: number; c: number };
}

export interface RenderExtras {
  sel: { ranges: Rect[]; active: { r: number; c: number } } | null;
  /** Celda que se está editando (no se pinta su texto). */
  editing: { r: number; c: number } | null;
  cond: CondEvaluator | null;
  peers: PeerMark[];
  /** Referencias de la fórmula en edición. */
  refs: { rect: Rect; color: string }[];
  clip: { rect: Rect; cut: boolean } | null;
  dashOffset: number;
  comments: Set<string>;
  find: { r: number; c: number } | null;
  /** Celdas con validación: «r:c» → tipo. */
  validation: (r: number, c: number) => "list" | "checkbox" | null;
  filter: { rect: Rect; active: Set<number> } | null;
  dark: boolean;
  /** Arrastre del asa de relleno. */
  fillPreview: Rect | null;
  showGrid: boolean;
}

const PT = 4 / 3;
const measureCache = new Map<string, number>();
function measure(ctx: CanvasRenderingContext2D, font: string, text: string): number {
  const k = font + "\u0000" + text;
  let w = measureCache.get(k);
  if (w === undefined) {
    w = ctx.measureText(text).width;
    if (measureCache.size > 40000) measureCache.clear();
    measureCache.set(k, w);
  }
  return w;
}

export function fontOf(s: Style): string {
  const size = (s.fs ?? DEFAULT_FONT_SIZE) * PT;
  const fam = s.ff ?? DEFAULT_FONT;
  return `${s.i ? "italic " : ""}${s.b ? "bold " : ""}${size.toFixed(2)}px ${/\s/.test(fam) ? `"${fam}"` : fam}, Arial, sans-serif`;
}

function borderWidth(b: Border) {
  return b.s === "thick" ? 3 : b.s === "medium" ? 2 : 1;
}

function wrapLines(ctx: CanvasRenderingContext2D, font: string, text: string, width: number): string[] {
  const out: string[] = [];
  for (const para of text.split("\n")) {
    const words = para.split(/(\s+)/);
    let line = "";
    for (const w of words) {
      const test = line + w;
      if (line && measure(ctx, font, test.trimEnd()) > width) {
        out.push(line.trimEnd());
        line = w.trimStart();
        // Palabra más larga que la celda: cortar por caracteres.
        while (measure(ctx, font, line) > width && line.length > 1) {
          let i = line.length - 1;
          while (i > 1 && measure(ctx, font, line.slice(0, i)) > width) i--;
          out.push(line.slice(0, i));
          line = line.slice(i);
        }
      } else line = test;
    }
    out.push(line);
  }
  return out;
}

interface Pane {
  rows: [number, number];
  cols: [number, number];
  x: number;
  y: number;
  w: number;
  h: number;
}

export function renderGrid(ctx: CanvasRenderingContext2D, L: Layout, ex: RenderExtras) {
  const v = L.v;
  const { width, height } = L;
  const theme = ex.dark
    ? { bg: "#1e1f22", grid: "#3a3c40", head: "#2a2c30", headText: "#c4c7cc", headSel: "#36465f", headSelText: "#dbe7ff", text: "#e6e6e6", line: "#4a4d52", frozen: "#5f6368" }
    : { bg: "#ffffff", grid: "#e2e3e3", head: "#f8f9fa", headText: "#5f6368", headSel: "#d3e3fd", headSelText: "#0b57d0", text: "#1f1f1f", line: "#c4c7c5", frozen: "#bdc1c6" };
  ctx.fillStyle = theme.bg;
  ctx.fillRect(0, 0, width, height);

  const [vr0, vr1] = L.visibleRows();
  const [vc0, vc1] = L.visibleCols();
  const panes: Pane[] = [{ rows: [vr0, vr1], cols: [vc0, vc1], x: L.bodyX, y: L.bodyY, w: width - L.bodyX, h: height - L.bodyY }];
  if (L.fr > 0) panes.push({ rows: [0, L.fr - 1], cols: [vc0, vc1], x: L.bodyX, y: HEADER_H, w: width - L.bodyX, h: L.frozenH });
  if (L.fc > 0) panes.push({ rows: [vr0, vr1], cols: [0, L.fc - 1], x: L.headerW, y: L.bodyY, w: L.frozenW, h: height - L.bodyY });
  if (L.fr > 0 && L.fc > 0) panes.push({ rows: [0, L.fr - 1], cols: [0, L.fc - 1], x: L.headerW, y: HEADER_H, w: L.frozenW, h: L.frozenH });

  const merges = v.merged();
  const styleAt = (r: number, c: number): Style => {
    const s = v.style(r, c);
    const extra = ex.cond?.styleAt(r, c);
    return extra ? { ...s, ...extra } : s;
  };

  for (const p of panes) {
    if (p.w <= 0 || p.h <= 0) continue;
    ctx.save();
    ctx.beginPath();
    ctx.rect(p.x, p.y, p.w, p.h);
    ctx.clip();
    drawPane(ctx, L, p, ex, theme, merges, styleAt);
    drawOverlays(ctx, L, ex, p);
    ctx.restore();
  }

  drawHeaders(ctx, L, ex, theme, vr0, vr1, vc0, vc1);

  // Líneas de inmovilización.
  ctx.fillStyle = theme.frozen;
  if (L.fr > 0) ctx.fillRect(0, L.bodyY - 2, width, 3);
  if (L.fc > 0) ctx.fillRect(L.bodyX - 2, 0, 3, height);
}

type Theme = { bg: string; grid: string; head: string; headText: string; headSel: string; headSelText: string; text: string; line: string; frozen: string };

function drawPane(ctx: CanvasRenderingContext2D, L: Layout, p: Pane, ex: RenderExtras, theme: Theme, merges: Rect[], styleAt: (r: number, c: number) => Style) {
  const v = L.v;
  const [r0, r1] = p.rows;
  const [c0, c1] = p.cols;
  const paneMerges = merges.filter((m) => m.r2 >= r0 && m.r1 <= r1 && m.c2 >= c0 && m.c1 <= c1);
  const covered = (r: number, c: number) => {
    for (const m of paneMerges) if (r >= m.r1 && r <= m.r2 && c >= m.c1 && c <= m.c2) return m;
    return null;
  };

  // 1. Fondos.
  for (let r = r0; r <= r1; r++) {
    const h = v.rowHeight(r);
    if (!h) continue;
    const y = L.rowY(r);
    for (let c = c0; c <= c1; c++) {
      const w = v.colWidth(c);
      if (!w) continue;
      const s = styleAt(r, c);
      if (s.bg) {
        ctx.fillStyle = s.bg;
        ctx.fillRect(L.colX(c), y, w, h);
      }
    }
  }

  // 2. Cuadrícula.
  if (ex.showGrid) {
    ctx.strokeStyle = theme.grid;
    ctx.lineWidth = 1;
    ctx.beginPath();
    const yTop = L.rowY(r0);
    const yBot = L.rowY(r1) + v.rowHeight(r1);
    const xLeft = L.colX(c0);
    const xRight = L.colX(c1) + v.colWidth(c1);
    for (let c = c0; c <= c1; c++) {
      const w = v.colWidth(c);
      if (!w) continue;
      const x = Math.floor(L.colX(c) + w) + 0.5;
      ctx.moveTo(x, yTop);
      ctx.lineTo(x, yBot);
    }
    for (let r = r0; r <= r1; r++) {
      const h = v.rowHeight(r);
      if (!h) continue;
      const y = Math.floor(L.rowY(r) + h) + 0.5;
      ctx.moveTo(xLeft, y);
      ctx.lineTo(xRight, y);
    }
    ctx.stroke();
  }

  // Celdas combinadas: tapar las líneas interiores.
  for (const m of paneMerges) {
    const R = L.rangeRect(m);
    const s = styleAt(m.r1, m.c1);
    ctx.fillStyle = s.bg ?? theme.bg;
    ctx.fillRect(R.x, R.y, R.w - 1, R.h - 1);
  }

  // 3. Texto.
  const usedCols = v.usedBounds().cols;
  // Empezar unas columnas antes: su texto puede desbordar hacia la vista.
  const startC = c0 >= L.fc ? Math.max(L.fc, c0 - 12) : 0;
  for (let r = r0; r <= r1; r++) {
    const h = v.rowHeight(r);
    if (!h) continue;
    const y = L.rowY(r);
    for (let c = startC; c <= c1; c++) {
      if (c >= usedCols && !paneMerges.length) break;
      const w = v.colWidth(c);
      if (!w) continue;
      const m = covered(r, c);
      if (m && (m.r1 !== r || m.c1 !== c)) {
        // Celda tapada; si el ancla queda fuera del panel, se pinta desde aquí.
        if (!(r === Math.max(m.r1, r0) && c === Math.max(m.c1, startC) && (m.r1 < r0 || m.c1 < startC))) continue;
      }
      if (ex.editing && ex.editing.r === r && ex.editing.c === c) continue;
      const ar = m ? m.r1 : r;
      const ac = m ? m.c1 : c;
      const val = v.value(ar, ac);
      const vt = ex.validation(ar, ac);
      if (val === null && vt !== "checkbox") continue;
      const s = styleAt(ar, ac);
      const box = m ? L.rangeRect(m) : { x: L.colX(c), y, w, h };
      if (vt === "checkbox" && (typeof val === "boolean" || val === null)) {
        drawCheckbox(ctx, box, val === true, ex.dark);
        continue;
      }
      const d = v.display(ar, ac, s);
      let text = d.text;
      if (!text) continue;
      const font = fontOf(s);
      ctx.font = font;
      const isNum = typeof val === "number";
      const isErr = isError(val);
      const align = s.ha ?? (isNum ? "right" : typeof val === "boolean" || isErr ? "center" : "left");
      const pad = 3;
      const wrap = s.wrap === "wrap";
      const fs = (s.fs ?? DEFAULT_FONT_SIZE) * PT;
      let clipX = box.x;
      let clipW = box.w;
      const tw = measure(ctx, font, text);
      if (!wrap && !m && tw + pad * 2 > w) {
        if (isNum && s.nf !== undefined && !/@/.test(s.nf)) {
          text = "#".repeat(Math.max(1, Math.floor((w - pad * 2) / Math.max(4, measure(ctx, font, "#")))));
        } else if (s.wrap !== "clip" && !isNum) {
          // Desbordar sobre celdas vacías.
          const dir = align === "right" ? -1 : 1;
          let need = tw + pad * 2 - w;
          let cc = c + dir;
          let extra = 0;
          const limit = 40;
          while (need > 0 && cc >= 0 && cc < v.colCount && Math.abs(cc - c) < limit) {
            const vv = v.value(r, cc);
            if (vv !== null && vv !== "") break;
            if (covered(r, cc)) break;
            const cw = v.colWidth(cc);
            extra += cw;
            need -= cw;
            // Tapar la cuadrícula bajo el texto.
            const sx = L.colX(cc);
            const bg = styleAt(r, cc).bg ?? theme.bg;
            ctx.fillStyle = bg;
            ctx.fillRect(dir > 0 ? sx - 1 : sx, y, cw, h - 1);
            cc += dir;
          }
          if (dir > 0) clipW = w + extra;
          else {
            clipX = box.x - extra;
            clipW = w + extra;
          }
          if (align === "center") {
            clipX = box.x - extra;
            clipW = w + extra * 2;
          }
        }
      }
      ctx.save();
      ctx.beginPath();
      ctx.rect(clipX, box.y, clipW, box.h);
      ctx.clip();
      ctx.fillStyle = d.color ?? s.fc ?? (isErr ? "#d93025" : theme.text);
      ctx.textBaseline = "alphabetic";
      const lineH = fs * 1.25;
      const lines = wrap ? wrapLines(ctx, font, text, box.w - pad * 2) : text.includes("\n") ? text.split("\n") : [text];
      const blockH = lines.length * lineH;
      const va = s.va ?? "bottom";
      let ty = va === "top" ? box.y + fs + 3 : va === "middle" ? box.y + (box.h - blockH) / 2 + fs : box.y + box.h - blockH + fs - 2;
      if (!wrap && lines.length === 1) ty = va === "top" ? box.y + fs + 3 : va === "middle" ? box.y + box.h / 2 + fs * 0.36 : box.y + box.h - 5;
      for (const line of lines) {
        const lw = measure(ctx, font, line);
        let tx: number;
        if (align === "right") tx = box.x + box.w - pad - lw;
        else if (align === "center") tx = box.x + (box.w - lw) / 2;
        else tx = box.x + pad;
        if (vt === "list" && align !== "left") tx -= 14;
        ctx.fillText(line, tx, ty);
        if (s.u || s.st) {
          ctx.fillRect(tx, s.u ? ty + 2 : ty - fs * 0.32, lw, Math.max(1, fs / 14));
        }
        ty += lineH;
      }
      ctx.restore();
    }
  }

  // 4. Bordes.
  for (let r = r0; r <= r1; r++) {
    const h = v.rowHeight(r);
    if (!h) continue;
    for (let c = c0; c <= c1; c++) {
      const w = v.colWidth(c);
      if (!w) continue;
      const s = v.style(r, c);
      if (!s.bt && !s.bb && !s.bl && !s.br) continue;
      const x = L.colX(c);
      const y = L.rowY(r);
      const line = (b: Border, x1: number, y1: number, x2: number, y2: number) => {
        ctx.strokeStyle = b.c || "#000";
        const bw = borderWidth(b);
        ctx.lineWidth = bw;
        ctx.setLineDash(b.s === "dashed" ? [4, 3] : b.s === "dotted" ? [1, 2] : []);
        ctx.beginPath();
        const off = bw % 2 ? 0.5 : 0;
        if (b.s === "double") {
          ctx.lineWidth = 1;
          if (y1 === y2) {
            ctx.moveTo(x1, Math.floor(y1) - 1 + 0.5);
            ctx.lineTo(x2, Math.floor(y1) - 1 + 0.5);
            ctx.moveTo(x1, Math.floor(y1) + 1 + 0.5);
            ctx.lineTo(x2, Math.floor(y1) + 1 + 0.5);
          } else {
            ctx.moveTo(Math.floor(x1) - 1 + 0.5, y1);
            ctx.lineTo(Math.floor(x1) - 1 + 0.5, y2);
            ctx.moveTo(Math.floor(x1) + 1 + 0.5, y1);
            ctx.lineTo(Math.floor(x1) + 1 + 0.5, y2);
          }
        } else if (y1 === y2) {
          ctx.moveTo(x1, Math.floor(y1) + off);
          ctx.lineTo(x2, Math.floor(y1) + off);
        } else {
          ctx.moveTo(Math.floor(x1) + off, y1);
          ctx.lineTo(Math.floor(x1) + off, y2);
        }
        ctx.stroke();
        ctx.setLineDash([]);
      };
      if (s.bt) line(s.bt, x, y, x + w, y);
      if (s.bb) line(s.bb, x, y + h, x + w, y + h);
      if (s.bl) line(s.bl, x, y, x, y + h);
      if (s.br) line(s.br, x + w, y, x + w, y + h);
    }
  }

  // 5. Indicadores: desplegables, comentarios, filtros.
  for (let r = r0; r <= r1; r++) {
    const h = v.rowHeight(r);
    if (!h) continue;
    for (let c = c0; c <= c1; c++) {
      const w = v.colWidth(c);
      if (!w) continue;
      const x = L.colX(c);
      const y = L.rowY(r);
      if (ex.validation(r, c) === "list") {
        ctx.fillStyle = ex.dark ? "#9aa0a6" : "#5f6368";
        const cx = x + w - 9;
        const cy = y + h / 2;
        ctx.beginPath();
        ctx.moveTo(cx - 4, cy - 2);
        ctx.lineTo(cx + 4, cy - 2);
        ctx.lineTo(cx, cy + 3);
        ctx.closePath();
        ctx.fill();
      }
      if (ex.comments.size && ex.comments.has(`${r}:${c}`)) {
        ctx.fillStyle = "#f9ab00";
        ctx.beginPath();
        ctx.moveTo(x + w - 7, y + 1);
        ctx.lineTo(x + w - 1, y + 1);
        ctx.lineTo(x + w - 1, y + 7);
        ctx.closePath();
        ctx.fill();
      }
      if (ex.filter && r === ex.filter.rect.r1 && c >= ex.filter.rect.c1 && c <= ex.filter.rect.c2) {
        const on = ex.filter.active.has(c);
        const bx = x + w - 18;
        const by = y + (h - 14) / 2;
        ctx.fillStyle = on ? "#0b57d0" : ex.dark ? "#3a3c40" : "#ffffff";
        ctx.strokeStyle = on ? "#0b57d0" : "#9aa0a6";
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.roundRect(bx + 0.5, by + 0.5, 15, 14, 3);
        ctx.fill();
        ctx.stroke();
        ctx.fillStyle = on ? "#fff" : "#5f6368";
        ctx.beginPath();
        ctx.moveTo(bx + 4, by + 4);
        ctx.lineTo(bx + 12, by + 4);
        ctx.lineTo(bx + 9, by + 8);
        ctx.lineTo(bx + 9, by + 11);
        ctx.lineTo(bx + 7, by + 12);
        ctx.lineTo(bx + 7, by + 8);
        ctx.closePath();
        ctx.fill();
      }
    }
  }
}

function drawCheckbox(ctx: CanvasRenderingContext2D, box: { x: number; y: number; w: number; h: number }, on: boolean, dark: boolean) {
  const s = 13;
  const x = Math.round(box.x + (box.w - s) / 2) + 0.5;
  const y = Math.round(box.y + (box.h - s) / 2) + 0.5;
  ctx.lineWidth = 1.5;
  ctx.strokeStyle = on ? "#0b57d0" : dark ? "#9aa0a6" : "#5f6368";
  ctx.fillStyle = on ? "#0b57d0" : "transparent";
  ctx.beginPath();
  ctx.roundRect(x, y, s, s, 2);
  if (on) ctx.fill();
  ctx.stroke();
  if (on) {
    ctx.strokeStyle = "#fff";
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(x + 3, y + 7);
    ctx.lineTo(x + 5.5, y + 9.5);
    ctx.lineTo(x + 10, y + 4);
    ctx.stroke();
  }
}

function drawOverlays(ctx: CanvasRenderingContext2D, L: Layout, ex: RenderExtras, p: Pane) {
  const v = L.v;
  const visible = (rect: Rect) => rect.r2 >= p.rows[0] && rect.r1 <= p.rows[1] && rect.c2 >= p.cols[0] && rect.c1 <= p.cols[1];
  const clampRect = (rect: Rect): Rect => ({
    r1: Math.max(rect.r1, p.rows[0] - 1 < 0 ? 0 : rect.r1 < p.rows[0] ? p.rows[0] : rect.r1),
    r2: Math.min(rect.r2, p.rows[1] + 1, v.rowCount - 1),
    c1: Math.max(rect.c1, rect.c1 < p.cols[0] ? p.cols[0] : rect.c1),
    c2: Math.min(rect.c2, p.cols[1] + 1, v.colCount - 1),
  });
  // Rect visible del rango, pero sus bordes reales si caen en el panel.
  const screen = (rect: Rect) => {
    const c = clampRect(rect);
    const R = L.rangeRect(c);
    // Si el rango empieza antes del panel, alargar hacia fuera para no pintar ese borde.
    if (rect.r1 < c.r1) {
      R.y -= 4;
      R.h += 4;
    }
    if (rect.c1 < c.c1) {
      R.x -= 4;
      R.w += 4;
    }
    return R;
  };

  // Hallazgo de la búsqueda.
  if (ex.find && visible({ r1: ex.find.r, c1: ex.find.c, r2: ex.find.r, c2: ex.find.c })) {
    const R = L.cellRect(ex.find.r, ex.find.c);
    ctx.fillStyle = "rgba(251, 188, 4, 0.35)";
    ctx.fillRect(R.x, R.y, R.w, R.h);
  }

  // Referencias de la fórmula en edición.
  for (const ref of ex.refs) {
    if (!visible(ref.rect)) continue;
    const R = screen(ref.rect);
    ctx.fillStyle = ref.color + "22";
    ctx.fillRect(R.x, R.y, R.w, R.h);
    ctx.strokeStyle = ref.color;
    ctx.lineWidth = 2;
    ctx.setLineDash([]);
    ctx.strokeRect(R.x + 1, R.y + 1, R.w - 2, R.h - 2);
  }

  // Selecciones de otras personas.
  for (const peer of ex.peers) {
    if (!visible(peer.rect)) continue;
    const R = screen(peer.rect);
    ctx.fillStyle = peer.color + "18";
    ctx.fillRect(R.x, R.y, R.w, R.h);
    ctx.strokeStyle = peer.color;
    ctx.lineWidth = 2;
    const A = L.cellRect(peer.active.r, peer.active.c);
    ctx.strokeRect(A.x + 1, A.y + 1, A.w - 2, A.h - 2);
    ctx.font = "600 11px system-ui, sans-serif";
    const tw = ctx.measureText(peer.name).width;
    const lx = A.x + A.w - Math.min(tw + 8, A.w + 40);
    const ly = A.y - 14;
    ctx.fillStyle = peer.color;
    ctx.fillRect(Math.max(L.headerW, lx), Math.max(HEADER_H, ly), tw + 8, 14);
    ctx.fillStyle = "#fff";
    ctx.textBaseline = "middle";
    ctx.fillText(peer.name, Math.max(L.headerW, lx) + 4, Math.max(HEADER_H, ly) + 7.5);
    ctx.textBaseline = "alphabetic";
  }

  // Selección propia.
  const sel = ex.sel;
  if (sel) {
    const accent = "#0b57d0";
    for (let i = 0; i < sel.ranges.length; i++) {
      const rect = sel.ranges[i];
      if (!visible(rect)) continue;
      const R = screen(rect);
      const single = rect.r1 === rect.r2 && rect.c1 === rect.c2;
      const m = v.mergeAt(rect.r1, rect.c1);
      const isMergeOnly = m && m.r1 === rect.r1 && m.c1 === rect.c1 && m.r2 === rect.r2 && m.c2 === rect.c2;
      if (!single && !isMergeOnly) {
        ctx.fillStyle = "rgba(11, 87, 208, 0.12)";
        ctx.fillRect(R.x, R.y, R.w, R.h);
      }
      if (i === sel.ranges.length - 1) {
        ctx.strokeStyle = accent;
        ctx.lineWidth = 1;
        ctx.strokeRect(R.x + 0.5, R.y + 0.5, R.w - 1, R.h - 1);
      }
    }
    // Celda activa.
    const am = v.mergeAt(sel.active.r, sel.active.c);
    const arect = am ?? { r1: sel.active.r, c1: sel.active.c, r2: sel.active.r, c2: sel.active.c };
    if (visible(arect)) {
      const A = L.rangeRect(arect);
      ctx.fillStyle = "transparent";
      ctx.strokeStyle = accent;
      ctx.lineWidth = 2;
      ctx.strokeRect(A.x + 1, A.y + 1, A.w - 2, A.h - 2);
    }
    // Asa de relleno.
    const last = sel.ranges[sel.ranges.length - 1];
    if (!ex.editing && last && last.r2 >= p.rows[0] && last.r2 <= p.rows[1] && last.c2 >= p.cols[0] && last.c2 <= p.cols[1]) {
      const R = L.rangeRect(last);
      ctx.fillStyle = accent;
      ctx.strokeStyle = "#fff";
      ctx.lineWidth = 1;
      ctx.fillRect(R.x + R.w - 4, R.y + R.h - 4, 7, 7);
      ctx.strokeRect(R.x + R.w - 4.5, R.y + R.h - 4.5, 8, 8);
    }
  }

  if (ex.fillPreview && visible(ex.fillPreview)) {
    const R = screen(ex.fillPreview);
    ctx.strokeStyle = "#5f6368";
    ctx.setLineDash([3, 3]);
    ctx.lineWidth = 1;
    ctx.strokeRect(R.x + 0.5, R.y + 0.5, R.w - 1, R.h - 1);
    ctx.setLineDash([]);
  }

  if (ex.clip && visible(ex.clip.rect)) {
    const R = screen(ex.clip.rect);
    ctx.strokeStyle = "#0b57d0";
    ctx.lineWidth = 2;
    ctx.setLineDash([5, 4]);
    ctx.lineDashOffset = -ex.dashOffset;
    ctx.strokeRect(R.x + 1, R.y + 1, R.w - 2, R.h - 2);
    ctx.setLineDash([]);
    ctx.lineDashOffset = 0;
  }
}

function drawHeaders(ctx: CanvasRenderingContext2D, L: Layout, ex: RenderExtras, theme: Theme, vr0: number, vr1: number, vc0: number, vc1: number) {
  const v = L.v;
  const { width, height } = L;
  const selCols = new Set<number>();
  const selRows = new Set<number>();
  const fullCols = new Set<number>();
  const fullRows = new Set<number>();
  if (ex.sel) {
    for (const r of ex.sel.ranges) {
      const wholeCol = r.r1 === 0 && r.r2 >= v.rowCount - 1;
      const wholeRow = r.c1 === 0 && r.c2 >= v.colCount - 1;
      for (let c = Math.max(r.c1, 0); c <= Math.min(r.c2, vc1); c++) {
        if (c < vc0 && c >= L.fc) continue;
        selCols.add(c);
        if (wholeCol) fullCols.add(c);
      }
      for (let i = Math.max(r.r1, 0); i <= Math.min(r.r2, vr1); i++) {
        if (i < vr0 && i >= L.fr) continue;
        selRows.add(i);
        if (wholeRow) fullRows.add(i);
      }
    }
  }
  // Encabezado de columnas.
  ctx.fillStyle = theme.head;
  ctx.fillRect(0, 0, width, HEADER_H);
  ctx.fillRect(0, 0, L.headerW, height);
  ctx.font = "12px system-ui, -apple-system, Segoe UI, Roboto, sans-serif";
  ctx.textBaseline = "middle";
  ctx.textAlign = "center";
  const drawCol = (c: number) => {
    const w = v.colWidth(c);
    if (!w) return;
    const x = L.colX(c);
    if (selCols.has(c)) {
      ctx.fillStyle = fullCols.has(c) ? "#0b57d0" : theme.headSel;
      ctx.fillRect(x, 0, w, HEADER_H);
    }
    ctx.fillStyle = fullCols.has(c) ? "#fff" : selCols.has(c) ? theme.headSelText : theme.headText;
    ctx.fillText(colName(c), x + w / 2, HEADER_H / 2 + 1);
    ctx.fillStyle = theme.line;
    ctx.fillRect(Math.floor(x + w), 0, 1, HEADER_H);
  };
  ctx.save();
  ctx.beginPath();
  ctx.rect(L.bodyX, 0, width - L.bodyX, HEADER_H);
  ctx.clip();
  for (let c = vc0; c <= vc1; c++) drawCol(c);
  ctx.restore();
  for (let c = 0; c < L.fc; c++) drawCol(c);

  const drawRow = (r: number) => {
    const h = v.rowHeight(r);
    if (!h) return;
    const y = L.rowY(r);
    if (selRows.has(r)) {
      ctx.fillStyle = fullRows.has(r) ? "#0b57d0" : theme.headSel;
      ctx.fillRect(0, y, L.headerW, h);
    }
    ctx.fillStyle = fullRows.has(r) ? "#fff" : selRows.has(r) ? theme.headSelText : theme.headText;
    ctx.fillText(String(r + 1), L.headerW / 2, y + h / 2 + 1);
    ctx.fillStyle = theme.line;
    ctx.fillRect(0, Math.floor(y + h), L.headerW, 1);
  };
  ctx.save();
  ctx.beginPath();
  ctx.rect(0, L.bodyY, L.headerW, height - L.bodyY);
  ctx.clip();
  for (let r = vr0; r <= vr1; r++) drawRow(r);
  ctx.restore();
  for (let r = 0; r < L.fr; r++) drawRow(r);

  // Marcas de filas/columnas ocultas.
  ctx.fillStyle = "#9aa0a6";
  for (let c = Math.max(1, vc0); c <= vc1; c++)
    if (v.isColHidden(c - 1) && !v.isColHidden(c)) {
      const x = L.colX(c);
      ctx.fillRect(x - 2, 4, 3, HEADER_H - 8);
    }
  for (let r = Math.max(1, vr0); r <= vr1; r++)
    if (v.isRowHidden(r - 1) && !v.isRowHidden(r)) {
      const y = L.rowY(r);
      ctx.fillRect(4, y - 2, L.headerW - 8, 3);
    }

  ctx.fillStyle = theme.line;
  ctx.fillRect(0, HEADER_H - 1, width, 1);
  ctx.fillRect(L.headerW - 1, 0, 1, height);
  // Esquina.
  ctx.fillStyle = theme.head;
  ctx.fillRect(0, 0, L.headerW - 1, HEADER_H - 1);
  ctx.fillStyle = theme.line;
  ctx.beginPath();
  ctx.moveTo(L.headerW - 4, HEADER_H - 12);
  ctx.lineTo(L.headerW - 4, HEADER_H - 4);
  ctx.lineTo(L.headerW - 12, HEADER_H - 4);
  ctx.closePath();
  ctx.fill();
  ctx.textAlign = "start";
  ctx.textBaseline = "alphabetic";
}

/** Ancho que necesita el contenido de una columna (doble clic en el borde del encabezado). */
export function autoFitWidth(ctx: CanvasRenderingContext2D, v: SheetView, c: number): number {
  const used = v.usedBounds();
  let max = 0;
  const lim = Math.min(used.rows, 5000);
  for (let r = 0; r < lim; r++) {
    const val = v.value(r, c);
    if (val === null) continue;
    const s = v.style(r, c);
    const t = v.display(r, c, s).text;
    const font = fontOf(s);
    ctx.font = font;
    const w = Math.max(...t.split("\n").map((x) => measure(ctx, font, x)));
    if (w > max) max = w;
  }
  return Math.max(30, Math.min(800, Math.ceil(max + 10)));
}

export function autoFitHeight(ctx: CanvasRenderingContext2D, v: SheetView, r: number): number {
  let max = 0;
  const used = v.usedBounds();
  for (let c = 0; c < Math.min(used.cols, 500); c++) {
    const val = v.value(r, c);
    if (val === null) continue;
    const s = v.style(r, c);
    const fs = (s.fs ?? DEFAULT_FONT_SIZE) * PT;
    const font = fontOf(s);
    ctx.font = font;
    const t = v.display(r, c, s).text;
    const lines = s.wrap === "wrap" ? wrapLines(ctx, font, t, v.colWidth(c) - 6).length : t.split("\n").length;
    max = Math.max(max, lines * fs * 1.25 + 8);
  }
  return Math.max(21, Math.ceil(max));
}
