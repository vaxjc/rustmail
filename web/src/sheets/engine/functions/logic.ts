import { err, isError, isMatrix, isRef, type Scalar, type Value } from "../values";
import { bool, broadcast, compare, scalar, toBool, toMatrix, type FnSpec } from "./helpers";

const E = Infinity;

/** Un valor «escalar» de resultado: celda única → su valor. */
const one = (v: Value): Value => (isRef(v) && v.isCell ? v.get(0, 0) : v);

function logicalAgg(name: string, es: string, desc: string, f: (vals: boolean[]) => boolean): FnSpec {
  return {
    name,
    es,
    cat: "logic",
    args: ["lógico1", "[lógico2, ...]"],
    desc,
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

export function logicFunctions(): FnSpec[] {
  return [
    {
      name: "IF", es: "SI", cat: "logic", args: ["prueba_lógica", "valor_si_verdadero", "[valor_si_falso]"], desc: "Devuelve un valor u otro según una condición.", min: 1, max: 3,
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
      name: "IFS", es: "SI.CONJUNTO", cat: "logic", args: ["condición1", "valor1", "[condición2, valor2, ...]"], desc: "Devuelve el valor de la primera condición que se cumple.", min: 2, max: E,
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
      name: "IFERROR", es: "SI.ERROR", cat: "logic", args: ["valor", "valor_si_error"], desc: "Devuelve otro valor si hay un error.", min: 2, max: 2,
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
      name: "IFNA", es: "SI.ND", cat: "logic", args: ["valor", "valor_si_nd"], desc: "Devuelve otro valor si el resultado es #N/A.", min: 2, max: 2,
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
      name: "SWITCH", es: "CAMBIAR", cat: "logic", args: ["expresión", "valor1", "resultado1", "[valor2, resultado2, ...]", "[predeterminado]"], desc: "Compara una expresión con una lista de valores.", min: 3, max: E,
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
      name: "CHOOSE", es: "ELEGIR", cat: "lookup", args: ["índice", "valor1", "[valor2, ...]"], desc: "Elige un valor de la lista según el índice.", min: 2, max: E,
      lazy: (ctx, [i, ...rest]) => {
        const n = scalar(i());
        const k = typeof n === "number" ? n : Number(toBool(ctx, n) === true);
        if (isError(n)) return n;
        const idx = Math.trunc(k);
        if (idx < 1 || idx > rest.length) return err("#VALUE!");
        return rest[idx - 1]() ?? 0;
      },
    },
    logicalAgg("AND", "Y", "VERDADERO si todos los argumentos lo son.", (v) => v.every(Boolean)),
    logicalAgg("OR", "O", "VERDADERO si alguno de los argumentos lo es.", (v) => v.some(Boolean)),
    logicalAgg("XOR", "XO", "VERDADERO si un número impar de argumentos lo son.", (v) => v.filter(Boolean).length % 2 === 1),
    {
      name: "NOT", es: "NO", cat: "logic", args: ["lógico"], desc: "Invierte el valor lógico.", min: 1, max: 1, lift: true,
      impl: (ctx, [a]) => {
        const b = bool(ctx, a);
        return isError(b) ? b : !b;
      },
    },
    { name: "TRUE", es: "VERDADERO", cat: "logic", args: [], desc: "El valor lógico VERDADERO.", min: 0, max: 0, impl: () => true },
    { name: "FALSE", es: "FALSO", cat: "logic", args: [], desc: "El valor lógico FALSO.", min: 0, max: 0, impl: () => false },
  ];
}

export function infoFunctions(): FnSpec[] {
  const is = (name: string, es: string, desc: string, f: (v: Scalar) => boolean): FnSpec => ({
    name,
    es,
    cat: "info",
    args: ["valor"],
    desc,
    min: 1,
    max: 1,
    lift: true,
    impl: (_ctx, [a]) => f(scalar(a)),
  });
  return [
    is("ISBLANK", "ESBLANCO", "VERDADERO si la celda está vacía.", (v) => v === null),
    is("ISNUMBER", "ESNUMERO", "VERDADERO si es un número.", (v) => typeof v === "number"),
    is("ISTEXT", "ESTEXTO", "VERDADERO si es texto.", (v) => typeof v === "string"),
    is("ISNONTEXT", "ESNOTEXTO", "VERDADERO si no es texto.", (v) => typeof v !== "string"),
    is("ISLOGICAL", "ESLOGICO", "VERDADERO si es un valor lógico.", (v) => typeof v === "boolean"),
    is("ISERROR", "ESERROR", "VERDADERO si es cualquier error.", (v) => isError(v)),
    is("ISERR", "ESERR", "VERDADERO si es un error distinto de #N/A.", (v) => isError(v) && v.code !== "#N/A"),
    is("ISNA", "ESNOD", "VERDADERO si es #N/A.", (v) => isError(v) && v.code === "#N/A"),
    {
      name: "ISEVEN", es: "ES.PAR", cat: "info", args: ["número"], desc: "VERDADERO si el número es par.", min: 1, max: 1, lift: true,
      impl: (_ctx, [a]) => {
        const v = scalar(a);
        if (isError(v)) return v;
        if (typeof v !== "number") return err("#VALUE!");
        return Math.trunc(v) % 2 === 0;
      },
    },
    {
      name: "ISODD", es: "ES.IMPAR", cat: "info", args: ["número"], desc: "VERDADERO si el número es impar.", min: 1, max: 1, lift: true,
      impl: (_ctx, [a]) => {
        const v = scalar(a);
        if (isError(v)) return v;
        if (typeof v !== "number") return err("#VALUE!");
        return Math.abs(Math.trunc(v)) % 2 === 1;
      },
    },
    {
      name: "ISREF", es: "ESREF", cat: "info", args: ["valor"], desc: "VERDADERO si es una referencia.", min: 1, max: 1,
      impl: (_ctx, [a]) => isRef(a),
    },
    {
      name: "ISFORMULA", es: "ESFORMULA", cat: "info", args: ["referencia"], desc: "VERDADERO si la celda contiene una fórmula.", min: 1, max: 1,
      impl: (ctx, [a]) => (isRef(a) ? ctx.isFormula(a.sheet, a.r1, a.c1) : err("#N/A")),
    },
    {
      name: "FORMULATEXT", es: "FORMULATEXTO", cat: "info", args: ["referencia"], desc: "Texto de la fórmula de una celda.", min: 1, max: 1,
      impl: (ctx, [a]) => (isRef(a) ? (ctx.formulaText(a.sheet, a.r1, a.c1) ?? err("#N/A")) : err("#N/A")),
    },
    { name: "NA", es: "NOD", cat: "info", args: [], desc: "El error #N/A.", min: 0, max: 0, impl: () => err("#N/A") },
    {
      name: "ERROR.TYPE", es: "TIPO.DE.ERROR", cat: "info", args: ["valor_de_error"], desc: "Número del tipo de error.", min: 1, max: 1,
      impl: (_ctx, [a]) => {
        const v = scalar(a);
        if (!isError(v)) return err("#N/A");
        const order = ["#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A", "#GETTING_DATA", "#SPILL!", "#CALC!"];
        const i = order.indexOf(v.code);
        return i >= 0 ? i + 1 : 8;
      },
    },
    {
      name: "TYPE", es: "TIPO", cat: "info", args: ["valor"], desc: "Tipo de valor: 1 número, 2 texto, 4 lógico, 16 error, 64 matriz.", min: 1, max: 1,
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
      name: "N", es: "N", cat: "info", args: ["valor"], desc: "Convierte un valor en número.", min: 1, max: 1, lift: true,
      impl: (_ctx, [a]) => {
        const v = scalar(a);
        if (typeof v === "number") return v;
        if (typeof v === "boolean") return v ? 1 : 0;
        if (isError(v)) return v;
        return 0;
      },
    },
    {
      name: "SHEET", es: "HOJA", cat: "info", args: ["[valor]"], desc: "Número de la hoja.", min: 0, max: 1,
      impl: (ctx, [a]) => (isRef(a) ? ctx.sheetIndex(a.sheet) + 1 : ctx.sheetIndex(ctx.sheet) + 1),
    },
    { name: "SHEETS", es: "HOJAS", cat: "info", args: [], desc: "Número de hojas del libro.", min: 0, max: 1, impl: (ctx) => ctx.sheetCount() },
  ];
}

export { toMatrix };
