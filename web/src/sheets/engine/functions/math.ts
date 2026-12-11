import { Arr, err, isError, isMatrix, type Scalar, type Value } from "../values";
import { collectNums, makeCriteria, num, scalar, toMatrix, toNum, type Ctx, type FnDef } from "./helpers";

type N = number;
const E = Infinity;

/** 1-argument math function applied element-wise. */
function m1(name: string, es: string, f: (x: N) => N | null, arg = "number"): FnDef {
  return {
    name,
    es,
    cat: "math",
    args: [arg],
    min: 1,
    max: 1,
    lift: true,
    impl: (ctx, [a]) => {
      const x = num(ctx, a);
      if (isError(x)) return x;
      const r = f(x);
      return r === null || !isFinite(r) ? err("#NUM!") : r;
    },
  };
}

function m2(name: string, es: string, args: string[], min: number, f: (x: N, y: N | undefined) => N | null | ReturnType<typeof err>): FnDef {
  return {
    name,
    es,
    cat: "math",
    args,
    min,
    max: 2,
    lift: true,
    impl: (ctx, [a, b]) => {
      const x = num(ctx, a);
      if (isError(x)) return x;
      let y: N | undefined;
      if (b !== undefined && b !== null) {
        const t = num(ctx, b);
        if (isError(t)) return t;
        y = t;
      }
      const r = f(x, y);
      if (isError(r)) return r;
      return r === null || !isFinite(r as number) ? err("#NUM!") : r;
    },
  };
}

function roundTo(x: N, d: N, mode: "round" | "up" | "down"): N {
  const p = Math.pow(10, Math.trunc(d));
  const v = x * p;
  // Fixes floating-point errors (e.g. 1.005*100 = 100.49999...).
  const fixed = parseFloat(v.toPrecision(15));
  let r: N;
  if (mode === "round") r = Math.sign(fixed) * Math.round(Math.abs(fixed));
  else if (mode === "up") r = Math.sign(fixed) * Math.ceil(Math.abs(fixed));
  else r = Math.sign(fixed) * Math.floor(Math.abs(fixed));
  return r / p;
}

function gcd(a: N, b: N): N {
  a = Math.abs(a);
  b = Math.abs(b);
  while (b) [a, b] = [b, a % b];
  return a;
}

function fact(n: N): N {
  if (n < 0) return NaN;
  let r = 1;
  for (let i = 2; i <= Math.floor(n); i++) r *= i;
  return r;
}

/** Iterates (criteria range, criterion) pairs of the *IFS functions. */
function ifsMask(ctx: Ctx, pairs: Value[], rows: number, cols: number): boolean[] | ReturnType<typeof err> {
  const mask = new Array(rows * cols).fill(true);
  for (let i = 0; i + 1 < pairs.length; i += 2) {
    const range = toMatrix(pairs[i]);
    if (range.rows !== rows || range.cols !== cols) return err("#VALUE!");
    const test = makeCriteria(ctx, scalar(pairs[i + 1]));
    for (let r = 0; r < rows; r++)
      for (let c = 0; c < cols; c++) {
        const k = r * cols + c;
        if (mask[k] && !test(range.get(r, c))) mask[k] = false;
      }
  }
  return mask;
}

function sumIf(ctx: Ctx, range: Value, crit: Value, sumRange: Value | undefined, mode: "sum" | "avg") {
  const rg = toMatrix(range);
  const sr = sumRange !== undefined ? toMatrix(sumRange) : rg;
  const test = makeCriteria(ctx, scalar(crit));
  let s = 0;
  let n = 0;
  for (let r = 0; r < rg.rows; r++)
    for (let c = 0; c < rg.cols; c++) {
      if (!test(rg.get(r, c))) continue;
      const v = r < sr.rows && c < sr.cols ? sr.get(r, c) : null;
      if (typeof v === "number") {
        s += v;
        n++;
      } else if (isError(v)) return v;
    }
  if (mode === "avg") return n ? s / n : err("#DIV/0!");
  return s;
}

