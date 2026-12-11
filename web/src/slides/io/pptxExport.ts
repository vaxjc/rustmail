// Exportación a .pptx con pptxgenjs (MIT). Después se retoca el ZIP con JSZip para añadir lo que
// pptxgenjs no sabe escribir (transiciones).
//
// Se conserva: tamaño de página, fondos (color, imagen; los degradados como imagen), cuadros de texto
// con formato (negrita, cursiva, subrayado, tachado, color, tamaño, fuente, enlaces, alineación, viñetas,
// numeración, sangría, interlineado), formas con relleno, borde y texto, líneas con flechas, imágenes,
// tablas, gráficos (barras, líneas, circular), notas del orador, diapositivas ocultas, secciones y
// transiciones (fundido y deslizar). Se pierde: animaciones; los vídeos quedan como enlace.
import PptxGenJS from "pptxgenjs";
import JSZip from "jszip";
import { paragraphs } from "../model/richtext";
import { firstFont, resolveColor, resolveFont } from "../model/themes";
import { SLIDE_W, slideHeight, type Background, type Deck, type ShapeKind, type SlideElement, type TextStyle, type Theme, type Delta } from "../model/types";
import { listMarkers } from "../render/style";
import { seriesColors } from "../render/Chart";
import { videoInfo } from "../render/SlideView";

/** Imagen del modelo → data URL (o null si no se puede leer). */
export type ImageResolver = (src: string) => Promise<string | null>;

const IN = (u: number) => u / 96;
const hex = (c: string) => {
  const h = c.replace("#", "").trim();
  if (/^[0-9a-f]{3}$/i.test(h)) return h.split("").map((x) => x + x).join("").toUpperCase();
  return /^[0-9a-f]{6}$/i.test(h) ? h.toUpperCase() : "000000";
};
const col = (c: string | null | undefined, theme: Theme, fb = "#000000") => hex(resolveColor(c ?? fb, theme, fb));

const SHAPE_MAP: Record<ShapeKind, string> = {
  rect: "rect",
  rounded: "roundRect",
  ellipse: "ellipse",
  triangle: "triangle",
  diamond: "diamond",
  arrow: "rightArrow",
  star: "star5",
  callout: "wedgeRoundRectCallout",
  line: "line",
};

type TextRun = { text: string; options: Record<string, unknown> };

/** Párrafos del modelo → trozos de texto de pptxgenjs. */
export function textRuns(delta: Delta, base: TextStyle & { placeholder?: string | null }, theme: Theme): TextRun[] {
  const ps = paragraphs(delta);
  const marks = listMarkers(ps);
  const out: TextRun[] = [];
  const heading = base.font === "heading" || (!base.font && base.placeholder === "title");
  const baseFont = firstFont(resolveFont(base.font, theme, heading ? "heading" : "body"));
  ps.forEach((p, i) => {
    const last = i === ps.length - 1;
    const para: Record<string, unknown> = {
      align: p.attrs.align ?? "left",
      ...(p.attrs.spacing ? { lineSpacingMultiple: p.attrs.spacing } : {}),
      ...(p.attrs.indent ? { indentLevel: p.attrs.indent } : {}),
    };
    if (p.attrs.list === "bullet") para.bullet = { characterCode: bulletCode(marks[i]) };
    else if (p.attrs.list === "ordered") para.bullet = { type: "number", style: (p.attrs.indent ?? 0) % 2 === 1 ? "alphaLcPeriod" : "arabicPeriod" };
    const runs = p.runs.length ? p.runs : [{ text: "", attrs: {} }];
    runs.forEach((r, j) => {
      const a = r.attrs;
      const o: Record<string, unknown> = {
        ...para,
        fontFace: a.font ? firstFont(resolveFont(a.font, theme)) : baseFont,
        fontSize: a.size ?? base.fontSize ?? 18,
        color: col(a.color ?? base.color ?? "$text", theme),
        bold: a.b ?? (base.bold || undefined),
        italic: a.i || undefined,
        underline: a.u ? { style: "sng" } : undefined,
        strike: a.s ? "sngStrike" : undefined,
        hyperlink: a.link ? { url: a.link } : undefined,
      };
      if (j === runs.length - 1 && !last) o.breakLine = true;
      out.push({ text: r.text, options: o });
    });
  });
  return out;
}

const bulletCode = (m: string) => (m === "◦" ? "25E6" : m === "▪" ? "25AA" : "2022");

