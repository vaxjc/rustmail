// Ida y vuelta .pptx: exportar una presentación de ejemplo con pptxgenjs e importarla con el lector
// propio debe conservar textos, formato básico, formas, tablas, gráficos, imágenes, fondos, notas,
// secciones, diapositivas ocultas y transiciones.
import { describe, expect, it } from "vitest";
import { exportPptx } from "../io/pptxExport";
import { importPptx } from "../io/pptxImport";
import { deckFromOutline } from "../model/layouts";
import { paragraphs, plainText } from "../model/richtext";
import { themeById } from "../model/themes";
import { uid, type ChartElement, type Deck, type ImageElement, type ShapeElement, type TableElement, type TextElement } from "../model/types";

const PNG =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAwS2OUAAAAABJRU5ErkJggg==";

function sampleDeck(): Deck {
  const deck = deckFromOutline(
    {
      title: "Plan anual",
      subtitle: "Equipo de producto",
      slides: [
        { title: "Objetivos", bullets: ["Crecer un 20 %", "Abrir dos mercados", "Mejorar la retención"], notes: "Hablar despacio." },
        { title: "Datos", bullets: [] , layout: "title-only" },
        { title: "Formas", layout: "title-only" },
        { title: "Anexo", bullets: ["Detalle"], notes: "Solo si hay tiempo." },
      ],
    },
    themeById("rustmail"),
  );
  const [cover, objetivos, datos, formas, anexo] = deck.slides;
  // Formato en el título de la portada.
  const t = cover.elements.find((e) => e.placeholder === "title") as TextElement;
  t.text = [{ insert: "Plan " }, { insert: "anual", attributes: { b: true, i: true, color: "#e0556b" } }, { insert: "\n", attributes: { align: "center" } }];
  cover.background = { kind: "color", color: "#fdf6e3" };
  objetivos.transition = { type: "fade", duration: 0.7 };
  // Tabla y gráfico.
  datos.elements.push(
    { id: uid("e"), type: "table", rows: 2, cols: 3, cells: { "0:0": "Región", "0:1": "T1", "0:2": "T2", "1:0": "Norte", "1:1": "12", "1:2": "15" }, header: true, fontSize: 14, headerFill: "$accent1", borderColor: "$muted", x: 60, y: 140, w: 400, h: 80, rot: 0, z: 5 } as TableElement,
    { id: uid("e"), type: "chart", chart: "bar", data: { labels: ["T1", "T2", "T3"], series: [{ name: "Ventas", values: [10, 14, 9] }] }, legend: true, x: 500, y: 140, w: 400, h: 300, rot: 0, z: 6 } as ChartElement,
  );
  datos.transition = { type: "slide", duration: 0.7 };
  // Formas, línea con flecha e imagen.
  formas.elements.push(
    { id: uid("e"), type: "shape", shape: "ellipse", fill: "#14a38b", stroke: null, strokeWidth: 0, text: [{ insert: "Centro\n" }], x: 80, y: 150, w: 200, h: 120, rot: 0, z: 5 } as ShapeElement,
    { id: uid("e"), type: "shape", shape: "rounded", fill: "#4f5bd5", stroke: "#1b1f3b", strokeWidth: 2, text: [{ insert: "\n" }], x: 320, y: 150, w: 200, h: 120, rot: 15, z: 6 } as ShapeElement,
    { id: uid("e"), type: "shape", shape: "line", fill: null, stroke: "#000000", strokeWidth: 3, endArrow: true, text: [{ insert: "\n" }], x: 560, y: 160, w: 200, h: 100, rot: 0, z: 7 } as ShapeElement,
    { id: uid("e"), type: "image", src: PNG, x: 600, y: 300, w: 120, h: 120, rot: 0, z: 8, fit: "fill" } as ImageElement,
  );
  anexo.skipped = true;
  anexo.section = "Material extra";
  return deck;
}