function aggIfs(ctx: Ctx, target: Value, pairs: Value[], mode: "sum" | "avg" | "max" | "min") {
  if (pairs.length % 2 !== 0) return err("#VALUE!");
  const t = toMatrix(target);
  const mask = ifsMask(ctx, pairs, t.rows, t.cols);
  if (isError(mask)) return mask;
  let s = 0;
  let n = 0;
  let mx = -Infinity;
  let mn = Infinity;
  for (let r = 0; r < t.rows; r++)
    for (let c = 0; c < t.cols; c++) {
      if (!mask[r * t.cols + c]) continue;
      const v = t.get(r, c);
      if (typeof v === "number") {
        s += v;
        n++;
        mx = Math.max(mx, v);
        mn = Math.min(mn, v);
      } else if (isError(v)) return v;
    }
  if (mode === "sum") return s;
  if (mode === "avg") return n ? s / n : err("#DIV/0!");
  if (mode === "max") return n ? mx : 0;
  return n ? mn : 0;
}

const SUBTOTAL_FNS: Record<number, string> = { 1: "AVERAGE", 2: "COUNT", 3: "COUNTA", 4: "MAX", 5: "MIN", 6: "PRODUCT", 7: "STDEV", 8: "STDEVP", 9: "SUM", 10: "VAR", 11: "VARP" };

