// La presentación viva sobre Yjs. Estructura del Y.Doc (tipos de primer nivel, para que dos clientes que
// empiezan a la vez no creen copias distintas):
//
//   meta   : Y.Map   { format, version, size, theme (objeto) }
//   slides : Y.Array<Y.Map>  cada diapositiva:
//            { id, layout, skipped, section, background, transition,
//              notes: Y.Text, elements: Y.Array<Y.Map> }
//            cada elemento: los campos de `SlideElement` como valores planos, salvo `text` (Y.Text con
//            formato delta). El orden de apilado es el campo `z`, no la posición en el array, así que
//            subir o bajar un elemento no obliga a moverlo (Yjs no sabe mover).
import * as Y from "yjs";
import { relayout, newSlide } from "./layouts";
import { ensureTrailingNewline } from "./richtext";
import { DEFAULT_THEME } from "./themes";
import { uid, type Deck, type Delta, type LayoutId, type PageSize, type Slide, type SlideElement, type Theme } from "./types";

/** Origen de las transacciones locales: lo que deshace el UndoManager. */
export const LOCAL = { local: true };
/** Origen de cambios locales que no se deben poder deshacer (p. ej. la carga inicial). */
export const SEED = { seed: true };

type YEl = Y.Map<unknown>;
type YSlide = Y.Map<unknown>;

const SLIDE_PLAIN = ["id", "layout", "skipped", "section", "background", "transition"] as const;

export function elementToY(el: SlideElement): YEl {
  const m = new Y.Map<unknown>();
  // (`m.has` no sirve aquí: un Y.Map aún sin integrar guarda sus valores aparte.)
  let hasText = false;
  for (const [k, v] of Object.entries(el)) {
    if (v === undefined) continue;
    if (k === "text") {
      const t = new Y.Text();
      t.applyDelta(ensureTrailingNewline(structuredClone(v as Delta)));
      m.set("text", t);
      hasText = true;
    } else m.set(k, structuredClone(v));
  }
  if ((el.type === "text" || el.type === "shape") && !hasText) {
    const t = new Y.Text();
    t.insert(0, "\n");
    m.set("text", t);
  }
  return m;
}

export function slideToY(s: Slide): YSlide {
  const m = new Y.Map<unknown>();
  for (const k of SLIDE_PLAIN) if (s[k] !== undefined) m.set(k, structuredClone(s[k]));
  const notes = new Y.Text();
  if (s.notes) notes.insert(0, s.notes);
  m.set("notes", notes);
  const els = new Y.Array<YEl>();
  els.push(s.elements.map(elementToY));
  m.set("elements", els);
  return m;
}

function cleanDelta(d: unknown[]): Delta {
  return (d as { insert: unknown; attributes?: Record<string, unknown> }[])
    .filter((op) => typeof op.insert === "string")
    .map((op) => {
      const attrs = op.attributes ? Object.fromEntries(Object.entries(op.attributes).filter(([, v]) => v !== null && v !== undefined)) : null;
      return attrs && Object.keys(attrs).length ? { insert: op.insert as string, attributes: attrs } : { insert: op.insert as string };
    });
}

export function yToElement(m: YEl): SlideElement {
  const out: Record<string, unknown> = {};
  m.forEach((v, k) => {
    out[k] = v instanceof Y.Text ? cleanDelta(v.toDelta()) : v;
  });
  return out as SlideElement;
}

export function yToSlide(m: YSlide): Slide {
  const els = m.get("elements") as Y.Array<YEl> | undefined;
  const notes = m.get("notes");
  return {
    id: String(m.get("id") ?? ""),
    layout: (m.get("layout") as LayoutId) ?? "blank",
    skipped: !!m.get("skipped"),
    section: (m.get("section") as string | null) ?? null,
    background: (m.get("background") as Slide["background"]) ?? null,
    transition: (m.get("transition") as Slide["transition"]) ?? null,
    notes: notes instanceof Y.Text ? notes.toString() : "",
    elements: els ? els.toArray().map(yToElement) : [],
  };
}

export function isSeeded(doc: Y.Doc): boolean {
  const f = doc.getMap("meta").get("format");
  // «orbita-slides»: presentaciones creadas antes de llamarse RustMail.
  return f === "rustmail-slides" || f === "orbita-slides";
}

