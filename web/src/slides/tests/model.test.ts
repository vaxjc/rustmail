// Modelo de Presentaciones: serialización Yjs, operaciones del DeckStore (con deshacer), texto con
// formato, cambio de diseño y pasos de la presentación.
import { describe, expect, it } from "vitest";
import * as Y from "yjs";
import { deckFromOutline, emptyDeck, newSlide, relayout } from "../model/layouts";
import { bulletsToDelta, fromParagraphs, paragraphs, plainText, plainToDelta } from "../model/richtext";
import { TEMPLATES } from "../model/templates";
import { applyFormat, insertText } from "../model/textops";
import { THEMES, themeById } from "../model/themes";
import type { Deck, Slide, TextElement } from "../model/types";
import { DeckStore, LOCAL, deckToUpdate, docToDeck, seedDoc } from "../model/ydoc";
import { next, prev, slideSteps, visibleSlides } from "../present/steps";

const flush = () => new Promise((r) => setTimeout(r, 0));

function sample(): Deck {
  const d = deckFromOutline(
    {
      title: "Informe",
      subtitle: "T4",
      slides: [
        { title: "Resultados", bullets: ["Ventas +18 %", "Margen estable"], notes: "Empezar por el dato." },
        { title: "Siguiente bloque" },
        { title: "Comparativa", bullets: ["A", "B", "C", "D", "E", "F", "G"] },
      ],
    },
    themeById("bosque"),
  );
  d.slides[1].background = { kind: "gradient", from: "#000000", to: "#ffffff", angle: 90 };
  d.slides[1].transition = { type: "fade", duration: 0.5 };
  d.slides[2].skipped = true;
  d.slides[2].section = "Anexo";
  return d;
}

describe("serialización Yjs", () => {
  it("ida y vuelta Deck → Y.Doc → Deck sin pérdidas", () => {
    const deck = sample();
    const doc = new Y.Doc();
    seedDoc(doc, deck);
    expect(docToDeck(doc)).toEqual(deck);
  });

  it("todas las plantillas se serializan y se vuelven a leer igual", () => {
    for (const t of TEMPLATES) {
      const deck = t.build();
      const doc = new Y.Doc();
      Y.applyUpdate(doc, deckToUpdate(deck));
      expect(docToDeck(doc), t.id).toEqual(deck);
      expect(deck.slides.length, t.id).toBeGreaterThan(0);
    }
  });

  it("dos clientes que editan a la vez convergen", () => {
    const a = new Y.Doc();
    const b = new Y.Doc();
    seedDoc(a, sample());
    Y.applyUpdate(b, Y.encodeStateAsUpdate(a));
    const sa = new DeckStore(a);
    const sb = new DeckStore(b);
    const first = sa.getDeck().slides[1];
    const title = first.elements.find((e) => e.placeholder === "title")!;
    sa.setText(first.id, title.id, plainToDelta("Resultados del año"));
    sb.addSlide("title-only", first.id);
    Y.applyUpdate(b, Y.encodeStateAsUpdate(a));
    Y.applyUpdate(a, Y.encodeStateAsUpdate(b));
    expect(docToDeck(a)).toEqual(docToDeck(b));
    expect(docToDeck(a).slides).toHaveLength(5);
  });
});

describe("DeckStore", () => {
  it("añadir, duplicar, mover, borrar y deshacer", async () => {
    const doc = new Y.Doc();
    seedDoc(doc, emptyDeck());
    const s = new DeckStore(doc);
    const first = s.getDeck().slides[0].id;
    const added = s.addSlide("title-body", first);
    s.undo.stopCapturing();
    expect(s.getDeck().slides.map((x) => x.id)).toEqual([first, added]);
    const [dup] = s.duplicateSlides([added]);
    s.undo.stopCapturing();
    expect(s.getDeck().slides).toHaveLength(3);
    expect(s.getDeck().slides[2].id).toBe(dup);
    s.moveSlides([dup], 0);
    s.undo.stopCapturing();
    expect(s.getDeck().slides[0].id).toBe(dup);
    s.deleteSlides([first]);
    s.undo.stopCapturing();
    expect(s.getDeck().slides.map((x) => x.id)).not.toContain(first);
    s.undo.undo();
    expect(s.getDeck().slides.map((x) => x.id)).toContain(first);
    // La vista se notifica una vez por tanda de cambios.
    let n = 0;
    s.subscribe(() => n++);
    s.setSlide(first, { skipped: true });
    s.setSlide(first, { section: "Uno" });
    await flush();
    expect(n).toBe(1);
    expect(s.getDeck().slides.find((x) => x.id === first)).toMatchObject({ skipped: true, section: "Uno" });
  });

  it("elementos: añadir, mover, orden de apilado y borrar", () => {
    const doc = new Y.Doc();
    seedDoc(doc, emptyDeck());
    const s = new DeckStore(doc);
    const sid = s.getDeck().slides[0].id;
    const [a, b] = s.getDeck().slides[0].elements;
    s.updateElements(sid, { [a.id]: { x: 10, y: 20 } });
    expect(s.getDeck().slides[0].elements.find((e) => e.id === a.id)).toMatchObject({ x: 10, y: 20 });
    s.reorder(sid, [a.id], "front");
    const els = s.getDeck().slides[0].elements;
    expect(els.find((e) => e.id === a.id)!.z).toBeGreaterThan(els.find((e) => e.id === b.id)!.z);
    s.deleteElements(sid, [b.id]);
    expect(s.getDeck().slides[0].elements.map((e) => e.id)).toEqual([a.id]);
  });

  it("cambiar el tema y el tamaño de página recoloca los marcadores", () => {
    const doc = new Y.Doc();
    seedDoc(doc, emptyDeck());
    const s = new DeckStore(doc);
    s.setTheme(THEMES[3]);
    s.setSize("4:3");
    const d = s.getDeck();
    expect(d.theme.id).toBe(THEMES[3].id);
    expect(d.size).toBe("4:3");
    for (const e of d.slides[0].elements) expect(e.y + e.h).toBeLessThanOrEqual(720);
  });
});