export function mathFunctions(call: (name: string, ctx: Ctx, args: Value[]) => Value): FnDef[] {
  return [
    {
      name: "SUM", es: "SUMA", cat: "math", args: ["number1", "[number2, ...]"], min: 1, max: E,
      impl: (ctx, args) => {
        const ns = collectNums(ctx, args);
        if (isError(ns)) return ns;
        let s = 0;
        for (const x of ns) s += x;
        return s;
      },
    },
    {
      name: "PRODUCT", es: "PRODUCTO", cat: "math", args: ["number1", "[number2, ...]"], min: 1, max: E,
      impl: (ctx, args) => {
        const ns = collectNums(ctx, args);
        if (isError(ns)) return ns;
        return ns.length ? ns.reduce((a, b) => a * b, 1) : 0;
      },
    },
    {
      name: "SUMSQ", es: "SUMA.CUADRADOS", cat: "math", args: ["number1", "[number2, ...]"], min: 1, max: E,
      impl: (ctx, args) => {
        const ns = collectNums(ctx, args);
        return isError(ns) ? ns : ns.reduce((a, b) => a + b * b, 0);
      },
    },
    {
      name: "SUMIF", es: "SUMAR.SI", cat: "math", args: ["range", "criterion", "[sum_range]"], min: 2, max: 3,
      impl: (ctx, [r, c, s]) => sumIf(ctx, r, c, s, "sum"),
    },
    {
      name: "SUMIFS", es: "SUMAR.SI.CONJUNTO", cat: "math", args: ["sum_range", "criteria_range1", "criterion1", "[criteria_range2, criterion2, ...]"], min: 3, max: E,
      impl: (ctx, [t, ...p]) => aggIfs(ctx, t, p, "sum"),
    },
    {
      name: "AVERAGEIF", es: "PROMEDIO.SI", cat: "stats", args: ["range", "criterion", "[average_range]"], min: 2, max: 3,
      impl: (ctx, [r, c, s]) => sumIf(ctx, r, c, s, "avg"),
    },
    {
      name: "AVERAGEIFS", es: "PROMEDIO.SI.CONJUNTO", cat: "stats", args: ["average_range", "criteria_range1", "criterion1", "[...]"], min: 3, max: E,
      impl: (ctx, [t, ...p]) => aggIfs(ctx, t, p, "avg"),
    },
    {
      name: "MAXIFS", es: "MAX.SI.CONJUNTO", cat: "stats", args: ["max_range", "criteria_range1", "criterion1", "[...]"], min: 3, max: E,
      impl: (ctx, [t, ...p]) => aggIfs(ctx, t, p, "max"),
    },
    {
      name: "MINIFS", es: "MIN.SI.CONJUNTO", cat: "stats", args: ["min_range", "criteria_range1", "criterion1", "[...]"], min: 3, max: E,
      impl: (ctx, [t, ...p]) => aggIfs(ctx, t, p, "min"),
    },
    {
      name: "COUNTIF", es: "CONTAR.SI", cat: "stats", args: ["range", "criterion"], min: 2, max: 2,
      impl: (ctx, [r, c]) => {
        const m = toMatrix(r);
        const test = makeCriteria(ctx, scalar(c));
        let n = 0;
        for (let i = 0; i < m.rows; i++) for (let j = 0; j < m.cols; j++) if (test(m.get(i, j))) n++;
        return n;
      },
    },
    {
      name: "COUNTIFS", es: "CONTAR.SI.CONJUNTO", cat: "stats", args: ["criteria_range1", "criterion1", "[criteria_range2, criterion2, ...]"], min: 2, max: E,
      impl: (ctx, args) => {
        if (args.length % 2) return err("#VALUE!");
        const m = toMatrix(args[0]);
        const mask = ifsMask(ctx, args, m.rows, m.cols);
        if (isError(mask)) return mask;
        return mask.filter(Boolean).length;
      },
    },
    {
      name: "SUMPRODUCT", es: "SUMAPRODUCTO", cat: "math", args: ["array1", "[array2, ...]"], min: 1, max: E,
      impl: (_ctx, args) => {
        const ms = args.map(toMatrix);
        const { rows, cols } = ms[0];
        if (ms.some((m) => m.rows !== rows || m.cols !== cols)) return err("#VALUE!");
        let s = 0;
        for (let r = 0; r < rows; r++)
          for (let c = 0; c < cols; c++) {
            let p = 1;
            for (const m of ms) {
              const v = m.get(r, c);
              if (isError(v)) return v;
              p *= typeof v === "number" ? v : 0;
            }
            s += p;
          }
        return s;
      },
    },
    m2("ROUND", "REDONDEAR", ["number", "num_digits"], 1, (x, d) => roundTo(x, d ?? 0, "round")),
    m2("ROUNDUP", "REDONDEAR.MAS", ["number", "num_digits"], 1, (x, d) => roundTo(x, d ?? 0, "up")),
    m2("ROUNDDOWN", "REDONDEAR.MENOS", ["number", "num_digits"], 1, (x, d) => roundTo(x, d ?? 0, "down")),
    m2("TRUNC", "TRUNCAR", ["number", "[num_digits]"], 1, (x, d) => roundTo(x, d ?? 0, "down")),
    m1("INT", "ENTERO", Math.floor),
    m1("ABS", "ABS", Math.abs),
    m1("SIGN", "SIGNO", Math.sign),
    m1("SQRT", "RAIZ", (x) => (x < 0 ? null : Math.sqrt(x))),
    m1("EXP", "EXP", Math.exp),
    m1("LN", "LN", (x) => (x <= 0 ? null : Math.log(x))),
    m1("LOG10", "LOG10", (x) => (x <= 0 ? null : Math.log10(x))),
    m2("LOG", "LOG", ["number", "[base]"], 1, (x, b) => (x <= 0 || (b ?? 10) <= 0 || b === 1 ? null : Math.log(x) / Math.log(b ?? 10))),
    m2("POWER", "POTENCIA", ["number", "power"], 2, (x, y) => Math.pow(x, y!)),
    m2("MOD", "RESIDUO", ["number", "divisor"], 2, (x, y) => (y === 0 ? err("#DIV/0!") : x - y! * Math.floor(x / y!))),
    m2("QUOTIENT", "COCIENTE", ["numerator", "denominator"], 2, (x, y) => (y === 0 ? err("#DIV/0!") : Math.trunc(x / y!))),
    m2("MROUND", "REDOND.MULT", ["number", "multiple"], 2, (x, m) => (m === 0 ? 0 : x * m! < 0 ? null : Math.round(x / m!) * m!)),
    m2("CEILING", "MULTIPLO.SUPERIOR", ["number", "[significance]"], 1, (x, m) => {
      const s = m ?? 1;
      return s === 0 ? 0 : Math.ceil(parseFloat((x / s).toPrecision(15))) * s;
    }),
    m2("FLOOR", "MULTIPLO.INFERIOR", ["number", "[significance]"], 1, (x, m) => {
      const s = m ?? 1;
      return s === 0 ? (x === 0 ? 0 : err("#DIV/0!")) : Math.floor(parseFloat((x / s).toPrecision(15))) * s;
    }),
    m2("CEILING.MATH", "MULTIPLO.SUPERIOR.MAT", ["number", "[significance]"], 1, (x, m) => {
      const s = Math.abs(m ?? 1);
      return s === 0 ? 0 : Math.ceil(parseFloat((x / s).toPrecision(15))) * s;
    }),
    m2("FLOOR.MATH", "MULTIPLO.INFERIOR.MAT", ["number", "[significance]"], 1, (x, m) => {
      const s = Math.abs(m ?? 1);
      return s === 0 ? 0 : Math.floor(parseFloat((x / s).toPrecision(15))) * s;
    }),
    m1("EVEN", "REDONDEA.PAR", (x) => Math.sign(x) * Math.ceil(Math.abs(x) / 2) * 2),
    m1("ODD", "REDONDEA.IMPAR", (x) => {
      const s = x < 0 ? -1 : 1;
      let v = Math.ceil(Math.abs(x));
      if (v % 2 === 0) v++;
      return s * v;
    }),
    m1("FACT", "FACT", (x) => (x < 0 ? null : fact(x))),
    m2("COMBIN", "COMBINAT", ["n", "k"], 2, (n, k) => {
      n = Math.trunc(n);
      const kk = Math.trunc(k!);
      if (n < 0 || kk < 0 || kk > n) return null;
      let r = 1;
      for (let i = 1; i <= kk; i++) r = (r * (n - kk + i)) / i;
      return Math.round(r);
    }),
    {
      name: "GCD", es: "M.C.D", cat: "math", args: ["number1", "[number2, ...]"], min: 1, max: E,
      impl: (ctx, args) => {
        const ns = collectNums(ctx, args);
        if (isError(ns)) return ns;
        if (ns.some((x) => x < 0)) return err("#NUM!");
        return ns.map(Math.trunc).reduce((a, b) => gcd(a, b), 0);
      },
    },
    {
      name: "LCM", es: "M.C.M", cat: "math", args: ["number1", "[number2, ...]"], min: 1, max: E,
      impl: (ctx, args) => {
        const ns = collectNums(ctx, args);
        if (isError(ns)) return ns;
        if (ns.some((x) => x < 0)) return err("#NUM!");
        return ns.map(Math.trunc).reduce((a, b) => (a === 0 || b === 0 ? 0 : Math.abs(a * b) / gcd(a, b)), 1);
      },
    },
    { name: "PI", es: "PI", cat: "math", args: [], min: 0, max: 0, impl: () => Math.PI },
    { name: "RAND", es: "ALEATORIO", cat: "math", args: [], min: 0, max: 0, volatile: true, impl: () => Math.random() },
    {
      name: "RANDBETWEEN", es: "ALEATORIO.ENTRE", cat: "math", args: ["bottom", "top"], min: 2, max: 2, volatile: true,
      impl: (ctx, [a, b]) => {
        const lo = num(ctx, a);
        const hi = num(ctx, b);
        if (isError(lo)) return lo;
        if (isError(hi)) return hi;
        const l = Math.ceil(lo);
        const h = Math.floor(hi);
        if (h < l) return err("#NUM!");
        return l + Math.floor(Math.random() * (h - l + 1));
      },
    },
    m1("SIN", "SENO", Math.sin, "angle"),
    m1("COS", "COS", Math.cos, "angle"),
    m1("TAN", "TAN", Math.tan, "angle"),
    m1("ASIN", "ASENO", (x) => (Math.abs(x) > 1 ? null : Math.asin(x))),
    m1("ACOS", "ACOS", (x) => (Math.abs(x) > 1 ? null : Math.acos(x))),
    m1("ATAN", "ATAN", Math.atan),
    m2("ATAN2", "ATAN2", ["x", "y"], 2, (x, y) => (x === 0 && y === 0 ? err("#DIV/0!") : Math.atan2(y!, x))),
    m1("DEGREES", "GRADOS", (x) => (x * 180) / Math.PI, "angle"),
    m1("RADIANS", "RADIANES", (x) => (x * Math.PI) / 180, "angle"),
    {
      name: "SUBTOTAL", es: "SUBTOTALES", cat: "math", args: ["function_num", "ref1", "[ref2, ...]"], min: 2, max: E,
      impl: (ctx, [f, ...refs]) => {
        const n = num(ctx, f);
        if (isError(n)) return n;
        const fn = SUBTOTAL_FNS[Math.trunc(n) % 100];
        if (!fn) return err("#VALUE!");
        return call(fn, ctx, refs);
      },
    },
    {
      name: "SEQUENCE", es: "SECUENCIA", cat: "array", args: ["rows", "[columns]", "[start]", "[step]"], min: 1, max: 4,
      impl: (ctx, [r, c, s, st]) => {
        const rows = num(ctx, r);
        const cols = c === undefined || c === null ? 1 : num(ctx, c);
        const start = s === undefined || s === null ? 1 : num(ctx, s);
        const step = st === undefined || st === null ? 1 : num(ctx, st);
        for (const x of [rows, cols, start, step]) if (isError(x)) return x;
        const R = Math.trunc(rows as number);
        const C = Math.trunc(cols as number);
        if (R < 1 || C < 1) return err("#CALC!");
        if (R * C > 1_000_000) return err("#NUM!");
        const data: Scalar[][] = [];
        let v = start as number;
        for (let i = 0; i < R; i++) {
          const row: Scalar[] = [];
          for (let j = 0; j < C; j++) {
            row.push(v);
            v += step as number;
          }
          data.push(row);
        }
        return new Arr(data);
      },
    },
    {
      name: "RANDARRAY", es: "MATRIZALEAT", cat: "array", args: ["[rows]", "[columns]"], min: 0, max: 2, volatile: true,
      impl: (ctx, [r, c]) => {
        const R = r === undefined || r === null ? 1 : num(ctx, r);
        const C = c === undefined || c === null ? 1 : num(ctx, c);
        if (isError(R)) return R;
        if (isError(C)) return C;
        if (R < 1 || C < 1 || R * C > 1_000_000) return err("#NUM!");
        return new Arr(Array.from({ length: Math.trunc(R) }, () => Array.from({ length: Math.trunc(C) }, () => Math.random())));
      },
    },
    {
      name: "MMULT", es: "MMULT", cat: "array", args: ["array1", "array2"], min: 2, max: 2,
      impl: (ctx, [a, b]) => {
        const A = toMatrix(a);
        const B = toMatrix(b);
        if (A.cols !== B.rows) return err("#VALUE!");
        const out: Scalar[][] = [];
        for (let i = 0; i < A.rows; i++) {
          const row: Scalar[] = [];
          for (let j = 0; j < B.cols; j++) {
            let s = 0;
            for (let k = 0; k < A.cols; k++) {
              const x = toNum(ctx, A.get(i, k));
              const y = toNum(ctx, B.get(k, j));
              if (isError(x)) return x;
              if (isError(y)) return y;
              s += x * y;
            }
            row.push(s);
          }
          out.push(row);
        }
        return new Arr(out);
      },
    },
    {
      name: "ROMAN", es: "NUMERO.ROMANO", cat: "math", args: ["number"], min: 1, max: 2, lift: [0],
      impl: (ctx, [a]) => {
        let n = num(ctx, a);
        if (isError(n)) return n;
        n = Math.trunc(n);
        if (n < 0 || n > 3999) return err("#VALUE!");
        const t: [number, string][] = [[1000, "M"], [900, "CM"], [500, "D"], [400, "CD"], [100, "C"], [90, "XC"], [50, "L"], [40, "XL"], [10, "X"], [9, "IX"], [5, "V"], [4, "IV"], [1, "I"]];
        let s = "";
        for (const [v, r] of t)
          while (n >= v) {
            s += r;
            n -= v;
          }
        return s;
      },
    },
  ];
}

export { isMatrix };
