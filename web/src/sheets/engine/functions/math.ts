import { Arr, err, isError, isMatrix, type Scalar, type Value } from "../values";
import { collectNums, makeCriteria, num, scalar, toMatrix, toNum, type Ctx, type FnSpec } from "./helpers";

type N = number;
const E = Infinity;

/** Función matemática de 1 argumento que se aplica elemento a elemento. */
function m1(name: string, es: string, desc: string, f: (x: N) => N | null, arg = "número"): FnSpec {
  return {
    name,
    es,
    cat: "math",
    args: [arg],
    desc,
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

function m2(name: string, es: string, desc: string, args: string[], min: number, f: (x: N, y: N | undefined) => N | null | ReturnType<typeof err>): FnSpec {
  return {
    name,
    es,
    cat: "math",
    args,
    desc,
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
  // Corrige errores de coma flotante (p. ej. 1.005*100 = 100.49999...).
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

/** Recorre pares (rango de criterio, criterio) de las funciones *.SI.CONJUNTO. */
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

export function mathFunctions(call: (name: string, ctx: Ctx, args: Value[]) => Value): FnSpec[] {
  return [
    {
      name: "SUM", es: "SUMA", cat: "math", args: ["número1", "[número2, ...]"], desc: "Suma de los números.", min: 1, max: E,
      impl: (ctx, args) => {
        const ns = collectNums(ctx, args);
        if (isError(ns)) return ns;
        let s = 0;
        for (const x of ns) s += x;
        return s;
      },
    },
    {
      name: "PRODUCT", es: "PRODUCTO", cat: "math", args: ["número1", "[número2, ...]"], desc: "Producto de los números.", min: 1, max: E,
      impl: (ctx, args) => {
        const ns = collectNums(ctx, args);
        if (isError(ns)) return ns;
        return ns.length ? ns.reduce((a, b) => a * b, 1) : 0;
      },
    },
    {
      name: "SUMSQ", es: "SUMA.CUADRADOS", cat: "math", args: ["número1", "[número2, ...]"], desc: "Suma de los cuadrados.", min: 1, max: E,
      impl: (ctx, args) => {
        const ns = collectNums(ctx, args);
        return isError(ns) ? ns : ns.reduce((a, b) => a + b * b, 0);
      },
    },
    {
      name: "SUMIF", es: "SUMAR.SI", cat: "math", args: ["rango", "criterio", "[rango_suma]"], desc: "Suma las celdas que cumplen un criterio.", min: 2, max: 3,
      impl: (ctx, [r, c, s]) => sumIf(ctx, r, c, s, "sum"),
    },
    {
      name: "SUMIFS", es: "SUMAR.SI.CONJUNTO", cat: "math", args: ["rango_suma", "rango_criterio1", "criterio1", "[rango_criterio2, criterio2, ...]"], desc: "Suma las celdas que cumplen varios criterios.", min: 3, max: E,
      impl: (ctx, [t, ...p]) => aggIfs(ctx, t, p, "sum"),
    },
    {
      name: "AVERAGEIF", es: "PROMEDIO.SI", cat: "stats", args: ["rango", "criterio", "[rango_promedio]"], desc: "Promedio de las celdas que cumplen un criterio.", min: 2, max: 3,
      impl: (ctx, [r, c, s]) => sumIf(ctx, r, c, s, "avg"),
    },
    {
      name: "AVERAGEIFS", es: "PROMEDIO.SI.CONJUNTO", cat: "stats", args: ["rango_promedio", "rango_criterio1", "criterio1", "[...]"], desc: "Promedio de las celdas que cumplen varios criterios.", min: 3, max: E,
      impl: (ctx, [t, ...p]) => aggIfs(ctx, t, p, "avg"),
    },
    {
      name: "MAXIFS", es: "MAX.SI.CONJUNTO", cat: "stats", args: ["rango_max", "rango_criterio1", "criterio1", "[...]"], desc: "Máximo de las celdas que cumplen los criterios.", min: 3, max: E,
      impl: (ctx, [t, ...p]) => aggIfs(ctx, t, p, "max"),
    },
    {
      name: "MINIFS", es: "MIN.SI.CONJUNTO", cat: "stats", args: ["rango_min", "rango_criterio1", "criterio1", "[...]"], desc: "Mínimo de las celdas que cumplen los criterios.", min: 3, max: E,
      impl: (ctx, [t, ...p]) => aggIfs(ctx, t, p, "min"),
    },
    {
      name: "COUNTIF", es: "CONTAR.SI", cat: "stats", args: ["rango", "criterio"], desc: "Cuenta las celdas que cumplen un criterio.", min: 2, max: 2,
      impl: (ctx, [r, c]) => {
        const m = toMatrix(r);
        const test = makeCriteria(ctx, scalar(c));
        let n = 0;
        for (let i = 0; i < m.rows; i++) for (let j = 0; j < m.cols; j++) if (test(m.get(i, j))) n++;
        return n;
      },
    },
    {
      name: "COUNTIFS", es: "CONTAR.SI.CONJUNTO", cat: "stats", args: ["rango_criterio1", "criterio1", "[rango_criterio2, criterio2, ...]"], desc: "Cuenta las celdas que cumplen varios criterios.", min: 2, max: E,
      impl: (ctx, args) => {
        if (args.length % 2) return err("#VALUE!");
        const m = toMatrix(args[0]);
        const mask = ifsMask(ctx, args, m.rows, m.cols);
        if (isError(mask)) return mask;
        return mask.filter(Boolean).length;
      },
    },
    {
      name: "SUMPRODUCT", es: "SUMAPRODUCTO", cat: "math", args: ["matriz1", "[matriz2, ...]"], desc: "Suma de los productos de los elementos correspondientes.", min: 1, max: E,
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
    m2("ROUND", "REDONDEAR", "Redondea a un número de decimales.", ["número", "núm_decimales"], 1, (x, d) => roundTo(x, d ?? 0, "round")),
    m2("ROUNDUP", "REDONDEAR.MAS", "Redondea alejándose de cero.", ["número", "núm_decimales"], 1, (x, d) => roundTo(x, d ?? 0, "up")),
    m2("ROUNDDOWN", "REDONDEAR.MENOS", "Redondea hacia cero.", ["número", "núm_decimales"], 1, (x, d) => roundTo(x, d ?? 0, "down")),
    m2("TRUNC", "TRUNCAR", "Quita los decimales (o los que sobren).", ["número", "[núm_decimales]"], 1, (x, d) => roundTo(x, d ?? 0, "down")),
    m1("INT", "ENTERO", "Redondea hacia abajo al entero más próximo.", Math.floor),
    m1("ABS", "ABS", "Valor absoluto.", Math.abs),
    m1("SIGN", "SIGNO", "Signo: 1, 0 o -1.", Math.sign),
    m1("SQRT", "RAIZ", "Raíz cuadrada.", (x) => (x < 0 ? null : Math.sqrt(x))),
    m1("EXP", "EXP", "e elevado a un número.", Math.exp),
    m1("LN", "LN", "Logaritmo natural.", (x) => (x <= 0 ? null : Math.log(x))),
    m1("LOG10", "LOG10", "Logaritmo en base 10.", (x) => (x <= 0 ? null : Math.log10(x))),
    m2("LOG", "LOG", "Logaritmo en la base indicada (10 por defecto).", ["número", "[base]"], 1, (x, b) => (x <= 0 || (b ?? 10) <= 0 || b === 1 ? null : Math.log(x) / Math.log(b ?? 10))),
    m2("POWER", "POTENCIA", "Número elevado a una potencia.", ["número", "potencia"], 2, (x, y) => Math.pow(x, y!)),
    m2("MOD", "RESIDUO", "Resto de una división.", ["número", "divisor"], 2, (x, y) => (y === 0 ? err("#DIV/0!") : x - y! * Math.floor(x / y!))),
    m2("QUOTIENT", "COCIENTE", "Parte entera de una división.", ["numerador", "denominador"], 2, (x, y) => (y === 0 ? err("#DIV/0!") : Math.trunc(x / y!))),
    m2("MROUND", "REDOND.MULT", "Redondea al múltiplo indicado.", ["número", "múltiplo"], 2, (x, m) => (m === 0 ? 0 : x * m! < 0 ? null : Math.round(x / m!) * m!)),
    m2("CEILING", "MULTIPLO.SUPERIOR", "Redondea hacia arriba al múltiplo indicado.", ["número", "[cifra_significativa]"], 1, (x, m) => {
      const s = m ?? 1;
      return s === 0 ? 0 : Math.ceil(parseFloat((x / s).toPrecision(15))) * s;
    }),
    m2("FLOOR", "MULTIPLO.INFERIOR", "Redondea hacia abajo al múltiplo indicado.", ["número", "[cifra_significativa]"], 1, (x, m) => {
      const s = m ?? 1;
      return s === 0 ? (x === 0 ? 0 : err("#DIV/0!")) : Math.floor(parseFloat((x / s).toPrecision(15))) * s;
    }),
    m2("CEILING.MATH", "MULTIPLO.SUPERIOR.MAT", "Redondea hacia arriba al múltiplo indicado.", ["número", "[cifra_significativa]"], 1, (x, m) => {
      const s = Math.abs(m ?? 1);
      return s === 0 ? 0 : Math.ceil(parseFloat((x / s).toPrecision(15))) * s;
    }),
    m2("FLOOR.MATH", "MULTIPLO.INFERIOR.MAT", "Redondea hacia abajo al múltiplo indicado.", ["número", "[cifra_significativa]"], 1, (x, m) => {
      const s = Math.abs(m ?? 1);
      return s === 0 ? 0 : Math.floor(parseFloat((x / s).toPrecision(15))) * s;
    }),
    m1("EVEN", "REDONDEA.PAR", "Redondea al par más próximo alejándose de cero.", (x) => Math.sign(x) * Math.ceil(Math.abs(x) / 2) * 2),
    m1("ODD", "REDONDEA.IMPAR", "Redondea al impar más próximo alejándose de cero.", (x) => {
      const s = x < 0 ? -1 : 1;
      let v = Math.ceil(Math.abs(x));
      if (v % 2 === 0) v++;
      return s * v;
    }),
    m1("FACT", "FACT", "Factorial.", (x) => (x < 0 ? null : fact(x))),
    m2("COMBIN", "COMBINAT", "Combinaciones de n elementos tomados de k en k.", ["n", "k"], 2, (n, k) => {
      n = Math.trunc(n);
      const kk = Math.trunc(k!);
      if (n < 0 || kk < 0 || kk > n) return null;
      let r = 1;
      for (let i = 1; i <= kk; i++) r = (r * (n - kk + i)) / i;
      return Math.round(r);
    }),
    {
      name: "GCD", es: "M.C.D", cat: "math", args: ["número1", "[número2, ...]"], desc: "Máximo común divisor.", min: 1, max: E,
      impl: (ctx, args) => {
        const ns = collectNums(ctx, args);
        if (isError(ns)) return ns;
        if (ns.some((x) => x < 0)) return err("#NUM!");
        return ns.map(Math.trunc).reduce((a, b) => gcd(a, b), 0);
      },
    },
    {
      name: "LCM", es: "M.C.M", cat: "math", args: ["número1", "[número2, ...]"], desc: "Mínimo común múltiplo.", min: 1, max: E,
      impl: (ctx, args) => {
        const ns = collectNums(ctx, args);
        if (isError(ns)) return ns;
        if (ns.some((x) => x < 0)) return err("#NUM!");
        return ns.map(Math.trunc).reduce((a, b) => (a === 0 || b === 0 ? 0 : Math.abs(a * b) / gcd(a, b)), 1);
      },
    },
    { name: "PI", es: "PI", cat: "math", args: [], desc: "El número π.", min: 0, max: 0, impl: () => Math.PI },
    { name: "RAND", es: "ALEATORIO", cat: "math", args: [], desc: "Número aleatorio entre 0 y 1.", min: 0, max: 0, volatile: true, impl: () => Math.random() },
    {
      name: "RANDBETWEEN", es: "ALEATORIO.ENTRE", cat: "math", args: ["inferior", "superior"], desc: "Entero aleatorio entre dos valores.", min: 2, max: 2, volatile: true,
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
    m1("SIN", "SENO", "Seno de un ángulo en radianes.", Math.sin, "ángulo"),
    m1("COS", "COS", "Coseno de un ángulo en radianes.", Math.cos, "ángulo"),
    m1("TAN", "TAN", "Tangente de un ángulo en radianes.", Math.tan, "ángulo"),
    m1("ASIN", "ASENO", "Arcoseno.", (x) => (Math.abs(x) > 1 ? null : Math.asin(x))),
    m1("ACOS", "ACOS", "Arcocoseno.", (x) => (Math.abs(x) > 1 ? null : Math.acos(x))),
    m1("ATAN", "ATAN", "Arcotangente.", Math.atan),
    m2("ATAN2", "ATAN2", "Arcotangente de las coordenadas x e y.", ["x", "y"], 2, (x, y) => (x === 0 && y === 0 ? err("#DIV/0!") : Math.atan2(y!, x))),
    m1("DEGREES", "GRADOS", "Radianes a grados.", (x) => (x * 180) / Math.PI, "ángulo"),
    m1("RADIANS", "RADIANES", "Grados a radianes.", (x) => (x * Math.PI) / 180, "ángulo"),
    {
      name: "SUBTOTAL", es: "SUBTOTALES", cat: "math", args: ["núm_función", "ref1", "[ref2, ...]"], desc: "Subtotal con la función indicada (1 promedio, 2 contar, 9 suma...).", min: 2, max: E,
      impl: (ctx, [f, ...refs]) => {
        const n = num(ctx, f);
        if (isError(n)) return n;
        const fn = SUBTOTAL_FNS[Math.trunc(n) % 100];
        if (!fn) return err("#VALUE!");
        return call(fn, ctx, refs);
      },
    },
    {
      name: "SEQUENCE", es: "SECUENCIA", cat: "array", args: ["filas", "[columnas]", "[inicio]", "[paso]"], desc: "Matriz de números consecutivos (desborda).", min: 1, max: 4,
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
      name: "RANDARRAY", es: "MATRIZALEAT", cat: "array", args: ["[filas]", "[columnas]"], desc: "Matriz de números aleatorios.", min: 0, max: 2, volatile: true,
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
      name: "MMULT", es: "MMULT", cat: "array", args: ["matriz1", "matriz2"], desc: "Producto de dos matrices.", min: 2, max: 2,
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
      name: "ROMAN", es: "NUMERO.ROMANO", cat: "math", args: ["número"], desc: "Número en cifras romanas.", min: 1, max: 2, lift: [0],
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
