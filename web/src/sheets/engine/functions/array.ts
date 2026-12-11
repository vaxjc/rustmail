import { Arr, err, isError, type Scalar } from "../values";
import { compare, int, toArray, toBool, toMatrix, type FnSpec } from "./helpers";

const E = Infinity;

function rowKey(row: Scalar[]): string {
  return row.map((v) => (typeof v === "string" ? `s:${v.toLowerCase()}` : `${typeof v}:${String(v)}`)).join("\u0001");
}

export function arrayFunctions(): FnSpec[] {
  return [
    {
      name: "FILTER", es: "FILTRAR", cat: "array", args: ["matriz", "condición1", "[condición2, ...]"], desc: "Filas (o columnas) que cumplen las condiciones (desborda).", min: 2, max: E,
      impl: (ctx, [a, ...conds]) => {
        if (isError(a)) return a;
        const data = toArray(a);
        const rows = data.length;
        const cols = rows ? data[0].length : 0;
        const cms = conds.map(toMatrix);
        // ¿Filtra filas (condición en columna) o columnas (condición en fila)?
        const byRows = cms.every((m) => m.rows === rows && m.cols === 1);
        const byCols = !byRows && cms.every((m) => m.cols === cols && m.rows === 1);
        if (!byRows && !byCols) return err("#VALUE!");
        const keep = (i: number) => {
          for (const m of cms) {
            const v = byRows ? m.get(i, 0) : m.get(0, i);
            if (isError(v)) return v;
            const b = toBool(ctx, v);
            if (isError(b)) return b;
            if (!b) return false;
          }
          return true;
        };
        if (byRows) {
          const out: Scalar[][] = [];
          for (let i = 0; i < rows; i++) {
            const k = keep(i);
            if (isError(k)) return k;
            if (k) out.push(data[i]);
          }
          return out.length ? new Arr(out) : err("#CALC!", "Ningún resultado");
        }
        const idx: number[] = [];
        for (let j = 0; j < cols; j++) {
          const k = keep(j);
          if (isError(k)) return k;
          if (k) idx.push(j);
        }
        if (!idx.length) return err("#CALC!", "Ningún resultado");
        return new Arr(data.map((r) => idx.map((j) => r[j])));
      },
    },
    {
      name: "SORT", es: "ORDENAR", cat: "array", args: ["matriz", "[índice_orden]", "[orden]", "[por_columna]"], desc: "Ordena un rango (desborda). Orden 1 ascendente, -1 descendente.", min: 1, max: 4,
      impl: (ctx, [a, idx, ord, byCol]) => {
        if (isError(a)) return a;
        let data = toArray(a);
        const col = byCol === undefined || byCol === null ? false : toBool(ctx, byCol as Scalar);
        if (isError(col)) return col;
        if (col) data = transpose(data);
        const indexes = idx === undefined || idx === null ? [1] : toArray(idx).flat();
        const orders = ord === undefined || ord === null ? [1] : toArray(ord).flat();
        const keys: { i: number; dir: number }[] = [];
        for (let k = 0; k < indexes.length; k++) {
          const i = typeof indexes[k] === "number" ? Math.trunc(indexes[k] as number) : NaN;
          const d = typeof orders[k] === "number" ? (orders[k] as number) : typeof orders[0] === "number" ? (orders[0] as number) : 1;
          if (!(i >= 1 && i <= (data[0]?.length ?? 0))) return err("#VALUE!");
          if (d !== 1 && d !== -1) return err("#VALUE!");
          keys.push({ i: i - 1, dir: d });
        }
        const sorted = [...data].sort((x, y) => {
          for (const k of keys) {
            const c = sortCompare(x[k.i], y[k.i]);
            if (c) return c * k.dir;
          }
          return 0;
        });
        return new Arr(col ? transpose(sorted) : sorted);
      },
    },
    {
      name: "SORTBY", es: "ORDENARPOR", cat: "array", args: ["matriz", "por_matriz1", "[orden1]", "[por_matriz2, orden2, ...]"], desc: "Ordena un rango según otros rangos (desborda).", min: 2, max: E,
      impl: (ctx, [a, ...rest]) => {
        if (isError(a)) return a;
        const data = toArray(a);
        const keys: { vals: Scalar[]; dir: number }[] = [];
        for (let i = 0; i < rest.length; i += 2) {
          const vals = toArray(rest[i]).flat();
          if (vals.length !== data.length) return err("#VALUE!");
          const d = rest[i + 1] === undefined ? 1 : int(ctx, rest[i + 1]);
          if (isError(d)) return d;
          keys.push({ vals, dir: d < 0 ? -1 : 1 });
        }
        const order = data.map((_, i) => i).sort((x, y) => {
          for (const k of keys) {
            const c = sortCompare(k.vals[x], k.vals[y]);
            if (c) return c * k.dir;
          }
          return x - y;
        });
        return new Arr(order.map((i) => data[i]));
      },
    },
    {
      name: "UNIQUE", es: "UNICOS", cat: "array", args: ["matriz", "[por_columna]", "[aparece_una_vez]"], desc: "Valores únicos de un rango (desborda).", min: 1, max: 3,
      impl: (ctx, [a, byCol, once]) => {
        if (isError(a)) return a;
        const col = byCol === undefined || byCol === null ? false : toBool(ctx, byCol as Scalar);
        const exactlyOnce = once === undefined || once === null ? false : toBool(ctx, once as Scalar);
        if (isError(col)) return col;
        if (isError(exactlyOnce)) return exactlyOnce;
        let data = toArray(a);
        if (col) data = transpose(data);
        const counts = new Map<string, number>();
        for (const r of data) counts.set(rowKey(r), (counts.get(rowKey(r)) ?? 0) + 1);
        const seen = new Set<string>();
        const out: Scalar[][] = [];
        for (const r of data) {
          const k = rowKey(r);
          if (seen.has(k)) continue;
          seen.add(k);
          if (exactlyOnce && counts.get(k)! > 1) continue;
          out.push(r);
        }
        if (!out.length) return err("#CALC!");
        return new Arr(col ? transpose(out) : out);
      },
    },
    {
      name: "FLATTEN", es: "APLANAR", cat: "array", args: ["rango1", "[rango2, ...]"], desc: "Todos los valores en una columna.", min: 1, max: E,
      impl: (_ctx, args) => {
        const out: Scalar[] = [];
        for (const a of args) for (const r of toArray(a)) for (const v of r) if (v !== null) out.push(v);
        return out.length ? Arr.fromColumn(out) : err("#CALC!");
      },
    },
    {
      name: "TOCOL", es: "ENCOL", cat: "array", args: ["matriz", "[ignorar]"], desc: "Matriz convertida en una columna.", min: 1, max: 2,
      impl: (ctx, [a, ig]) => {
        const mode = ig === undefined || ig === null ? 0 : int(ctx, ig);
        if (isError(mode)) return mode;
        const out: Scalar[] = [];
        for (const r of toArray(a))
          for (const v of r) {
            if ((mode === 1 || mode === 3) && v === null) continue;
            if ((mode === 2 || mode === 3) && isError(v)) continue;
            out.push(v);
          }
        return out.length ? Arr.fromColumn(out) : err("#CALC!");
      },
    },
    {
      name: "TOROW", es: "ENFILA", cat: "array", args: ["matriz", "[ignorar]"], desc: "Matriz convertida en una fila.", min: 1, max: 2,
      impl: (ctx, [a, ig]) => {
        const mode = ig === undefined || ig === null ? 0 : int(ctx, ig);
        if (isError(mode)) return mode;
        const out: Scalar[] = [];
        for (const r of toArray(a))
          for (const v of r) {
            if ((mode === 1 || mode === 3) && v === null) continue;
            if ((mode === 2 || mode === 3) && isError(v)) continue;
            out.push(v);
          }
        return out.length ? Arr.fromRow(out) : err("#CALC!");
      },
    },
  ];
}

function transpose(d: Scalar[][]): Scalar[][] {
  if (!d.length) return d;
  return d[0].map((_, c) => d.map((r) => r[c]));
}

/** Orden de ORDENAR: vacías al final. */
function sortCompare(a: Scalar, b: Scalar): number {
  if (a === null && b === null) return 0;
  if (a === null) return 1;
  if (b === null) return -1;
  return compare(a, b);
}
