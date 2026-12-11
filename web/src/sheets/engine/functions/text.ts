import { Arr, err, isError, isMatrix, type Scalar } from "../values";
import { bool, int, num, parseNumberText, scalar, str, toStr, wildcardToRegex, type Ctx, type FnSpec } from "./helpers";

const E = Infinity;

function t1(name: string, es: string, desc: string, f: (s: string) => Scalar, arg = "texto"): FnSpec {
  return {
    name,
    es,
    cat: "text",
    args: [arg],
    desc,
    min: 1,
    max: 1,
    lift: true,
    impl: (ctx, [a]) => {
      const s = str(ctx, a);
      return isError(s) ? s : f(s);
    },
  };
}

function fixed(ctx: Ctx, n: number, decimals: number, noCommas: boolean): string {
  const d = Math.max(0, Math.min(127, decimals));
  const rounded = decimals < 0 ? Math.round(n / 10 ** -decimals) * 10 ** -decimals : n;
  let [ip, fp] = Math.abs(rounded).toFixed(d).split(".");
  if (!noCommas) ip = ip.replace(/\B(?=(\d{3})+(?!\d))/g, ctx.decimal === "," ? "." : ",");
  const dec = ctx.decimal === "," ? "," : ".";
  return (rounded < 0 ? "-" : "") + ip + (fp ? dec + fp : "");
}

