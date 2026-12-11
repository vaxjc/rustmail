// Importación de .pptx: se abre el ZIP con JSZip (usado bajo licencia MIT) y se traduce el XML de
// PresentationML a nuestro modelo con un lector propio.
//
// Se importa: tamaño de página, colores y fuentes del tema, fondos (color, degradado de dos colores,
// imagen; propios, del diseño o del patrón), cuadros de texto y marcadores (con formato de carácter,
// alineación, viñetas, numeración, sangría e interlineado), formas predefinidas habituales con relleno,
// borde y texto, conectores y líneas con flechas, imágenes, grupos (se aplanan conservando la
// posición), tablas (texto de las celdas), gráficos de barras, líneas y circulares (datos guardados en
// caché), notas del orador, diapositivas ocultas, secciones y transiciones (como fundido o deslizar).
// Se pierde: animaciones, recortes de imagen, degradados de más de dos colores, efectos (sombras,
// reflejos, 3D), formas libres y SmartArt (quedan como rectángulos o se omiten), WordArt, audio y vídeo
// incrustados, combinación de celdas, estilos de tabla, comentarios y la herencia completa de estilos de
// texto del patrón (se aplican tamaños razonables por tipo de marcador).
import JSZip from "jszip";
import { compact } from "../model/richtext";
import { DEFAULT_THEME } from "../model/themes";
import {
  SLIDE_W,
  slideHeight,
  uid,
  type Background,
  type ChartElement,
  type Deck,
  type Delta,
  type DeltaOp,
  type LayoutId,
  type PageSize,
  type Placeholder,
  type ShapeElement,
  type ShapeKind,
  type Slide,
  type SlideElement,
  type TextAttrs,
  type TextElement,
  type Theme,
} from "../model/types";
import { child, children, descendants, parseXml, type XNode } from "./xml";

export type ImportResult = { deck: Deck; warnings: string[] };

type Ctx = {
  zip: JSZip;
  kx: number;
  ky: number;
  scheme: Record<string, string>;
  theme: Theme;
  warnings: Set<string>;
  media: Map<string, string>;
};

const EMU_PT = 12700;

function dirname(p: string) {
  return p.slice(0, p.lastIndexOf("/") + 1);
}

function resolvePath(base: string, target: string): string {
  if (target.startsWith("/")) return target.slice(1);
  const parts = (dirname(base) + target).split("/");
  const out: string[] = [];
  for (const p of parts) {
    if (p === "..") out.pop();
    else if (p !== ".") out.push(p);
  }
  return out.join("/");
}

async function readXml(zip: JSZip, path: string): Promise<XNode | null> {
  const f = zip.file(path);
  if (!f) return null;
  return parseXml(await f.async("string"));
}

async function rels(zip: JSZip, path: string): Promise<Record<string, { target: string; type: string }>> {
  const relPath = `${dirname(path)}_rels/${path.slice(path.lastIndexOf("/") + 1)}.rels`;
  const x = await readXml(zip, relPath);
  const out: Record<string, { target: string; type: string }> = {};
  for (const r of children(x, "Relationship")) {
    out[r.attrs.Id] = { target: r.attrs.TargetMode === "External" ? r.attrs.Target : resolvePath(path, r.attrs.Target), type: r.attrs.Type ?? "" };
  }
  return out;
}

// ---------- Colores ----------

const SCHEME_ALIAS: Record<string, string> = { tx1: "dk1", bg1: "lt1", tx2: "dk2", bg2: "lt2" };

function clamp255(n: number) {
  return Math.max(0, Math.min(255, Math.round(n)));
}

function applyMods(hex: string, node: XNode): string {
  let r = parseInt(hex.slice(0, 2), 16);
  let g = parseInt(hex.slice(2, 4), 16);
  let b = parseInt(hex.slice(4, 6), 16);
  for (const m of node.children) {
    const v = Number(m.attrs.val ?? "100000") / 100000;
    if (m.name === "a:lumMod") [r, g, b] = [r * v, g * v, b * v];
    else if (m.name === "a:lumOff") [r, g, b] = [r + 255 * v, g + 255 * v, b + 255 * v];
    else if (m.name === "a:tint") [r, g, b] = [r + (255 - r) * (1 - v), g + (255 - g) * (1 - v), b + (255 - b) * (1 - v)];
    else if (m.name === "a:shade") [r, g, b] = [r * v, g * v, b * v];
  }
  return [r, g, b].map((x) => clamp255(x).toString(16).padStart(2, "0")).join("");
}

