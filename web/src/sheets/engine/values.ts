// Formula engine values: scalars, errors, arrays and references.

import { t } from "./engine.i18n";

export type ErrorCode =
  | "#NULL!"
  | "#DIV/0!"
  | "#VALUE!"
  | "#REF!"
  | "#NAME?"
  | "#NUM!"
  | "#N/A"
  | "#SPILL!"
  | "#CYCLE!"
  | "#CALC!";

export const ERROR_CODES: ErrorCode[] = ["#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A", "#SPILL!", "#CYCLE!", "#CALC!"];

/** Spanish error names (as shown with the "es" locale). */
export const ERROR_ES: Record<ErrorCode, string> = {
  "#NULL!": "#¡NULO!",
  "#DIV/0!": "#¡DIV/0!",
  "#VALUE!": "#¡VALOR!",
  "#REF!": "#¡REF!",
  "#NAME?": "#¿NOMBRE?",
  "#NUM!": "#¡NUM!",
  "#N/A": "#N/A",
  "#SPILL!": "#¡DESBORDAMIENTO!",
  "#CYCLE!": "#CICLO!",
  "#CALC!": "#¡CALC!",
};

const ERROR_HELP_KEYS = {
  "#NULL!": "errorHelp.null",
  "#DIV/0!": "errorHelp.div0",
  "#VALUE!": "errorHelp.value",
  "#REF!": "errorHelp.ref",
  "#NAME?": "errorHelp.name",
  "#NUM!": "errorHelp.num",
  "#N/A": "errorHelp.na",
  "#SPILL!": "errorHelp.spill",
  "#CYCLE!": "errorHelp.cycle",
  "#CALC!": "errorHelp.calc",
} as const satisfies Record<ErrorCode, string>;

/** What each error means, in the interface language (getters: translated when read). */
export const ERROR_HELP: Record<ErrorCode, string> = Object.defineProperties(
  {} as Record<ErrorCode, string>,
  Object.fromEntries(ERROR_CODES.map((c) => [c, { get: () => t(ERROR_HELP_KEYS[c]), enumerable: true }])),
);

/** Error detail: fixed text or a function that translates it when read (follows the interface language). */
export type ErrorMessage = string | (() => string);

export class FormulaError {
  readonly #message?: ErrorMessage;
  constructor(
    public readonly code: ErrorCode,
    message?: ErrorMessage,
  ) {
    this.#message = message;
  }
  get message(): string | undefined {
    const m = this.#message;
    return typeof m === "function" ? m() : m;
  }
  toString() {
    return this.code;
  }
}

export const err = (code: ErrorCode, message?: ErrorMessage) => new FormulaError(code, message);
export const isError = (v: unknown): v is FormulaError => v instanceof FormulaError;

/** Scalar value. `null` = empty cell. */
export type Scalar = number | string | boolean | FormulaError | null;

/** Array of values (result of ranges and array functions). */
export interface Matrix {
  readonly rows: number;
  readonly cols: number;
  get(r: number, c: number): Scalar;
}

export class Arr implements Matrix {
  readonly rows: number;
  readonly cols: number;
  constructor(public readonly data: Scalar[][]) {
    this.rows = data.length;
    this.cols = data.length ? data[0].length : 0;
  }
  get(r: number, c: number): Scalar {
    const row = this.data[r];
    if (!row) return null;
    const v = row[c];
    return v === undefined ? null : v;
  }
  static fromColumn(vals: Scalar[]) {
    return new Arr(vals.map((v) => [v]));
  }
  static fromRow(vals: Scalar[]) {
    return new Arr([vals]);
  }
}

export const isMatrix = (v: unknown): v is Matrix =>
  !!v && typeof v === "object" && !(v instanceof FormulaError) && "rows" in (v as object) && "get" in (v as object);

/** Reference to an area (resolved: sheet by id, 0-based indices, both ends included). */
export class RefValue implements Matrix {
  constructor(
    public readonly sheet: string,
    public readonly r1: number,
    public readonly c1: number,
    public readonly r2: number,
    public readonly c2: number,
    private readonly reader: (sheet: string, r: number, c: number) => Scalar,
  ) {}
  get rows() {
    return this.r2 - this.r1 + 1;
  }
  get cols() {
    return this.c2 - this.c1 + 1;
  }
  get(r: number, c: number): Scalar {
    return this.reader(this.sheet, this.r1 + r, this.c1 + c);
  }
  get isCell() {
    return this.r1 === this.r2 && this.c1 === this.c2;
  }
  /** Sub-area (indices relative to this reference). */
  subRef(r1: number, c1: number, r2: number, c2: number): RefValue {
    return new RefValue(this.sheet, this.r1 + r1, this.c1 + c1, this.r1 + r2, this.c1 + c2, this.reader);
  }
}

export const isRef = (v: unknown): v is RefValue => v instanceof RefValue;

/** Any value an expression can produce. */
export type Value = Scalar | Matrix;

/** Time and date: spreadsheet-style serial numbers (days since 1899-12-30). */
const EPOCH = Date.UTC(1899, 11, 30);
const DAY_MS = 86400000;

export function dateToSerial(y: number, m: number, d: number): number {
  // 1-based m; allows overflow (month 13 = next January, day 0 = last day of the previous month).
  return Math.round((Date.UTC(y, m - 1, d) - EPOCH) / DAY_MS);
}

export function serialToDate(serial: number): { y: number; m: number; d: number; wd: number } {
  const ms = EPOCH + Math.floor(serial) * DAY_MS;
  const dt = new Date(ms);
  return { y: dt.getUTCFullYear(), m: dt.getUTCMonth() + 1, d: dt.getUTCDate(), wd: dt.getUTCDay() };
}

export function serialToTime(serial: number): { h: number; mi: number; s: number; ms: number } {
  let frac = serial - Math.floor(serial);
  let total = Math.round(frac * DAY_MS);
  if (total >= DAY_MS) total = DAY_MS - 1;
  const h = Math.floor(total / 3600000);
  total -= h * 3600000;
  const mi = Math.floor(total / 60000);
  total -= mi * 60000;
  const s = Math.floor(total / 1000);
  frac = total - s * 1000;
  return { h, mi, s, ms: frac };
}

export function nowSerial(now = new Date()): number {
  const local = Date.UTC(now.getFullYear(), now.getMonth(), now.getDate(), now.getHours(), now.getMinutes(), now.getSeconds(), now.getMilliseconds());
  return (local - EPOCH) / DAY_MS;
}

export function todaySerial(now = new Date()): number {
  return dateToSerial(now.getFullYear(), now.getMonth() + 1, now.getDate());
}