describe("pptx", () => {
  it("exportar e importar conserva el contenido", async () => {
    const deck = sampleDeck();
    const blob = await exportPptx(deck, "Plan anual", async (src) => (src.startsWith("data:") ? src : null));
    expect(blob.size).toBeGreaterThan(5000);
    const { deck: back, warnings } = await importPptx(await blob.arrayBuffer());
    expect(back.size).toBe("16:9");
    expect(back.slides).toHaveLength(deck.slides.length);

    // Títulos y notas.
    const titleOf = (i: number) => plainText((back.slides[i].elements.find((e) => e.placeholder === "title") as TextElement | undefined)?.text ?? [{ insert: "\n" }]);
    expect(titleOf(0)).toBe("Plan anual");
    expect(titleOf(1)).toBe("Objetivos");
    expect(back.slides[1].notes).toBe("Hablar despacio.");
    expect(back.slides[4].notes).toBe("Solo si hay tiempo.");

    // Formato de carácter y alineación del título de la portada.
    const coverTitle = back.slides[0].elements.find((e) => e.placeholder === "title") as TextElement;
    const bold = coverTitle.text.find((op) => op.insert === "anual");
    expect(bold?.attributes).toMatchObject({ b: true, i: true, color: "#e0556b" });
    expect(paragraphs(coverTitle.text)[0].attrs.align).toBe("center");
    expect(back.slides[0].background).toEqual({ kind: "color", color: "#fdf6e3" });

    // Viñetas.
    const body = back.slides[1].elements.find((e) => e.placeholder === "body") as TextElement;
    expect(plainText(body.text)).toBe("Crecer un 20 %\nAbrir dos mercados\nMejorar la retención");
    expect(paragraphs(body.text).every((p) => p.attrs.list === "bullet")).toBe(true);
    expect(back.slides[1].layout).toBe("title-body");

    // Tabla y gráfico.
    const table = back.slides[2].elements.find((e) => e.type === "table") as TableElement;
    expect(table).toMatchObject({ rows: 2, cols: 3 });
    expect(table.cells).toMatchObject({ "0:0": "Región", "1:0": "Norte", "1:2": "15" });
    const chart = back.slides[2].elements.find((e) => e.type === "chart") as ChartElement;
    expect(chart.chart).toBe("bar");
    expect(chart.data.labels).toEqual(["T1", "T2", "T3"]);
    expect(chart.data.series[0]).toEqual({ name: "Ventas", values: [10, 14, 9] });

    // Formas, línea con flecha e imagen (posiciones en píxeles de la diapositiva).
    const shapes = back.slides[3].elements.filter((e) => e.type === "shape") as ShapeElement[];
    const ellipse = shapes.find((s) => s.shape === "ellipse")!;
    expect(ellipse).toMatchObject({ fill: "#14a38b" });
    expect(Math.round(ellipse.x)).toBe(80);
    expect(Math.round(ellipse.w)).toBe(200);
    expect(plainText(ellipse.text)).toBe("Centro");
    const rounded = shapes.find((s) => s.shape === "rounded")!;
    expect(rounded.rot).toBe(15);
    expect(rounded.stroke).toBe("#1b1f3b");
    const line = shapes.find((s) => s.shape === "line")!;
    expect(line.endArrow).toBe(true);
    const img = back.slides[3].elements.find((e) => e.type === "image") as ImageElement;
    expect(img.src.startsWith("data:image/png;base64,")).toBe(true);

    // Oculta, sección y transiciones.
    expect(back.slides[4].skipped).toBe(true);
    expect(back.slides[4].section).toBe("Material extra");
    expect(back.slides[1].transition?.type).toBe("fade");
    expect(back.slides[2].transition?.type).toBe("slide");
    expect(back.slides[0].transition).toBeNull();
    expect(warnings).toEqual([]);
  }, 30_000);

  it("un archivo que no es pptx da un error claro", async () => {
    await expect(importPptx(new TextEncoder().encode("hola").buffer)).rejects.toThrow();
  });
});
