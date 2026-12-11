// Presentaciones de RustMail: inicio (/slides), editor (/slides/:id) y presentación (/slides/:id/present).
// Se carga de forma diferida desde App.tsx.
import { useMemo } from "react";
import { Route, Routes, useParams } from "react-router-dom";
import { OfficeHome, type OfficeTemplate } from "../office";
import { PresentPage } from "./present/Present";
import { SlidesEditor } from "./editor/SlidesEditor";
import { deckText } from "./data/session";
import { TEMPLATES } from "./model/templates";
import { deckToUpdate } from "./model/ydoc";
import { SlideView } from "./render/SlideView";
import "./formats";
import "./slides.css";

function TemplateThumb({ build }: { build: () => import("./model/types").Deck }) {
  const deck = useMemo(build, [build]);
  const s = deck.slides[0];
  return <span className="sl-tpl-thumb">{s && <SlideView slide={s} theme={deck.theme} size={deck.size} width={130} mode="thumb" />}</span>;
}

function Home() {
  const templates: OfficeTemplate[] = useMemo(
    () =>
      TEMPLATES.map((t) => ({
        id: t.id,
        name: t.name,
        title: t.id === "blank" ? "Presentación sin título" : t.name,
        thumb: <TemplateThumb build={t.build} />,
        build: async () => {
          const deck = t.build();
          return { update: deckToUpdate(deck), preview: deckText(deck).slice(0, 1200) };
        },
      })),
    [],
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
