// Estilos compartidos por la vista estática del texto y el editor de texto (que pinta el DOM a mano).
import type { CSSProperties } from "react";
import { resolveColor, resolveFont } from "../model/themes";
import { PT, type TextAttrs, type TextStyle, type Theme } from "../model/types";
import type { Paragraph } from "../model/richtext";

export const TEXT_PAD = { x: 9.6, y: 4.8 };
const BULLETS = ["•", "◦", "▪"];

/** Marcador de cada párrafo («•», «1.», «a.»…) o "" si no es de lista. */
export function listMarkers(ps: Paragraph[]): string[] {
  const counters: number[] = [];
  return ps.map((p) => {
    const lvl = Math.max(0, Math.min(4, p.attrs.indent ?? 0));
    if (p.attrs.list === "ordered") {
      counters.length = lvl + 1;
      counters[lvl] = (counters[lvl] ?? 0) + 1;
      const n = counters[lvl];
      return lvl % 2 === 1 ? `${String.fromCharCode(96 + ((n - 1) % 26) + 1)}.` : `${n}.`;
    }
    counters.length = lvl;
    if (p.attrs.list === "bullet") return BULLETS[lvl % BULLETS.length];
    return "";
  });
}

export function paraStyle(a: TextAttrs, base: TextStyle): CSSProperties {
  const indent = Math.max(0, Math.min(4, a.indent ?? 0));
  const size = (base.fontSize ?? 18) * PT;
  const pad = (a.list ? 1.3 : 0) * size + indent * 1.4 * size;
  return {
    textAlign: a.align ?? "left",
    lineHeight: String(1.2 * (a.spacing ?? 1)),
    paddingLeft: pad ? `${pad}px` : undefined,
    position: "relative",
    minHeight: "1em",
    margin: 0,
    marginBottom: a.list ? `${size * 0.25}px` : `${size * 0.1}px`,
  };
}

/** Desplazamiento del marcador de lista respecto al borde izquierdo del párrafo (px). */
export function markerLeft(a: TextAttrs, base: TextStyle): number {
  const size = (base.fontSize ?? 18) * PT;
  return Math.max(0, Math.min(4, a.indent ?? 0)) * 1.4 * size;
}

export function runStyle(a: TextAttrs, theme: Theme): CSSProperties {
  const deco = [a.u ? "underline" : "", a.s ? "line-through" : ""].filter(Boolean).join(" ");
  return {
    fontWeight: a.b === true ? 700 : a.b === false ? 400 : undefined,
    fontStyle: a.i ? "italic" : undefined,
    textDecoration: deco || undefined,
    color: a.color ? resolveColor(a.color, theme) : undefined,
    fontSize: a.size ? `${a.size * PT}px` : undefined,
    fontFamily: a.font ? resolveFont(a.font, theme) : undefined,
  };
}

/** Estilo del contenedor de texto de un elemento (cuadro o forma). */
export function textBoxStyle(el: TextStyle, theme: Theme, placeholder?: string | null): CSSProperties {
  const heading = el.font === "heading" || (!el.font && placeholder === "title");
  return {
    position: "absolute",
    inset: 0,
    padding: `${TEXT_PAD.y}px ${TEXT_PAD.x}px`,
    display: "flex",
    flexDirection: "column",
    justifyContent: el.valign === "middle" ? "center" : el.valign === "bottom" ? "flex-end" : "flex-start",
    fontSize: `${(el.fontSize ?? 18) * PT}px`,
    fontFamily: resolveFont(el.font, theme, heading ? "heading" : "body"),
    color: resolveColor(el.color ?? "$text", theme),
    fontWeight: el.bold ? (placeholder === "title" ? (theme.titleWeight ?? 700) : 700) : 400,
    textTransform: placeholder === "title" && theme.titleCaps ? "uppercase" : undefined,
    overflowWrap: "break-word",
    whiteSpace: "pre-wrap",
    boxSizing: "border-box",
    overflow: "visible",
  };
}

/** CSS de React a propiedades de `element.style` (para el editor, que construye el DOM a mano). */
export function applyStyle(node: HTMLElement, s: CSSProperties) {
  for (const [k, v] of Object.entries(s)) {
    if (v === undefined || v === null) continue;
    (node.style as unknown as Record<string, string>)[k] = String(v);
  }
}