/** Color de un nodo que contiene `a:srgbClr`, `a:schemeClr`, `a:sysClr` o `a:prstClr`. */
function colorOf(n: XNode | null, ctx: Ctx): string | null {
  if (!n) return null;
  const c = n.children.find((x) => ["a:srgbClr", "a:schemeClr", "a:sysClr", "a:prstClr"].includes(x.name));
  if (!c) return null;
  let hex: string | null = null;
  if (c.name === "a:srgbClr") hex = c.attrs.val;
  else if (c.name === "a:sysClr") hex = c.attrs.lastClr ?? (c.attrs.val === "window" ? "FFFFFF" : "000000");
  else if (c.name === "a:schemeClr") {
    const key = SCHEME_ALIAS[c.attrs.val] ?? c.attrs.val;
    hex = ctx.scheme[key] ?? (key === "phClr" ? ctx.scheme.accent1 : null);
  } else if (c.name === "a:prstClr") hex = ({ black: "000000", white: "FFFFFF", red: "FF0000", blue: "0000FF", green: "008000", yellow: "FFFF00", gray: "808080" } as Record<string, string>)[c.attrs.val] ?? "000000";
  if (!hex || !/^[0-9a-f]{6}$/i.test(hex)) return null;
  return `#${applyMods(hex, c).toLowerCase()}`;
}

function fillOf(spPr: XNode | null, ctx: Ctx): string | null | undefined {
  if (!spPr) return undefined;
  if (child(spPr, "a:noFill")) return null;
  const solid = child(spPr, "a:solidFill");
  if (solid) return colorOf(solid, ctx);
  const grad = child(spPr, "a:gradFill");
  if (grad) return colorOf(child(grad, "a:gsLst/a:gs"), ctx);
  return undefined;
}

// ---------- Geometría ----------

type Xf = { x: number; y: number; w: number; h: number; rot: number; flipH: boolean; flipV: boolean };

function xfrmOf(n: XNode | null): Xf | null {
  if (!n) return null;
  const off = child(n, "a:off");
  const ext = child(n, "a:ext");
  if (!off || !ext) return null;
  return {
    x: Number(off.attrs.x ?? 0),
    y: Number(off.attrs.y ?? 0),
    w: Number(ext.attrs.cx ?? 0),
    h: Number(ext.attrs.cy ?? 0),
    rot: Number(n.attrs.rot ?? 0) / 60000,
    flipH: n.attrs.flipH === "1",
    flipV: n.attrs.flipV === "1",
  };
}

/** Transformación de un grupo: de coordenadas de los hijos a coordenadas de la diapositiva (EMU). */
type GroupT = (x: Xf) => Xf;
const identity: GroupT = (x) => x;

function groupTransform(grpSpPr: XNode | null, parent: GroupT): GroupT {
  const xf = child(grpSpPr, "a:xfrm");
  if (!xf) return parent;
  const off = child(xf, "a:off");
  const ext = child(xf, "a:ext");
  const chOff = child(xf, "a:chOff");
  const chExt = child(xf, "a:chExt");
  if (!off || !ext || !chOff || !chExt) return parent;
  const sx = Number(chExt.attrs.cx) ? Number(ext.attrs.cx) / Number(chExt.attrs.cx) : 1;
  const sy = Number(chExt.attrs.cy) ? Number(ext.attrs.cy) / Number(chExt.attrs.cy) : 1;
  return (c) =>
    parent({
      ...c,
      x: Number(off.attrs.x) + (c.x - Number(chOff.attrs.x)) * sx,
      y: Number(off.attrs.y) + (c.y - Number(chOff.attrs.y)) * sy,
      w: c.w * sx,
      h: c.h * sy,
    });
}

const PRST: Record<string, ShapeKind> = {
  rect: "rect",
  roundRect: "rounded",
  snipRoundRect: "rounded",
  round1Rect: "rounded",
  round2SameRect: "rounded",
  ellipse: "ellipse",
  triangle: "triangle",
  rtTriangle: "triangle",
  diamond: "diamond",
  rightArrow: "arrow",
  leftArrow: "arrow",
  notchedRightArrow: "arrow",
  star5: "star",
  star4: "star",
  star6: "star",
  star7: "star",
  star8: "star",
  wedgeRectCallout: "callout",
  wedgeRoundRectCallout: "callout",
  wedgeEllipseCallout: "callout",
  cloudCallout: "callout",
  line: "line",
  straightConnector1: "line",
  bentConnector3: "line",
  curvedConnector3: "line",
};

// ---------- Texto ----------

type TextDefaults = { size: number; bullets: boolean; color?: string };

