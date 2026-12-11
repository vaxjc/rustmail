import { err, isError, type Value } from "../values";
import { collectNums, num, type Ctx, type FnSpec } from "./helpers";

function nums(ctx: Ctx, args: (Value | undefined)[], defaults: number[]): number[] | ReturnType<typeof err> {
  const out: number[] = [];
  for (let i = 0; i < defaults.length; i++) {
    const a = args[i];
    if (a === undefined || a === null) {
      if (Number.isNaN(defaults[i])) return err("#VALUE!");
      out.push(defaults[i]);
      continue;
    }
    const n = num(ctx, a);
    if (isError(n)) return n;
    out.push(n);
  }
  return out;
}

const R = NaN; // obligatorio

export function pmt(rate: number, nper: number, pv: number, fv = 0, type = 0): number {
  if (rate === 0) return -(pv + fv) / nper;
  const f = Math.pow(1 + rate, nper);
  return (-(rate * (pv * f + fv)) / ((1 + rate * type) * (f - 1)));
}

export function fv(rate: number, nper: number, pmtV: number, pv = 0, type = 0): number {
  if (rate === 0) return -(pv + pmtV * nper);
  const f = Math.pow(1 + rate, nper);
  return -(pv * f + (pmtV * (1 + rate * type) * (f - 1)) / rate);
}

export function pv(rate: number, nper: number, pmtV: number, fvV = 0, type = 0): number {
  if (rate === 0) return -(fvV + pmtV * nper);
  const f = Math.pow(1 + rate, nper);
  return -(fvV + (pmtV * (1 + rate * type) * (f - 1)) / rate) / f;
}

function ipmt(rate: number, per: number, nper: number, pvV: number, fvV: number, type: number): number {
  const p = pmt(rate, nper, pvV, fvV, type);
  if (per === 1 && type === 1) return 0;
  const balance = fv(rate, per - 1, p, pvV, type);
  const interest = balance * rate;
  return type === 1 ? interest / (1 + rate) : interest;
}

