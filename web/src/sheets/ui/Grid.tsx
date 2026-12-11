// Rejilla: lienzo virtualizado, desplazamiento nativo, selección con ratón y teclado, edición en la celda,
// asa de relleno, cambio de tamaño de filas/columnas y señalado de referencias en fórmulas.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { CondEvaluator } from "../model/condfmt";
import type { Rect } from "../model/types";
import { DEFAULT_FONT_SIZE } from "../model/types";
import { type SheetController, norm } from "./controller";
import { FormulaAssist, type AssistHandle } from "./FormulaAssist";
import { HEADER_H, Layout } from "./layout";
import { canPointAt, highlightRefs, refText, type PointState } from "./pointing";
import { autoFitHeight, autoFitWidth, fontOf, renderGrid, type PeerMark } from "./render";

/** Alto máximo del espaciador (los navegadores no admiten elementos de decenas de millones de px). */
const MAX_SCROLL = 8_000_000;

export interface GridMenuEvent {
  x: number;
  y: number;
  area: "cell" | "row" | "col";
}

export interface GridProps {
  ctl: SheetController;
  peers: PeerMark[];
  comments: Set<string>;
  dark: boolean;
  showGrid: boolean;
  touch: boolean;
  onContextMenu: (e: GridMenuEvent) => void;
  onOpenList: (r: number, c: number, at: { x: number; y: number; w: number }) => void;
  onOpenFilter: (c: number, at: { x: number; y: number }) => void;
  onKeyCommand: (e: KeyboardEvent | React.KeyboardEvent) => boolean;
  /** Capa sobre la rejilla (gráficos) con la geometría actual. */
  overlay?: (L: Layout) => ReactNode;
  /** Celda sobre la que está el ratón (para mostrar comentarios). */
  onHoverCell?: (cell: { r: number; c: number; x: number; y: number } | null) => void;
  /** Recibe la función para enfocar la rejilla. */
  focusRef?: React.MutableRefObject<(() => void) | null>;
}

type Drag =
  | { kind: "select"; add: boolean }
  | { kind: "rows"; from: number }
  | { kind: "cols"; from: number }
  | { kind: "fill"; src: Rect; target: Rect | null }
  | { kind: "resizeCol"; c: number; startX: number; startW: number }
  | { kind: "resizeRow"; r: number; startY: number; startH: number }
  | { kind: "point"; anchor: { r: number; c: number } };

