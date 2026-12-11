// A presentation model as plain JSON. It's the "interchange" form: what is saved in Drive
// as a snapshot, what the MCP tools read, templates, the clipboard and import
// and export. In the editor the live document is a Y.Doc (see ydoc.ts) converted to and from this.
//
// Units: the slide is 960 wide (1 unit = 1 px at 96 dpi, 10 inches) and 540 (16:9) or
// 720 (4:3) tall. Font sizes are in points (pt), as in any presentation
// program: on screen 1 pt = 4/3 units.

export const SLIDE_W = 960;
export type PageSize = "16:9" | "4:3";
export const slideHeight = (size: PageSize) => (size === "4:3" ? 720 : 540);
export const PT = 4 / 3;

/** Colours: "#rrggbb" or a theme reference ("$accent1", "$text"…), which changes with the theme. */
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
  /** Background decoration for slides that don't have their own. */
  background?: Background | null;
  /** Title style: uppercase, weight. */
  titleCaps?: boolean;
  titleWeight?: number;
  /** Accent bar next to the title (some themes). */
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

/** Attributes of a text run ("delta" format: character attributes on the text, paragraph ones on its "\n"). */
export type TextAttrs = {
  b?: boolean;
  i?: boolean;
  u?: boolean;
  s?: boolean;
  color?: Color;
  /** Size in pt. */
  size?: number;
  font?: string;
  link?: string;
  // Paragraph attributes (on the "\n" that closes the paragraph):
  align?: "left" | "center" | "right" | "justify";
  list?: "bullet" | "ordered";
  indent?: number;
  /** Line spacing (multiple: 1, 1.15, 1.5, 2). */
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
  /** Stacking order (higher = in front). */
  z: number;
  locked?: boolean;
  /** Elements with the same group are selected and moved together. */
  group?: string | null;
  placeholder?: Placeholder | null;
  anim?: Animation | null;
  opacity?: number;
};

export type TextStyle = {
  /** Base size in pt (runs can override it). */
  fontSize?: number;
  color?: Color;
  font?: "heading" | "body" | string;
  bold?: boolean;
  valign?: "top" | "middle" | "bottom";
  /** Text fit: "shrink" reduces the size if it doesn't fit. */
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
    /** Arrows at the ends (lines). */
    startArrow?: boolean;
    endArrow?: boolean;
    /** Lines go from the top-left corner to the bottom-right unless flipped. */
    flipH?: boolean;
    flipV?: boolean;
    text: Delta;
  };
export type ImageElement = Base & {
  type: "image";
  src: string;
  /** Drive item it comes from (if it was uploaded to Drive). */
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
  /** Cells as "row:column". */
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
  /** If set, a section with that name starts here. */
  section?: string | null;
};

export type Deck = {
  format: "rustmail-slides";
  version: 1;
  size: PageSize;
  theme: Theme;
  slides: Slide[];
};

/** Outline schema used by the AI and the MCP tools. */
export type OutlineSlide = { title: string; bullets?: string[]; notes?: string; layout?: LayoutId; subtitle?: string };
export type Outline = { title: string; subtitle?: string; slides: OutlineSlide[] };

let counter = 0;
/** Short, unique identifier (it doesn't need to be global: it just mustn't clash within the document). */
export function uid(prefix = ""): string {
  counter = (counter + 1) % 1679616;
  const rnd = Math.floor(Math.random() * 2176782336).toString(36).padStart(6, "0");
  return `${prefix}${Date.now().toString(36).slice(-5)}${counter.toString(36)}${rnd}`;
}
