// Selector de tema y de diseño de diapositiva (con vistas previas).
import { useMemo } from "react";
import { X } from "lucide-react";
import { LAYOUTS, layoutElements, PLACEHOLDER_PROMPT } from "../model/layouts";
import { plainToDelta } from "../model/richtext";
import { THEMES } from "../model/themes";
import type { Deck, LayoutId, PageSize, Slide, Theme } from "../model/types";
import { SlideView } from "../render/SlideView";

function sampleSlide(layout: LayoutId, size: PageSize, title = "Título", sub = "Subtítulo"): Slide {
  return {
    id: `sample-${layout}`,
    layout,
    notes: "",
    elements: layoutElements(layout, size).map((e) => {
      if (e.type !== "text") return e;
      const align = e.text[0]?.attributes?.align;
      const words: Record<string, string> = { title, subtitle: sub, body: "Texto", body2: "Texto", caption: "Leyenda" };
      return { ...e, text: plainToDelta(words[e.placeholder ?? ""] ?? PLACEHOLDER_PROMPT.body, align ? { align, ...(e.placeholder?.startsWith("body") ? { list: "bullet" } : {}) } : e.placeholder?.startsWith("body") ? { list: "bullet" } : {}) };
    }),
  };
}

export function ThemePanel({ deck, onPick, onClose }: { deck: Deck; onPick: (t: Theme) => void; onClose: () => void }) {
  const sample = useMemo(() => sampleSlide("title", deck.size, "Aa", "Tema"), [deck.size]);
  return (
    <aside className="sl-panel" aria-label="Temas">
      <header className="sl-panel-head">
        <h2>Temas</h2>
        <button type="button" className="icon-btn" aria-label="Cerrar panel" onClick={onClose}>
          <X size={18} />
        </button>
      </header>
      <div className="sl-panel-body sl-theme-list">
        {THEMES.map((t) => (
          <button key={t.id} type="button" className={`sl-theme-card${deck.theme.id === t.id ? " on" : ""}`} onClick={() => onPick(t)} aria-pressed={deck.theme.id === t.id}>
            <SlideView slide={sample} theme={t} size={deck.size} width={220} mode="thumb" />
            <span>{t.name}</span>
          </button>
        ))}
      </div>
    </aside>
  );
}

export function LayoutGrid({ size, theme, onPick, current }: { size: PageSize; theme: Theme; onPick: (l: LayoutId) => void; current?: LayoutId }) {
  const samples = useMemo(() => LAYOUTS.map((l) => ({ ...l, slide: sampleSlide(l.id, size) })), [size]);
  return (
    <div className="sl-layout-grid" role="menu">
      {samples.map((l) => (
        <button key={l.id} type="button" role="menuitem" className={`sl-layout-card${current === l.id ? " on" : ""}`} onClick={() => onPick(l.id)}>
          <SlideView slide={l.slide} theme={theme} size={size} width={132} mode="thumb" />
          <span>{l.name}</span>
        </button>
      ))}
    </div>
  );
}
