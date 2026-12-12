// Names of the built-in analysis templates and their sections, in the interface language
// (the server sends them in English; custom templates are shown as written).
import type { Template } from "./transcriptsApi";
import { t as tGlobal, messages } from "./transcripts.i18n";

type T = typeof tGlobal;
type Key = Parameters<T>[0];

const has = (k: string): k is Key => k in messages.en;

export function templateName(tr: T, tpl: Pick<Template, "id" | "name" | "builtin"> | null | undefined, fallback = ""): string {
  if (!tpl) return fallback;
  const k = `tpl.${tpl.id}`;
  return tpl.builtin && has(k) ? tr(k) : tpl.name;
}

/** Title of a section of an analysis, looking it up in the template the analysis used. */
export function sectionTitle(tr: T, tpl: Pick<Template, "id" | "builtin" | "sections"> | null | undefined, key: string, saved?: string): string {
  const k = `sec.${tpl?.id ?? ""}.${key}`;
  if (tpl?.builtin && has(k)) return tr(k);
  return tpl?.sections.find((s) => s.key === key)?.title ?? saved ?? key.replace(/_/g, " ");
}