/** Rellena un Y.Doc vacío con una presentación. */
export function seedDoc(doc: Y.Doc, deck: Deck, origin: unknown = SEED) {
  doc.transact(() => {
    const meta = doc.getMap("meta");
    meta.set("format", "rustmail-slides");
    meta.set("version", 1);
    meta.set("size", deck.size);
    meta.set("theme", structuredClone(deck.theme));
    const slides = doc.getArray<YSlide>("slides");
    if (slides.length) slides.delete(0, slides.length);
    slides.push(deck.slides.map(slideToY));
  }, origin);
}

export function docToDeck(doc: Y.Doc): Deck {
  const meta = doc.getMap("meta");
  return {
    format: "rustmail-slides",
    version: 1,
    size: (meta.get("size") as PageSize) ?? "16:9",
    theme: (meta.get("theme") as Theme) ?? DEFAULT_THEME,
    slides: doc.getArray<YSlide>("slides").toArray().map(yToSlide),
  };
}

export function deckToUpdate(deck: Deck): Uint8Array {
  const doc = new Y.Doc();
  seedDoc(doc, deck);
  return Y.encodeStateAsUpdate(doc);
}

/** Copia profunda de un elemento con id nuevo (duplicar, pegar). */
export function cloneElement(el: SlideElement, dx = 0, dy = 0, keepGroup = false): SlideElement {
  const c = structuredClone(el);
  c.id = uid("e");
  c.x += dx;
  c.y += dy;
  if (!keepGroup) c.group = null;
  return c;
}

export function cloneSlide(s: Slide): Slide {
  const groups = new Map<string, string>();
  const c = structuredClone(s);
  c.id = uid("s");
  c.section = null;
  c.elements = c.elements.map((e) => {
    const n = { ...e, id: uid("e") };
    if (e.group) {
      if (!groups.has(e.group)) groups.set(e.group, uid("g"));
      n.group = groups.get(e.group)!;
    }
    return n;
  });
  return c;
}

type Listener = () => void;

/**
 * Envoltorio del Y.Doc para la interfaz: instantánea en JSON (con caché por diapositiva, para que React
 * solo repinte lo que cambia), mutaciones en transacciones locales y deshacer/rehacer.
 */
export class DeckStore {
  readonly doc: Y.Doc;
  readonly meta: Y.Map<unknown>;
  readonly slides: Y.Array<YSlide>;
  readonly undo: Y.UndoManager;
  private cache = new WeakMap<YSlide, Slide>();
  private snapshot: Deck | null = null;
  private listeners = new Set<Listener>();
  private scheduled = false;

  constructor(doc: Y.Doc) {
    this.doc = doc;
    this.meta = doc.getMap("meta");
    this.slides = doc.getArray<YSlide>("slides");
    this.undo = new Y.UndoManager([this.meta, this.slides], { trackedOrigins: new Set([LOCAL]), captureTimeout: 600 });
    this.meta.observe(() => this.invalidate());
    this.slides.observeDeep((events) => {
      for (const ev of events) {
        let t: Y.AbstractType<unknown> | null = ev.target as Y.AbstractType<unknown>;
        while (t && t._item && t._item.parent !== this.slides) t = t._item.parent as Y.AbstractType<unknown>;
        if (t && t instanceof Y.Map) this.cache.delete(t as YSlide);
      }
      this.invalidate();
    });
  }

  destroy() {
    this.undo.destroy();
    this.listeners.clear();
  }

  private invalidate() {
    this.snapshot = null;
    if (this.scheduled) return;
    this.scheduled = true;
    queueMicrotask(() => {
      this.scheduled = false;
      this.listeners.forEach((l) => l());
    });
  }

  subscribe = (l: Listener) => {
    this.listeners.add(l);
    return () => {
      this.listeners.delete(l);
    };
  };

  getDeck = (): Deck => {
    if (this.snapshot) return this.snapshot;
    const slides = this.slides.toArray().map((m) => {
      let s = this.cache.get(m);
      if (!s) {
        s = yToSlide(m);
        this.cache.set(m, s);
      }
      return s;
    });
    this.snapshot = {
      format: "rustmail-slides",
      version: 1,
      size: (this.meta.get("size") as PageSize) ?? "16:9",
      theme: (this.meta.get("theme") as Theme) ?? DEFAULT_THEME,
      slides,
    };
    return this.snapshot;
  };

  transact(fn: () => void) {
    this.doc.transact(fn, LOCAL);
  }

