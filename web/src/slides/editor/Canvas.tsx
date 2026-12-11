// Editing canvas: selection (also by dragging), moving with snap guides, resizing, rotating,
// line endpoints, text and cell editing, grid and rulers, and other people's presence.
import { useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { Lock } from "lucide-react";
import * as Y from "yjs";
import { SLIDE_W, slideHeight, type Deck, type Slide, type SlideElement, type TableElement } from "../model/types";
import type { DeckStore } from "../model/ydoc";
import { SlideView, type ElementOverride } from "../render/SlideView";
import { bbox, intersects, rotatePoint, rotatedBox, snapMove, snapValue, type Box, type Guide } from "./geometry";
import { TextEditor, type TextEditorHandle } from "./TextEditor";
import type { TextAttrs } from "../model/types";
import { useT } from "../editor.i18n";

export type RemotePeer = { id: number; name: string; color: string; slideId?: string; selection?: string[]; cursor?: { x: number; y: number } | null };

type Handle = "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";
const HANDLES: Handle[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];
const HANDLE_POS: Record<Handle, [number, number]> = { nw: [0, 0], n: [0.5, 0], ne: [1, 0], e: [1, 0.5], se: [1, 1], s: [0.5, 1], sw: [0, 1], w: [0, 0.5] };
const MIN = 8;

type Drag =
  | { kind: "move"; ids: string[]; start: Record<string, Box>; x0: number; y0: number; moved: boolean; clickId: string | null; additive: boolean }
  | { kind: "resize"; handle: Handle; ids: string[]; start: Record<string, Box & { rot: number }>; box: Box; x0: number; y0: number }
  | { kind: "rotate"; id: string; cx: number; cy: number; rot0: number; a0: number }
  | { kind: "line"; id: string; end: 0 | 1; other: [number, number] }
  | { kind: "band"; x0: number; y0: number; x1: number; y1: number; base: string[] };

export type CanvasProps = {
  store: DeckStore;
  deck: Deck;
  slide: Slide;
  selection: string[];
  setSelection: (ids: string[]) => void;
  editingId: string | null;
  setEditing: (id: string | null, selectAll?: boolean) => void;
  scale: number;
  grid: boolean;
  rulers: boolean;
  readOnly: boolean;
  textRef: RefObject<TextEditorHandle | null>;
  onTextAttrs: (a: TextAttrs) => void;
  onImageRequest: (elId: string) => void;
  onOpenFormat: () => void;
  peers: RemotePeer[];
  onCursor?: (p: { x: number; y: number } | null) => void;
  onUndo: (redo: boolean) => void;
  onDropFiles: (files: File[], at: { x: number; y: number }) => void;
  onContextMenu?: (e: React.MouseEvent, elId: string | null) => void;
};

/** Ids of an element's group (or just the element). */
export function groupOf(slide: Slide, id: string): string[] {
  const el = slide.elements.find((e) => e.id === id);
  if (!el?.group) return [id];
  return slide.elements.filter((e) => e.group === el.group).map((e) => e.id);
}

export function Canvas(p: CanvasProps) {
  const tr = useT();
  const { deck, slide, selection, scale, readOnly } = p;
  const H = slideHeight(deck.size);
  const frameRef = useRef<HTMLDivElement>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [preview, setPreview] = useState<Record<string, Partial<SlideElement>> | null>(null);
  const [guides, setGuides] = useState<Guide[]>([]);
  const [cell, setCell] = useState<{ id: string; r: number; c: number } | null>(null);
  const dragRef = useRef<Drag | null>(null);
  dragRef.current = drag;

  // Switching slides cancels whatever was in progress.
  useEffect(() => {
    setDrag(null);
    setPreview(null);
    setGuides([]);
    setCell(null);
  }, [slide.id]);

  const live: Slide = useMemo(() => {
    if (!preview) return slide;
    return { ...slide, elements: slide.elements.map((e) => (preview[e.id] ? ({ ...e, ...preview[e.id] } as SlideElement) : e)) };
  }, [slide, preview]);

  const toSlide = (cx: number, cy: number): [number, number] => {
    const r = frameRef.current!.getBoundingClientRect();
    return [(cx - r.left) / scale, (cy - r.top) / scale];
  };

  const byId = (id: string) => slide.elements.find((e) => e.id === id);
  const tol = 6 / scale;

  const commit = (patches: Record<string, Partial<SlideElement>>) => {
    const round: Record<string, Partial<SlideElement>> = {};
    for (const [id, pt] of Object.entries(patches)) {
      const r: Record<string, unknown> = {};
      for (const [k, v] of Object.entries(pt)) r[k] = typeof v === "number" && ["x", "y", "w", "h", "rot"].includes(k) ? Math.round(v * 10) / 10 : v;
      round[id] = r as Partial<SlideElement>;
    }
    p.store.updateElements(slide.id, round);
  };

  // ---------- Pointer ----------

  const onPointerDown = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement;
    if (target.closest(".sl-handle") || target.closest(".sl-editable") || target.closest(".sl-cell-input")) return;
    if (p.editingId) p.setEditing(null);
    if (cell) setCell(null);
    const [x, y] = toSlide(e.clientX, e.clientY);
    const elNode = target.closest(".sl-slide .sl-el") as HTMLElement | null;
    const id = elNode?.dataset.id ?? null;
    const additive = e.shiftKey || e.metaKey || e.ctrlKey;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    if (!id) {
      if (!additive) p.setSelection([]);
      setDrag({ kind: "band", x0: x, y0: y, x1: x, y1: y, base: additive ? selection : [] });
      return;
    }
    const ids = groupOf(slide, id);
    let next = selection;
    if (additive) {
      next = ids.every((i) => selection.includes(i)) ? selection.filter((i) => !ids.includes(i)) : [...selection, ...ids.filter((i) => !selection.includes(i))];
      p.setSelection(next);
    } else if (!selection.includes(id)) {
      next = ids;
      p.setSelection(next);
    }
    if (readOnly) return;
    const movable = next.filter((i) => !byId(i)?.locked);
    const start: Record<string, Box> = {};
    for (const i of movable) {
      const el = byId(i)!;
      start[i] = { x: el.x, y: el.y, w: el.w, h: el.h };
    }
    setDrag({ kind: "move", ids: movable, start, x0: x, y0: y, moved: false, clickId: additive ? null : id, additive });
  };

  const onPointerMove = (e: React.PointerEvent) => {
    const [x, y] = toSlide(e.clientX, e.clientY);
    p.onCursor?.({ x: Math.round(x), y: Math.round(y) });
    const d = dragRef.current;
    if (!d) return;
    if (d.kind === "band") {
      setDrag({ ...d, x1: x, y1: y });
      const band = { x: Math.min(d.x0, x), y: Math.min(d.y0, y), w: Math.abs(x - d.x0), h: Math.abs(y - d.y0) };
      const hit = slide.elements.filter((el) => intersects(band, rotatedBox(el))).flatMap((el) => groupOf(slide, el.id));
      p.setSelection([...new Set([...d.base, ...hit])]);
      return;
    }
    if (d.kind === "move") {
      let dx = x - d.x0;
      let dy = y - d.y0;
      if (!d.moved && Math.hypot(dx * scale, dy * scale) < 3) return;
      if (!d.moved) setDrag({ ...d, moved: true });
      if (e.shiftKey) {
        if (Math.abs(dx) > Math.abs(dy)) dy = 0;
        else dx = 0;
      }
      const boxes = d.ids.map((i) => d.start[i]);
      const b = bbox(boxes);
      if (!b) return;
      let g: Guide[] = [];
      if (!e.altKey) {
        const others = slide.elements.filter((el) => !d.ids.includes(el.id)).map(rotatedBox);
        const s = snapMove({ ...b, x: b.x + dx, y: b.y + dy }, others, SLIDE_W, H, tol);
        dx += s.dx;
        dy += s.dy;
        g = s.guides;
      }
      setGuides(g);
      const pv: Record<string, Partial<SlideElement>> = {};
      for (const i of d.ids) pv[i] = { x: d.start[i].x + dx, y: d.start[i].y + dy };
      setPreview(pv);
      return;
    }
    if (d.kind === "rotate") {
      let a = (Math.atan2(y - d.cy, x - d.cx) * 180) / Math.PI;
      let rot = d.rot0 + (a - d.a0);
      rot = ((rot % 360) + 360) % 360;
      if (e.shiftKey) rot = Math.round(rot / 15) * 15;
      else for (const t of [0, 90, 180, 270, 360]) if (Math.abs(rot - t) < 4) rot = t % 360;
      a = rot;
      setPreview({ [d.id]: { rot: Math.round(a * 10) / 10 } });
      return;
    }
    if (d.kind === "line") {
      let [ex, ey] = [x, y];
      if (e.shiftKey) {
        const ang = Math.atan2(ey - d.other[1], ex - d.other[0]);
        const len = Math.hypot(ex - d.other[0], ey - d.other[1]);
        const snapA = (Math.round((ang * 180) / Math.PI / 15) * 15 * Math.PI) / 180;
        ex = d.other[0] + Math.cos(snapA) * len;
        ey = d.other[1] + Math.sin(snapA) * len;
      } else {
        const others = slide.elements.filter((el) => el.id !== d.id);
        const cx = [0, SLIDE_W / 2, SLIDE_W, ...others.flatMap((o) => [o.x, o.x + o.w / 2, o.x + o.w])];
        const cy = [0, H / 2, H, ...others.flatMap((o) => [o.y, o.y + o.h / 2, o.y + o.h])];
        ex = snapValue(ex, cx, tol).v;
        ey = snapValue(ey, cy, tol).v;
      }
      const [ax, ay] = d.other;
      const [p0, p1] = d.end === 0 ? [[ex, ey], [ax, ay]] : [[ax, ay], [ex, ey]];
      setPreview({
        [d.id]: { x: Math.min(p0[0], p1[0]), y: Math.min(p0[1], p1[1]), w: Math.abs(p1[0] - p0[0]), h: Math.abs(p1[1] - p0[1]), flipH: p0[0] > p1[0], flipV: p0[1] > p1[1] } as Partial<SlideElement>,
      });
      return;
    }
    if (d.kind === "resize") {
      const [hx, hy] = HANDLE_POS[d.handle];
      const sx = hx === 1 ? 1 : hx === 0 ? -1 : 0;
      const sy = hy === 1 ? 1 : hy === 0 ? -1 : 0;
      if (d.ids.length === 1) {
        const id = d.ids[0];
        const s = d.start[id];
        const el = byId(id)!;
        const c0x = s.x + s.w / 2;
        const c0y = s.y + s.h / 2;
        const [lx, ly] = rotatePoint(x, y, c0x, c0y, -s.rot);
        let left = s.x;
        let right = s.x + s.w;
        let top = s.y;
        let bottom = s.y + s.h;
        const vx = s.rot ? [] : [0, SLIDE_W / 2, SLIDE_W, ...slide.elements.filter((o) => o.id !== id).flatMap((o) => [o.x, o.x + o.w / 2, o.x + o.w])];
        const vy = s.rot ? [] : [0, H / 2, H, ...slide.elements.filter((o) => o.id !== id).flatMap((o) => [o.y, o.y + o.h / 2, o.y + o.h])];
        const g: Guide[] = [];
        if (sx === 1) {
          const sv = e.altKey ? { v: lx, hit: null } : snapValue(lx, vx, tol);
          right = Math.max(left + MIN, sv.v);
          if (sv.hit !== null) g.push({ axis: "x", pos: sv.hit, from: 0, to: H });
        } else if (sx === -1) {
          const sv = e.altKey ? { v: lx, hit: null } : snapValue(lx, vx, tol);
          left = Math.min(right - MIN, sv.v);
          if (sv.hit !== null) g.push({ axis: "x", pos: sv.hit, from: 0, to: H });
        }
        if (sy === 1) {
          const sv = e.altKey ? { v: ly, hit: null } : snapValue(ly, vy, tol);
          bottom = Math.max(top + (el.type === "text" ? 20 : MIN), sv.v);
          if (sv.hit !== null) g.push({ axis: "y", pos: sv.hit, from: 0, to: SLIDE_W });
        } else if (sy === -1) {
          const sv = e.altKey ? { v: ly, hit: null } : snapValue(ly, vy, tol);
          top = Math.min(bottom - MIN, sv.v);
          if (sv.hit !== null) g.push({ axis: "y", pos: sv.hit, from: 0, to: SLIDE_W });
        }
        let w = right - left;
        let h = bottom - top;
        const keep = sx !== 0 && sy !== 0 && (el.type === "image" ? !e.shiftKey : e.shiftKey);
        if (keep && s.w > 0 && s.h > 0) {
          const k = Math.max(w / s.w, h / s.h);
          w = s.w * k;
          h = s.h * k;
          if (sx === -1) left = right - w;
          if (sy === -1) top = bottom - h;
        }
        // The opposite edge doesn't move in slide coordinates (even if the element is rotated).
        const nclx = left + w / 2;
        const ncly = top + h / 2;
        const [ncx, ncy] = rotatePoint(nclx, ncly, c0x, c0y, s.rot);
        setGuides(g);
        setPreview({ [id]: { x: ncx - w / 2, y: ncy - h / 2, w, h } });
      } else {
        // Several: the common box is scaled from the opposite corner.
        const b = d.box;
        const ax = sx === 1 ? b.x : b.x + b.w;
        const ay = sy === 1 ? b.y : b.y + b.h;
        let kx = sx === 0 ? 1 : Math.max(0.05, (sx === 1 ? x - b.x : b.x + b.w - x) / b.w);
        let ky = sy === 0 ? 1 : Math.max(0.05, (sy === 1 ? y - b.y : b.y + b.h - y) / b.h);
        if (e.shiftKey && sx !== 0 && sy !== 0) kx = ky = Math.max(kx, ky);
        const pv: Record<string, Partial<SlideElement>> = {};
        for (const id of d.ids) {
          const s = d.start[id];
          pv[id] = {
            x: sx === 0 ? s.x : ax + (s.x - ax) * kx - (sx === -1 ? s.w * kx : 0) + (sx === -1 ? 0 : 0),
            y: sy === 0 ? s.y : ay + (s.y - ay) * ky - (sy === -1 ? s.h * ky : 0),
            w: s.w * kx,
            h: s.h * ky,
          };
          if (sx === -1) pv[id].x = ax - (ax - s.x - s.w) * kx - s.w * kx;
          if (sy === -1) pv[id].y = ay - (ay - s.y - s.h) * ky - s.h * ky;
        }
        setPreview(pv);
      }
    }
  };

  const onPointerUp = () => {
    const d = dragRef.current;
    setDrag(null);
    setGuides([]);
    if (!d) return;
    if (d.kind === "move" && !d.moved && d.clickId && !d.additive) {
      // Click without moving inside a multiple selection: only that element (or its group) stays selected.
      const ids = groupOf(slide, d.clickId);
      if (selection.length > ids.length) p.setSelection(ids);
    }
    if (preview) commit(preview);
    setPreview(null);
  };

  const startHandle = (e: React.PointerEvent, handle: Handle) => {
    e.stopPropagation();
    e.preventDefault();
    if (readOnly) return;
    (frameRef.current!.parentElement as HTMLElement).setPointerCapture(e.pointerId);
    const [x, y] = toSlide(e.clientX, e.clientY);
    const ids = selection.filter((i) => !byId(i)?.locked);
    const start: Record<string, Box & { rot: number }> = {};
    for (const i of ids) {
      const el = byId(i)!;
      start[i] = { x: el.x, y: el.y, w: el.w, h: el.h, rot: el.rot };
    }
    setDrag({ kind: "resize", handle, ids, start, box: bbox(ids.map((i) => start[i]))!, x0: x, y0: y });
  };

  const startRotate = (e: React.PointerEvent, el: SlideElement) => {
    e.stopPropagation();
    e.preventDefault();
    if (readOnly) return;
    (frameRef.current!.parentElement as HTMLElement).setPointerCapture(e.pointerId);
    const [x, y] = toSlide(e.clientX, e.clientY);
    const cx = el.x + el.w / 2;
    const cy = el.y + el.h / 2;
    setDrag({ kind: "rotate", id: el.id, cx, cy, rot0: el.rot, a0: (Math.atan2(y - cy, x - cx) * 180) / Math.PI });
  };

  const lineEnds = (el: SlideElement & { flipH?: boolean; flipV?: boolean }): [[number, number], [number, number]] => {
    const x1 = el.flipH ? el.x + el.w : el.x;
    const x2 = el.flipH ? el.x : el.x + el.w;
    const y1 = el.flipV ? el.y + el.h : el.y;
    const y2 = el.flipV ? el.y : el.y + el.h;
    return [
      [x1, y1],
      [x2, y2],
    ];
  };

  const startLineEnd = (e: React.PointerEvent, el: SlideElement, end: 0 | 1) => {
    e.stopPropagation();
    e.preventDefault();
    if (readOnly) return;
    (frameRef.current!.parentElement as HTMLElement).setPointerCapture(e.pointerId);
    const ends = lineEnds(el as SlideElement & { flipH?: boolean; flipV?: boolean });
    setDrag({ kind: "line", id: el.id, end, other: ends[end === 0 ? 1 : 0] });
  };

  const onDoubleClick = (e: React.MouseEvent) => {
    if (readOnly) return;
    const target = e.target as HTMLElement;
    const id = (target.closest(".sl-slide .sl-el") as HTMLElement | null)?.dataset.id;
    if (!id) return;
    const el = byId(id);
    if (!el || el.locked) return;
    if (el.type === "text" || (el.type === "shape" && el.shape !== "line")) {
      p.setSelection([id]);
      p.setEditing(id);
    } else if (el.type === "image") p.onImageRequest(id);
    else if (el.type === "table") {
      const td = target.closest("td[data-cell]") as HTMLElement | null;
      const [r, c] = (td?.dataset.cell ?? "0:0").split(":").map(Number);
      p.setSelection([id]);
      setCell({ id, r, c });
    } else if (el.type === "chart" || el.type === "video") p.onOpenFormat();
  };

  // ---------- Painting ----------

  const overrides: Record<string, ElementOverride> = {};
  const editingEl = p.editingId ? live.elements.find((e) => e.id === p.editingId) : null;
  const ytext = p.editingId ? p.store.text(slide.id, p.editingId) : null;
  if (editingEl && ytext && (editingEl.type === "text" || editingEl.type === "shape")) {
    overrides[editingEl.id] = {
      editor: (
        <EditorHost
          key={`${slide.id}-${editingEl.id}`}
          ytext={ytext}
          el={editingEl}
          deck={deck}
          textRef={p.textRef}
          onAttrs={p.onTextAttrs}
          onExit={() => p.setEditing(null)}
          onUndo={p.onUndo}
          onGrow={(h) => {
            if (editingEl.type === "text" && !editingEl.placeholder && (editingEl.valign ?? "top") === "top" && h > editingEl.h + 1) p.store.updateElement(slide.id, editingEl.id, { h: Math.ceil(h) });
          }}
        />
      ),
      className: "is-editing",
    };
  }

  const selEls = live.elements.filter((e) => selection.includes(e.id));
  const single = selEls.length === 1 ? selEls[0] : null;
  const isLine = single?.type === "shape" && single.shape === "line";
  const multiBox = selEls.length > 1 ? bbox(selEls.map(rotatedBox)) : null;
  const s = scale;

  const outline = (el: SlideElement, extra?: CSSProperties, children?: ReactNode, key?: string) => (
    <div
      key={key ?? el.id}
      className="sl-sel-box"
      style={{ left: el.x * s, top: el.y * s, width: Math.max(el.w * s, 1), height: Math.max(el.h * s, 1), transform: el.rot ? `rotate(${el.rot}deg)` : undefined, ...extra }}
    >
      {children}
    </div>
  );

  const peerOutlines = p.peers.flatMap((peer) =>
    peer.slideId === slide.id
      ? (peer.selection ?? [])
          .map((id) => live.elements.find((e) => e.id === id))
          .filter(Boolean)
          .map((el) =>
            outline(el!, { borderColor: peer.color, borderStyle: "solid" }, <span className="sl-peer-tag" style={{ background: peer.color }}>{peer.name}</span>, `peer-${peer.id}-${el!.id}`),
          )
      : [],
  );

  const tableEl = cell ? (live.elements.find((e) => e.id === cell.id) as TableElement | undefined) : undefined;

  return (
    <div
      className="sl-canvas-area"
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onPointerLeave={() => p.onCursor?.(null)}
      onDoubleClick={onDoubleClick}
      onClickCapture={(e) => {
        if ((e.target as HTMLElement).closest(".sl-slide a")) e.preventDefault();
      }}
      onContextMenu={(e) => {
        const id = ((e.target as HTMLElement).closest(".sl-slide .sl-el") as HTMLElement | null)?.dataset.id ?? null;
        if (id && !selection.includes(id)) p.setSelection(groupOf(slide, id));
        p.onContextMenu?.(e, id);
      }}
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes("Files")) e.preventDefault();
      }}
      onDrop={(e) => {
        const files = Array.from(e.dataTransfer.files).filter((f) => f.type.startsWith("image/"));
        if (!files.length) return;
        e.preventDefault();
        const [x, y] = toSlide(e.clientX, e.clientY);
        p.onDropFiles(files, { x, y });
      }}
    >
      <div className="sl-canvas-inner" style={{ width: SLIDE_W * s, height: H * s }}>
        {p.rulers && <Rulers scale={s} w={SLIDE_W} h={H} />}
        <div ref={frameRef} className="sl-canvas-frame" style={{ width: SLIDE_W * s, height: H * s }}>
          <SlideView slide={live} theme={deck.theme} size={deck.size} width={SLIDE_W * s} mode="edit" overrides={overrides} />
          {p.grid && <div className="sl-grid" style={{ backgroundSize: `${40 * s}px ${40 * s}px` }} />}
          <div className="sl-overlay">
            {peerOutlines}
            {selEls.map((el) =>
              outline(
                el,
                el.locked ? { borderStyle: "dashed" } : undefined,
                el.locked ? (
                  <span className="sl-lock" title={tr("canvas.locked")}>
                    <Lock size={12} />
                  </span>
                ) : null,
              ),
            )}
            {multiBox && <div className="sl-sel-box sl-multi" style={{ left: multiBox.x * s, top: multiBox.y * s, width: multiBox.w * s, height: multiBox.h * s }} />}
            {!readOnly && !p.editingId && single && !single.locked && !isLine && (
              <div className="sl-handles" style={{ left: single.x * s, top: single.y * s, width: single.w * s, height: single.h * s, transform: single.rot ? `rotate(${single.rot}deg)` : undefined }}>
                {HANDLES.map((h) => (
                  <span key={h} className={`sl-handle h-${h}`} onPointerDown={(e) => startHandle(e, h)} />
                ))}
                <span className="sl-rot-stem" />
                <span className="sl-handle sl-rot" title={tr("canvas.rotate")} onPointerDown={(e) => startRotate(e, single)} />
              </div>
            )}
            {!readOnly && single && !single.locked && isLine && (
              <>
                {lineEnds(single as SlideElement & { flipH?: boolean; flipV?: boolean }).map(([lx, ly], i) => (
                  <span key={i} className="sl-handle sl-line-end" style={{ left: lx * s, top: ly * s }} onPointerDown={(e) => startLineEnd(e, single, i as 0 | 1)} />
                ))}
              </>
            )}
            {!readOnly && !p.editingId && multiBox && selEls.every((e) => !e.locked) && (
              <div className="sl-handles" style={{ left: multiBox.x * s, top: multiBox.y * s, width: multiBox.w * s, height: multiBox.h * s }}>
                {(["nw", "ne", "se", "sw"] as Handle[]).map((h) => (
                  <span key={h} className={`sl-handle h-${h}`} onPointerDown={(e) => startHandle(e, h)} />
                ))}
              </div>
            )}
            {guides.map((g, i) => (
              <div
                key={i}
                className="sl-guide"
                style={g.axis === "x" ? { left: g.pos * s, top: g.from * s, height: (g.to - g.from) * s, width: 1 } : { top: g.pos * s, left: g.from * s, width: (g.to - g.from) * s, height: 1 }}
              />
            ))}
            {drag?.kind === "band" && (
              <div className="sl-band" style={{ left: Math.min(drag.x0, drag.x1) * s, top: Math.min(drag.y0, drag.y1) * s, width: Math.abs(drag.x1 - drag.x0) * s, height: Math.abs(drag.y1 - drag.y0) * s }} />
            )}
            {p.peers
              .filter((peer) => peer.slideId === slide.id && peer.cursor)
              .map((peer) => (
                <div key={`c-${peer.id}`} className="sl-peer-cursor" style={{ left: peer.cursor!.x * s, top: peer.cursor!.y * s, color: peer.color }}>
                  <svg width="16" height="16" viewBox="0 0 16 16">
                    <path d="M1 1 L14 7 L8 8.5 L6 15 Z" fill="currentColor" stroke="#fff" strokeWidth="1" />
                  </svg>
                  <span style={{ background: peer.color }}>{peer.name}</span>
                </div>
              ))}
          </div>
          {tableEl && cell && <CellEditor key={`${cell.id}-${cell.r}-${cell.c}`} el={tableEl} r={cell.r} c={cell.c} frame={frameRef} store={p.store} slideId={slide.id} onMove={(r, c) => setCell(r === null ? null : { id: cell.id, r, c: c! })} />}
        </div>
      </div>
    </div>
  );
}

