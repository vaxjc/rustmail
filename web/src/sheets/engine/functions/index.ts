// Registro de funciones: nombre canónico (inglés) ↔ nombre en español, ayuda y aplicación.

import { err, type Value } from "../values";
import type { Ctx, FnSpec } from "./helpers";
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
  for (const f of list) {
    REGISTRY.set(f.name, f);
    ES_TO_EN.set(f.es.toUpperCase(), f.name);
  }
}

/** Nombre canónico de una función escrita en inglés o español (sin distinguir mayúsculas ni tildes del prefijo). */
export function resolveFunction(raw: string): string {
  let up = raw.toUpperCase();
  if (up.startsWith("_XLFN.")) up = up.slice(6);
  if (up.startsWith("_XLWS.")) up = up.slice(6);
  if (up.startsWith("_XLFN._XLWS.")) up = up.slice(12);
  if (REGISTRY.has(up)) return up;
  const en = ES_TO_EN.get(up);
  if (en) return en;
  // Sin tilde: «ANO» → AÑO no, pero «DIAS.LAB» ya coincide; probar quitando tildes.
  const plain = up.normalize("NFD").replace(/[̀-ͯ]/g, "");
  for (const [es, en2] of ES_TO_EN) if (es.normalize("NFD").replace(/[̀-ͯ]/g, "") === plain && !es.includes("Ñ")) return en2;
  return up;
}

export function getFunction(name: string): FnSpec | undefined {
  return REGISTRY.get(name);
}

/** Nombre para mostrar según el idioma. */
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

export const CATEGORY_LABELS: Record<string, string> = {
  math: "Matemáticas",
  logic: "Lógicas",
  text: "Texto",
  lookup: "Búsqueda y referencia",
  date: "Fecha y hora",
  stats: "Estadísticas",
  financial: "Financieras",
  array: "Matrices",
  info: "Información",
};
