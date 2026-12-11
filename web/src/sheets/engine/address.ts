// Direcciones A1: columnas por letras, filas desde 1 (internamente todo en base 0).

export const MAX_COLS = 18278; // ZZZ
export const MAX_ROWS = 10_000_000;

export function colName(c: number): string {
  let n = c + 1;
  let s = "";
  while (n > 0) {
    const m = (n - 1) % 26;
    s = String.fromCharCode(65 + m) + s;
    n = Math.floor((n - 1) / 26);
  }
  return s;
}

export function colIndex(name: string): number {
  let n = 0;
  for (let i = 0; i < name.length; i++) {
    const ch = name.charCodeAt(i) & ~32; // mayúscula
    if (ch < 65 || ch > 90) return -1;
    n = n * 26 + (ch - 64);
  }
  return n - 1;
}

export interface CellAddr {
  row: number;
  col: number;
  absRow?: boolean;
  absCol?: boolean;
}

export interface RangeAddr {
  sheet?: string;
  r1: number;
  c1: number;
  r2: number;
  c2: number;
}

const CELL_RE = /^(\$?)([A-Za-z]{1,3})(\$?)(\d+)$/;

export function parseCell(s: string): CellAddr | null {
  const m = CELL_RE.exec(s.trim());
  if (!m) return null;
  const col = colIndex(m[2]);
  const row = parseInt(m[4], 10) - 1;
  if (col < 0 || col >= MAX_COLS || row < 0 || row >= MAX_ROWS) return null;
  return { row, col, absCol: m[1] === "$", absRow: m[3] === "$" };
}

export function cellName(row: number, col: number, absRow = false, absCol = false): string {
  return `${absCol ? "$" : ""}${colName(col)}${absRow ? "$" : ""}${row + 1}`;
}

/** Nombre de hoja tal como se escribe en una referencia (con comillas si hace falta). */
export function quoteSheet(name: string): string {
  if (/^[A-Za-z_ÁÉÍÓÚÜÑáéíóúüñ][A-Za-z0-9_.ÁÉÍÓÚÜÑáéíóúüñ]*$/.test(name) && !CELL_RE.test(name) && !/^[A-Za-z]{1,3}$/.test(name) && !/^R\d*C\d*$/i.test(name))
    return name;
  return `'${name.replace(/'/g, "''")}'`;
}

export function rangeName(r: RangeAddr, withSheet = false): string {
  const a = cellName(r.r1, r.c1);
  const b = cellName(r.r2, r.c2);
  const body = a === b ? a : `${a}:${b}`;
  return withSheet && r.sheet ? `${quoteSheet(r.sheet)}!${body}` : body;
}

/** «A1», «A1:B3», «Hoja 1!A1:B3», «A:C», «2:5». Sin hoja si no se indica. */
export function parseRange(text: string): RangeAddr | null {
  let s = text.trim();
  let sheet: string | undefined;
  const bang = s.lastIndexOf("!");
  if (bang >= 0) {
    sheet = s.slice(0, bang);
    if (sheet.startsWith("'") && sheet.endsWith("'")) sheet = sheet.slice(1, -1).replace(/''/g, "'");
    s = s.slice(bang + 1);
  }
  const parts = s.split(":");
  if (parts.length > 2 || !parts[0]) return null;
  const a = parts[0].replace(/\$/g, "");
  const b = (parts[1] ?? parts[0]).replace(/\$/g, "");
  const ca = parseCell(a);
  const cb = parseCell(b);
  if (ca && cb)
    return { sheet, r1: Math.min(ca.row, cb.row), c1: Math.min(ca.col, cb.col), r2: Math.max(ca.row, cb.row), c2: Math.max(ca.col, cb.col) };
  if (/^[A-Za-z]{1,3}$/.test(a) && /^[A-Za-z]{1,3}$/.test(b)) {
    const x = colIndex(a);
    const y = colIndex(b);
    return { sheet, r1: 0, c1: Math.min(x, y), r2: MAX_ROWS - 1, c2: Math.max(x, y) };
  }
  if (/^\d+$/.test(a) && /^\d+$/.test(b)) {
    const x = parseInt(a, 10) - 1;
    const y = parseInt(b, 10) - 1;
    if (x < 0 || y < 0) return null;
    return { sheet, r1: Math.min(x, y), c1: 0, r2: Math.max(x, y), c2: MAX_COLS - 1 };
  }
  return null;
}

/** Clave numérica de una celda dentro de una hoja. */
export const COL_SPAN = 1 << 15; // 32768 > MAX_COLS
export const key = (r: number, c: number) => r * COL_SPAN + c;
export const keyRow = (k: number) => Math.floor(k / COL_SPAN);
export const keyCol = (k: number) => k % COL_SPAN;
