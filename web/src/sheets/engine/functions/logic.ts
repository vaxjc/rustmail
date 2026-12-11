import { err, isError, isMatrix, isRef, type Scalar, type Value } from "../values";
import { bool, broadcast, compare, scalar, toBool, toMatrix, type FnDef } from "./helpers";

const E = Infinity;

/** A "scalar" result value: single cell → its value. */
const one = (v: Value): Value => (isRef(v) && v.isCell ? v.get(0, 0) : v);

function logicalAgg(name: string, es: string, f: (vals: boolean[]) => boolean): FnDef {
  return {
    name,
    es,
    cat: "logic",
    args: ["logical1", "[logical2, ...]"],
    min: 1,
    max: E,
    impl: (ctx, args) => {
      const vals: boolean[] = [];
      for (const a of args) {
        if (isMatrix(a)) {
          for (let r = 0; r < a.rows; r++)
            for (let c = 0; c < a.cols; c++) {
              const v = a.get(r, c);
              if (isError(v)) return v;
              if (typeof v === "boolean") vals.push(v);
              else if (typeof v === "number") vals.push(v !== 0);
            }
        } else {
          if (a === null || a === undefined) continue;
          const b = toBool(ctx, a);
          if (isError(b)) return b;
          vals.push(b);
        }
      }
      if (!vals.length) return err("#VALUE!");
      return f(vals);
    },
  };
}

export function logicFunctions(): FnDef[] {
  return [
    {
      name: "IF", es: "SI", cat: "logic", args: ["logical_test", "value_if_true", "[value_if_false]"], min: 1, max: 3,
      lazy: (ctx, [c, t, f]) => {
        const cond = one(c());
        if (isMatrix(cond)) {
          const tv = t ? one(t()) : true;
          const fv = f ? one(f()) : false;
          return broadcast([cond, tv ?? 0, fv ?? 0], ([x, a, b]) => {
            const bb = toBool(ctx, x);
            if (isError(bb)) return bb;
            return (bb ? a : b) ?? 0;
          });
        }
        const b = toBool(ctx, cond);
        if (isError(b)) return b;
        if (b) return t ? (one(t()) ?? 0) : true;
        return f ? (one(f()) ?? 0) : false;
      },
    },
    {
      name: "IFS", es: "SI.CONJUNTO", cat: "logic", args: ["condition1", "value1", "[condition2, value2, ...]"], min: 2, max: E,
      lazy: (ctx, args) => {
        if (args.length % 2) return err("#N/A");
        for (let i = 0; i < args.length; i += 2) {
          const b = bool(ctx, args[i]());
          if (isError(b)) return b;
          if (b) return one(args[i + 1]()) ?? 0;
        }
        return err("#N/A");
      },
    },
    {
      name: "IFERROR", es: "SI.ERROR", cat: "logic", args: ["value", "value_if_error"], min: 2, max: 2,
      lazy: (_ctx, [v, alt]) => {
        const x = one(v());
        if (isMatrix(x)) {
          let altV: Value | undefined;
          return broadcast([x], ([y]) => {
            if (!isError(y)) return y;
            altV ??= one(alt());
            return scalar(altV) ?? 0;
          });
        }
        return isError(x) ? (one(alt()) ?? 0) : (x ?? 0);
      },
    },
    {
      name: "IFNA", es: "SI.ND", cat: "logic", args: ["value", "value_if_na"], min: 2, max: 2,
      lazy: (_ctx, [v, alt]) => {
        const x = one(v());
        if (isMatrix(x)) {
          let altV: Value | undefined;
          return broadcast([x], ([y]) => {
            if (!(isError(y) && y.code === "#N/A")) return y;
            altV ??= one(alt());
            return scalar(altV) ?? 0;
          });
        }
        return isError(x) && x.code === "#N/A" ? (one(alt()) ?? 0) : (x ?? 0);
      },
    },
    {
      name: "SWITCH", es: "CAMBIAR", cat: "logic", args: ["expression", "value1", "result1", "[value2, result2, ...]", "[default]"], min: 3, max: E,
      lazy: (_ctx, [e, ...rest]) => {
        const x = scalar(e());
        if (isError(x)) return x;
        let i = 0;
        for (; i + 1 < rest.length; i += 2) {
          const v = scalar(rest[i]());
          if (isError(v)) return v;
          if (compare(x, v) === 0 && typeof x === typeof v) return one(rest[i + 1]()) ?? 0;
        }
        if (i < rest.length) return one(rest[i]()) ?? 0;
        return err("#N/A");
      },
    },
    {
      name: "CHOOSE", es: "ELEGIR", cat: "lookup", args: ["index", "value1", "[value2, ...]"], min: 2, max: E,
      lazy: (ctx, [i, ...rest]) => {
        const n = scalar(i());
        const k = typeof n === "number" ? n : Number(toBool(ctx, n) === true);
        if (isError(n)) return n;
        const idx = Math.trunc(k);
        if (idx < 1 || idx > rest.length) return err("#VALUE!");
        return rest[idx - 1]() ?? 0;
      },
    },
    logicalAgg("AND", "Y", (v) => v.every(Boolean)),
    logicalAgg("OR", "O", (v) => v.some(Boolean)),
    logicalAgg("XOR", "XO", (v) => v.filter(Boolean).length % 2 === 1),
    {
      name: "NOT", es: "NO", cat: "logic", args: ["logical"], min: 1, max: 1, lift: true,
      impl: (ctx, [a]) => {
        const b = bool(ctx, a);
        return isError(b) ? b : !b;
      },
    },
    { name: "TRUE", es: "VERDADERO", cat: "logic", args: [], min: 0, max: 0, impl: () => true },
    { name: "FALSE", es: "FALSO", cat: "logic", args: [], min: 0, max: 0, impl: () => false },
  ];
}

