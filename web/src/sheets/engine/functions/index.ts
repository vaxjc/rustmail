// Function registry: canonical (English) name ↔ Spanish name, help and implementation.

import { err, type Value } from "../values";
import type { Category, Ctx, FnDef, FnSpec } from "./helpers";
import { messages, t } from "../engine.i18n";
import { mathFunctions } from "./math";
import { statsFunctions } from "./stats";
import { infoFunctions, logicFunctions } from "./logic";
import { textFunctions } from "./text";
import { lookupFunctions } from "./lookup";
import { dateFunctions } from "./date";
import { financialFunctions } from "./financial";
import { arrayFunctions } from "./array";

export type { FnSpec, Ctx, Category } from "./helpers";

const REGISTRY = new Map<string, FnSpec>();
const ES_TO_EN = new Map<string, string>();

type EngineKey = keyof typeof messages.en;

/** Canonical argument name ("criteria_range2", "[number2, ...]") → label in the interface language. */
export function argLabel(arg: string): string {
  return arg.replace(/[a-z_]+/g, (tok) => {
    const key = `arg.${tok.replace(/_([a-z])/g, (_m, c: string) => c.toUpperCase())}`;
    return key in messages.en ? t(key as EngineKey) : tok;
  });
}

/** Descriptions and arguments are read from the catalogue on every access (they follow the interface language). */
function toSpec(def: FnDef): FnSpec {
  const { args, ...rest } = def;
  return Object.defineProperties(rest, {
    args: { get: () => args.map(argLabel), enumerable: true },
    desc: { get: () => t(`desc.${def.name}` as EngineKey), enumerable: true },
  }) as FnSpec;
}

function callByName(name: string, ctx: Ctx, args: Value[]): Value {
  const f = REGISTRY.get(name);
  if (!f?.impl) return err("#NAME?");
  return f.impl(ctx, args);
}

for (const list of [
  mathFunctions(callByName),
  statsFunctions(),
  logicFunctions(),
  infoFunctions(),
  textFunctions(),
  lookupFunctions(),
  dateFunctions(),
  financialFunctions(),
  arrayFunctions(),
]) {
  for (const def of list) {
    const f = toSpec(def);
    REGISTRY.set(f.name, f);
    ES_TO_EN.set(f.es.toUpperCase(), f.name);
  }
}

/** Canonical name of a function written in English or Spanish (ignoring case and accents in the prefix). */
export function resolveFunction(raw: string): string {
  let up = raw.toUpperCase();
  if (up.startsWith("_XLFN.")) up = up.slice(6);
  if (up.startsWith("_XLWS.")) up = up.slice(6);
  if (up.startsWith("_XLFN._XLWS.")) up = up.slice(12);
  if (REGISTRY.has(up)) return up;
  const en = ES_TO_EN.get(up);
  if (en) return en;
  // Without accents: «ANO» → not AÑO, but «DIAS.LAB» already matches; try stripping accents.
  const plain = up.normalize("NFD").replace(/[̀-ͯ]/g, "");
  for (const [es, en2] of ES_TO_EN) if (es.normalize("NFD").replace(/[̀-ͯ]/g, "") === plain && !es.includes("Ñ")) return en2;
  return up;
}

export function getFunction(name: string): FnSpec | undefined {
  return REGISTRY.get(name);
}

/** Display name according to the language. */
export function displayName(canonical: string, lang: "en" | "es"): string {
  const f = REGISTRY.get(canonical);
  if (!f) return canonical;
  return lang === "es" ? f.es : f.name;
}

export function isKnownEnglishOnly(raw: string): boolean {
  const up = raw.toUpperCase();
  return REGISTRY.has(up) && !ES_TO_EN.has(up);
}

export function isKnownSpanish(raw: string): boolean {
  return ES_TO_EN.has(raw.toUpperCase());
}

export function allFunctions(): FnSpec[] {
  return [...REGISTRY.values()];
}

const CATEGORIES: Category[] = ["math", "logic", "text", "lookup", "date", "stats", "financial", "array", "info"];

/** Name of each category in the interface language (getters: translated when read). */
export const CATEGORY_LABELS: Record<string, string> = Object.defineProperties(
  {},
  Object.fromEntries(CATEGORIES.map((c) => [c, { get: () => t(`cat.${c}` as EngineKey), enumerable: true }])),
);
