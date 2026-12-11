import { err, isError, isMatrix, type Value } from "../values";
import { collectNums, num, toMatrix, type Ctx, type FnSpec } from "./helpers";

const E = Infinity;

function agg(name: string, es: string, desc: string, f: (ns: number[]) => number | ReturnType<typeof err>, allA = false): FnSpec {
  return {
    name,
    es,
    cat: "stats",
    args: ["valor1", "[valor2, ...]"],
    desc,
    min: 1,
    max: E,
    impl: (ctx, args) => {
      const ns = collectNums(ctx, args, { allA });
      if (isError(ns)) return ns;
      return f(ns);
    },
  };
}

const mean = (ns: number[]) => ns.reduce((a, b) => a + b, 0) / ns.length;

function variance(ns: number[], sample: boolean) {
  const n = ns.length;
  if (n < (sample ? 2 : 1)) return err("#DIV/0!");
  const m = mean(ns);
  let s = 0;
  for (const x of ns) s += (x - m) * (x - m);
  return s / (sample ? n - 1 : n);
}

function percentile(ns: number[], k: number, exclusive = false) {
  if (!ns.length) return err("#NUM!");
  const s = [...ns].sort((a, b) => a - b);
  const n = s.length;
  if (exclusive) {
    const pos = k * (n + 1) - 1;
    if (pos < 0 || pos > n - 1) return err("#NUM!");
    const lo = Math.floor(pos);
    return s[lo] + (pos - lo) * ((s[lo + 1] ?? s[lo]) - s[lo]);
  }
  if (k < 0 || k > 1) return err("#NUM!");
  const pos = k * (n - 1);
  const lo = Math.floor(pos);
  const hi = Math.min(n - 1, lo + 1);
  return s[lo] + (pos - lo) * (s[hi] - s[lo]);
}

/** Pares (x, y) numéricos de dos rangos del mismo tamaño. */
function pairs(a: Value, b: Value): [number[], number[]] | ReturnType<typeof err> {
  const A = toMatrix(a);
  const B = toMatrix(b);
  if (A.rows * A.cols !== B.rows * B.cols) return err("#N/A");
  const xs: number[] = [];
  const ys: number[] = [];
  for (let i = 0; i < A.rows * A.cols; i++) {
    const x = A.get(Math.floor(i / A.cols), i % A.cols);
    const y = B.get(Math.floor(i / B.cols), i % B.cols);
    if (isError(x)) return x;
    if (isError(y)) return y;
    if (typeof x === "number" && typeof y === "number") {
      xs.push(x);
      ys.push(y);
    }
  }
  return [xs, ys];
}

function linreg(xs: number[], ys: number[]) {
  const mx = mean(xs);
  const my = mean(ys);
  let sxy = 0;
  let sxx = 0;
  for (let i = 0; i < xs.length; i++) {
    sxy += (xs[i] - mx) * (ys[i] - my);
    sxx += (xs[i] - mx) ** 2;
  }
  if (sxx === 0) return null;
  const slope = sxy / sxx;
  return { slope, intercept: my - slope * mx };
}

function kth(ctx: Ctx, arr: Value, k: Value, largest: boolean) {
  const ns = collectNums(ctx, [isMatrix(arr) ? arr : toMatrix(arr)]);
  if (isError(ns)) return ns;
  const kk = num(ctx, k);
  if (isError(kk)) return kk;
  const i = Math.ceil(kk) - 1;
  if (i < 0 || i >= ns.length) return err("#NUM!");
  const s = [...ns].sort((a, b) => (largest ? b - a : a - b));
  return s[i];
}

function rank(ctx: Ctx, v: Value, ref: Value, order: Value | undefined, avg: boolean) {
  const x = num(ctx, v);
  if (isError(x)) return x;
  const ns = collectNums(ctx, [toMatrix(ref)]);
  if (isError(ns)) return ns;
  const asc = order !== undefined && order !== null && num(ctx, order) !== 0;
  if (!ns.includes(x)) return err("#N/A");
  const better = ns.filter((n) => (asc ? n < x : n > x)).length;
  if (!avg) return better + 1;
  const same = ns.filter((n) => n === x).length;
  return better + (same + 1) / 2;
}