function paragraphsToDelta(txBody: XNode | null, ctx: Ctx, def: TextDefaults): { delta: Delta; maxSize: number } {
  const ops: DeltaOp[] = [];
  let maxSize = 0;
  const ps = children(txBody, "a:p");
  for (const p of ps) {
    const pPr = child(p, "a:pPr");
    const para: TextAttrs = {};
    const algn = pPr?.attrs.algn;
    if (algn === "ctr") para.align = "center";
    else if (algn === "r") para.align = "right";
    else if (algn === "just" || algn === "dist") para.align = "justify";
    const lvl = Number(pPr?.attrs.lvl ?? 0);
    if (lvl) para.indent = Math.min(4, lvl);
    if (child(pPr, "a:buAutoNum")) para.list = "ordered";
    else if (child(pPr, "a:buChar") || child(pPr, "a:buBlip")) para.list = "bullet";
    else if (!child(pPr, "a:buNone") && def.bullets) para.list = "bullet";
    const spc = child(pPr, "a:lnSpc/a:spcPct");
    if (spc) {
      const v = Math.round((Number(spc.attrs.val) / 100000) * 100) / 100;
      if (v && v !== 1) para.spacing = v;
    }
    let hasText = false;
    for (const r of p.children) {
      if (r.name === "a:br") {
        ops.push({ insert: "\n", attributes: { ...para } });
        continue;
      }
      if (r.name !== "a:r" && r.name !== "a:fld") continue;
      const t = child(r, "a:t")?.text ?? "";
      if (!t) continue;
      hasText = true;
      const rPr = child(r, "a:rPr");
      const a: TextAttrs = {};
      if (rPr?.attrs.b === "1") a.b = true;
      if (rPr?.attrs.i === "1") a.i = true;
      if (rPr?.attrs.u && rPr.attrs.u !== "none") a.u = true;
      if (rPr?.attrs.strike && rPr.attrs.strike !== "noStrike") a.s = true;
      if (rPr?.attrs.sz) {
        const sz = Number(rPr.attrs.sz) / 100;
        a.size = sz;
        maxSize = Math.max(maxSize, sz);
      }
      const color = colorOf(child(rPr, "a:solidFill"), ctx);
      if (color) a.color = color;
      const font = child(rPr, "a:latin")?.attrs.typeface;
      if (font && !font.startsWith("+")) a.font = `'${font}', ${ctx.theme.fonts.body}`;
      const link = child(rPr, "a:hlinkClick")?.attrs["r:id"];
      if (link && ctx.media.has(`link:${link}`)) a.link = ctx.media.get(`link:${link}`);
      ops.push({ insert: t.replace(/\n/g, " "), ...(Object.keys(a).length ? { attributes: a } : {}) });
    }
    // Un párrafo vacío de lista no lleva viñeta.
    if (!hasText && para.list && def.bullets) delete para.list;
    ops.push({ insert: "\n", ...(Object.keys(para).length ? { attributes: para } : {}) });
  }
  if (!ops.length) ops.push({ insert: "\n" });
  // El tamaño más habitual pasa a ser el tamaño base del cuadro.
  return { delta: compact(ops), maxSize };
}

/** Tamaño de letra más frecuente (por caracteres) para usarlo como base y quitarlo de los trozos. */
function normalizeSizes(delta: Delta, fallback: number): { delta: Delta; base: number } {
  const count = new Map<number, number>();
  for (const op of delta) if (op.attributes?.size && op.insert !== "\n") count.set(op.attributes.size, (count.get(op.attributes.size) ?? 0) + op.insert.length);
  let base = fallback;
  let best = 0;
  count.forEach((n, sz) => {
    if (n > best) {
      best = n;
      base = sz;
    }
  });
  return {
    base,
    delta: delta.map((op) => {
      if (!op.attributes || op.attributes.size !== base) return op;
      const rest = { ...op.attributes };
      delete rest.size;
      return Object.keys(rest).length ? { insert: op.insert, attributes: rest } : { insert: op.insert };
    }),
  };
}

// ---------- Lectura de diapositivas ----------

type Placeholders = Map<string, Xf>;

