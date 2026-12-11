// Cliente de /api/slides/... (IA de Presentaciones) y estado de la IA.
import { useEffect, useState } from "react";
import { req } from "../../api";
import type { LayoutId, Outline } from "../model/types";

export type AiOutlineSlide = { title: string; bullets: string[]; notes: string; layout: LayoutId };
export type AiOutline = { title: string; subtitle: string; slides: AiOutlineSlide[] };

export const slidesApi = {
  /** Esbozo de presentación a partir de un tema o de un documento (de Drive o texto pegado). */
  outline: (p: { topic?: string; document_id?: string; text?: string; slides?: number; audience?: string }) => req<{ outline: AiOutline }>("POST", "/api/slides/ai/outline", p),
  /** Mejora los textos de una diapositiva: devuelve el mismo número de bloques, en el mismo orden. */
  improve: (p: { blocks: { role: string; text: string }[]; instruction?: string; deck_title?: string }) => req<{ blocks: string[] }>("POST", "/api/slides/ai/improve", p),
  /** Notas del orador para una diapositiva. */
  notes: (p: { slide_text: string; deck_title?: string; context?: string }) => req<{ notes: string }>("POST", "/api/slides/ai/notes", p),
};

type AiStatus = { available: boolean; features: { writing: boolean } };
let cached: Promise<AiStatus> | null = null;

/** ¿Está disponible la ayuda para escribir? (la IA de Presentaciones depende de ella). */
export function useAiWriting(): boolean {
  const [on, setOn] = useState(false);
  useEffect(() => {
    if (!cached) cached = req<AiStatus>("GET", "/api/ai/status").catch(() => ({ available: false, features: { writing: false } }));
    let live = true;
    void cached.then((s) => live && setOn(!!s.available && !!s.features?.writing));
    return () => {
      live = false;
    };
  }, []);
  return on;
}

export function toOutline(o: AiOutline): Outline {
  return { title: o.title, subtitle: o.subtitle, slides: o.slides.map((s) => ({ title: s.title, bullets: s.bullets, notes: s.notes, layout: s.layout })) };
}
