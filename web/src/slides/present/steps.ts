// Pasos de una presentación: diapositivas visibles y, dentro de cada una, los clics de las animaciones.
import type { Deck, Slide, SlideElement } from "../model/types";

export type ElementStep = { step: number; delay: number; type: NonNullable<SlideElement["anim"]>["type"]; duration: number };

/**
 * Cada animación «al hacer clic» abre un paso nuevo; «después de la anterior» va en el mismo paso que la
 * anterior, con retraso. Las que van «después» sin ninguna antes se ven al entrar (paso 0).
 */
export function slideSteps(slide: Slide): { count: number; map: Record<string, ElementStep> } {
  const anims = slide.elements.filter((e) => e.anim).sort((a, b) => a.anim!.order - b.anim!.order || a.z - b.z);
  const map: Record<string, ElementStep> = {};
  let step = 0;
  let delay = 0;
  for (const e of anims) {
    const a = e.anim!;
    const duration = a.duration ?? 0.5;
    if (a.trigger === "click") {
      step++;
      delay = 0;
    } else delay += 1;
    map[e.id] = { step, delay: delay * duration, type: a.type, duration };
  }
  return { count: step, map };
}

/** Índices de las diapositivas que se presentan (las ocultas se saltan). */
export function visibleSlides(deck: Deck): number[] {
  const out: number[] = [];
  deck.slides.forEach((s, i) => !s.skipped && out.push(i));
  return out;
}

export type Pos = { index: number; step: number };

export function next(deck: Deck, p: Pos): Pos | null {
  const s = deck.slides[p.index];
  if (s && p.step < slideSteps(s).count) return { index: p.index, step: p.step + 1 };
  for (let i = p.index + 1; i < deck.slides.length; i++) if (!deck.slides[i].skipped) return { index: i, step: 0 };
  return null;
}

export function prev(deck: Deck, p: Pos): Pos | null {
  if (p.step > 0) return { index: p.index, step: p.step - 1 };
  for (let i = p.index - 1; i >= 0; i--) if (!deck.slides[i].skipped) return { index: i, step: slideSteps(deck.slides[i]).count };
  return null;
}

/** Primera diapositiva visible a partir de `i` (o la última visible). */
export function firstVisibleFrom(deck: Deck, i: number): number {
  for (let k = Math.max(0, i); k < deck.slides.length; k++) if (!deck.slides[k].skipped) return k;
  const vis = visibleSlides(deck);
  return vis[vis.length - 1] ?? 0;
}