/** Posiciones de los marcadores de un diseño y su patrón (por tipo y por índice). */
async function placeholderBoxes(zip: JSZip, layoutPath: string | null): Promise<{ map: Placeholders; bg: XNode | null; masterBg: XNode | null }> {
  const map: Placeholders = new Map();
  let bg: XNode | null = null;
  let masterBg: XNode | null = null;
  if (!layoutPath) return { map, bg, masterBg };
  const read = async (path: string) => {
    const x = await readXml(zip, path);
    for (const sp of descendants(child(x, "p:cSld/p:spTree"), "p:sp")) {
      const ph = child(sp, "p:nvSpPr/p:nvPr/p:ph");
      const xf = xfrmOf(child(sp, "p:spPr/a:xfrm"));
      if (!ph || !xf) continue;
      const type = ph.attrs.type ?? "body";
      if (!map.has(`t:${type}`)) map.set(`t:${type}`, xf);
      if (ph.attrs.idx && !map.has(`i:${ph.attrs.idx}`)) map.set(`i:${ph.attrs.idx}`, xf);
    }
    return x;
  };
  const layout = await read(layoutPath);
  bg = child(layout, "p:cSld/p:bg");
  const lr = await rels(zip, layoutPath);
  const masterPath = Object.values(lr).find((r) => r.type.endsWith("/slideMaster"))?.target;
  if (masterPath) {
    const master = await read(masterPath);
    masterBg = child(master, "p:cSld/p:bg");
  }
  return { map, bg, masterBg };
}