export function statsFunctions(): FnSpec[] {
  return [
    agg("AVERAGE", "PROMEDIO", "Media aritmética.", (ns) => (ns.length ? mean(ns) : err("#DIV/0!"))),
    agg("AVERAGEA", "PROMEDIOA", "Media contando texto como 0 y lógicos como 1 o 0.", (ns) => (ns.length ? mean(ns) : err("#DIV/0!")), true),
    agg("MAX", "MAX", "Valor máximo.", (ns) => (ns.length ? maxOf(ns) : 0)),
    agg("MIN", "MIN", "Valor mínimo.", (ns) => (ns.length ? minOf(ns) : 0)),
    agg("MAXA", "MAXA", "Máximo contando texto y lógicos.", (ns) => (ns.length ? maxOf(ns) : 0), true),
    agg("MINA", "MINA", "Mínimo contando texto y lógicos.", (ns) => (ns.length ? minOf(ns) : 0), true),
    agg("MEDIAN", "MEDIANA", "Mediana.", (ns) => {
      if (!ns.length) return err("#NUM!");
      const s = [...ns].sort((a, b) => a - b);
      const m = s.length >> 1;
      return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
    }),
    agg("MODE", "MODA", "Valor más frecuente.", mode),
    agg("MODE.SNGL", "MODA.UNO", "Valor más frecuente.", mode),
    agg("STDEV", "DESVEST", "Desviación estándar de una muestra.", (ns) => sqrtOrErr(variance(ns, true))),
    agg("STDEV.S", "DESVEST.M", "Desviación estándar de una muestra.", (ns) => sqrtOrErr(variance(ns, true))),
    agg("STDEVP", "DESVESTP", "Desviación estándar de la población.", (ns) => sqrtOrErr(variance(ns, false))),
    agg("STDEV.P", "DESVEST.P", "Desviación estándar de la población.", (ns) => sqrtOrErr(variance(ns, false))),
    agg("VAR", "VAR", "Varianza de una muestra.", (ns) => variance(ns, true)),
    agg("VAR.S", "VAR.S", "Varianza de una muestra.", (ns) => variance(ns, true)),
    agg("VARP", "VARP", "Varianza de la población.", (ns) => variance(ns, false)),
    agg("VAR.P", "VAR.P", "Varianza de la población.", (ns) => variance(ns, false)),
    agg("GEOMEAN", "MEDIA.GEOM", "Media geométrica.", (ns) => (!ns.length || ns.some((x) => x <= 0) ? err("#NUM!") : Math.exp(ns.reduce((a, b) => a + Math.log(b), 0) / ns.length))),
    agg("HARMEAN", "MEDIA.ARMO", "Media armónica.", (ns) => (!ns.length || ns.some((x) => x <= 0) ? err("#NUM!") : ns.length / ns.reduce((a, b) => a + 1 / b, 0))),
    agg("AVEDEV", "DESVPROM", "Desviación absoluta media.", (ns) => {
      if (!ns.length) return err("#NUM!");
      const m = mean(ns);
      return ns.reduce((a, b) => a + Math.abs(b - m), 0) / ns.length;
    }),
    {
      name: "COUNT", es: "CONTAR", cat: "stats", args: ["valor1", "[valor2, ...]"], desc: "Cuenta los números.", min: 1, max: E,
      impl: (ctx, args) => {
        let n = 0;
        for (const a of args) {
          if (isMatrix(a)) {
            for (let r = 0; r < a.rows; r++) for (let c = 0; c < a.cols; c++) if (typeof a.get(r, c) === "number") n++;
          } else if (typeof a === "number" || typeof a === "boolean" || (typeof a === "string" && !isError(num(ctx, a)))) n++;
        }
        return n;
      },
    },
    {
      name: "COUNTA", es: "CONTARA", cat: "stats", args: ["valor1", "[valor2, ...]"], desc: "Cuenta las celdas no vacías.", min: 1, max: E,
      impl: (_ctx, args) => {
        let n = 0;
        for (const a of args) {
          if (isMatrix(a)) {
            for (let r = 0; r < a.rows; r++) for (let c = 0; c < a.cols; c++) if (a.get(r, c) !== null) n++;
          } else if (a !== null && a !== undefined) n++;
        }
        return n;
      },
    },
    {
      name: "COUNTBLANK", es: "CONTAR.BLANCO", cat: "stats", args: ["rango"], desc: "Cuenta las celdas vacías.", min: 1, max: 1,
      impl: (_ctx, [a]) => {
        const m = toMatrix(a);
        let n = 0;
        for (let r = 0; r < m.rows; r++)
          for (let c = 0; c < m.cols; c++) {
            const v = m.get(r, c);
            if (v === null || v === "") n++;
          }
        return n;
      },
    },
    {
      name: "COUNTUNIQUE", es: "CONTAR.UNICOS", cat: "stats", args: ["valor1", "[valor2, ...]"], desc: "Cuenta los valores distintos.", min: 1, max: E,
      impl: (_ctx, args) => {
        const seen = new Set<string>();
        for (const a of args) {
          const m = toMatrix(a);
          for (let r = 0; r < m.rows; r++)
            for (let c = 0; c < m.cols; c++) {
              const v = m.get(r, c);
              if (v === null || v === "") continue;
              seen.add(typeof v === "string" ? `s:${v.toLowerCase()}` : `${typeof v}:${String(v)}`);
            }
        }
        return seen.size;
      },
    },
    { name: "LARGE", es: "K.ESIMO.MAYOR", cat: "stats", args: ["matriz", "k"], desc: "El k-ésimo mayor valor.", min: 2, max: 2, impl: (ctx, [a, k]) => kth(ctx, a, k, true) },
    { name: "SMALL", es: "K.ESIMO.MENOR", cat: "stats", args: ["matriz", "k"], desc: "El k-ésimo menor valor.", min: 2, max: 2, impl: (ctx, [a, k]) => kth(ctx, a, k, false) },
    { name: "RANK", es: "JERARQUIA", cat: "stats", args: ["número", "referencia", "[orden]"], desc: "Posición de un número en una lista.", min: 2, max: 3, impl: (ctx, [v, r, o]) => rank(ctx, v, r, o, false) },
    { name: "RANK.EQ", es: "JERARQUIA.EQV", cat: "stats", args: ["número", "referencia", "[orden]"], desc: "Posición de un número en una lista.", min: 2, max: 3, impl: (ctx, [v, r, o]) => rank(ctx, v, r, o, false) },
    { name: "RANK.AVG", es: "JERARQUIA.MEDIA", cat: "stats", args: ["número", "referencia", "[orden]"], desc: "Posición media en caso de empate.", min: 2, max: 3, impl: (ctx, [v, r, o]) => rank(ctx, v, r, o, true) },
    {
      name: "PERCENTILE", es: "PERCENTIL", cat: "stats", args: ["matriz", "k"], desc: "Percentil k (0 a 1).", min: 2, max: 2,
      impl: (ctx, [a, k]) => {
        const ns = collectNums(ctx, [toMatrix(a)]);
        const kk = num(ctx, k);
        if (isError(ns)) return ns;
        if (isError(kk)) return kk;
        return percentile(ns, kk);
      },
    },
    {
      name: "PERCENTILE.INC", es: "PERCENTIL.INC", cat: "stats", args: ["matriz", "k"], desc: "Percentil k (0 a 1, inclusivo).", min: 2, max: 2,
      impl: (ctx, [a, k]) => {
        const ns = collectNums(ctx, [toMatrix(a)]);
        const kk = num(ctx, k);
        if (isError(ns)) return ns;
        if (isError(kk)) return kk;
        return percentile(ns, kk);
      },
    },
    {
      name: "PERCENTILE.EXC", es: "PERCENTIL.EXC", cat: "stats", args: ["matriz", "k"], desc: "Percentil k (exclusivo).", min: 2, max: 2,
      impl: (ctx, [a, k]) => {
        const ns = collectNums(ctx, [toMatrix(a)]);
        const kk = num(ctx, k);
        if (isError(ns)) return ns;
        if (isError(kk)) return kk;
        return percentile(ns, kk, true);
      },
    },
    {
      name: "QUARTILE", es: "CUARTIL", cat: "stats", args: ["matriz", "cuartil"], desc: "Cuartil (0 a 4).", min: 2, max: 2,
      impl: (ctx, [a, q]) => {
        const ns = collectNums(ctx, [toMatrix(a)]);
        const qq = num(ctx, q);
        if (isError(ns)) return ns;
        if (isError(qq)) return qq;
        const k = Math.trunc(qq);
        if (k < 0 || k > 4) return err("#NUM!");
        return percentile(ns, k / 4);
      },
    },
    {
      name: "CORREL", es: "COEF.DE.CORREL", cat: "stats", args: ["matriz1", "matriz2"], desc: "Coeficiente de correlación.", min: 2, max: 2,
      impl: (_ctx, [a, b]) => {
        const p = pairs(a, b);
        if (isError(p)) return p;
        const [xs, ys] = p;
        if (xs.length < 2) return err("#DIV/0!");
        const mx = mean(xs);
        const my = mean(ys);
        let sxy = 0;
        let sxx = 0;
        let syy = 0;
        for (let i = 0; i < xs.length; i++) {
          sxy += (xs[i] - mx) * (ys[i] - my);
          sxx += (xs[i] - mx) ** 2;
          syy += (ys[i] - my) ** 2;
        }
        if (!sxx || !syy) return err("#DIV/0!");
        return sxy / Math.sqrt(sxx * syy);
      },
    },
    {
      name: "SLOPE", es: "PENDIENTE", cat: "stats", args: ["conocido_y", "conocido_x"], desc: "Pendiente de la recta de regresión.", min: 2, max: 2,
      impl: (_ctx, [y, x]) => {
        const p = pairs(x, y);
        if (isError(p)) return p;
        const r = linreg(p[0], p[1]);
        return r ? r.slope : err("#DIV/0!");
      },
    },
    {
      name: "INTERCEPT", es: "INTERSECCION.EJE", cat: "stats", args: ["conocido_y", "conocido_x"], desc: "Ordenada en el origen de la recta de regresión.", min: 2, max: 2,
      impl: (_ctx, [y, x]) => {
        const p = pairs(x, y);
        if (isError(p)) return p;
        const r = linreg(p[0], p[1]);
        return r ? r.intercept : err("#DIV/0!");
      },
    },
    {
      name: "FORECAST", es: "PRONOSTICO", cat: "stats", args: ["x", "conocido_y", "conocido_x"], desc: "Valor previsto por regresión lineal.", min: 3, max: 3,
      impl: (ctx, [xv, y, x]) => {
        const xx = num(ctx, xv);
        if (isError(xx)) return xx;
        const p = pairs(x, y);
        if (isError(p)) return p;
        const r = linreg(p[0], p[1]);
        return r ? r.intercept + r.slope * xx : err("#DIV/0!");
      },
    },
  ];
}

function mode(ns: number[]) {
  if (!ns.length) return err("#N/A");
  const counts = new Map<number, number>();
  let best = ns[0];
  let bestN = 0;
  for (const x of ns) {
    const n = (counts.get(x) ?? 0) + 1;
    counts.set(x, n);
    if (n > bestN) {
      best = x;
      bestN = n;
    }
  }
  return bestN < 2 ? err("#N/A") : best;
}

function sqrtOrErr(v: number | ReturnType<typeof err>) {
  return isError(v) ? v : Math.sqrt(v);
}

export type { Ctx };

function maxOf(ns: number[]) {
  let m = -Infinity;
  for (const x of ns) if (x > m) m = x;
  return m;
}
function minOf(ns: number[]) {
  let m = Infinity;
  for (const x of ns) if (x < m) m = x;
  return m;
}
