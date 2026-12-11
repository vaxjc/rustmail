// Message catalogues: `defineCatalog({ en, es }, "module.area")` → `{ t, useT, messages, id }`.
// See README.md in this folder for the conventions.
import { Fragment, createElement, isValidElement, useSyncExternalStore, type ReactNode } from "react";
import { getLocale, intlLocale, localeData, subscribeLocale, type Locale } from "./core";
import { messages as commonMessages } from "./common.i18n";

/** Plural forms, chosen with `Intl.PluralRules` from `vars.count`. `zero` (optional) is used for exactly 0. */
export type Plural = { zero?: string; one?: string; two?: string; few?: string; many?: string; other: string };
export type Message = string | Plural;
export type Messages = Record<string, Message>;
/** A translation must have every key of the English side, with the same shape (text or plural). */
export type Translations<E extends Messages> = { [K in keyof E]: E[K] extends string ? string : Plural };
export type Catalog<E extends Messages> = { en: E; es: Translations<E> };

export type Vars = Record<string, string | number | null | undefined>;
/** For `t.rich`: placeholders may be React nodes; `<tag>…</tag>` pairs call a function with the inner text. */
export type RichVars = Record<string, ReactNode | ((chunk: ReactNode) => ReactNode)>;

export type CommonKey = keyof typeof commonMessages.en;

export interface TFunction<K extends string> {
  /** Translated text. `vars` fills `{name}` placeholders; `count` also picks the plural form. */
  (key: K | CommonKey, vars?: Vars): string;
  /** Like `t`, but returns React nodes: placeholders can be elements and `<b>…</b>` can be wrapped. */
  rich(key: K | CommonKey, vars?: RichVars): ReactNode;
  /** Locale these strings are in (fixed for bound functions from `useT()`, live for the global `t`). */
  readonly locale: Locale;
}

const pluralRules = new Map<string, Intl.PluralRules>();
function pluralCategory(loc: Locale, n: number): Intl.LDMLPluralRule {
  const tag = intlLocale(loc);
  let pr = pluralRules.get(tag);
  if (!pr) pluralRules.set(tag, (pr = new Intl.PluralRules(tag)));
  return pr.select(n);
}

function pick(msg: Message, loc: Locale, vars?: Vars | RichVars): string {
  if (typeof msg === "string") return msg;
  const raw = vars?.count;
  const n = typeof raw === "number" ? raw : Number(raw ?? 0);
  if (n === 0 && msg.zero !== undefined) return msg.zero;
  return msg[pluralCategory(loc, n)] ?? msg.other;
}

const PLACEHOLDER = /\{(\w+)(?:,\s*(number))?\}/g;

function fill(text: string, loc: Locale, vars?: Vars): string {
  if (!vars) return text;
  return text.replace(PLACEHOLDER, (whole, name: string, kind?: string) => {
    const v = vars[name];
    if (v === undefined || v === null) return whole;
    if (kind === "number" && typeof v === "number") return new Intl.NumberFormat(intlLocale(loc)).format(v);
    return String(v);
  });
}

const RICH = /<(\w+)>([\s\S]*?)<\/\1>|\{(\w+)(?:,\s*(number))?\}/g;

function fillRich(text: string, loc: Locale, vars: RichVars = {}): ReactNode {
  const out: ReactNode[] = [];
  let last = 0;
  for (const m of text.matchAll(RICH)) {
    if (m.index! > last) out.push(text.slice(last, m.index));
    last = m.index! + m[0].length;
    if (m[1] !== undefined) {
      const fn = vars[m[1]];
      const inner = fillRich(m[2], loc, vars);
      out.push(typeof fn === "function" ? fn(inner) : inner);
    } else {
      const v = vars[m[3]];
      if (v === undefined || v === null) out.push(m[0]);
      else if (m[4] === "number" && typeof v === "number") out.push(new Intl.NumberFormat(intlLocale(loc)).format(v));
      else if (typeof v === "function") out.push(m[0]);
      else out.push(v as ReactNode);
    }
  }
  if (last < text.length) out.push(text.slice(last));
  if (out.length === 1 && !isValidElement(out[0])) return out[0];
  return createElement(Fragment, null, ...out);
}

type AnyCatalog = { en: Messages; es: Messages };

/** Id of the shared catalogue's translation files (src/locales/<locale>/lib.i18n.common.json). */
export const COMMON_ID = "lib.i18n.common";

/** The message in `loc`: built-in (en/es) or from the downloaded files of the other languages. */
function inLocale(cat: AnyCatalog, id: string, key: string, loc: Locale): Message | undefined {
  if (loc === "en" || loc === "es") return cat[loc][key];
  return localeData<Messages>(id, loc)?.[key];
}

function lookup(cat: AnyCatalog, id: string, key: string, loc: Locale): Message | undefined {
  const common = commonMessages as unknown as AnyCatalog;
  return inLocale(cat, id, key, loc) ?? cat.en[key] ?? inLocale(common, COMMON_ID, key, loc) ?? common.en[key];
}

function warnMissing(key: string) {
  if (import.meta.env?.DEV) console.warn(`[i18n] missing key: ${key}`);
}

function makeT<K extends string>(cat: AnyCatalog, id: string, locale: () => Locale): TFunction<K> {
  const t = ((key: string, vars?: Vars) => {
    const loc = locale();
    const msg = lookup(cat, id, key, loc);
    if (msg === undefined) {
      warnMissing(key);
      return key;
    }
    return fill(pick(msg, loc, vars), loc, vars);
  }) as TFunction<K>;
  t.rich = (key: string, vars?: RichVars) => {
    const loc = locale();
    const msg = lookup(cat, id, key, loc);
    if (msg === undefined) {
      warnMissing(key);
      return key;
    }
    return fillRich(pick(msg, loc, vars), loc, vars);
  };
  Object.defineProperty(t, "locale", { get: locale });
  return t;
}

/** Re-renders the component when the language changes and returns the active locale. */
export function useLocale(): Locale {
  return useSyncExternalStore(subscribeLocale, getLocale, getLocale);
}

/**
 * Declares a module's catalogue. Returns:
 * - `t`: works anywhere (utilities, toasts, event handlers); reads the active locale on each call.
 * - `useT()`: hook for components; re-renders on language change and returns `t` bound to it.
 * - `messages`: the raw catalogue (for the completeness test).
 * - `id`: names the translation files of the other languages, src/locales/<locale>/<id>.json.
 * Keys of the shared catalogue (common.i18n.ts) are available through every module's `t`.
 */
export function defineCatalog<E extends Messages>(messages: Catalog<E>, id: string) {
  type K = Extract<keyof E, string>;
  const cat = messages as unknown as AnyCatalog;
  const t = makeT<K>(cat, id, getLocale);
  const bound: Partial<Record<Locale, TFunction<K>>> = {};
  const forLocale = (loc: Locale) => (bound[loc] ??= makeT<K>(cat, id, () => loc));
  function useT(): TFunction<K> {
    return forLocale(useLocale());
  }
  return { t, useT, messages, id };
}