  // ---------- Búsquedas ----------

  slideIndex(id: string): number {
    return this.slides.toArray().findIndex((m) => m.get("id") === id);
  }
  ySlide(id: string): YSlide | null {
    return this.slides.toArray().find((m) => m.get("id") === id) ?? null;
  }
  yElements(slideId: string): Y.Array<YEl> | null {
    return (this.ySlide(slideId)?.get("elements") as Y.Array<YEl>) ?? null;
  }
  yElement(slideId: string, elId: string): YEl | null {
    return this.yElements(slideId)?.toArray().find((m) => m.get("id") === elId) ?? null;
  }
  text(slideId: string, elId: string): Y.Text | null {
    const t = this.yElement(slideId, elId)?.get("text");
    return t instanceof Y.Text ? t : null;
  }
  notes(slideId: string): Y.Text | null {
    const t = this.ySlide(slideId)?.get("notes");
    return t instanceof Y.Text ? t : null;
  }

  // ---------- Presentación ----------

  setTheme(theme: Theme) {
    this.transact(() => this.meta.set("theme", structuredClone(theme)));
  }

  /** Cambia el tamaño de página reescalando en vertical lo que hay en cada diapositiva. */
  setSize(size: PageSize) {
    const from = (this.meta.get("size") as PageSize) ?? "16:9";
    if (from === size) return;
    const k = (size === "4:3" ? 720 : 540) / (from === "4:3" ? 720 : 540);
    this.transact(() => {
      this.meta.set("size", size);
      for (const s of this.slides) {
        for (const e of (s.get("elements") as Y.Array<YEl>).toArray()) {
          e.set("y", Math.round((e.get("y") as number) * k));
          e.set("h", Math.round((e.get("h") as number) * k));
        }
      }
    });
  }

  // ---------- Diapositivas ----------

  insertSlides(index: number, slides: Slide[]) {
    this.transact(() => this.slides.insert(Math.max(0, Math.min(index, this.slides.length)), slides.map(slideToY)));
  }

  addSlide(layout: LayoutId, afterId?: string | null): string {
    const size = this.getDeck().size;
    const s = newSlide(layout, size);
    const idx = afterId ? this.slideIndex(afterId) + 1 : this.slides.length;
    this.insertSlides(idx, [s]);
    return s.id;
  }

  deleteSlides(ids: string[]) {
    this.transact(() => {
      for (const id of ids) {
        const i = this.slideIndex(id);
        if (i >= 0) {
          // La sección que empezaba aquí pasa a la siguiente diapositiva.
          const section = this.slides.get(i).get("section");
          if (section && i + 1 < this.slides.length && !this.slides.get(i + 1).get("section")) this.slides.get(i + 1).set("section", section);
          this.slides.delete(i, 1);
        }
      }
    });
  }

  duplicateSlides(ids: string[]): string[] {
    const deck = this.getDeck();
    const out: string[] = [];
    this.transact(() => {
      for (const id of ids) {
        const s = deck.slides.find((x) => x.id === id);
        if (!s) continue;
        const c = cloneSlide(s);
        out.push(c.id);
        this.slides.insert(this.slideIndex(id) + 1, [slideToY(c)]);
      }
    });
    return out;
  }

  /** Mueve diapositivas a la posición `to` (índice en la lista sin ellas). Yjs no mueve: copia y borra. */
  moveSlides(ids: string[], to: number) {
    const deck = this.getDeck();
    const moving = deck.slides.filter((s) => ids.includes(s.id));
    if (!moving.length) return;
    this.transact(() => {
      for (const s of moving) this.slides.delete(this.slideIndex(s.id), 1);
      this.slides.insert(Math.max(0, Math.min(to, this.slides.length)), moving.map(slideToY));
    });
  }

  setSlide(id: string, patch: Partial<Pick<Slide, "skipped" | "section" | "background" | "transition">>) {
    this.transact(() => {
      const m = this.ySlide(id);
      if (!m) return;
      for (const [k, v] of Object.entries(patch)) {
        if (v === undefined || v === null) m.delete(k);
        else m.set(k, structuredClone(v));
      }
    });
  }

  setSlidesProp(ids: string[], patch: Partial<Pick<Slide, "background" | "transition">>) {
    this.transact(() => ids.forEach((id) => this.setSlide(id, patch)));
  }

