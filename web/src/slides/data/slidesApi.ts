// Client for /api/slides/... (Presentations AI) and AI status.
import { useEffect, useState } from "react";
import { req } from "../../api";
import type { LayoutId, Outline } from "../model/types";

export type AiOutlineSlide = { title: string; bullets: string[]; notes: string; layout: LayoutId };
export type AiOutline = { title: string; subtitle: string; slides: AiOutlineSlide[] };

export const slidesApi = {
  /** Presentation outline from a topic or a document (from Drive or pasted text). */
  outline: (p: { topic?: string; document_id?: string; text?: string; slides?: number; audience?: string }) => req<{ outline: AiOutline }>("POST", "/api/slides/ai/outline", p),
  /** Improves a slide's text: returns the same number of blocks, in the same order. */
  improve: (p: { blocks: { role: string; text: string }[]; instruction?: string; deck_title?: string }) => req<{ blocks: string[] }>("POST", "/api/slides/ai/improve", p),
  /** Speaker notes for a slide. */
  notes: (p: { slide_text: string; deck_title?: string; context?: string }) => req<{ notes: string }>("POST", "/api/slides/ai/notes", p),
};

type AiStatus = { available: boolean; features: { writing: boolean } };
let cached: Promise<AiStatus> | null = null;

/** Is writing help available? (Presentations AI depends on it). */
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
