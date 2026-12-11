// RustMail Presentations: home (/slides), editor (/slides/:id) and presenting (/slides/:id/present).
// Lazy-loaded from App.tsx.
import { useMemo } from "react";
import { Route, Routes, useParams } from "react-router-dom";
import { OfficeHome, type OfficeTemplate } from "../office";
import { PresentPage } from "./present/Present";
import { SlidesEditor } from "./editor/SlidesEditor";
import { deckText } from "./data/session";
import { useT } from "./i18n";
import { useLocale } from "../lib/i18n";
import { TEMPLATES } from "./model/templates";
import { deckToUpdate } from "./model/ydoc";
import { SlideView } from "./render/SlideView";
import "./formats";
import "./slides.css";

function TemplateThumb({ build }: { build: () => import("./model/types").Deck }) {
  // The sample text follows the active language.
  const locale = useLocale();
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const deck = useMemo(build, [build, locale]);
  const s = deck.slides[0];
  return <span className="sl-tpl-thumb">{s && <SlideView slide={s} theme={deck.theme} size={deck.size} width={130} mode="thumb" />}</span>;
}

function Home() {
  const t = useT();
  const templates: OfficeTemplate[] = useMemo(
    () =>
      TEMPLATES.map((tpl) => ({
        id: tpl.id,
        name: t(tpl.nameKey),
        title: tpl.id === "blank" ? t("home.untitled") : t(tpl.nameKey),
        thumb: <TemplateThumb build={tpl.build} />,
        build: async () => {
          const deck = tpl.build();
          return { update: deckToUpdate(deck), preview: deckText(deck).slice(0, 1200) };
        },
      })),
    [t],
  );
  return <OfficeHome kind="slides" app="slides" templates={templates} accept=".pptx,.ppsx,.potx" />;
}

function EditorRoute() {
  const { id = "" } = useParams();
  return <SlidesEditor key={id} id={id} />;
}

export default function SlidesApp() {
  return (
    <Routes>
      <Route index element={<Home />} />
      <Route path=":id/present" element={<PresentPage />} />
      <Route path=":id" element={<EditorRoute />} />
    </Routes>
  );
}
