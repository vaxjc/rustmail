import { Arr, err, isError, isMatrix, type Scalar } from "../values";
import { bool, int, num, parseNumberText, scalar, str, toStr, wildcardToRegex, type Ctx, type FnDef } from "./helpers";

const E = Infinity;

function t1(name: string, es: string, f: (s: string) => Scalar, arg = "text"): FnDef {
  return {
    name,
    es,
    cat: "text",
    args: [arg],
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

export function textFunctions(): FnDef[] {
  return [
    {
      name: "CONCATENATE", es: "CONCATENAR", cat: "text", args: ["text1", "[text2, ...]"], min: 1, max: E, lift: true,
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
      name: "CONCAT", es: "CONCAT", cat: "text", args: ["text1", "[text2, ...]"], min: 1, max: E,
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
      name: "TEXTJOIN", es: "UNIRCADENAS", cat: "text", args: ["delimiter", "ignore_empty", "text1", "[text2, ...]"], min: 3, max: E,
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
      name: "LEFT", es: "IZQUIERDA", cat: "text", args: ["text", "[num_chars]"], min: 1, max: 2, lift: true,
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
      name: "RIGHT", es: "DERECHA", cat: "text", args: ["text", "[num_chars]"], min: 1, max: 2, lift: true,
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
      name: "MID", es: "EXTRAE", cat: "text", args: ["text", "start_num", "num_chars"], min: 3, max: 3, lift: true,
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
    t1("LEN", "LARGO", (s) => [...s].length),
    t1("UPPER", "MAYUSC", (s) => s.toLocaleUpperCase("es")),
    t1("LOWER", "MINUSC", (s) => s.toLocaleLowerCase("es")),
    t1("PROPER", "NOMPROPIO", (s) => s.toLocaleLowerCase("es").replace(/(^|[^\p{L}\p{N}'])(\p{L})/gu, (_m, a: string, b: string) => a + b.toLocaleUpperCase("es"))),
    t1("TRIM", "ESPACIOS", (s) => s.replace(/ +/g, " ").trim()),
    t1("CLEAN", "LIMPIAR", (s) => s.replace(/[\x00-\x1f]/g, "")),
    t1("CODE", "CODIGO", (s) => (s.length ? s.charCodeAt(0) : err("#VALUE!"))),
    t1("UNICODE", "UNICODE", (s) => (s.length ? s.codePointAt(0)! : err("#VALUE!"))),
    {
      name: "CHAR", es: "CARACTER", cat: "text", args: ["number"], min: 1, max: 1, lift: true,
      impl: (ctx, [a]) => {
        const n = int(ctx, a);
        if (isError(n)) return n;
        if (n < 1 || n > 255) return err("#VALUE!");
        return String.fromCharCode(n);
      },
    },
    {
      name: "UNICHAR", es: "UNICAR", cat: "text", args: ["number"], min: 1, max: 1, lift: true,
      impl: (ctx, [a]) => {
        const n = int(ctx, a);
        if (isError(n)) return n;
        if (n < 1 || n > 0x10ffff) return err("#VALUE!");
        return String.fromCodePoint(n);
      },
    },
    {
      name: "SUBSTITUTE", es: "SUSTITUIR", cat: "text", args: ["text", "old_text", "new_text", "[instance_num]"], min: 3, max: 4, lift: true,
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
      name: "REPLACE", es: "REEMPLAZAR", cat: "text", args: ["old_text", "start_num", "num_chars", "new_text"], min: 4, max: 4, lift: true,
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
      name: "FIND", es: "ENCONTRAR", cat: "text", args: ["find_text", "within_text", "[start_num]"], min: 2, max: 3, lift: true,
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
      name: "SEARCH", es: "HALLAR", cat: "text", args: ["find_text", "within_text", "[start_num]"], min: 2, max: 3, lift: true,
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
      name: "REPT", es: "REPETIR", cat: "text", args: ["text", "number_times"], min: 2, max: 2, lift: true,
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
      name: "EXACT", es: "IGUAL", cat: "text", args: ["text1", "text2"], min: 2, max: 2, lift: true,
      impl: (ctx, [a, b]) => {
        const x = str(ctx, a);
        const y = str(ctx, b);
        if (isError(x)) return x;
        if (isError(y)) return y;
        return x === y;
      },
    },
    {
      name: "VALUE", es: "VALOR", cat: "text", args: ["text"], min: 1, max: 1, lift: true,
      impl: (ctx, [a]) => {
        const v = scalar(a);
        if (typeof v === "number") return v;
        return num(ctx, v);
      },
    },
    {
      name: "NUMBERVALUE", es: "VALOR.NUMERO", cat: "text", args: ["text", "[decimal_separator]", "[group_separator]"], min: 1, max: 3, lift: true,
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
      name: "T", es: "T", cat: "text", args: ["value"], min: 1, max: 1, lift: true,
      impl: (_ctx, [a]) => {
        const v = scalar(a);
        if (isError(v)) return v;
        return typeof v === "string" ? v : "";
      },
    },
    {
      name: "TEXT", es: "TEXTO", cat: "text", args: ["value", "format"], min: 2, max: 2, lift: true,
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
      name: "FIXED", es: "DECIMAL", cat: "text", args: ["number", "[decimals]", "[no_commas]"], min: 1, max: 3, lift: true,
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
      name: "DOLLAR", es: "MONEDA", cat: "text", args: ["number", "[decimals]"], min: 1, max: 2, lift: true,
      impl: (ctx, [a, d]) => {
        const n = num(ctx, a);
        const dd = d === undefined || d === null ? 2 : int(ctx, d);
        if (isError(n)) return n;
        if (isError(dd)) return dd;
        return ctx.decimal === "," ? `${fixed(ctx, n, dd, false)} €` : `$${fixed(ctx, n, dd, false)}`;
      },
    },
    {
      name: "SPLIT", es: "DIVIDIR", cat: "text", args: ["text", "delimiter", "[split_by_each]", "[remove_empty]"], min: 2, max: 4,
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
      name: "TEXTBEFORE", es: "TEXTOANTES", cat: "text", args: ["text", "delimiter", "[occurrence]"], min: 2, max: 3, lift: true,
      impl: (ctx, [a, d, n]) => beforeAfter(ctx, a, d, n, true),
    },
    {
      name: "TEXTAFTER", es: "TEXTODESPUES", cat: "text", args: ["text", "delimiter", "[occurrence]"], min: 2, max: 3, lift: true,
      impl: (ctx, [a, d, n]) => beforeAfter(ctx, a, d, n, false),
    },
    {
      name: "REGEXMATCH", es: "REGEXMATCH", cat: "text", args: ["text", "regular_expression"], min: 2, max: 2, lift: true,
      impl: (ctx, [a, r]) => {
        const re = regex(ctx, r);
        const s = str(ctx, a);
        if (isError(re)) return re;
        if (isError(s)) return s;
        return re.test(s);
      },
    },
    {
      name: "REGEXEXTRACT", es: "REGEXEXTRACT", cat: "text", args: ["text", "regular_expression"], min: 2, max: 2, lift: true,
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
      name: "REGEXREPLACE", es: "REGEXREPLACE", cat: "text", args: ["text", "regular_expression", "replacement"], min: 3, max: 3, lift: true,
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
