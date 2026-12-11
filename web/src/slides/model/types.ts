// Modelo de una presentación en JSON plano. Es la forma «de intercambio»: lo que se guarda en Drive
// como instantánea, lo que leen las herramientas MCP, las plantillas, el portapapeles y la importación
// y exportación. En el editor el documento vivo es un Y.Doc (ver ydoc.ts) que se convierte de y a esto.
//
// Unidades: la diapositiva mide 960 de ancho (1 unidad = 1 px a 96 ppp, 10 pulgadas) y 540 (16:9) o
// 720 (4:3) de alto. Los tamaños de letra van en puntos (pt), como en cualquier programa de
// presentaciones: en pantalla 1 pt = 4/3 unidades.

export const SLIDE_W = 960;
export type PageSize = "16:9" | "4:3";
export const slideHeight = (size: PageSize) => (size === "4:3" ? 720 : 540);
export const PT = 4 / 3;

/** Colores: «#rrggbb» o una referencia al tema («$accent1», «$text»…), que cambia con el tema. */
export type Color = string;

export type ThemeColors = {
  bg: string;
  surface: string;
  text: string;
  muted: string;
  title: string;
  accent1: string;
  accent2: string;
  accent3: string;
  accent4: string;
};
export type ThemeColorKey = keyof ThemeColors;
export const THEME_COLOR_KEYS: ThemeColorKey[] = ["bg", "surface", "text", "muted", "title", "accent1", "accent2", "accent3", "accent4"];

export type Theme = {
  id: string;
  name: string;
  colors: ThemeColors;
  fonts: { heading: string; body: string };
  /** Decoración del fondo de las diapositivas que no la tengan propia. */
  background?: Background | null;
  /** Estilo de los títulos: mayúsculas, peso. */
  titleCaps?: boolean;
  titleWeight?: number;
  /** Barra de acento junto al título (algunos temas). */
  accentBar?: boolean;
};

export type Background =
  | { kind: "color"; color: Color }
  | { kind: "gradient"; from: Color; to: Color; angle: number }
  | { kind: "image"; src: string; fit?: "cover" | "contain" };

export type TransitionType = "none" | "fade" | "slide";
export type Transition = { type: TransitionType; duration: number };

export type AnimType = "appear" | "fade" | "fly";
export type AnimTrigger = "click" | "after";
export type Animation = { type: AnimType; trigger: AnimTrigger; order: number; duration?: number };

/** Atributos de un trozo de texto (formato «delta»: atributos de carácter en el texto, de párrafo en su «\n»). */
export type TextAttrs = {
  b?: boolean;
  i?: boolean;
  u?: boolean;
  s?: boolean;
  color?: Color;
  /** Tamaño en pt. */
  size?: number;
  font?: string;
  link?: string;
  // De párrafo (en el «\n» que cierra el párrafo):
  align?: "left" | "center" | "right" | "justify";
  list?: "bullet" | "ordered";
  indent?: number;
  /** Interlineado (múltiplo: 1, 1.15, 1.5, 2). */
  spacing?: number;
};
export const PARA_ATTRS = ["align", "list", "indent", "spacing"] as const;
export type DeltaOp = { insert: string; attributes?: TextAttrs };
export type Delta = DeltaOp[];

export type ShapeKind = "rect" | "rounded" | "ellipse" | "triangle" | "arrow" | "line" | "star" | "callout" | "diamond";

export type Placeholder = "title" | "subtitle" | "body" | "body2" | "caption" | "image";

type Base = {
  id: string;
  x: number;
  y: number;
  w: number;
  h: number;
  rot: number;
  /** Orden de apilado (mayor = delante). */
  z: number;
  locked?: boolean;
  /** Elementos con el mismo grupo se seleccionan y mueven juntos. */
  group?: string | null;
  placeholder?: Placeholder | null;
  anim?: Animation | null;
  opacity?: number;
};

export type TextStyle = {
  /** Tamaño base en pt (los trozos pueden sobrescribirlo). */
  fontSize?: number;
  color?: Color;
  font?: "heading" | "body" | string;
  bold?: boolean;
  valign?: "top" | "middle" | "bottom";
  /** Ajuste del texto: «shrink» reduce el tamaño si no cabe. */
  autofit?: boolean;
};

export type TextElement = Base & TextStyle & { type: "text"; text: Delta; fill?: Color | null; stroke?: Color | null; strokeWidth?: number };
export type ShapeElement = Base &
  TextStyle & {
    type: "shape";
    shape: ShapeKind;
    fill: Color | null;
    stroke: Color | null;
    strokeWidth: number;
    dash?: "solid" | "dash" | "dot";
    /** Flechas en los extremos (líneas). */
    startArrow?: boolean;
    endArrow?: boolean;
    /** Las líneas van de la esquina superior izquierda a la inferior derecha salvo si se invierten. */
    flipH?: boolean;
    flipV?: boolean;
    text: Delta;
  };
export type ImageElement = Base & {
  type: "image";
  src: string;
  /** Elemento de Drive del que viene (si se subió a Drive). */
  driveId?: string | null;
  alt?: string;
  fit?: "cover" | "contain" | "fill";
  stroke?: Color | null;
  strokeWidth?: number;
  radius?: number;
};
export type TableElement = Base & {
  type: "table";
  rows: number;
  cols: number;
  /** Celdas en «fila:columna». */
  cells: Record<string, string>;
  header: boolean;
  fontSize: number;
  headerFill: Color;
  borderColor: Color;
  banded?: boolean;
};
export type ChartType = "bar" | "line" | "pie";
export type ChartData = { labels: string[]; series: { name: string; values: number[] }[] };
export type ChartElement = Base & { type: "chart"; chart: ChartType; data: ChartData; title?: string; legend?: boolean };
export type VideoElement = Base & { type: "video"; url: string };

export type SlideElement = TextElement | ShapeElement | ImageElement | TableElement | ChartElement | VideoElement;
export type ElementType = SlideElement["type"];

export type LayoutId = "title" | "title-body" | "two-columns" | "section" | "title-only" | "blank" | "image-caption";

export type Slide = {
  id: string;
  layout: LayoutId;
  elements: SlideElement[];
  notes: string;
  background?: Background | null;
  transition?: Transition | null;
  skipped?: boolean;
  /** Si tiene valor, empieza aquí una sección con ese nombre. */
  section?: string | null;
};

export type Deck = {
  format: "rustmail-slides";
  version: 1;
  size: PageSize;
  theme: Theme;
  slides: Slide[];
};

/** Esquema del esbozo que usan la IA y las herramientas MCP. */
export type OutlineSlide = { title: string; bullets?: string[]; notes?: string; layout?: LayoutId; subtitle?: string };
export type Outline = { title: string; subtitle?: string; slides: OutlineSlide[] };

let counter = 0;
/** Identificador corto y único (no hace falta que sea global: basta con que no choque dentro del documento). */
export function uid(prefix = ""): string {
  counter = (counter + 1) % 1679616;
  const rnd = Math.floor(Math.random() * 2176782336).toString(36).padStart(6, "0");
  return `${prefix}${Date.now().toString(36).slice(-5)}${counter.toString(36)}${rnd}`;
}
