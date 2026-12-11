// Thumbnail strip: select, reorder by dragging, duplicate, delete, hide and sections.
import { memo, useRef, useState } from "react";
import { ChevronDown, ChevronRight, EyeOff, Plus } from "lucide-react";
import type { Deck, Slide, Theme, PageSize } from "../model/types";
import { SlideView } from "../render/SlideView";
import type { RemotePeer } from "./Canvas";
import { useT } from "../editor.i18n";

type Props = {
  deck: Deck;
  current: string;
  selected: string[];
  onSelect: (id: string, e: { shift: boolean; toggle: boolean }) => void;
  onMove: (ids: string[], to: number) => void;
  onContext: (e: React.MouseEvent, id: string) => void;
  onAdd: () => void;
  onRenameSection: (id: string) => void;
  readOnly: boolean;
  horizontal: boolean;
  peers: RemotePeer[];
};

const Thumb = memo(function Thumb({ slide, theme, size, width }: { slide: Slide; theme: Theme; size: PageSize; width: number }) {
  return <SlideView slide={slide} theme={theme} size={size} width={width} mode="thumb" />;
});

export function Filmstrip(p: Props) {
  const tr = useT();
  const { deck } = p;
  const [drop, setDrop] = useState<number | null>(null);
  const [dragging, setDragging] = useState<string[] | null>(null);
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const listRef = useRef<HTMLDivElement>(null);
  const width = p.horizontal ? 112 : 168;

  // Sections: each slide belongs to the last section opened before it.
  let sectionId: string | null = null;
  const sectionOf: Record<string, string | null> = {};
  for (const s of deck.slides) {
    if (s.section) sectionId = s.id;
    sectionOf[s.id] = sectionId;
  }

  const indexAt = (clientX: number, clientY: number): number => {
    const items = Array.from(listRef.current?.querySelectorAll<HTMLElement>("[data-slide-index]") ?? []);
    for (const it of items) {
      const r = it.getBoundingClientRect();
      const mid = p.horizontal ? r.left + r.width / 2 : r.top + r.height / 2;
      if ((p.horizontal ? clientX : clientY) < mid) return Number(it.dataset.slideIndex);
    }
    return deck.slides.length;
  };

  const startDrag = (e: React.PointerEvent, id: string) => {
    if (p.readOnly || e.button !== 0) return;
    const x0 = e.clientX;
    const y0 = e.clientY;
    const ids = p.selected.includes(id) ? p.selected : [id];
    let active = false;
    const move = (ev: PointerEvent) => {
      if (!active && Math.hypot(ev.clientX - x0, ev.clientY - y0) > 6) {
        active = true;
        setDragging(ids);
      }
      if (active) setDrop(indexAt(ev.clientX, ev.clientY));
    };
    const up = (ev: PointerEvent) => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      if (active) {
        const at = indexAt(ev.clientX, ev.clientY);
        // Target position in the list without the ones being moved.
        const before = deck.slides.slice(0, at).filter((s) => !ids.includes(s.id)).length;
        p.onMove(ids, before);
      }
      setDrop(null);
      setDragging(null);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  let n = 0;
  return (
    <div className={`sl-film${p.horizontal ? " horizontal" : ""}`} ref={listRef} role="listbox" aria-label={tr("strip.label")} aria-multiselectable="true">
      {deck.slides.map((s, i) => {
        const sec = sectionOf[s.id];
        const hidden = sec && collapsed.has(sec) && !s.section;
        if (!s.skipped) n++;
        const peers = p.peers.filter((peer) => peer.slideId === s.id);
        return (
          <div key={s.id} className="sl-film-group">
            {s.section && (
              <div className="sl-section">
                <button
                  type="button"
                  className="sl-section-toggle"
                  aria-label={collapsed.has(s.id) ? tr("strip.showSection") : tr("strip.collapseSection")}
                  onClick={() =>
                    setCollapsed((c) => {
                      const nx = new Set(c);
                      if (nx.has(s.id)) nx.delete(s.id);
                      else nx.add(s.id);
                      return nx;
                    })
                  }
                >
                  {collapsed.has(s.id) ? <ChevronRight size={14} /> : <ChevronDown size={14} />}
                </button>
                <button type="button" className="sl-section-name" onDoubleClick={() => !p.readOnly && p.onRenameSection(s.id)} title={tr("strip.renameHint")}>
                  {s.section}
                </button>
              </div>
            )}
            {!hidden && (
              <div
                data-slide-index={i}
                role="option"
                aria-selected={p.selected.includes(s.id)}
                tabIndex={s.id === p.current ? 0 : -1}
                className={`sl-film-item${s.id === p.current ? " current" : ""}${p.selected.includes(s.id) ? " selected" : ""}${s.skipped ? " skipped" : ""}${dragging?.includes(s.id) ? " dragging" : ""}`}
                onPointerDown={(e) => startDrag(e, s.id)}
                onClick={(e) => p.onSelect(s.id, { shift: e.shiftKey, toggle: e.metaKey || e.ctrlKey })}
                onContextMenu={(e) => {
                  e.preventDefault();
                  p.onContext(e, s.id);
                }}
              >
                {drop === i && <div className="sl-drop-line" />}
                <span className="sl-film-num">{s.skipped ? <EyeOff size={12} aria-label={tr("strip.hidden")} /> : n}</span>
                <div className="sl-film-thumb">
                  <Thumb slide={s} theme={deck.theme} size={deck.size} width={width} />
                  {peers.length > 0 && (
                    <div className="sl-film-peers">
                      {peers.slice(0, 3).map((peer) => (
                        <span key={peer.id} title={peer.name} style={{ background: peer.color }}>
                          {peer.name.slice(0, 1).toUpperCase()}
                        </span>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            )}
          </div>
        );
      })}
      {drop === deck.slides.length && <div className="sl-drop-line end" />}
      {!p.readOnly && (
        <button type="button" className="sl-film-add" onClick={p.onAdd} aria-label={tr("cmd.newSlide")}>
          <Plus size={18} />
          {!p.horizontal && <span>{tr("cmd.newSlide")}</span>}
        </button>
      )}
    </div>
  );
}