async function mediaDataUrl(ctx: Ctx, path: string): Promise<string | null> {
  if (ctx.media.has(path)) return ctx.media.get(path)!;
  const f = ctx.zip.file(path);
  if (!f) return null;
  const ext = path.slice(path.lastIndexOf(".") + 1).toLowerCase();
  const mime = ({ png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", svg: "image/svg+xml", webp: "image/webp", bmp: "image/bmp" } as Record<string, string>)[ext];
  if (!mime) {
    ctx.warnings.add("Algunas imágenes en formatos no compatibles (EMF, WMF, TIFF) no se han importado.");
    return null;
  }
  const b64 = await f.async("base64");
  const url = `data:${mime};base64,${b64}`;
  ctx.media.set(path, url);
  return url;
}

async function backgroundOf(bg: XNode | null, r: Record<string, { target: string; type: string }>, ctx: Ctx): Promise<Background | null> {
  const pr = child(bg, "p:bgPr");
  if (!pr) {
    const ref = child(bg, "p:bgRef");
    const c = ref ? colorOf(ref, ctx) : null;
    return c ? { kind: "color", color: c } : null;
  }
  const solid = child(pr, "a:solidFill");
  if (solid) {
    const c = colorOf(solid, ctx);
    return c ? { kind: "color", color: c } : null;
  }
  const grad = child(pr, "a:gradFill");
  if (grad) {
    const stops = children(child(grad, "a:gsLst"), "a:gs");
    const from = colorOf(stops[0] ?? null, ctx);
    const to = colorOf(stops[stops.length - 1] ?? null, ctx);
    if (stops.length > 2) ctx.warnings.add("Los degradados de más de dos colores se han simplificado.");
    const ang = Number(child(grad, "a:lin")?.attrs.ang ?? 0) / 60000;
    if (from && to) return { kind: "gradient", from, to, angle: Math.round(ang + 90) % 360 };
  }
  const blip = child(pr, "a:blipFill/a:blip");
  if (blip) {
    const target = r[blip.attrs["r:embed"]]?.target;
    const src = target ? await mediaDataUrl(ctx, target) : null;
    if (src) return { kind: "image", src, fit: "cover" };
  }
  return null;
}

function toBox(xf: Xf, ctx: Ctx) {
  return { x: Math.round(xf.x * ctx.kx * 10) / 10, y: Math.round(xf.y * ctx.ky * 10) / 10, w: Math.round(xf.w * ctx.kx * 10) / 10, h: Math.round(xf.h * ctx.ky * 10) / 10, rot: Math.round(xf.rot * 10) / 10 };
}

const PH_MAP: Record<string, Placeholder> = { title: "title", ctrTitle: "title", subTitle: "subtitle", body: "body", obj: "body" };

async function readSlide(ctx: Ctx, path: string, idx: number): Promise<Slide> {
  const x = await readXml(ctx.zip, path);
  const r = await rels(ctx.zip, path);
  for (const [id, rel] of Object.entries(r)) if (rel.type.endsWith("/hyperlink")) ctx.media.set(`link:${id}`, rel.target);
  const layoutPath = Object.values(r).find((v) => v.type.endsWith("/slideLayout"))?.target ?? null;
  const ph = await placeholderBoxes(ctx.zip, layoutPath);
  const elements: SlideElement[] = [];
  let z = 0;
  let bodies = 0;

  const walk = async (tree: XNode | null, t: GroupT, group: string | null) => {
    if (!tree) return;
    for (const n of tree.children) {
      if (n.name === "p:grpSp") {
        await walk(n, groupTransform(child(n, "p:grpSpPr"), t), group ?? uid("g"));
        continue;
      }
      const el = await readShape(n, t, group);
      if (el) elements.push(...(Array.isArray(el) ? el : [el]));
    }
  };

  const readShape = async (n: XNode, t: GroupT, group: string | null): Promise<SlideElement | null> => {
    if (n.name === "p:sp" || n.name === "p:cxnSp") {
      const nv = child(n, n.name === "p:sp" ? "p:nvSpPr/p:nvPr/p:ph" : "p:nvCxnSpPr/p:nvPr/p:ph");
      const spPr = child(n, "p:spPr");
      let xf = xfrmOf(child(spPr, "a:xfrm"));
      const phType = nv ? (nv.attrs.type ?? "body") : null;
      if (!xf && nv) xf = ph.map.get(`i:${nv.attrs.idx}`) ?? ph.map.get(`t:${phType}`) ?? null;
      if (!xf) return null;
      if (phType && ["dt", "ftr", "sldNum", "hdr"].includes(phType)) return null;
      const b = toBox(t(xf), ctx);
      const prst = child(spPr, "a:prstGeom")?.attrs.prst ?? (child(spPr, "a:custGeom") ? "custom" : "rect");
      if (prst === "custom") ctx.warnings.add("Las formas libres se han importado como rectángulos.");
      const kind: ShapeKind = PRST[prst] ?? "rect";
      if (!PRST[prst] && prst !== "custom") ctx.warnings.add("Algunas formas poco habituales se han importado como rectángulos.");
      const ln = child(spPr, "a:ln");
      const lnNone = !!child(ln, "a:noFill");
      const stroke = lnNone ? null : colorOf(child(ln, "a:solidFill"), ctx);
      const strokeWidth = ln?.attrs.w ? Math.max(0.5, Math.round((Number(ln.attrs.w) / EMU_PT) * (4 / 3) * 10) / 10) : 1;
      const fill = fillOf(spPr, ctx);
      const styleFill = colorOf(child(n, "p:style/a:fillRef"), ctx);
      const styleLine = colorOf(child(n, "p:style/a:lnRef"), ctx);
      const named0 = child(n, "p:nvSpPr/p:cNvPr")?.attrs.name?.match(/^(?:rustmail|orbita):(title|subtitle|body|body2|caption)$/)?.[1] as Placeholder | undefined;
      const placeholder: Placeholder | null = named0 ?? (phType ? (PH_MAP[phType] ?? (phType === "pic" ? null : "body")) : null);
      const isTitle = placeholder === "title";
      const txBody = child(n, "p:txBody");
      const anchor = child(txBody, "a:bodyPr")?.attrs.anchor;
      const valign = anchor === "ctr" ? "middle" : anchor === "b" ? "bottom" : isTitle ? "bottom" : "top";
      const defSize = isTitle ? (phType === "ctrTitle" ? 44 : 32) : placeholder === "subtitle" ? 22 : placeholder === "body" ? 20 : 18;
      const { delta } = paragraphsToDelta(txBody, ctx, { size: defSize, bullets: placeholder === "body" && !!phType && phType !== "subTitle" && !named0 });
      const norm = normalizeSizes(delta, defSize);
      const common = { id: uid("e"), ...b, z: ++z, group, placeholder: placeholder === "body" ? (bodies++ === 0 ? "body" : "body2") : placeholder } as const;
      const isLine = kind === "line" || n.name === "p:cxnSp";
      if (isLine) {
        const head = child(ln, "a:headEnd")?.attrs.type;
        const tail = child(ln, "a:tailEnd")?.attrs.type;
        const s: ShapeElement = {
          ...common,
          placeholder: null,
          type: "shape",
          shape: "line",
          fill: null,
          stroke: stroke ?? styleLine ?? "#000000",
          strokeWidth,
          flipH: xf.flipH || undefined,
          flipV: xf.flipV || undefined,
          startArrow: head && head !== "none" ? true : undefined,
          endArrow: tail && tail !== "none" ? true : undefined,
          text: [{ insert: "\n" }],
        };
        return s;
      }
      const hasFill = fill ? true : fill === undefined ? !!styleFill : false;
      const hasLine = !lnNone && (!!stroke || (!ln && !!styleLine));
      const txBox = child(n, "p:nvSpPr/p:cNvSpPr")?.attrs.txBox === "1";
      const plainBox = kind === "rect" && (txBox || (!hasFill && !hasLine));
      if (placeholder || plainBox) {
        const el: TextElement = {
          ...common,
          type: "text",
          text: norm.delta,
          fontSize: norm.base,
          font: isTitle ? "heading" : "body",
          color: isTitle ? "$title" : placeholder === "subtitle" ? "$muted" : "$text",
          valign,
          bold: isTitle ? true : undefined,
          fill: fill ?? null,
          stroke: stroke && !lnNone ? stroke : null,
          strokeWidth: stroke ? strokeWidth : undefined,
        };
        if (!el.fill) delete el.fill;
        if (!el.stroke) {
          delete el.stroke;
          delete el.strokeWidth;
        }
        return el;
      }
      const shape: ShapeElement = {
        ...common,
        placeholder: null,
        type: "shape",
        shape: kind,
        fill: fill === undefined ? styleFill ?? "$accent1" : fill,
        stroke: lnNone ? null : stroke ?? (ln ? null : styleLine ?? null),
        strokeWidth: stroke || (!ln && styleLine) ? strokeWidth : 0,
        text: norm.delta,
        fontSize: norm.base,
        color: "#ffffff",
        valign: anchor === "t" ? "top" : anchor === "b" ? "bottom" : "middle",
      };
      if (prst === "leftArrow") shape.rot = (shape.rot + 180) % 360;
      return shape;
    }
    if (n.name === "p:pic") {
      const xf = xfrmOf(child(n, "p:spPr/a:xfrm"));
      const blip = child(n, "p:blipFill/a:blip");
      if (!xf || !blip) return null;
      if (child(n, "p:blipFill/a:srcRect")?.attrs && Object.keys(child(n, "p:blipFill/a:srcRect")!.attrs).length) ctx.warnings.add("Los recortes de imagen no se conservan.");
      if (child(n, "p:nvPicPr/p:nvPr/a:videoFile") || child(n, "p:nvPicPr/p:nvPr/a:audioFile")) ctx.warnings.add("El audio y el vídeo incrustados no se importan (queda su imagen).");
      const target = r[blip.attrs["r:embed"]]?.target;
      const src = target ? await mediaDataUrl(ctx, target) : null;
      if (!src) return null;
      return { id: uid("e"), type: "image", ...toBox(t(xf), ctx), z: ++z, group, src, fit: "fill", alt: child(n, "p:nvPicPr/p:cNvPr")?.attrs.descr || undefined };
    }
    if (n.name === "p:graphicFrame") {
      const xf = xfrmOf(child(n, "p:xfrm"));
      const data = child(n, "a:graphic/a:graphicData");
      if (!xf || !data) return null;
      const b = toBox(t(xf), ctx);
      const tbl = child(data, "a:tbl");
      if (tbl) {
        const rows = children(tbl, "a:tr");
        const cells: Record<string, string> = {};
        let cols = 0;
        rows.forEach((tr, ri) => {
          const tcs = children(tr, "a:tc");
          cols = Math.max(cols, tcs.length);
          tcs.forEach((tc, ci) => {
            if (tc.attrs.gridSpan || tc.attrs.rowSpan || tc.attrs.hMerge || tc.attrs.vMerge) ctx.warnings.add("Las celdas combinadas de las tablas se han separado.");
            const text = children(child(tc, "a:txBody"), "a:p")
              .map((p) => descendants(p, "a:t").map((x) => x.text).join(""))
              .join("\n");
            if (text) cells[`${ri}:${ci}`] = text;
          });
        });
        const firstRun = descendants(tbl, "a:rPr").find((x) => x.attrs.sz);
        return {
          id: uid("e"),
          type: "table",
          ...b,
          z: ++z,
          group,
          rows: Math.max(1, rows.length),
          cols: Math.max(1, cols),
          cells,
          header: child(tbl, "a:tblPr")?.attrs.firstRow === "1",
          banded: child(tbl, "a:tblPr")?.attrs.bandRow === "1" || undefined,
          fontSize: firstRun ? Number(firstRun.attrs.sz) / 100 : 14,
          headerFill: "$accent1",
          borderColor: "$muted",
        };
      }
      const chartRef = descendants(data, "c:chart")[0];
      if (chartRef) {
        const target = r[chartRef.attrs["r:id"]]?.target;
        const cx = target ? await readXml(ctx.zip, target) : null;
        const chart = cx ? readChart(cx) : null;
        if (chart) return { id: uid("e"), type: "chart", ...b, z: ++z, group, ...chart };
        ctx.warnings.add("Algunos gráficos de tipos no compatibles no se han importado.");
        return null;
      }
      ctx.warnings.add("SmartArt y otros objetos incrustados no se han importado.");
      return null;
    }
    return null;
  };

  await walk(child(x, "p:cSld/p:spTree"), identity, null);

  // Notas del orador.
  let notes = "";
  const notesPath = Object.values(r).find((v) => v.type.endsWith("/notesSlide"))?.target;
  if (notesPath) {
    const nx = await readXml(ctx.zip, notesPath);
    for (const sp of descendants(nx, "p:sp")) {
      const t = child(sp, "p:nvSpPr/p:nvPr/p:ph")?.attrs.type;
      if (t !== "body") continue;
      notes = children(child(sp, "p:txBody"), "a:p")
        .map((p) => descendants(p, "a:t").map((q) => q.text).join(""))
        .join("\n")
        .trim();
    }
  }

  const bg = (await backgroundOf(child(x, "p:cSld/p:bg"), r, ctx)) ?? (ph.bg ? await backgroundOf(ph.bg, layoutPath ? await rels(ctx.zip, layoutPath) : {}, ctx) : null);
  const trNode = child(x, "p:transition");
  let transition: Slide["transition"] = null;
  if (trNode) {
    const kind = trNode.children[0]?.name;
    if (kind) transition = { type: kind === "p:fade" || kind === "p:dissolve" ? "fade" : "slide", duration: trNode.attrs.spd === "fast" ? 0.4 : trNode.attrs.spd === "slow" ? 1.2 : 0.7 };
    if (kind && !["p:fade", "p:push", "p:wipe", "p:cover", "p:pull", "p:dissolve"].includes(kind)) ctx.warnings.add("Algunas transiciones se han sustituido por «Deslizar».");
  }
  if (child(x, "p:timing") && descendants(child(x, "p:timing"), "p:par").length) ctx.warnings.add("Las animaciones no se importan.");

  const titles = elements.filter((e) => e.placeholder === "title").length;
  const body = elements.filter((e) => e.placeholder === "body" || e.placeholder === "body2").length;
  const sub = elements.some((e) => e.placeholder === "subtitle");
  const layout: LayoutId = titles && sub && !body ? "title" : titles && body >= 2 ? "two-columns" : titles && body ? "title-body" : titles ? "title-only" : "blank";
  return {
    id: uid("s"),
    layout: idx === 0 && layout === "title-only" && sub ? "title" : layout,
    elements,
    notes,
    background: bg,
    transition,
    skipped: x?.attrs.show === "0",
    section: null,
  };
}

function readChart(x: XNode): Pick<ChartElement, "chart" | "data" | "title" | "legend"> | null {
  const plot = descendants(x, "c:plotArea")[0];
  if (!plot) return null;
  const node = plot.children.find((c) => ["c:barChart", "c:bar3DChart", "c:lineChart", "c:line3DChart", "c:pieChart", "c:pie3DChart", "c:doughnutChart", "c:areaChart"].includes(c.name));
  if (!node) return null;
  const chart: ChartElement["chart"] = /pie|doughnut/i.test(node.name) ? "pie" : /line|area/i.test(node.name) ? "line" : "bar";
  const pts = (n: XNode | null) => {
    const cache = n ? (descendants(n, "c:strCache")[0] ?? descendants(n, "c:numCache")[0] ?? descendants(n, "c:lvl")[0]) : null;
    const list: string[] = [];
    for (const pt of children(cache, "c:pt")) list[Number(pt.attrs.idx ?? list.length)] = child(pt, "c:v")?.text ?? "";
    return list;
  };
  const series = children(node, "c:ser").map((s, i) => ({ name: pts(child(s, "c:tx"))[0] || `Serie ${i + 1}`, values: pts(child(s, "c:val")).map((v) => Number(v) || 0) }));
  if (!series.length) return null;
  const labels = pts(child(children(node, "c:ser")[0], "c:cat"));
  const n = Math.max(labels.length, ...series.map((s) => s.values.length));
  const titleNode = descendants(x, "c:title")[0];
  const title = titleNode ? descendants(titleNode, "a:t").map((t) => t.text).join("") : undefined;
  return {
    chart,
    data: { labels: Array.from({ length: n }, (_, i) => labels[i] ?? `${i + 1}`), series: series.map((s) => ({ ...s, values: Array.from({ length: n }, (_, i) => s.values[i] ?? 0) })) },
    title: title || undefined,
    legend: !!descendants(x, "c:legend")[0],
  };
}

async function readTheme(zip: JSZip, presPath: string): Promise<{ scheme: Record<string, string>; theme: Theme }> {
  const pr = await rels(zip, presPath);
  const masterPath = Object.values(pr).find((r) => r.type.endsWith("/slideMaster"))?.target;
  let themePath = Object.values(pr).find((r) => r.type.endsWith("/theme"))?.target;
  if (masterPath) {
    const mr = await rels(zip, masterPath);
    themePath = Object.values(mr).find((r) => r.type.endsWith("/theme"))?.target ?? themePath;
  }
  const x = themePath ? await readXml(zip, themePath) : null;
  const scheme: Record<string, string> = {};
  const cs = descendants(x, "a:clrScheme")[0];
  for (const c of cs?.children ?? []) {
    const v = c.children[0];
    const hex = v?.name === "a:srgbClr" ? v.attrs.val : v?.name === "a:sysClr" ? v.attrs.lastClr : null;
    if (hex) scheme[c.name.replace("a:", "")] = hex;
  }
  const major = child(descendants(x, "a:majorFont")[0], "a:latin")?.attrs.typeface;
  const minor = child(descendants(x, "a:minorFont")[0], "a:latin")?.attrs.typeface;
  const h = (k: string, fb: string) => (scheme[k] ? `#${scheme[k].toLowerCase()}` : fb);
  const d = DEFAULT_THEME;
  const font = (f: string | undefined, fb: string) => (f ? `'${f}', ${fb}` : fb);
  const theme: Theme = {
    id: "imported",
    name: "Importado",
    colors: {
      bg: h("lt1", d.colors.bg),
      surface: h("lt2", d.colors.surface),
      text: h("dk1", d.colors.text),
      muted: h("dk2", d.colors.muted),
      title: h("dk1", d.colors.title),
      accent1: h("accent1", d.colors.accent1),
      accent2: h("accent2", d.colors.accent2),
      accent3: h("accent3", d.colors.accent3),
      accent4: h("accent4", d.colors.accent4),
    },
    fonts: { heading: font(major, d.fonts.heading), body: font(minor, d.fonts.body) },
    titleWeight: 700,
  };
  return { scheme, theme };
}

export async function importPptx(data: ArrayBuffer | Uint8Array | Blob): Promise<ImportResult> {
  const zip = await JSZip.loadAsync(data instanceof Blob ? await data.arrayBuffer() : data);
  const ct = await readXml(zip, "[Content_Types].xml");
  const presPath = (children(ct, "Override").find((o) => /presentationml\.(presentation|slideshow|template)\.main\+xml/.test(o.attrs.ContentType ?? ""))?.attrs.PartName ?? "/ppt/presentation.xml").replace(/^\//, "");
  const pres = await readXml(zip, presPath);
  if (!pres) throw new Error("El archivo no es una presentación de PowerPoint válida");
  const sz = child(pres, "p:sldSz");
  const cx = Number(sz?.attrs.cx ?? 12192000);
  const cy = Number(sz?.attrs.cy ?? 6858000);
  const size: PageSize = Math.abs(cy / cx - 0.75) < 0.05 ? "4:3" : "16:9";
  const H = slideHeight(size);
  const { scheme, theme } = await readTheme(zip, presPath);
  const ctx: Ctx = { zip, kx: SLIDE_W / cx, ky: H / cy, scheme, theme, warnings: new Set(), media: new Map() };
  if (Math.abs(cy / cx - H / SLIDE_W) > 0.02) ctx.warnings.add("El tamaño de página no es 16:9 ni 4:3: el contenido se ha ajustado.");
  const pr = await rels(zip, presPath);
  const ids = children(child(pres, "p:sldIdLst"), "p:sldId");
  // Secciones (extensión de PowerPoint 2010).
  const sectionAt = new Map<string, string>();
  for (const sec of descendants(pres, "p14:section")) {
    const first = descendants(sec, "p14:sldId")[0];
    if (first && sec.attrs.name) sectionAt.set(first.attrs.id, sec.attrs.name);
  }
  const slides: Slide[] = [];
  for (const [i, s] of ids.entries()) {
    const target = pr[s.attrs["r:id"]]?.target;
    if (!target) continue;
    const slide = await readSlide(ctx, target, i);
    const sec = sectionAt.get(s.attrs.id);
    if (sec) slide.section = sec;
    slides.push(slide);
  }
  if (!slides.length) throw new Error("La presentación no tiene diapositivas");
  return { deck: { format: "rustmail-slides", version: 1, size, theme, slides }, warnings: [...ctx.warnings] };
}