export function infoFunctions(): FnDef[] {
  const is = (name: string, es: string, f: (v: Scalar) => boolean): FnDef => ({
    name,
    es,
    cat: "info",
    args: ["value"],
    min: 1,
    max: 1,
    lift: true,
    impl: (_ctx, [a]) => f(scalar(a)),
  });
  return [
    is("ISBLANK", "ESBLANCO", (v) => v === null),
    is("ISNUMBER", "ESNUMERO", (v) => typeof v === "number"),
    is("ISTEXT", "ESTEXTO", (v) => typeof v === "string"),
    is("ISNONTEXT", "ESNOTEXTO", (v) => typeof v !== "string"),
    is("ISLOGICAL", "ESLOGICO", (v) => typeof v === "boolean"),
    is("ISERROR", "ESERROR", (v) => isError(v)),
    is("ISERR", "ESERR", (v) => isError(v) && v.code !== "#N/A"),
    is("ISNA", "ESNOD", (v) => isError(v) && v.code === "#N/A"),
    {
      name: "ISEVEN", es: "ES.PAR", cat: "info", args: ["number"], min: 1, max: 1, lift: true,
      impl: (_ctx, [a]) => {
        const v = scalar(a);
        if (isError(v)) return v;
        if (typeof v !== "number") return err("#VALUE!");
        return Math.trunc(v) % 2 === 0;
      },
    },
    {
      name: "ISODD", es: "ES.IMPAR", cat: "info", args: ["number"], min: 1, max: 1, lift: true,
      impl: (_ctx, [a]) => {
        const v = scalar(a);
        if (isError(v)) return v;
        if (typeof v !== "number") return err("#VALUE!");
        return Math.abs(Math.trunc(v)) % 2 === 1;
      },
    },
    {
      name: "ISREF", es: "ESREF", cat: "info", args: ["value"], min: 1, max: 1,
      impl: (_ctx, [a]) => isRef(a),
    },
    {
      name: "ISFORMULA", es: "ESFORMULA", cat: "info", args: ["reference"], min: 1, max: 1,
      impl: (ctx, [a]) => (isRef(a) ? ctx.isFormula(a.sheet, a.r1, a.c1) : err("#N/A")),
    },
    {
      name: "FORMULATEXT", es: "FORMULATEXTO", cat: "info", args: ["reference"], min: 1, max: 1,
      impl: (ctx, [a]) => (isRef(a) ? (ctx.formulaText(a.sheet, a.r1, a.c1) ?? err("#N/A")) : err("#N/A")),
    },
    { name: "NA", es: "NOD", cat: "info", args: [], min: 0, max: 0, impl: () => err("#N/A") },
    {
      name: "ERROR.TYPE", es: "TIPO.DE.ERROR", cat: "info", args: ["error_value"], min: 1, max: 1,
      impl: (_ctx, [a]) => {
        const v = scalar(a);
        if (!isError(v)) return err("#N/A");
        const order = ["#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A", "#GETTING_DATA", "#SPILL!", "#CALC!"];
        const i = order.indexOf(v.code);
        return i >= 0 ? i + 1 : 8;
      },
    },
    {
      name: "TYPE", es: "TIPO", cat: "info", args: ["value"], min: 1, max: 1,
      impl: (_ctx, [a]) => {
        if (isMatrix(a) && !(isRef(a) && a.isCell)) return 64;
        const v = scalar(a);
        if (typeof v === "number" || v === null) return 1;
        if (typeof v === "string") return 2;
        if (typeof v === "boolean") return 4;
        return 16;
      },
    },
    {
      name: "N", es: "N", cat: "info", args: ["value"], min: 1, max: 1, lift: true,
      impl: (_ctx, [a]) => {
        const v = scalar(a);
        if (typeof v === "number") return v;
        if (typeof v === "boolean") return v ? 1 : 0;
        if (isError(v)) return v;
        return 0;
      },
    },
    {
      name: "SHEET", es: "HOJA", cat: "info", args: ["[value]"], min: 0, max: 1,
      impl: (ctx, [a]) => (isRef(a) ? ctx.sheetIndex(a.sheet) + 1 : ctx.sheetIndex(ctx.sheet) + 1),
    },
    { name: "SHEETS", es: "HOJAS", cat: "info", args: [], min: 0, max: 1, impl: (ctx) => ctx.sheetCount() },
  ];
}

export { toMatrix };