describe("texto con formato", () => {
  it("párrafos ↔ delta", () => {
    const d = bulletsToDelta(["Uno", "Dos"]);
    expect(plainText(d)).toBe("Uno\nDos");
    expect(paragraphs(d).map((p) => p.attrs.list)).toEqual(["bullet", "bullet"]);
    expect(fromParagraphs(paragraphs(d))).toEqual(d);
  });

  it("escribir tras una viñeta no hereda el formato de párrafo y el formato se aplica por tramos", () => {
    const doc = new Y.Doc();
    const t = doc.getText("t");
    t.applyDelta(bulletsToDelta(["Hola"]));
    insertText(t, 4, " mundo", { b: true });
    const delta = t.toDelta() as { insert: string; attributes?: Record<string, unknown> }[];
    expect(delta).toEqual([{ insert: "Hola" }, { insert: " mundo", attributes: { b: true } }, { insert: "\n", attributes: { list: "bullet" } }]);
    applyFormat(t, 0, t.length, { b: undefined, align: "center" });
    expect(t.toDelta()).toEqual([{ insert: "Hola mundo" }, { insert: "\n", attributes: { list: "bullet", align: "center" } }]);
  });

  it("deshacer agrupa la escritura local y no toca los cambios de otros", () => {
    const doc = new Y.Doc();
    seedDoc(doc, emptyDeck());
    const s = new DeckStore(doc);
    const sl = s.getDeck().slides[0];
    const title = sl.elements[0] as TextElement;
    const t = s.text(sl.id, title.id)!;
    doc.transact(() => insertText(t, 0, "Mío", {}), LOCAL);
    doc.transact(() => t.insert(t.length - 1, " (remoto)"), "remoto");
    s.undo.undo();
    expect(t.toString()).toBe(" (remoto)\n");
  });
});

describe("diseños", () => {
  it("cambiar de diseño conserva el texto de los marcadores", () => {
    const s: Slide = newSlide("title-body", "16:9");
    s.elements = s.elements.map((e) => (e.type === "text" ? { ...e, text: e.placeholder === "title" ? plainToDelta("Título") : bulletsToDelta(["a", "b"]) } : e));
    const two = relayout(s, "two-columns", "16:9");
    expect(two.elements.filter((e) => e.type === "text").map((e) => plainText((e as TextElement).text))).toEqual(["Título", "a\nb", ""]);
    const blank = relayout(two, "blank", "16:9");
    expect(blank.elements).toHaveLength(2);
    expect(blank.elements.every((e) => e.placeholder === null)).toBe(true);
  });
});

describe("pasos de la presentación", () => {
  it("animaciones al hacer clic y después de la anterior; las ocultas se saltan", () => {
    const deck = sample();
    const s = deck.slides[1];
    s.elements = [
      { ...(s.elements[0] as TextElement), anim: { type: "fade", trigger: "click", order: 1 } },
      { ...(s.elements[1] as TextElement), anim: { type: "fly", trigger: "after", order: 2 } },
    ];
    const st = slideSteps(s);
    expect(st.count).toBe(1);
    expect(st.map[s.elements[1].id]).toMatchObject({ step: 1, type: "fly" });
    expect(st.map[s.elements[1].id].delay).toBeGreaterThan(0);
    expect(visibleSlides(deck)).toEqual([0, 1, 3]);
    let p = { index: 1, step: 0 };
    p = next(deck, p)!;
    expect(p).toEqual({ index: 1, step: 1 });
    p = next(deck, p)!;
    expect(p).toEqual({ index: 3, step: 0 });
    expect(next(deck, p)).toBeNull();
    expect(prev(deck, p)).toEqual({ index: 1, step: 1 });
  });
});