export function Grid(props: GridProps) {
  const { ctl } = props;
  const model = ctl.model;
  const boxRef = useRef<HTMLDivElement>(null);
  const pasteValuesRef = useRef(false);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const assistRef = useRef<AssistHandle>(null);
  const [size, setSize] = useState({ w: 800, h: 600 });
  const [scroll, setScroll] = useState({ x: 0, y: 0 });
  const [, setTick] = useState(0);
  const dragRef = useRef<Drag | null>(null);
  const pointRef = useRef<PointState | null>(null);
  const lastPointer = useRef<{ x: number; y: number } | null>(null);
  const [guide, setGuide] = useState<{ x?: number; y?: number } | null>(null);
  const [fillPreview, setFillPreview] = useState<Rect | null>(null);
  const [dash, setDash] = useState(0);
  const frame = useRef(0);

  // Re-pintar con cada cambio del libro o del controlador.
  useEffect(() => {
    const bump = () => setTick((n) => (n + 1) % 1e9);
    const a = ctl.subscribe(bump);
    const b = model.subscribe(bump);
    return () => {
      a();
      b();
    };
  }, [ctl, model]);

  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    setSize({ w: el.clientWidth, h: el.clientHeight });
    return () => ro.disconnect();
  }, []);

  const v = ctl.view;
  const totalW = v.totalWidth();
  const totalH = v.totalHeight();
  const tmpL = new Layout(v, size.w, size.h, 0, 0);
  const contentW = tmpL.headerW + totalW + 60;
  const contentH = HEADER_H + totalH + 60;
  const spacerH = Math.min(contentH, MAX_SCROLL);
  const yScale = contentH > MAX_SCROLL ? (contentH - size.h) / Math.max(1, MAX_SCROLL - size.h) : 1;
  const maxSX = Math.max(0, totalW - (size.w - tmpL.bodyX) + 60);
  const maxSY = Math.max(0, totalH - tmpL.frozenH - (size.h - tmpL.bodyY) + 60);
  const sx = Math.min(scroll.x, maxSX);
  const sy = Math.min(scroll.y, maxSY);
  const L = new Layout(v, size.w, size.h, sx, sy);
  const Lref = useRef(L);
  Lref.current = L;

  const cond = useMemo(() => {
    const ev = new CondEvaluator(v);
    return ev.empty ? null : ev;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [v, model.version, model.engine.version]);

  const validationAt = useMemo(() => {
    const list: { rect: Rect; type: "list" | "checkbox" }[] = [];
    for (const val of v.validations.values()) {
      if (val.rule.type !== "list" && val.rule.type !== "checkbox") continue;
      const rect = v.rectOf(val.range);
      if (rect) list.push({ rect, type: val.rule.type });
    }
    return (r: number, c: number) => {
      for (const x of list) if (r >= x.rect.r1 && r <= x.rect.r2 && c >= x.rect.c1 && c <= x.rect.c2) return x.type;
      return null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [v, model.version]);

  const filterInfo = useMemo(() => {
    const f = v.filter;
    if (!f) return null;
    const rect = v.rectOf(f.range);
    if (!rect) return null;
    const active = new Set<number>();
    for (const cid of Object.keys(f.crit)) {
      const c = v.colIdx.get(cid);
      if (c !== undefined) active.add(c);
    }
    return { rect, active };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [v, model.version]);

  const editing = ctl.editing && ctl.editing.sheet === ctl.sheetId ? ctl.editing : null;
  const refs = useMemo(() => {
    const e = ctl.editing;
    if (!e || !e.text.startsWith("=")) return [];
    return highlightRefs(model, e.text, e.sheet, ctl.sheetId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ctl.editing?.text, ctl.sheetId, model.version]);

  // Hormigas del portapapeles.
  useEffect(() => {
    if (!ctl.clipMark) return;
    const t = window.setInterval(() => setDash((d) => (d + 1) % 9), 90);
    return () => window.clearInterval(t);
  }, [ctl.clipMark]);

  // Pintado.
  useEffect(() => {
    cancelAnimationFrame(frame.current);
    frame.current = requestAnimationFrame(() => {
      const cv = canvasRef.current;
      if (!cv) return;
      const dpr = window.devicePixelRatio || 1;
      const W = Math.round(size.w * dpr);
      const H = Math.round(size.h * dpr);
      if (cv.width !== W || cv.height !== H) {
        cv.width = W;
        cv.height = H;
      }
      const ctx = cv.getContext("2d");
      if (!ctx) return;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      renderGrid(ctx, Lref.current, {
        sel: ctl.sel,
        editing: editing ? { r: editing.r, c: editing.c } : null,
        cond,
        peers: props.peers,
        refs,
        clip: ctl.clipMark && ctl.clipMark.sheet === ctl.sheetId ? ctl.clipMark : null,
        dashOffset: dash,
        comments: props.comments,
        find: ctl.findHit && ctl.findHit.sheet === ctl.sheetId ? ctl.findHit : null,
        validation: validationAt,
        filter: filterInfo,
        dark: props.dark,
        fillPreview,
        showGrid: props.showGrid,
      });
    });
  });

  // Desplazamiento.
  const onScroll = () => {
    const el = scrollRef.current;
    if (!el) return;
    setScroll({ x: el.scrollLeft, y: Math.round(el.scrollTop * yScale) });
  };

  const scrollToCell = useCallback(
    (p: { r: number; c: number }) => {
      const el = scrollRef.current;
      if (!el) return;
      const target = Lref.current.scrollFor(p.r, p.c);
      if (target.x !== Lref.current.scrollX) el.scrollLeft = target.x;
      if (target.y !== Lref.current.scrollY) el.scrollTop = target.y / yScale;
      setScroll({ x: target.x, y: target.y });
    },
    [yScale],
  );
  useEffect(() => {
    ctl.scrollTo = scrollToCell;
  }, [ctl, scrollToCell]);

  const focus = useCallback(() => {
    if (props.touch && !ctl.editing) return;
    inputRef.current?.focus({ preventScroll: true });
  }, [ctl, props.touch]);
  useEffect(() => {
    if (props.focusRef) props.focusRef.current = focus;
  }, [focus, props.focusRef]);

  // El área de texto oculta: con un carácter seleccionado para que copiar/cortar funcionen siempre.
  useLayoutEffect(() => {
    const ta = inputRef.current;
    if (!ta) return;
    if (!ctl.editing) {
      if (ta.value !== " ") ta.value = " ";
      if (document.activeElement === ta) ta.select();
    } else if (ta.value !== ctl.editing.text) {
      ta.value = ctl.editing.text;
      const c = Math.min(ctl.editing.caret, ctl.editing.text.length);
      ta.setSelectionRange(c, c);
    }
  });

  useEffect(() => {
    if (ctl.editing && ctl.editing.sheet === ctl.sheetId && !ctl.editing.inBar) inputRef.current?.focus({ preventScroll: true });
  }, [ctl.editing, ctl.sheetId]);

  // ---------- Referencias señaladas ----------

  const insertPointRef = (rect: Rect, anchor: { r: number; c: number }) => {
    const e = ctl.editing;
    if (!e) return;
    const ref = refText(model, rect, ctl.sheetId, e.sheet);
    const p = pointRef.current;
    let text: string;
    let start: number;
    if (p && p.end <= e.text.length) {
      text = e.text.slice(0, p.start) + ref + e.text.slice(p.end);
      start = p.start;
    } else {
      const caret = Math.min(e.caret, e.text.length);
      text = e.text.slice(0, caret) + ref + e.text.slice(caret);
      start = caret;
    }
    pointRef.current = { start, end: start + ref.length, anchor, cur: { r: rect.r2 === anchor.r ? rect.r1 : rect.r2, c: rect.c2 === anchor.c ? rect.c1 : rect.c2 } };
    ctl.setEditText(text, start + ref.length);
  };

  const canPoint = () => {
    const e = ctl.editing;
    if (!e || !e.text.startsWith("=")) return false;
    const p = pointRef.current;
    if (p && e.caret === p.end) return true;
    pointRef.current = null;
    return canPointAt(e.text, e.caret, model.formulaLocale);
  };

  // ---------- Ratón ----------

  const local = (e: { clientX: number; clientY: number }) => {
    const r = boxRef.current!.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };

  const onMouseDown = (e: React.MouseEvent) => {
    if (e.button !== 0 && e.button !== 2) return;
    const { x, y } = local(e);
    if (x > size.w || y > size.h) return; // barras de desplazamiento
    const L = Lref.current;
    const hit = L.hit(x, y);
    if (e.button === 2) {
      // Botón derecho: conservar la selección si el clic cae dentro.
      if (hit.area === "cell" && !ctl.sel.ranges.some((r) => hit.r >= r.r1 && hit.r <= r.r2 && hit.c >= r.c1 && hit.c <= r.c2)) ctl.select({ r: hit.r, c: hit.c });
      if (hit.area === "row" && !ctl.selectedRows().includes(hit.r)) ctl.selectRows(hit.r, hit.r);
      if (hit.area === "col" && !ctl.selectedCols().includes(hit.c)) ctl.selectCols(hit.c, hit.c);
      return;
    }
    e.preventDefault();
    lastPointer.current = { x, y };
    if (hit.area === "corner") {
      ctl.selectAll();
      focus();
      return;
    }
    if (hit.area === "col") {
      if (hit.resize !== undefined && !ctl.readOnly) {
        dragRef.current = { kind: "resizeCol", c: hit.resize, startX: x, startW: v.colWidth(hit.resize) };
        setGuide({ x });
      } else {
        ctl.commitEdit();
        if (e.shiftKey) ctl.selectCols(ctl.sel.anchor.c, hit.c);
        else {
          ctl.selectCols(hit.c, hit.c, { add: e.ctrlKey || e.metaKey });
          ctl.sel.anchor = { r: 0, c: hit.c };
        }
        dragRef.current = { kind: "cols", from: e.shiftKey ? ctl.sel.anchor.c : hit.c };
      }
      focus();
      return;
    }
    if (hit.area === "row") {
      if (hit.resize !== undefined && !ctl.readOnly) {
        dragRef.current = { kind: "resizeRow", r: hit.resize, startY: y, startH: v.rowHeight(hit.resize) };
        setGuide({ y });
      } else {
        ctl.commitEdit();
        if (e.shiftKey) ctl.selectRows(ctl.sel.anchor.r, hit.r);
        else {
          ctl.selectRows(hit.r, hit.r, { add: e.ctrlKey || e.metaKey });
          ctl.sel.anchor = { r: hit.r, c: 0 };
        }
        dragRef.current = { kind: "rows", from: e.shiftKey ? ctl.sel.anchor.r : hit.r };
      }
      focus();
      return;
    }
    if (hit.area !== "cell") return;
    // Señalar una referencia mientras se escribe una fórmula.
    if (ctl.editing && canPoint()) {
      const anchor = e.shiftKey && pointRef.current ? pointRef.current.anchor : { r: hit.r, c: hit.c };
      insertPointRef(norm(anchor, { r: hit.r, c: hit.c }), anchor);
      dragRef.current = { kind: "point", anchor };
      return;
    }
    // Asa de relleno.
    const last = ctl.range;
    const R = L.rangeRect(last);
    if (!ctl.readOnly && !ctl.editing && Math.abs(x - (R.x + R.w)) <= 6 && Math.abs(y - (R.y + R.h)) <= 6) {
      dragRef.current = { kind: "fill", src: { ...last }, target: null };
      return;
    }
    // Casillas, desplegables y botones de filtro.
    const cellR = L.cellRect(hit.r, hit.c);
    const vt = validationAt(hit.r, hit.c);
    if (vt === "checkbox" && !ctl.readOnly && Math.abs(x - (cellR.x + cellR.w / 2)) <= 10 && Math.abs(y - (cellR.y + cellR.h / 2)) <= 10) {
      ctl.select({ r: hit.r, c: hit.c });
      ctl.toggleCheckbox(hit.r, hit.c);
      focus();
      return;
    }
    if (vt === "list" && !ctl.readOnly && x >= cellR.x + cellR.w - 18) {
      ctl.select({ r: hit.r, c: hit.c });
      props.onOpenList(hit.r, hit.c, { x: cellR.x, y: cellR.y + cellR.h, w: cellR.w });
      return;
    }
    if (filterInfo && hit.r === filterInfo.rect.r1 && hit.c >= filterInfo.rect.c1 && hit.c <= filterInfo.rect.c2 && x >= cellR.x + cellR.w - 20) {
      props.onOpenFilter(hit.c, { x: cellR.x + cellR.w - 20, y: cellR.y + cellR.h });
      return;
    }
    if (ctl.editing && !ctl.commitEdit()) return;
    ctl.select({ r: hit.r, c: hit.c }, { extend: e.shiftKey, add: e.ctrlKey || e.metaKey });
    dragRef.current = { kind: "select", add: e.ctrlKey || e.metaKey };
    focus();
  };

  const dragTo = (x: number, y: number) => {
    const d = dragRef.current;
    if (!d) return;
    const L = Lref.current;
    const cell = L.cellAt(x, y);
    switch (d.kind) {
      case "select":
        if (cell.r !== ctl.sel.active.r || cell.c !== ctl.sel.active.c || ctl.range.r2 !== cell.r || ctl.range.c2 !== cell.c) {
          const rect = ctl.expandMerges(norm(ctl.sel.anchor, cell));
          ctl.sel.ranges[ctl.sel.ranges.length - 1] = rect;
          ctl.changed();
        }
        break;
      case "rows":
        ctl.selectRows(d.from, cell.r);
        ctl.sel.anchor = { r: d.from, c: 0 };
        break;
      case "cols":
        ctl.selectCols(d.from, cell.c);
        ctl.sel.anchor = { r: 0, c: d.from };
        break;
      case "point":
        insertPointRef(norm(d.anchor, cell), d.anchor);
        break;
      case "fill": {
        const s = d.src;
        const dr = cell.r > s.r2 ? cell.r - s.r2 : cell.r < s.r1 ? cell.r - s.r1 : 0;
        const dc = cell.c > s.c2 ? cell.c - s.c2 : cell.c < s.c1 ? cell.c - s.c1 : 0;
        let target: Rect | null = null;
        if (Math.abs(dr) >= Math.abs(dc) && dr) target = dr > 0 ? { ...s, r2: cell.r } : { ...s, r1: cell.r };
        else if (dc) target = dc > 0 ? { ...s, c2: cell.c } : { ...s, c1: cell.c };
        d.target = target;
        setFillPreview(target);
        break;
      }
      case "resizeCol":
        setGuide({ x: Math.max(L.colX(d.c) + 8, x) });
        break;
      case "resizeRow":
        setGuide({ y: Math.max(L.rowY(d.r) + 6, y) });
        break;
    }
  };

  useEffect(() => {
    const move = (e: MouseEvent) => {
      if (!dragRef.current) {
        return;
      }
      const p = local(e);
      lastPointer.current = p;
      dragTo(p.x, p.y);
    };
    const up = (e: MouseEvent) => {
      const d = dragRef.current;
      if (!d) return;
      dragRef.current = null;
      const p = local(e);
      if (d.kind === "fill") {
        setFillPreview(null);
        if (d.target) ctl.fill(d.src, d.target);
      } else if (d.kind === "resizeCol") {
        setGuide(null);
        const w = Math.max(8, d.startW + (p.x - d.startX));
        const cols = ctl.isWholeCols() && ctl.selectedCols().includes(d.c) ? ctl.selectedCols() : [d.c];
        model.setColWidths(ctl.sheetId, cols, w);
      } else if (d.kind === "resizeRow") {
        setGuide(null);
        const h = Math.max(6, d.startH + (p.y - d.startY));
        const rows = ctl.isWholeRows() && ctl.selectedRows().includes(d.r) ? ctl.selectedRows() : [d.r];
        model.setRowHeights(ctl.sheetId, rows, h);
      }
      if (d.kind === "point" && !ctl.editing?.inBar) inputRef.current?.focus({ preventScroll: true });
    };
    // Desplazamiento automático al arrastrar fuera de la vista.
    const timer = window.setInterval(() => {
      const d = dragRef.current;
      const p = lastPointer.current;
      const el = scrollRef.current;
      if (!d || !p || !el || d.kind === "resizeCol" || d.kind === "resizeRow") return;
      const L = Lref.current;
      let dx = 0;
      let dy = 0;
      if (p.x > L.width - 4) dx = 30;
      else if (p.x < L.bodyX && d.kind !== "rows") dx = -30;
      if (p.y > L.height - 4) dy = 30;
      else if (p.y < L.bodyY && d.kind !== "cols") dy = -30;
      if (dx || dy) {
        el.scrollLeft += dx;
        el.scrollTop += dy / yScale;
        dragTo(Math.min(Math.max(p.x, L.bodyX + 1), L.width - 1), Math.min(Math.max(p.y, L.bodyY + 1), L.height - 1));
      }
    }, 50);
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
    return () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
      window.clearInterval(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ctl, model, yScale]);

  const onHover = (e: React.MouseEvent) => {
    const el = scrollRef.current;
    if (!el || dragRef.current) return;
    const { x, y } = local(e);
    const hit = Lref.current.hit(x, y);
    let cursor = "cell";
    if (hit.area === "col") cursor = hit.resize !== undefined ? "col-resize" : "s-resize";
    else if (hit.area === "row") cursor = hit.resize !== undefined ? "row-resize" : "e-resize";
    else if (hit.area === "corner") cursor = "default";
    else if (hit.area === "cell") {
      const R = Lref.current.rangeRect(ctl.range);
      if (!ctl.readOnly && Math.abs(x - (R.x + R.w)) <= 6 && Math.abs(y - (R.y + R.h)) <= 6) cursor = "crosshair";
      else if (validationAt(hit.r, hit.c) || (filterInfo && hit.r === filterInfo.rect.r1)) cursor = "pointer";
      props.onHoverCell?.({ r: hit.r, c: hit.c, x, y });
    }
    if (hit.area !== "cell") props.onHoverCell?.(null);
    if (el.style.cursor !== cursor) el.style.cursor = cursor;
  };

  const onDoubleClick = (e: React.MouseEvent) => {
    const { x, y } = local(e);
    const L = Lref.current;
    const hit = L.hit(x, y);
    const ctx = canvasRef.current?.getContext("2d");
    if (hit.area === "col" && hit.resize !== undefined && ctx && !ctl.readOnly) {
      const cols = ctl.isWholeCols() && ctl.selectedCols().includes(hit.resize) ? ctl.selectedCols() : [hit.resize];
      model.tx(() => {
        for (const c of cols) model.setColWidths(ctl.sheetId, [c], autoFitWidth(ctx, v, c));
      });
      return;
    }
    if (hit.area === "row" && hit.resize !== undefined && ctx && !ctl.readOnly) {
      const rows = ctl.isWholeRows() && ctl.selectedRows().includes(hit.resize) ? ctl.selectedRows() : [hit.resize];
      model.tx(() => {
        for (const r of rows) model.setRowHeights(ctl.sheetId, [r], autoFitHeight(ctx, v, r));
      });
      return;
    }
    if (hit.area !== "cell" || ctl.readOnly) return;
    // Doble clic en el asa: rellenar hacia abajo hasta donde llegan los datos de al lado.
    const R = L.rangeRect(ctl.range);
    if (Math.abs(x - (R.x + R.w)) <= 6 && Math.abs(y - (R.y + R.h)) <= 6) {
      const src = ctl.range;
      const side = src.c1 > 0 ? src.c1 - 1 : src.c2 + 1;
      let end = src.r2;
      while (end + 1 < v.rowCount && v.value(end + 1, side) !== null) end++;
      if (end > src.r2) ctl.fill(src, { ...src, r2: end });
      return;
    }
    if (validationAt(hit.r, hit.c) === "checkbox") return;
    ctl.startEdit({ mode: "edit" });
    inputRef.current?.focus({ preventScroll: true });
  };

  // ---------- Teclado ----------

  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.nativeEvent.isComposing) return;
    const mod = e.ctrlKey || e.metaKey;
    // Ctrl+Mayús+V: el evento «paste» que sigue pega solo valores.
    pasteValuesRef.current = mod && e.shiftKey && e.key.toLowerCase() === "v";
    const ed = ctl.editing;
    if (ed) {
      if (assistRef.current?.key(e)) return;
      if (e.key === "Escape") {
        e.preventDefault();
        pointRef.current = null;
        ctl.cancelEdit();
        return;
      }
      if (e.key === "Enter" && e.altKey) {
        e.preventDefault();
        const ta = e.currentTarget;
        const s = ta.selectionStart;
        const text = ta.value.slice(0, s) + "\n" + ta.value.slice(ta.selectionEnd);
        ctl.setEditText(text, s + 1);
        ctl.editing!.mode = "edit";
        return;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        e.preventDefault();
        pointRef.current = null;
        if (!ctl.commitEdit(e.key === "Enter" && mod)) return;
        if (e.key === "Enter") {
          if (!mod) ctl.advance(e.shiftKey ? -1 : 1, 0);
        } else ctl.advance(0, e.shiftKey ? -1 : 1);
        return;
      }
      if (e.key.startsWith("Arrow") && ed.mode === "enter") {
        const dr = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
        const dc = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
        if (canPoint()) {
          e.preventDefault();
          const p = pointRef.current;
          const base = p ? p.cur : { r: ed.r, c: ed.c };
          const next = { r: Math.max(0, Math.min(v.rowCount - 1, base.r + dr)), c: Math.max(0, Math.min(v.colCount - 1, base.c + dc)) };
          const anchor = e.shiftKey && p ? p.anchor : next;
          insertPointRef(norm(anchor, next), anchor);
          if (pointRef.current) pointRef.current.cur = next;
          scrollToCell(next);
          return;
        }
        if (ed.text.startsWith("=") && ed.text.length > 1) {
          // Fórmula a medias: las flechas mueven el cursor.
          ctl.editing!.mode = "edit";
          return;
        }
        e.preventDefault();
        if (!ctl.commitEdit()) return;
        ctl.move(dr, dc);
        return;
      }
      if (e.key === "F2") {
        e.preventDefault();
        ctl.editing!.mode = ed.mode === "edit" ? "enter" : "edit";
        ctl.changed();
        return;
      }
      if (mod && (e.key === "z" || e.key === "y")) return; // deshacer del área de texto
      return;
    }
    if (props.onKeyCommand(e)) {
      e.preventDefault();
      return;
    }
    const shift = e.shiftKey;
    const moves: Record<string, [number, number]> = { ArrowDown: [1, 0], ArrowUp: [-1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1] };
    if (moves[e.key]) {
      e.preventDefault();
      const [dr, dc] = moves[e.key];
      ctl.move(dr, dc, { extend: shift, jump: mod });
      return;
    }
    const L = Lref.current;
    const pageRows = Math.max(1, Math.floor((L.height - L.bodyY) / 21) - 1);
    switch (e.key) {
      case "Enter":
        e.preventDefault();
        if (shift) ctl.advance(-1, 0);
        else if (ctl.range.r1 !== ctl.range.r2 || ctl.range.c1 !== ctl.range.c2) ctl.advance(1, 0);
        else if (validationAt(ctl.sel.active.r, ctl.sel.active.c) === "checkbox") ctl.toggleCheckbox(ctl.sel.active.r, ctl.sel.active.c);
        else ctl.startEdit({ mode: "edit" });
        return;
      case "Tab":
        e.preventDefault();
        ctl.advance(0, shift ? -1 : 1);
        return;
      case "F2":
        e.preventDefault();
        ctl.startEdit({ mode: "edit" });
        return;
      case "Delete":
      case "Backspace":
        e.preventDefault();
        ctl.clearSelection("values");
        return;
      case "Escape":
        if (ctl.clipMark) {
          ctl.clipMark = null;
          ctl.changed();
        }
        return;
      case "PageDown":
      case "PageUp":
        e.preventDefault();
        ctl.move(e.key === "PageDown" ? pageRows : -pageRows, 0, { extend: shift });
        return;
      case "Home":
        e.preventDefault();
        if (mod) ctl.select({ r: 0, c: 0 }, { extend: shift });
        else ctl.select({ r: ctl.sel.active.r, c: 0 }, { extend: shift });
        return;
      case "End": {
        e.preventDefault();
        const used = v.usedBounds();
        if (mod) ctl.select({ r: Math.max(0, used.rows - 1), c: Math.max(0, used.cols - 1) }, { extend: shift });
        else ctl.select({ r: ctl.sel.active.r, c: Math.max(0, used.cols - 1) }, { extend: shift });
        return;
      }
      case " ":
        if (validationAt(ctl.sel.active.r, ctl.sel.active.c) === "checkbox" && !mod && !shift) {
          e.preventDefault();
          ctl.toggleCheckbox(ctl.sel.active.r, ctl.sel.active.c);
          return;
        }
        if (mod) {
          e.preventDefault();
          ctl.selectCols(ctl.range.c1, ctl.range.c2);
          return;
        }
        if (shift) {
          e.preventDefault();
          ctl.selectRows(ctl.range.r1, ctl.range.r2);
          return;
        }
        return;
    }
  };

  const onInput = (e: React.FormEvent<HTMLTextAreaElement>) => {
    const ta = e.currentTarget;
    if (ctl.readOnly) {
      ta.value = " ";
      return;
    }
    if (!ctl.editing) {
      const text = ta.value.trim() === "" ? ta.value.replace(/^ /, "") : ta.value;
      if (!text) return;
      pointRef.current = null;
      ctl.startEdit({ text, mode: "enter" });
      return;
    }
    if (pointRef.current && ta.value !== ctl.editing.text) pointRef.current = null;
    ctl.setEditText(ta.value, ta.selectionStart);
  };

  const onSelect = (e: React.SyntheticEvent<HTMLTextAreaElement>) => {
    const ed = ctl.editing;
    if (!ed) return;
    const c = e.currentTarget.selectionStart;
    if (c !== ed.caret) {
      ed.caret = c;
      ctl.changed();
    }
  };

  // Portapapeles del sistema.
  const onCopy = (e: React.ClipboardEvent, cut = false) => {
    if (ctl.editing) return;
    e.preventDefault();
    const data = ctl.copy(cut && !ctl.readOnly);
    if (!data) return;
    e.clipboardData.setData("text/plain", data.text);
    e.clipboardData.setData("text/html", data.html);
  };
  const onPaste = (e: React.ClipboardEvent) => {
    if (ctl.editing || ctl.readOnly) return;
    e.preventDefault();
    const html = e.clipboardData.getData("text/html");
    const text = e.clipboardData.getData("text/plain");
    const valuesOnly = pasteValuesRef.current;
    pasteValuesRef.current = false;
    ctl.paste({ html: html || undefined, text }, valuesOnly);
  };

  // ---------- Editor en la celda ----------

  let editorStyle: React.CSSProperties = { left: -9999, top: 0, width: 1, height: 1, opacity: 0 };
  let assistPos: React.CSSProperties | null = null;
  if (editing) {
    const m = v.mergeAt(editing.r, editing.c);
    const R = m ? L.rangeRect(m) : L.cellRect(editing.r, editing.c);
    const s = v.style(editing.r, editing.c);
    const fs = (s.fs ?? DEFAULT_FONT_SIZE) * (4 / 3);
    const lines = editing.text.split("\n").length;
    const ctx = canvasRef.current?.getContext("2d");
    let textW = 0;
    if (ctx) {
      ctx.font = fontOf(s);
      for (const line of editing.text.split("\n")) textW = Math.max(textW, ctx.measureText(line).width);
    }
    const x = Math.max(L.headerW, R.x);
    const maxW = Math.max(R.w, size.w - x - 4);
    const w = Math.min(maxW, Math.max(R.w, textW + 16));
    const h = Math.max(R.h, lines * fs * 1.25 + 6);
    editorStyle = {
      left: x,
      top: Math.max(HEADER_H, R.y),
      width: w,
      height: h,
      font: fontOf(s),
      color: s.fc,
      background: s.bg ?? undefined,
      textAlign: s.ha ?? (editing.text.startsWith("=") ? "left" : undefined),
      whiteSpace: s.wrap === "wrap" ? "pre-wrap" : "pre",
      opacity: 1,
    };
    assistPos = { left: x, top: Math.max(HEADER_H, R.y) + h + 2 };
  }

  return (
    <div className="sh-grid" ref={boxRef}>
      <canvas ref={canvasRef} className="sh-canvas" style={{ width: size.w, height: size.h }} aria-hidden="true" />
      <div
        ref={scrollRef}
        className="sh-scroll"
        onScroll={onScroll}
        onMouseDown={onMouseDown}
        onMouseMove={onHover}
        onMouseLeave={() => props.onHoverCell?.(null)}
        onDoubleClick={onDoubleClick}
        onContextMenu={(e) => {
          e.preventDefault();
          const { x, y } = local(e);
          const hit = Lref.current.hit(x, y);
          if (hit.area === "cell" || hit.area === "row" || hit.area === "col") props.onContextMenu({ x: e.clientX, y: e.clientY, area: hit.area });
        }}
      >
        <div style={{ width: contentW, height: spacerH }} />
      </div>
      <div className="sh-overlay" style={{ left: 0, top: 0, width: size.w, height: size.h }}>
        {props.overlay?.(L)}
      </div>
      {guide && <div className="sh-guide" style={guide.x !== undefined ? { left: guide.x, top: 0, width: 1, height: size.h } : { top: guide.y, left: 0, height: 1, width: size.w }} />}
      <textarea
        ref={inputRef}
        className={"sh-editor" + (editing ? " on" : "")}
        style={editorStyle}
        aria-label={`Celda ${ctl.nameBoxText()}`}
        spellCheck={false}
        autoCapitalize="off"
        autoComplete="off"
        autoCorrect="off"
        readOnly={ctl.readOnly}
        onKeyDown={onKeyDown}
        onInput={onInput}
        onSelect={onSelect}
        onCopy={(e) => onCopy(e)}
        onCut={(e) => onCopy(e, true)}
        onPaste={onPaste}
        onBlur={() => {
          // Al salir de la hoja (otro control), se confirma lo escrito salvo si se va a la barra de fórmulas.
          window.setTimeout(() => {
            const a = document.activeElement as HTMLElement | null;
            if (ctl.editing && !ctl.editing.inBar && a !== inputRef.current && !a?.closest(".sh-fbar,.sh-assist,.sh-tabs")) ctl.commitEdit();
          }, 0);
        }}
      />
      {editing && assistPos && !editing.inBar && (
        <FormulaAssist
          ref={assistRef}
          text={editing.text}
          caret={editing.caret}
          loc={model.formulaLocale}
          style={assistPos}
          onPick={(text, caret) => {
            ctl.setEditText(text, caret);
            inputRef.current?.focus();
            requestAnimationFrame(() => inputRef.current?.setSelectionRange(caret, caret));
          }}
        />
      )}
    </div>
  );
}