  applyLayout(id: string, layout: LayoutId) {
    const deck = this.getDeck();
    const s = deck.slides.find((x) => x.id === id);
    if (!s) return;
    const next = relayout(s, layout, deck.size);
    this.replaceSlideContent(id, next);
  }

  /** Sustituye el contenido de una diapositiva conservando su id y posición. */
  replaceSlideContent(id: string, next: Slide) {
    this.transact(() => {
      const m = this.ySlide(id);
      if (!m) return;
      m.set("layout", next.layout);
      const els = m.get("elements") as Y.Array<YEl>;
      els.delete(0, els.length);
      els.push(next.elements.map(elementToY));
      if (next.notes !== undefined) {
        const notes = m.get("notes") as Y.Text;
        if (notes.toString() !== next.notes) {
          notes.delete(0, notes.length);
          notes.insert(0, next.notes);
        }
      }
    });
  }

  // ---------- Elementos ----------

  maxZ(slideId: string): number {
    const els = this.yElements(slideId);
    return els ? els.toArray().reduce((z, m) => Math.max(z, (m.get("z") as number) ?? 0), 0) : 0;
  }

  addElements(slideId: string, els: SlideElement[]) {
    this.transact(() => {
      const arr = this.yElements(slideId);
      if (!arr) return;
      let z = this.maxZ(slideId);
      arr.push(els.map((e) => elementToY({ ...e, z: ++z })));
    });
  }

  /** Aplica cambios planos (no de texto) a varios elementos; `undefined`/`null` borra la clave. */
  updateElements(slideId: string, patches: Record<string, Partial<SlideElement>>) {
    this.transact(() => {
      const arr = this.yElements(slideId);
      if (!arr) return;
      for (const m of arr.toArray()) {
        const p = patches[m.get("id") as string];
        if (!p) continue;
        for (const [k, v] of Object.entries(p)) {
          if (k === "id" || k === "text") continue;
          if (v === undefined || v === null) m.delete(k);
          else if (m.get(k) !== v) m.set(k, typeof v === "object" ? structuredClone(v) : v);
        }
      }
    });
  }

  updateElement(slideId: string, id: string, patch: Partial<SlideElement>) {
    this.updateElements(slideId, { [id]: patch });
  }

  deleteElements(slideId: string, ids: string[]) {
    this.transact(() => {
      const arr = this.yElements(slideId);
      if (!arr) return;
      for (let i = arr.length - 1; i >= 0; i--) if (ids.includes(arr.get(i).get("id") as string)) arr.delete(i, 1);
    });
  }

  /** Sustituye el texto de un elemento por un delta. */
  setText(slideId: string, elId: string, delta: Delta) {
    this.transact(() => {
      const t = this.text(slideId, elId);
      if (!t) return;
      t.delete(0, t.length);
      t.applyDelta(ensureTrailingNewline(structuredClone(delta)));
    });
  }

  setNotes(slideId: string, notes: string) {
    this.transact(() => {
      const t = this.notes(slideId);
      if (!t) return;
      t.delete(0, t.length);
      t.insert(0, notes);
    });
  }

  /** Orden de apilado: «front», «back», «forward», «backward». */
  reorder(slideId: string, ids: string[], how: "front" | "back" | "forward" | "backward") {
    const slide = this.getDeck().slides.find((s) => s.id === slideId);
    if (!slide) return;
    const sorted = [...slide.elements].sort((a, b) => a.z - b.z).map((e) => e.id);
    const sel = sorted.filter((id) => ids.includes(id));
    let rest = sorted.filter((id) => !ids.includes(id));
    let order: string[];
    if (how === "front") order = [...rest, ...sel];
    else if (how === "back") order = [...sel, ...rest];
    else {
      order = [...sorted];
      const step = how === "forward" ? 1 : -1;
      const list = how === "forward" ? [...sel].reverse() : sel;
      for (const id of list) {
        const i = order.indexOf(id);
        const j = i + step;
        if (j < 0 || j >= order.length || ids.includes(order[j])) continue;
        [order[i], order[j]] = [order[j], order[i]];
      }
      rest = [];
    }
    const patches: Record<string, Partial<SlideElement>> = {};
    order.forEach((id, i) => (patches[id] = { z: i + 1 }));
    this.updateElements(slideId, patches);
  }
}

export function emptyDoc(): Y.Doc {
  return new Y.Doc();
}
