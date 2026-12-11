// Parser: tokens → tree. Precedence as in common spreadsheets:
// ":" > unary "-" > "%" > "^" > "* /" > "+ -" > "&" > comparisons.

import type { ErrorCode } from "./values";
import { t as tr } from "./engine.i18n";
import { tokenize, type FormulaLocale, type RefInfo, type Tok } from "./lexer";

export type Node =
  | { k: "num"; v: number }
  | { k: "str"; v: string }
  | { k: "bool"; v: boolean }
  | { k: "err"; v: ErrorCode }
  | { k: "ref"; ref: RefInfo }
  | { k: "name"; name: string }
  | { k: "fn"; name: string; args: Node[] }
  | { k: "un"; op: string; a: Node }
  | { k: "bin"; op: string; a: Node; b: Node }
  | { k: "arr"; rows: Node[][] }
  | { k: "empty" };

/** Syntax error. `text` translates the message when read (follows the interface language). */
export class ParseError extends Error {
  constructor(readonly text: () => string) {
    super(text());
  }
}

export function parseTokens(all: Tok[], resolveFn: (name: string) => string): Node {
  const toks = all.filter((t) => t.t !== "ws");
  let p = 0;
  const peek = () => toks[p];
  const next = () => toks[p++];
  const isOp = (s: string) => {
    const t = toks[p];
    return !!t && t.t === "op" && t.s === s;
  };

  function expr(): Node {
    return comparison();
  }
  function comparison(): Node {
    let a = concat();
    while (p < toks.length) {
      const t = peek();
      if (t.t === "op" && ["=", "<>", "<", ">", "<=", ">="].includes(t.s)) {
        p++;
        a = { k: "bin", op: t.s, a, b: concat() };
      } else break;
    }
    return a;
  }
  function concat(): Node {
    let a = additive();
    while (isOp("&")) {
      p++;
      a = { k: "bin", op: "&", a, b: additive() };
    }
    return a;
  }
  function additive(): Node {
    let a = mult();
    while (isOp("+") || isOp("-")) {
      const op = next().s;
      a = { k: "bin", op, a, b: mult() };
    }
    return a;
  }
  function mult(): Node {
    let a = power();
    while (isOp("*") || isOp("/")) {
      const op = next().s;
      a = { k: "bin", op, a, b: power() };
    }
    return a;
  }
  function power(): Node {
    let a = unary();
    while (isOp("^")) {
      p++;
      a = { k: "bin", op: "^", a, b: unary() };
    }
    return a;
  }
  function unary(): Node {
    if (isOp("-") || isOp("+")) {
      const op = next().s;
      const a = unary();
      return op === "-" ? { k: "un", op: "-", a } : { k: "un", op: "+", a };
    }
    return postfix();
  }
  function postfix(): Node {
    let a = range();
    while (isOp("%")) {
      p++;
      a = { k: "un", op: "%", a };
    }
    return a;
  }
  function range(): Node {
    let a = primary();
    while (isOp(":")) {
      p++;
      a = { k: "bin", op: ":", a, b: primary() };
    }
    return a;
  }
  function primary(): Node {
    const t = next();
    if (!t) throw new ParseError(() => tr("parse.incomplete"));
    switch (t.t) {
      case "num":
        return { k: "num", v: t.v };
      case "str":
        return { k: "str", v: t.v };
      case "bool":
        return { k: "bool", v: t.v };
      case "err":
        return { k: "err", v: t.v };
      case "ref":
        return t.ref.invalid ? { k: "err", v: "#REF!" } : { k: "ref", ref: t.ref };
      case "name":
        return { k: "name", name: t.s };
      case "func": {
        const lp = next();
        if (!lp || lp.t !== "lp") throw new ParseError(() => tr("parse.missing", { token: "(" }));
        const args: Node[] = [];
        if (peek()?.t === "rp") {
          p++;
          return { k: "fn", name: resolveFn(t.name), args };
        }
        for (;;) {
          const q = peek();
          if (!q) throw new ParseError(() => tr("parse.missing", { token: ")" }));
          if (q.t === "sep" || q.t === "rp") args.push({ k: "empty" });
          else args.push(expr());
          const e = next();
          if (!e) throw new ParseError(() => tr("parse.missing", { token: ")" }));
          if (e.t === "rp") break;
          if (e.t !== "sep") throw new ParseError(() => tr("parse.extra", { token: e.s }));
        }
        return { k: "fn", name: resolveFn(t.name), args };
      }
      case "lp": {
        const e = expr();
        const r = next();
        if (!r || r.t !== "rp") throw new ParseError(() => tr("parse.missing", { token: ")" }));
        return e;
      }
      case "lb": {
        const rows: Node[][] = [[]];
        for (;;) {
          const q = peek();
          if (!q) throw new ParseError(() => tr("parse.missing", { token: "}" }));
          if (q.t === "rb") {
            p++;
            break;
          }
          let sign = 1;
          while (isOp("-") || isOp("+")) if (next().s === "-") sign = -sign;
          const v = next();
          if (!v) throw new ParseError(() => tr("parse.missing", { token: "}" }));
          if (v.t === "num") rows[rows.length - 1].push({ k: "num", v: sign * v.v });
          else if (v.t === "str") rows[rows.length - 1].push({ k: "str", v: v.v });
          else if (v.t === "bool") rows[rows.length - 1].push({ k: "bool", v: v.v });
          else if (v.t === "err") rows[rows.length - 1].push({ k: "err", v: v.v });
          else throw new ParseError(() => tr("parse.arrayValuesOnly"));
          const s = peek();
          if (s?.t === "acol" || s?.t === "sep") p++;
          else if (s?.t === "arow") {
            p++;
            rows.push([]);
          }
        }
        const w = rows[0].length;
        if (rows.some((r) => r.length !== w)) throw new ParseError(() => tr("parse.arrayRowSize"));
        return { k: "arr", rows };
      }
      case "op":
        throw new ParseError(() => tr("parse.unexpectedOperator", { token: t.s }));
      default:
        throw new ParseError(() => tr("parse.unexpected", { token: t.s }));
    }
  }

  const bad = toks.find((t) => t.t === "bad");
  if (bad) throw new ParseError(() => tr("parse.badChar", { token: bad.s }));
  if (toks.length === 0) throw new ParseError(() => tr("parse.empty"));
  const root = expr();
  if (p < toks.length) {
    const extra = toks[p];
    throw new ParseError(() => tr("parse.extra", { token: extra.s }));
  }
  return root;
}

export function parseFormula(src: string, loc: FormulaLocale, resolveFn: (name: string) => string): Node {
  const body = src.startsWith("=") ? src.slice(1) : src;
  return parseTokens(tokenize(body, loc), resolveFn);
}

/** Iterates over every reference in a tree. */
export function walkRefs(n: Node, fn: (ref: RefInfo) => void, names?: (name: string) => void): void {
  switch (n.k) {
    case "ref":
      fn(n.ref);
      break;
    case "name":
      names?.(n.name);
      break;
    case "fn":
      for (const a of n.args) walkRefs(a, fn, names);
      break;
    case "un":
      walkRefs(n.a, fn, names);
      break;
    case "bin":
      walkRefs(n.a, fn, names);
      walkRefs(n.b, fn, names);
      break;
    default:
      break;
  }
}

export function walkFns(n: Node, fn: (name: string) => void): void {
  switch (n.k) {
    case "fn":
      fn(n.name);
      for (const a of n.args) walkFns(a, fn);
      break;
    case "un":
      walkFns(n.a, fn);
      break;
    case "bin":
      walkFns(n.a, fn);
      walkFns(n.b, fn);
      break;
    default:
      break;
  }
}
