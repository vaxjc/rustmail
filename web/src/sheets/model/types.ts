// Types of the spreadsheet model stored in Yjs.
//
// Y.Doc structure (root types, so two people never create the same container at the same time):
//   sheetOrder : Y.Array<string>          sheet ids in order
//   sheets     : Y.Map<Y.Map>             id → sheet
//   names      : Y.Map<string>            defined name → canonical reference («Sheet1!$A$1:$B$4»)
//   wbSettings : Y.Map                    lang ("es" | "en"), decimal ("," | ".")
//   calc       : Y.Map                    cache of formula results (for readers without an engine: MCP)
// Each sheet (Y.Map):
//   name, color, hidden, frozenRows, frozenCols
//   rows, cols : Y.Array<string>          stable row/column ids (insert = insert an id)
//   cells      : Y.Map<Raw>               «rowId:colId» → number | text | boolean | canonical «=formula»
//   styles     : Y.Map<Style>             «rowId:colId» → style
//   rowMeta    : Y.Map<RowMeta>           rowId → height, hidden, row style
//   colMeta    : Y.Map<ColMeta>           colId → width, hidden, column style
//   merges, validations, condFormats, charts : Y.Map<id, …> with ranges by ids (IdRange)
//   filter     : FilterSpec | undefined
// Two people editing different cells touch different keys: there's never a conflict.

export type Raw = number | string | boolean;

export type HAlign = "left" | "center" | "right";
export type VAlign = "top" | "middle" | "bottom";

export interface Border {
  /** «thin», «medium», «thick», «dashed», «dotted», «double». */
  s: string;
  c: string;
}

export interface Style {
  b?: boolean;
  i?: boolean;
  u?: boolean;
  st?: boolean;
  ff?: string;
  fs?: number;
  fc?: string;
  bg?: string;
  ha?: HAlign;
  va?: VAlign;
  /** "wrap" wraps the text; "clip" clips it; no value overflows. */
  wrap?: "wrap" | "clip";
  /** Number format code (canonical). */
  nf?: string;
  bt?: Border;
  bb?: Border;
  bl?: Border;
  br?: Border;
  /** Text rotation in degrees. */
  rot?: number;
}

export interface RowMeta {
  h?: number;
  hidden?: boolean;
  style?: Style;
}

export interface ColMeta {
  w?: number;
  hidden?: boolean;
  style?: Style;
}

/** Range with row and column ids (survives insertions). `s` = sheet id if it isn't the same sheet. */
export interface IdRange {
  s?: string;
  r1: string;
  c1: string;
  r2: string;
  c2: string;
}

export interface Rect {
  r1: number;
  c1: number;
  r2: number;
  c2: number;
}

export type ValidationRule =
  | { type: "list"; values?: string[]; source?: IdRange; strict?: boolean; chip?: boolean }
  | { type: "checkbox"; on?: Raw; off?: Raw }
  | { type: "number"; op: "between" | "gt" | "lt" | "gte" | "lte" | "eq"; a: number; b?: number; strict?: boolean }
  | { type: "textLength"; max: number; strict?: boolean };

export interface Validation {
  range: IdRange;
  rule: ValidationRule;
  help?: string;
}

export type CondRule =
  | { type: "cell"; op: "gt" | "lt" | "gte" | "lte" | "eq" | "neq" | "between"; a: string; b?: string }
  | { type: "text"; op: "contains" | "notContains" | "starts" | "ends" | "eq"; a: string }
  | { type: "blank" }
  | { type: "notBlank" }
  | { type: "duplicate" }
  | { type: "formula"; f: string }
  | { type: "scale"; min: string; mid?: string; max: string };

export interface CondFormat {
  range: IdRange;
  rule: CondRule;
  style: Pick<Style, "b" | "i" | "u" | "st" | "fc" | "bg">;
  /** Order (lower = first). */
  order: number;
}

export type ChartType = "column" | "bar" | "line" | "area" | "pie" | "scatter";

export interface ChartSpec {
  type: ChartType;
  range: IdRange & { s: string };
  title?: string;
  /** The first row/column are headers. */
  headers: boolean;
  /** Series in columns (default) or in rows. */
  byRows?: boolean;
  legend?: boolean;
  stacked?: boolean;
  /** Position: cell (ids) and offset in pixels. */
  anchor: { r: string; c: string; dx: number; dy: number };
  w: number;
  h: number;
  colors?: string[];
  xTitle?: string;
  yTitle?: string;
}

export interface FilterCriterion {
  /** Hidden values (text as displayed). */
  hidden?: string[];
  /** Additional condition. */
  cond?: { op: "gt" | "lt" | "eq" | "neq" | "contains" | "notContains" | "blank" | "notBlank"; v?: string };
}

export interface FilterSpec {
  range: IdRange;
  /** colId → criterion. */
  crit: Record<string, FilterCriterion>;
  /** Applied order (informational only). */
  sort?: { c: string; dir: 1 | -1 };
}

export interface SheetInfo {
  id: string;
  name: string;
  color?: string;
  hidden?: boolean;
}

export const DEFAULT_ROW_H = 21;
export const DEFAULT_COL_W = 100;
export const DEFAULT_ROWS = 1000;
export const DEFAULT_COLS = 26;
export const DEFAULT_FONT = "Arial";
export const DEFAULT_FONT_SIZE = 10;