export function textFunctions(): FnSpec[] {
  return [
    {
      name: "CONCATENATE", es: "CONCATENAR", cat: "text", args: ["texto1", "[texto2, ...]"], desc: "Une varios textos.", min: 1, max: E, lift: true,
      impl: (ctx, args) => {
        let s = "";
        for (const a of args) {
          const t = str(ctx, a ?? null);
          if (isError(t)) return t;
          s += t;
        }
        return s;
      },
    },
    {
      name: "CONCAT", es: "CONCAT", cat: "text", args: ["texto1", "[texto2, ...]"], desc: "Une textos y rangos.", min: 1, max: E,
      impl: (ctx, args) => {
        let s = "";
        for (const a of args) {
          if (isMatrix(a)) {
            for (let r = 0; r < a.rows; r++)
              for (let c = 0; c < a.cols; c++) {
                const t = toStr(ctx, a.get(r, c));
                if (isError(t)) return t;
                s += t;
              }
          } else {
            const t = toStr(ctx, a ?? null);
            if (isError(t)) return t;
            s += t;
          }
        }
        return s;
      },
    },
    {
      name: "TEXTJOIN", es: "UNIRCADENAS", cat: "text", args: ["delimitador", "ignorar_vacías", "texto1", "[texto2, ...]"], desc: "Une textos con un delimitador.", min: 3, max: E,
      impl: (ctx, [d, ig, ...rest]) => {
        const delim = str(ctx, d);
        const ignore = bool(ctx, ig);
        if (isError(delim)) return delim;
        if (isError(ignore)) return ignore;
        const parts: string[] = [];
        for (const a of rest) {
          const vals: Scalar[] = [];
          if (isMatrix(a)) {
            for (let r = 0; r < a.rows; r++) for (let c = 0; c < a.cols; c++) vals.push(a.get(r, c));
          } else vals.push(a ?? null);
          for (const v of vals) {
            const t = toStr(ctx, v);
            if (isError(t)) return t;
            if (ignore && t === "") continue;
            parts.push(t);
          }
        }
        return parts.join(delim);
      },
    },
    {
      name: "LEFT", es: "IZQUIERDA", cat: "text", args: ["texto", "[núm_caracteres]"], desc: "Primeros caracteres de un texto.", min: 1, max: 2, lift: true,
      impl: (ctx, [a, n]) => {
        const s = str(ctx, a);
        const k = n === undefined || n === null ? 1 : int(ctx, n);
        if (isError(s)) return s;
        if (isError(k)) return k;
        if (k < 0) return err("#VALUE!");
        return [...s].slice(0, k).join("");
      },
    },
    {
      name: "RIGHT", es: "DERECHA", cat: "text", args: ["texto", "[núm_caracteres]"], desc: "Últimos caracteres de un texto.", min: 1, max: 2, lift: true,
      impl: (ctx, [a, n]) => {
        const s = str(ctx, a);
        const k = n === undefined || n === null ? 1 : int(ctx, n);
        if (isError(s)) return s;
        if (isError(k)) return k;
        if (k < 0) return err("#VALUE!");
        const ch = [...s];
        return k === 0 ? "" : ch.slice(Math.max(0, ch.length - k)).join("");
      },
    },
    {
      name: "MID", es: "EXTRAE", cat: "text", args: ["texto", "posición_inicial", "núm_caracteres"], desc: "Caracteres del medio de un texto.", min: 3, max: 3, lift: true,
      impl: (ctx, [a, p, n]) => {
        const s = str(ctx, a);
        const start = int(ctx, p);
        const k = int(ctx, n);
        if (isError(s)) return s;
        if (isError(start)) return start;
        if (isError(k)) return k;
        if (start < 1 || k < 0) return err("#VALUE!");
        return [...s].slice(start - 1, start - 1 + k).join("");
      },
    },
    t1("LEN", "LARGO", "Número de caracteres.", (s) => [...s].length),
    t1("UPPER", "MAYUSC", "Convierte a mayúsculas.", (s) => s.toLocaleUpperCase("es")),
    t1("LOWER", "MINUSC", "Convierte a minúsculas.", (s) => s.toLocaleLowerCase("es")),
    t1("PROPER", "NOMPROPIO", "Pone en mayúscula la primera letra de cada palabra.", (s) => s.toLocaleLowerCase("es").replace(/(^|[^\p{L}\p{N}'])(\p{L})/gu, (_m, a: string, b: string) => a + b.toLocaleUpperCase("es"))),
    t1("TRIM", "ESPACIOS", "Quita los espacios sobrantes.", (s) => s.replace(/ +/g, " ").trim()),
    t1("CLEAN", "LIMPIAR", "Quita los caracteres no imprimibles.", (s) => s.replace(/[\x00-\x1f]/g, "")),
    t1("CODE", "CODIGO", "Código del primer carácter.", (s) => (s.length ? s.charCodeAt(0) : err("#VALUE!"))),
    t1("UNICODE", "UNICODE", "Código Unicode del primer carácter.", (s) => (s.length ? s.codePointAt(0)! : err("#VALUE!"))),
    {
      name: "CHAR", es: "CARACTER", cat: "text", args: ["número"], desc: "Carácter con ese código.", min: 1, max: 1, lift: true,
      impl: (ctx, [a]) => {
        const n = int(ctx, a);
        if (isError(n)) return n;
        if (n < 1 || n > 255) return err("#VALUE!");
        return String.fromCharCode(n);
      },
    },
    {
      name: "UNICHAR", es: "UNICAR", cat: "text", args: ["número"], desc: "Carácter Unicode con ese código.", min: 1, max: 1, lift: true,
      impl: (ctx, [a]) => {
        const n = int(ctx, a);
        if (isError(n)) return n;
        if (n < 1 || n > 0x10ffff) return err("#VALUE!");
        return String.fromCodePoint(n);
      },
    },
    {
      name: "SUBSTITUTE", es: "SUSTITUIR", cat: "text", args: ["texto", "texto_original", "texto_nuevo", "[núm_de_instancia]"], desc: "Sustituye un texto por otro.", min: 3, max: 4, lift: true,
      impl: (ctx, [a, o, n, i]) => {
        const s = str(ctx, a);
        const from = str(ctx, o);
        const to = str(ctx, n);
        if (isError(s)) return s;
        if (isError(from)) return from;
        if (isError(to)) return to;
        if (!from) return s;
        if (i === undefined || i === null) return s.split(from).join(to);
        const k = int(ctx, i);
        if (isError(k)) return k;
        if (k < 1) return err("#VALUE!");
        let pos = -1;
        for (let c = 0; c < k; c++) {
          pos = s.indexOf(from, pos + 1);
          if (pos < 0) return s;
        }
        return s.slice(0, pos) + to + s.slice(pos + from.length);
      },
    },
    {
      name: "REPLACE", es: "REEMPLAZAR", cat: "text", args: ["texto_original", "posición_inicial", "núm_caracteres", "texto_nuevo"], desc: "Reemplaza parte de un texto.", min: 4, max: 4, lift: true,
      impl: (ctx, [a, p, n, t]) => {
        const s = str(ctx, a);
        const start = int(ctx, p);
        const k = int(ctx, n);
        const nt = str(ctx, t);
        if (isError(s)) return s;
        if (isError(start)) return start;
        if (isError(k)) return k;
        if (isError(nt)) return nt;
        if (start < 1 || k < 0) return err("#VALUE!");
        return s.slice(0, start - 1) + nt + s.slice(start - 1 + k);
      },
    },
    {
      name: "FIND", es: "ENCONTRAR", cat: "text", args: ["texto_buscado", "dentro_del_texto", "[posición_inicial]"], desc: "Posición de un texto (distingue mayúsculas).", min: 2, max: 3, lift: true,
      impl: (ctx, [f, w, p]) => {
        const needle = str(ctx, f);
        const hay = str(ctx, w);
        const start = p === undefined || p === null ? 1 : int(ctx, p);
        if (isError(needle)) return needle;
        if (isError(hay)) return hay;
        if (isError(start)) return start;
        if (start < 1 || start > hay.length + 1) return err("#VALUE!");
        const i = hay.indexOf(needle, start - 1);
        return i < 0 ? err("#VALUE!") : i + 1;
      },
    },
    {
      name: "SEARCH", es: "HALLAR", cat: "text", args: ["texto_buscado", "dentro_del_texto", "[posición_inicial]"], desc: "Posición de un texto (sin distinguir mayúsculas; admite comodines).", min: 2, max: 3, lift: true,
      impl: (ctx, [f, w, p]) => {
        const needle = str(ctx, f);
        const hay = str(ctx, w);
        const start = p === undefined || p === null ? 1 : int(ctx, p);
        if (isError(needle)) return needle;
        if (isError(hay)) return hay;
        if (isError(start)) return start;
        if (start < 1 || start > hay.length + 1) return err("#VALUE!");
        const re = wildcardToRegex(needle, false);
        const m = re.exec(hay.slice(start - 1));
        return m ? m.index + start : err("#VALUE!");
      },
    },
    {
      name: "REPT", es: "REPETIR", cat: "text", args: ["texto", "núm_de_veces"], desc: "Repite un texto.", min: 2, max: 2, lift: true,
      impl: (ctx, [a, n]) => {
        const s = str(ctx, a);
        const k = int(ctx, n);
        if (isError(s)) return s;
        if (isError(k)) return k;
        if (k < 0 || s.length * k > 32767) return err("#VALUE!");
        return s.repeat(k);
      },
    },
    {
      name: "EXACT", es: "IGUAL", cat: "text", args: ["texto1", "texto2"], desc: "VERDADERO si los textos son idénticos.", min: 2, max: 2, lift: true,
      impl: (ctx, [a, b]) => {
        const x = str(ctx, a);
        const y = str(ctx, b);
        if (isError(x)) return x;
        if (isError(y)) return y;
        return x === y;
      },
    },
    {
      name: "VALUE", es: "VALOR", cat: "text", args: ["texto"], desc: "Convierte un texto en número.", min: 1, max: 1, lift: true,
      impl: (ctx, [a]) => {
        const v = scalar(a);
        if (typeof v === "number") return v;
        return num(ctx, v);
      },
    },
    {
      name: "NUMBERVALUE", es: "VALOR.NUMERO", cat: "text", args: ["texto", "[separador_decimal]", "[separador_grupos]"], desc: "Convierte un texto en número con separadores dados.", min: 1, max: 3, lift: true,
      impl: (ctx, [a, d, g]) => {
        const s = str(ctx, a);
        if (isError(s)) return s;
        const dec = d === undefined || d === null ? ctx.decimal : str(ctx, d);
        const grp = g === undefined || g === null ? (ctx.decimal === "," ? "." : ",") : str(ctx, g);
        if (isError(dec)) return dec;
        if (isError(grp)) return grp;
        const t = s.split(grp).join("").replace(dec, ".");
        const n = parseNumberText(t, ".");
        return n === null ? err("#VALUE!") : n;
      },
    },
    {
      name: "T", es: "T", cat: "text", args: ["valor"], desc: "El texto, o vacío si no es texto.", min: 1, max: 1, lift: true,
      impl: (_ctx, [a]) => {
        const v = scalar(a);
        if (isError(v)) return v;
        return typeof v === "string" ? v : "";
      },
    },
    {
      name: "TEXT", es: "TEXTO", cat: "text", args: ["valor", "formato"], desc: "Da formato a un número como texto (p. ej. «0,00», «dd/mm/aaaa»).", min: 2, max: 2, lift: true,
      impl: (ctx, [a, f]) => {
        const v = scalar(a);
        const fmt = str(ctx, f);
        if (isError(v)) return v;
        if (isError(fmt)) return fmt;
        if (typeof v === "string") {
          const n = parseNumberText(v, ctx.decimal);
          if (n === null) return v;
          return ctx.format(n, fmt);
        }
        const n = num(ctx, v);
        if (isError(n)) return n;
        return ctx.format(n, fmt);
      },
    },
    {
      name: "FIXED", es: "DECIMAL", cat: "text", args: ["número", "[decimales]", "[no_separar_millares]"], desc: "Número como texto con decimales fijos.", min: 1, max: 3, lift: true,
      impl: (ctx, [a, d, nc]) => {
        const n = num(ctx, a);
        const dd = d === undefined || d === null ? 2 : int(ctx, d);
        const no = nc === undefined || nc === null ? false : bool(ctx, nc);
        if (isError(n)) return n;
        if (isError(dd)) return dd;
        if (isError(no)) return no;
        return fixed(ctx, n, dd, no);
      },
    },
    {
      name: "DOLLAR", es: "MONEDA", cat: "text", args: ["número", "[decimales]"], desc: "Número como texto con formato de moneda.", min: 1, max: 2, lift: true,
      impl: (ctx, [a, d]) => {
        const n = num(ctx, a);
        const dd = d === undefined || d === null ? 2 : int(ctx, d);
        if (isError(n)) return n;
        if (isError(dd)) return dd;
        return ctx.decimal === "," ? `${fixed(ctx, n, dd, false)} €` : `$${fixed(ctx, n, dd, false)}`;
      },
    },
    {
      name: "SPLIT", es: "DIVIDIR", cat: "text", args: ["texto", "delimitador", "[dividir_por_cada]", "[quitar_vacíos]"], desc: "Divide un texto en columnas (desborda).", min: 2, max: 4,
      impl: (ctx, [a, d, each, rm]) => {
        const s = str(ctx, a);
        const delim = str(ctx, d);
        if (isError(s)) return s;
        if (isError(delim)) return delim;
        const byEach = each === undefined || each === null ? true : bool(ctx, each);
        const remove = rm === undefined || rm === null ? true : bool(ctx, rm);
        if (isError(byEach)) return byEach;
        if (isError(remove)) return remove;
        let parts: string[];
        if (!delim) parts = [s];
        else if (byEach) {
          const re = new RegExp(`[${delim.replace(/[\]\\^-]/g, "\\$&")}]`);
          parts = s.split(re);
        } else parts = s.split(delim);
        if (remove) parts = parts.filter((p) => p !== "");
        if (!parts.length) return err("#VALUE!");
        return Arr.fromRow(parts.map((p) => {
          const n = parseNumberText(p, ctx.decimal);
          return n === null ? p : n;
        }));
      },
    },
    {
      name: "TEXTBEFORE", es: "TEXTOANTES", cat: "text", args: ["texto", "delimitador", "[núm_instancia]"], desc: "Texto antes de un delimitador.", min: 2, max: 3, lift: true,
      impl: (ctx, [a, d, n]) => beforeAfter(ctx, a, d, n, true),
    },
    {
      name: "TEXTAFTER", es: "TEXTODESPUES", cat: "text", args: ["texto", "delimitador", "[núm_instancia]"], desc: "Texto después de un delimitador.", min: 2, max: 3, lift: true,
      impl: (ctx, [a, d, n]) => beforeAfter(ctx, a, d, n, false),
    },
    {
      name: "REGEXMATCH", es: "REGEXMATCH", cat: "text", args: ["texto", "expresión_regular"], desc: "VERDADERO si el texto cumple la expresión regular.", min: 2, max: 2, lift: true,
      impl: (ctx, [a, r]) => {
        const re = regex(ctx, r);
        const s = str(ctx, a);
        if (isError(re)) return re;
        if (isError(s)) return s;
        return re.test(s);
      },
    },
    {
      name: "REGEXEXTRACT", es: "REGEXEXTRACT", cat: "text", args: ["texto", "expresión_regular"], desc: "Primera coincidencia de la expresión regular.", min: 2, max: 2, lift: true,
      impl: (ctx, [a, r]) => {
        const re = regex(ctx, r);
        const s = str(ctx, a);
        if (isError(re)) return re;
        if (isError(s)) return s;
        const m = re.exec(s);
        if (!m) return err("#N/A");
        return m[1] ?? m[0];
      },
    },
    {
      name: "REGEXREPLACE", es: "REGEXREPLACE", cat: "text", args: ["texto", "expresión_regular", "sustitución"], desc: "Sustituye las coincidencias de la expresión regular.", min: 3, max: 3, lift: true,
      impl: (ctx, [a, r, t]) => {
        const re = regex(ctx, r, "g");
        const s = str(ctx, a);
        const rep = str(ctx, t);
        if (isError(re)) return re;
        if (isError(s)) return s;
        if (isError(rep)) return rep;
        return s.replace(re, rep);
      },
    },
  ];
}

function regex(ctx: Ctx, r: Parameters<typeof str>[1], flags = "") {
  const p = str(ctx, r);
  if (isError(p)) return p;
  try {
    return new RegExp(p, flags);
  } catch {
    return err("#VALUE!");
  }
}

function beforeAfter(ctx: Ctx, a: Parameters<typeof str>[1], d: Parameters<typeof str>[1], n: Parameters<typeof str>[1] | undefined, before: boolean) {
  const s = str(ctx, a);
  const delim = str(ctx, d);
  const k = n === undefined || n === null ? 1 : int(ctx, n);
  if (isError(s)) return s;
  if (isError(delim)) return delim;
  if (isError(k)) return k;
  if (k === 0) return err("#VALUE!");
  if (!delim) return before ? "" : s;
  const idx: number[] = [];
  let p = s.indexOf(delim);
  while (p >= 0) {
    idx.push(p);
    p = s.indexOf(delim, p + delim.length);
  }
  const pos = k > 0 ? idx[k - 1] : idx[idx.length + k];
  if (pos === undefined) return err("#N/A");
  return before ? s.slice(0, pos) : s.slice(pos + delim.length);
}
