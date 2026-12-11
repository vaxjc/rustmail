// Tipos del modelo de hoja de cálculo guardado en Yjs.
//
// Estructura del Y.Doc (tipos raíz, para que dos personas nunca creen el mismo contenedor a la vez):
//   sheetOrder : Y.Array<string>          ids de hoja en orden
//   sheets     : Y.Map<Y.Map>             id → hoja
//   names      : Y.Map<string>            nombre definido → referencia canónica («Hoja1!$A$1:$B$4»)
//   wbSettings : Y.Map                    lang ("es" | "en"), decimal ("," | ".")
//   calc       : Y.Map                    caché de resultados de fórmulas (para lectores sin motor: MCP)
// Cada hoja (Y.Map):
//   name, color, hidden, frozenRows, frozenCols
//   rows, cols : Y.Array<string>          ids estables de fila/columna (insertar = insertar un id)
//   cells      : Y.Map<Raw>               «idFila:idCol» → número | texto | lógico | «=fórmula» canónica
//   styles     : Y.Map<Style>             «idFila:idCol» → estilo
//   rowMeta    : Y.Map<RowMeta>           idFila → alto, oculta, estilo de fila
//   colMeta    : Y.Map<ColMeta>           idCol → ancho, oculta, estilo de columna
//   merges, validations, condFormats, charts : Y.Map<id, …> con rangos por ids (IdRange)
//   filter     : FilterSpec | undefined
// Dos personas que editan celdas distintas tocan claves distintas: nunca hay conflicto.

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
  /** «wrap» ajusta el texto; «clip» lo recorta; sin valor desborda. */
  wrap?: "wrap" | "clip";
  /** Código de formato de número (canónico). */
  nf?: string;
  bt?: Border;
  bb?: Border;
  bl?: Border;
  br?: Border;
  /** Giro del texto en grados. */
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

/** Rango con ids de fila y columna (sobrevive a inserciones). `s` = id de hoja si no es la propia. */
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
  /** Orden (menor = primero). */
  order: number;
}

export type ChartType = "column" | "bar" | "line" | "area" | "pie" | "scatter";

export interface ChartSpec {
  type: ChartType;
  range: IdRange & { s: string };
  title?: string;
  /** La primera fila/columna son encabezados. */
  headers: boolean;
  /** Series en columnas (por defecto) o en filas. */
  byRows?: boolean;
  legend?: boolean;
  stacked?: boolean;
  /** Posición: celda (ids) y desplazamiento en píxeles. */
  anchor: { r: string; c: string; dx: number; dy: number };
  w: number;
  h: number;
  colors?: string[];
  xTitle?: string;
  yTitle?: string;
}

export interface FilterCriterion {
  /** Valores ocultos (texto tal como se muestra). */
  hidden?: string[];
  /** Condición adicional. */
  cond?: { op: "gt" | "lt" | "eq" | "neq" | "contains" | "notContains" | "blank" | "notBlank"; v?: string };
}

export interface FilterSpec {
  range: IdRange;
  /** idCol → criterio. */
  crit: Record<string, FilterCriterion>;
  /** Orden aplicado (solo informativo). */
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
