// Theme and slide layout picker (with previews).
import { useMemo } from "react";
import { X } from "lucide-react";
import { LAYOUTS, layoutElements, placeholderPrompt } from "../model/layouts";
import { plainToDelta } from "../model/richtext";
import { THEMES } from "../model/themes";
import type { Deck, LayoutId, PageSize, Slide, Theme } from "../model/types";
import { SlideView } from "../render/SlideView";
import { t, useT } from "../editor.i18n";
import { t as ts, themeLabel } from "../i18n";

function sampleSlide(layout: LayoutId, size: PageSize, title = t("sampleSlide.title"), sub = t("sampleSlide.subtitle")): Slide {
  return {
    id: `sample-${layout}`,
    layout,
    notes: "",
    elements: layoutElements(layout, size).map((e) => {
      if (e.type !== "text") return e;
      const align = e.text[0]?.attributes?.align;
      const words: Record<string, string> = { title, subtitle: sub, body: t("sampleSlide.body"), body2: t("sampleSlide.body"), caption: t("sampleSlide.caption") };
      return { ...e, text: plainToDelta(words[e.placeholder ?? ""] ?? placeholderPrompt("body"), align ? { align, ...(e.placeholder?.startsWith("body") ? { list: "bullet" } : {}) } : e.placeholder?.startsWith("body") ? { list: "bullet" } : {}) };
    }),
  };
}

export function ThemePanel({ deck, onPick, onClose }: { deck: Deck; onPick: (t: Theme) => void; onClose: () => void }) {
  const tr = useT();
  const sample = useMemo(() => sampleSlide("title", deck.size, "Aa", tr("themes.sampleTheme")), [deck.size, tr]);
  return (
    <aside className="sl-panel" aria-label={tr("themes.title")}>
      <header className="sl-panel-head">
        <h2>{tr("themes.title")}</h2>
        <button type="button" className="icon-btn" aria-label={tr("fmt.closePanel")} onClick={onClose}>
          <X size={18} />
        </button>
      </header>
      <div className="sl-panel-body sl-theme-list">
        {THEMES.map((t) => (
          <button key={t.id} type="button" className={`sl-theme-card${deck.theme.id === t.id ? " on" : ""}`} onClick={() => onPick(t)} aria-pressed={deck.theme.id === t.id}>
            <SlideView slide={sample} theme={t} size={deck.size} width={220} mode="thumb" />
            <span>{themeLabel(t)}</span>
          </button>
        ))}
      </div>
    </aside>
  );
}

export function LayoutGrid({ size, theme, onPick, current }: { size: PageSize; theme: Theme; onPick: (l: LayoutId) => void; current?: LayoutId }) {
  const tr = useT();
  const samples = useMemo(() => LAYOUTS.map((l) => ({ ...l, slide: sampleSlide(l.id, size) })), [size, tr]); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <div className="sl-layout-grid" role="menu">
      {samples.map((l) => (
        <button key={l.id} type="button" role="menuitem" className={`sl-layout-card${current === l.id ? " on" : ""}`} onClick={() => onPick(l.id)}>
          <SlideView slide={l.slide} theme={theme} size={size} width={132} mode="thumb" />
          <span>{ts(l.nameKey)}</span>
        </button>
      ))}
    </div>
  );
}