export function financialFunctions(): FnSpec[] {
  return [
    {
      name: "PMT", es: "PAGO", cat: "financial", args: ["tasa", "núm_per", "va", "[vf]", "[tipo]"], desc: "Pago periódico de un préstamo.", min: 3, max: 5,
      impl: (ctx, args) => {
        const v = nums(ctx, args, [R, R, R, 0, 0]);
        if (isError(v)) return v;
        const [rate, n, p, f, t] = v;
        if (n === 0) return err("#NUM!");
        return pmt(rate, n, p, f, t ? 1 : 0);
      },
    },
    {
      name: "PV", es: "VA", cat: "financial", args: ["tasa", "núm_per", "pago", "[vf]", "[tipo]"], desc: "Valor actual de una inversión.", min: 3, max: 5,
      impl: (ctx, args) => {
        const v = nums(ctx, args, [R, R, R, 0, 0]);
        if (isError(v)) return v;
        const [rate, n, p, f, t] = v;
        return pv(rate, n, p, f, t ? 1 : 0);
      },
    },
    {
      name: "FV", es: "VF", cat: "financial", args: ["tasa", "núm_per", "pago", "[va]", "[tipo]"], desc: "Valor futuro de una inversión.", min: 3, max: 5,
      impl: (ctx, args) => {
        const v = nums(ctx, args, [R, R, R, 0, 0]);
        if (isError(v)) return v;
        const [rate, n, p, a, t] = v;
        return fv(rate, n, p, a, t ? 1 : 0);
      },
    },
    {
      name: "NPER", es: "NPER", cat: "financial", args: ["tasa", "pago", "va", "[vf]", "[tipo]"], desc: "Número de periodos de una inversión.", min: 3, max: 5,
      impl: (ctx, args) => {
        const v = nums(ctx, args, [R, R, R, 0, 0]);
        if (isError(v)) return v;
        const [rate, p, a, f, t] = v;
        if (rate === 0) return p === 0 ? err("#NUM!") : -(a + f) / p;
        const k = p * (1 + rate * (t ? 1 : 0));
        const x = (k - f * rate) / (k + a * rate);
        if (x <= 0) return err("#NUM!");
        return Math.log(x) / Math.log(1 + rate);
      },
    },
    {
      name: "RATE", es: "TASA", cat: "financial", args: ["núm_per", "pago", "va", "[vf]", "[tipo]", "[estimación]"], desc: "Tasa de interés por periodo.", min: 3, max: 6,
      impl: (ctx, args) => {
        const v = nums(ctx, args, [R, R, R, 0, 0, 0.1]);
        if (isError(v)) return v;
        const [n, p, a, f, t, guess] = v;
        const type = t ? 1 : 0;
        let r = guess;
        for (let i = 0; i < 100; i++) {
          const y = r === 0 ? a + p * n + f : a * Math.pow(1 + r, n) + p * (1 + r * type) * ((Math.pow(1 + r, n) - 1) / r) + f;
          const h = 1e-7;
          const r2 = r + h;
          const y2 = a * Math.pow(1 + r2, n) + p * (1 + r2 * type) * ((Math.pow(1 + r2, n) - 1) / r2) + f;
          const d = (y2 - y) / h;
          if (!isFinite(d) || d === 0) return err("#NUM!");
          const nr = r - y / d;
          if (Math.abs(nr - r) < 1e-10) return nr;
          r = nr;
        }
        return err("#NUM!");
      },
    },
    {
      name: "NPV", es: "VNA", cat: "financial", args: ["tasa", "valor1", "[valor2, ...]"], desc: "Valor neto actual de flujos periódicos.", min: 2, max: Infinity,
      impl: (ctx, [r, ...rest]) => {
        const rate = num(ctx, r);
        if (isError(rate)) return rate;
        const flows = collectNums(ctx, rest);
        if (isError(flows)) return flows;
        return flows.reduce((s, c, i) => s + c / Math.pow(1 + rate, i + 1), 0);
      },
    },
    {
      name: "IRR", es: "TIR", cat: "financial", args: ["valores", "[estimación]"], desc: "Tasa interna de retorno.", min: 1, max: 2,
      impl: (ctx, [vals, g]) => {
        const flows = collectNums(ctx, [vals]);
        if (isError(flows)) return flows;
        if (!flows.some((x) => x > 0) || !flows.some((x) => x < 0)) return err("#NUM!");
        let r = g === undefined || g === null ? 0.1 : (num(ctx, g) as number);
        if (isError(r)) return r;
        for (let i = 0; i < 200; i++) {
          let f = 0;
          let df = 0;
          for (let k = 0; k < flows.length; k++) {
            f += flows[k] / Math.pow(1 + r, k);
            df -= (k * flows[k]) / Math.pow(1 + r, k + 1);
          }
          if (df === 0) return err("#NUM!");
          const nr = r - f / df;
          if (Math.abs(nr - r) < 1e-12) return nr;
          r = nr;
        }
        return err("#NUM!");
      },
    },
    {
      name: "IPMT", es: "PAGOINT", cat: "financial", args: ["tasa", "periodo", "núm_per", "va", "[vf]", "[tipo]"], desc: "Intereses pagados en un periodo.", min: 4, max: 6,
      impl: (ctx, args) => {
        const v = nums(ctx, args, [R, R, R, R, 0, 0]);
        if (isError(v)) return v;
        const [rate, per, n, a, f, t] = v;
        if (per < 1 || per > n) return err("#NUM!");
        return ipmt(rate, per, n, a, f, t ? 1 : 0);
      },
    },
    {
      name: "PPMT", es: "PAGOPRIN", cat: "financial", args: ["tasa", "periodo", "núm_per", "va", "[vf]", "[tipo]"], desc: "Capital amortizado en un periodo.", min: 4, max: 6,
      impl: (ctx, args) => {
        const v = nums(ctx, args, [R, R, R, R, 0, 0]);
        if (isError(v)) return v;
        const [rate, per, n, a, f, t] = v;
        if (per < 1 || per > n) return err("#NUM!");
        return pmt(rate, n, a, f, t ? 1 : 0) - ipmt(rate, per, n, a, f, t ? 1 : 0);
      },
    },
    {
      name: "EFFECT", es: "INT.EFECTIVO", cat: "financial", args: ["tasa_nominal", "núm_per_año"], desc: "Tasa de interés efectiva anual.", min: 2, max: 2,
      impl: (ctx, args) => {
        const v = nums(ctx, args, [R, R]);
        if (isError(v)) return v;
        const [r, n] = v;
        if (r <= 0 || n < 1) return err("#NUM!");
        const k = Math.trunc(n);
        return Math.pow(1 + r / k, k) - 1;
      },
    },
    {
      name: "SLN", es: "SLN", cat: "financial", args: ["costo", "valor_residual", "vida"], desc: "Amortización lineal por periodo.", min: 3, max: 3,
      impl: (ctx, args) => {
        const v = nums(ctx, args, [R, R, R]);
        if (isError(v)) return v;
        const [c, s, l] = v;
        return l === 0 ? err("#DIV/0!") : (c - s) / l;
      },
    },
  ];
}