async function gradientPng(from: string, to: string, angle: number, w: number, h: number): Promise<string | null> {
  if (typeof document === "undefined") return null;
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const ctx = c.getContext("2d");
  if (!ctx) return null;
  // Ángulo CSS: 0° = hacia arriba, 90° = hacia la derecha.
  const a = ((angle - 90) * Math.PI) / 180;
  const len = Math.abs(w * Math.cos(a)) + Math.abs(h * Math.sin(a));
  const cx = w / 2;
  const cy = h / 2;
  const g = ctx.createLinearGradient(cx - (Math.cos(a) * len) / 2, cy - (Math.sin(a) * len) / 2, cx + (Math.cos(a) * len) / 2, cy + (Math.sin(a) * len) / 2);
  g.addColorStop(0, from);
  g.addColorStop(1, to);
  ctx.fillStyle = g;
  ctx.fillRect(0, 0, w, h);
  return c.toDataURL("image/png");
}

async function background(bg: Background | null | undefined, theme: Theme, H: number, images: ImageResolver): Promise<Record<string, unknown>> {
  const b = bg ?? theme.background ?? { kind: "color", color: "$bg" };
  if (b.kind === "color") return { color: col(b.color, theme, theme.colors.bg) };
  if (b.kind === "gradient") {
    const from = resolveColor(b.from, theme);
    const png = await gradientPng(from, resolveColor(b.to, theme), b.angle, 960, Math.round(H));
    return png ? { data: png } : { color: hex(from) };
  }
  const data = await images(b.src);
  return data ? { data } : { color: col("$bg", theme) };
}

/** pptxgenjs quiere «image/png;base64,…» sin el prefijo «data:». */
const pgData = (dataUrl: string) => dataUrl.replace(/^data:/, "");

export async function exportPptx(deck: Deck, title: string, images: ImageResolver): Promise<Blob> {
  const pptx = new PptxGenJS();
  const H = slideHeight(deck.size);
  pptx.defineLayout({ name: "RUSTMAIL", width: IN(SLIDE_W), height: IN(H) });
  pptx.layout = "RUSTMAIL";
  pptx.title = title;
  pptx.company = "RustMail";
  const theme = deck.theme;
  pptx.theme = { headFontFace: firstFont(theme.fonts.heading), bodyFontFace: firstFont(theme.fonts.body) };
  const sections = deck.slides.some((s) => s.section);
  let currentSection: string | null = null;
  if (sections && !deck.slides[0]?.section) {
    currentSection = "Sin título";
    pptx.addSection({ title: currentSection });
  }

  for (const s of deck.slides) {
    if (s.section) {
      currentSection = s.section;
      pptx.addSection({ title: s.section });
    }
    const slide = pptx.addSlide(currentSection ? { sectionTitle: currentSection } : undefined);
    slide.background = (await background(s.background, theme, H, images)) as PptxGenJS.BackgroundProps;
    if (s.skipped) slide.hidden = true;
    const els = [...s.elements].sort((a, b) => a.z - b.z);
    for (const el of els) await addElement(pptx, slide, el, theme, images);
    if (s.notes.trim()) slide.addNotes(s.notes);
  }

  const blob = (await pptx.write({ outputType: "blob" })) as Blob;
  return addTransitions(blob, deck);
}

function box(el: SlideElement) {
  return { x: IN(el.x), y: IN(el.y), w: IN(Math.max(el.w, 0)), h: IN(Math.max(el.h, 0)), rotate: el.rot || undefined };
}