function EditorHost({
  ytext,
  el,
  deck,
  textRef,
  onAttrs,
  onExit,
  onUndo,
  onGrow,
}: {
  ytext: Y.Text;
  el: SlideElement;
  deck: Deck;
  textRef: RefObject<TextEditorHandle | null>;
  onAttrs: (a: TextAttrs) => void;
  onExit: () => void;
  onUndo: (redo: boolean) => void;
  onGrow: (h: number) => void;
}) {
  const base = el as SlideElement & { fontSize?: number; color?: string; font?: string; valign?: "top" | "middle" | "bottom" };
  return <TextEditor ref={textRef as RefObject<TextEditorHandle>} ytext={ytext} base={base} theme={deck.theme} onAttrs={onAttrs} onExit={onExit} onUndo={onUndo} onHeight={onGrow} />;
}

/** Edit box for a table cell, on top of the cell. Enter/Tab move to the next one. */
function CellEditor({ el, r, c, frame, store, slideId, onMove }: { el: TableElement; r: number; c: number; frame: RefObject<HTMLDivElement | null>; store: DeckStore; slideId: string; onMove: (r: number | null, c?: number) => void }) {
  const tr = useT();
  const [value, setValue] = useState(el.cells[`${r}:${c}`] ?? "");
  const [rect, setRect] = useState<{ left: number; top: number; width: number; height: number } | null>(null);
  const ref = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    const td = frame.current?.querySelector(`.sl-slide [data-id="${el.id}"] td[data-cell="${r}:${c}"]`) as HTMLElement | null;
    const fr = frame.current?.getBoundingClientRect();
    if (td && fr) {
      const b = td.getBoundingClientRect();
      setRect({ left: b.left - fr.left, top: b.top - fr.top, width: b.width, height: b.height });
    }
    requestAnimationFrame(() => {
      ref.current?.focus();
      ref.current?.select();
    });
  }, [el.id, r, c, frame]);
  const save = () => {
    if ((el.cells[`${r}:${c}`] ?? "") !== value) store.updateElement(slideId, el.id, { cells: { ...el.cells, [`${r}:${c}`]: value } } as Partial<SlideElement>);
  };
  if (!rect) return null;
  return (
    <textarea
      ref={ref}
      className="sl-cell-input"
      aria-label={tr("canvas.cell", { r: r + 1, c: c + 1 })}
      value={value}
      style={{ left: rect.left, top: rect.top, width: rect.width, height: Math.max(rect.height, 28) }}
      onChange={(e) => setValue(e.target.value)}
      onPointerDown={(e) => e.stopPropagation()}
      onBlur={() => {
        save();
      }}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Escape") {
          save();
          onMove(null);
        } else if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
          e.preventDefault();
          save();
          let nr = r;
          let nc = c + (e.shiftKey && e.key === "Tab" ? -1 : 1);
          if (e.key === "Enter") {
            nr = r + 1;
            nc = c;
          }
          if (nc >= el.cols) {
            nc = 0;
            nr++;
          }
          if (nc < 0) {
            nc = el.cols - 1;
            nr--;
          }
          if (nr >= el.rows || nr < 0) onMove(null);
          else onMove(nr, nc);
        }
      }}
    />
  );
}

/** Rulers in centimetres (the slide is 25.4 cm wide). */
function Rulers({ scale, w, h }: { scale: number; w: number; h: number }) {
  const cm = 96 / 2.54;
  const ticks = (len: number) => Array.from({ length: Math.floor(len / cm) + 1 }, (_, i) => i);
  return (
    <>
      <div className="sl-ruler sl-ruler-x" style={{ width: w * scale }}>
        {ticks(w).map((i) => (
          <span key={i} style={{ left: i * cm * scale }}>
            {i % 2 === 0 && scale > 0.35 ? i : ""}
          </span>
        ))}
      </div>
      <div className="sl-ruler sl-ruler-y" style={{ height: h * scale }}>
        {ticks(h).map((i) => (
          <span key={i} style={{ top: i * cm * scale }}>
            {i % 2 === 0 && scale > 0.35 ? i : ""}
          </span>
        ))}
      </div>
    </>
  );
}