async function addElement(pptx: PptxGenJS, slide: PptxGenJS.Slide, el: SlideElement, theme: Theme, images: ImageResolver) {
  const transparency = el.opacity !== undefined && el.opacity < 1 ? Math.round((1 - el.opacity) * 100) : undefined;
  switch (el.type) {
    case "text": {
      const runs = textRuns(el.text, el, theme);
      slide.addText(runs as PptxGenJS.TextProps[], {
        ...box(el),
        valign: el.valign ?? "top",
        margin: [3.6, 7.2, 3.6, 7.2],
        fill: el.fill ? { color: col(el.fill, theme), transparency } : undefined,
        line: el.stroke ? { color: col(el.stroke, theme), width: el.strokeWidth || 1 } : undefined,
        fit: "none",
        isTextBox: true,
        objectName: el.placeholder ? `rustmail:${el.placeholder}` : undefined,
      } as PptxGenJS.TextPropsOptions);
      return;
    }
    case "shape": {
      const shape = SHAPE_MAP[el.shape] as PptxGenJS.ShapeType;
      const line = el.stroke
        ? {
            color: col(el.stroke, theme),
            width: el.strokeWidth || 1,
            dashType: el.dash === "dash" ? "dash" : el.dash === "dot" ? "sysDot" : "solid",
            beginArrowType: el.startArrow ? "triangle" : undefined,
            endArrowType: el.endArrow ? "triangle" : undefined,
          }
        : undefined;
      const opts = {
        ...box(el),
        fill: el.fill ? { color: col(el.fill, theme), transparency } : undefined,
        line: line as PptxGenJS.ShapeLineProps | undefined,
        flipH: el.flipH || undefined,
        flipV: el.flipV || undefined,
        rectRadius: el.shape === "rounded" ? 0.16 : undefined,
      };
      if (el.shape === "line") {
        slide.addShape(shape, opts as PptxGenJS.ShapeProps);
        return;
      }
      const hasText = el.text.some((op) => op.insert.trim());
      if (hasText) slide.addText(textRuns(el.text, el, theme) as PptxGenJS.TextProps[], { ...opts, shape, valign: el.valign ?? "middle", margin: [3.6, 7.2, 3.6, 7.2] } as PptxGenJS.TextPropsOptions);
      else slide.addShape(shape, opts as PptxGenJS.ShapeProps);
      return;
    }
    case "image": {
      if (!el.src) return;
      const data = await images(el.src);
      if (!data) return;
      const b = box(el);
      slide.addImage({
        data: pgData(data),
        ...b,
        altText: el.alt,
        rounding: false,
        transparency,
        ...(el.fit === "contain" || el.fit === "cover" || el.fit === undefined ? { sizing: { type: el.fit === "contain" ? "contain" : "cover", w: b.w, h: b.h } } : {}),
      } as PptxGenJS.ImageProps);
      return;
    }
    case "table": {
      const rows: PptxGenJS.TableRow[] = [];
      for (let r = 0; r < el.rows; r++) {
        const row: PptxGenJS.TableCell[] = [];
        for (let c = 0; c < el.cols; c++) {
          const head = el.header && r === 0;
          row.push({
            text: el.cells[`${r}:${c}`] ?? "",
            options: {
              bold: head || undefined,
              color: head ? "FFFFFF" : col("$text", theme),
              fill: head ? { color: col(el.headerFill, theme) } : el.banded && r > 0 && r % 2 === 0 ? { color: col("$surface", theme) } : undefined,
            },
          });
        }
        rows.push(row);
      }
      const b = box(el);
      slide.addTable(rows, {
        x: b.x,
        y: b.y,
        w: b.w,
        h: b.h,
        fontSize: el.fontSize,
        fontFace: firstFont(theme.fonts.body),
        border: { type: "solid", pt: 1, color: col(el.borderColor, theme) },
        colW: Array.from({ length: el.cols }, () => b.w / el.cols),
        valign: "middle",
      });
      return;
    }
    case "chart": {
      const type = el.chart === "bar" ? pptx.ChartType.bar : el.chart === "line" ? pptx.ChartType.line : pptx.ChartType.pie;
      const series = el.chart === "pie" ? el.data.series.slice(0, 1) : el.data.series;
      const data = series.map((s) => ({ name: s.name, labels: el.data.labels, values: el.data.labels.map((_, i) => Number(s.values[i]) || 0) }));
      slide.addChart(type, data, {
        ...box(el),
        showLegend: el.legend !== false,
        legendPos: "b",
        showTitle: !!el.title,
        title: el.title,
        chartColors: seriesColors(theme).map(hex),
        barDir: "col",
        barGrouping: "clustered",
        catAxisLabelColor: col("$text", theme),
        valAxisLabelColor: col("$muted", theme),
        legendColor: col("$text", theme),
        titleColor: col("$text", theme),
        showPercent: el.chart === "pie",
      } as PptxGenJS.IChartOpts);
      return;
    }
    case "video": {
      const info = videoInfo(el.url);
      slide.addText([{ text: `▶ ${info.label}`, options: { hyperlink: el.url ? { url: info.href } : undefined, color: "FFFFFF", fontSize: 20, bold: true } }], {
        ...box(el),
        fill: { color: "111111" },
        align: "center",
        valign: "middle",
      });
      return;
    }
  }
}

/** Añade `<p:transition>` a las diapositivas que la tienen (pptxgenjs no lo hace). */
async function addTransitions(blob: Blob, deck: Deck): Promise<Blob> {
  if (!deck.slides.some((s) => s.transition && s.transition.type !== "none")) return new Blob([blob], { type: PPTX_MIME });
  const zip = await JSZip.loadAsync(await blob.arrayBuffer());
  for (let i = 0; i < deck.slides.length; i++) {
    const t = deck.slides[i].transition;
    if (!t || t.type === "none") continue;
    const path = `ppt/slides/slide${i + 1}.xml`;
    const f = zip.file(path);
    if (!f) continue;
    let xml = await f.async("string");
    const spd = t.duration <= 0.5 ? "fast" : t.duration <= 1 ? "med" : "slow";
    const tag = `<p:transition spd="${spd}">${t.type === "fade" ? "<p:fade/>" : '<p:push dir="u"/>'}</p:transition>`;
    if (xml.includes("<p:timing")) xml = xml.replace("<p:timing", `${tag}<p:timing`);
    else xml = xml.replace("</p:sld>", `${tag}</p:sld>`);
    zip.file(path, xml);
  }
  return zip.generateAsync({ type: "blob", mimeType: PPTX_MIME });
}

const PPTX_MIME = "application/vnd.openxmlformats-officedocument.presentationml.presentation";
