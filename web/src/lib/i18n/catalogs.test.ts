// Every catalogue must be complete in every language: same keys as `en`, same kind of message (text
// or plural), the same {placeholders} and the same <tags>.
// - English and Spanish live in the catalogue itself: `src/<module>/i18n.ts` or
//   `src/<module>/<area>.i18n.ts`, exporting `messages` and `id`.
// - The other languages live in `src/locales/<locale>/<id>.json` (loaded on demand), plus the
//   document and presentation template texts (`docs.templates.json`, `slides.templates.json`).
import { describe, expect, it } from "vitest";
import type { Message, Messages } from "./catalog";
import { BUILTIN_LOCALES, LOCALES } from "./core";
import { TEMPLATE_HTML_EN } from "../../docs/templates";
import { TEMPLATE_TEXTS_EN } from "../../slides/model/templates";

const files = import.meta.glob<{ messages?: { en: Messages; es: Messages }; id?: string }>(["/src/**/i18n.ts", "/src/**/*.i18n.ts"], { eager: true });
const localeFiles = import.meta.glob<{ default: unknown }>("/src/locales/*/*.json", { eager: true });
const localeFile = (loc: string, id: string) => localeFiles[`/src/locales/${loc}/${id}.json`]?.default;
const EXTRA = LOCALES.filter((l) => !BUILTIN_LOCALES.includes(l));

const texts = (m: Message) => (typeof m === "string" ? [m] : Object.values(m).filter((v): v is string => typeof v === "string"));
const tokens = (m: Message) => {
  const s = new Set<string>();
  for (const x of texts(m)) {
    for (const p of x.matchAll(/\{(\w+)(?:,\s*number)?\}/g)) s.add(`{${p[1]}}`);
    for (const p of x.matchAll(/<(\w+)>/g)) s.add(`<${p[1]}>`);
  }
  return [...s].sort();
};

/** Differences between the English catalogue and a translation. */
function compare(en: Messages, tr: Messages): { missing: string[]; extra: string[]; bad: string[] } {
  const missing = Object.keys(en).filter((k) => !(k in tr));
  const extra = Object.keys(tr).filter((k) => !(k in en));
  const bad: string[] = [];
  for (const k of Object.keys(en)) {
    if (!(k in tr)) continue;
    const a = en[k];
    const b = tr[k];
    if (typeof a !== typeof b) bad.push(`${k}: text vs plural`);
    else if (typeof a !== "string" && typeof b !== "string" && (!("other" in a) || !("other" in b))) bad.push(`${k}: plural without "other"`);
    else if (tokens(a).join() !== tokens(b).join()) bad.push(`${k}: ${tokens(a).join(" ")} ≠ ${tokens(b).join(" ")}`);
    for (const s of [...texts(a), ...texts(b)]) if (!s.trim()) bad.push(`${k}: empty text`);
  }
  return { missing, extra, bad };
}

/** Same JSON shape (keys, array lengths, value types); strings may differ. */
function shape(v: unknown): unknown {
  if (Array.isArray(v)) return v.map(shape);
  if (v && typeof v === "object") return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, shape(x)]));
  return typeof v;
}

describe("i18n catalogues", () => {
  const entries = Object.entries(files);

  it("finds the catalogues", () => {
    expect(entries.length).toBeGreaterThan(0);
    expect(entries.some(([p]) => p.endsWith("common.i18n.ts"))).toBe(true);
  });

  it("catalogue ids are unique", () => {
    const ids = entries.map(([, m]) => m.id).filter(Boolean);
    expect(new Set(ids).size).toBe(ids.length);
  });

  for (const [path, mod] of entries) {
    describe(path, () => {
      it("exports `messages` with en and es, and an `id`", () => {
        expect(mod.messages, `${path} must export \`messages\` (from defineCatalog)`).toBeTruthy();
        expect(typeof mod.messages!.en).toBe("object");
        expect(typeof mod.messages!.es).toBe("object");
        expect(mod.id, `${path} must export \`id\``).toBeTruthy();
      });
      if (!mod.messages || !mod.id) return;
      const { en, es } = mod.messages;

      it("es is complete", () => {
        expect(compare(en, es)).toEqual({ missing: [], extra: [], bad: [] });
      });

      for (const loc of EXTRA) {
        it(`${loc} is complete (src/locales/${loc}/${mod.id}.json)`, () => {
          const tr = localeFile(loc, mod.id!) as Messages | undefined;
          expect(tr, `missing src/locales/${loc}/${mod.id}.json`).toBeTruthy();
          expect(compare(en, tr!)).toEqual({ missing: [], extra: [], bad: [] });
        });
      }
    });
  }

  for (const loc of EXTRA) {
    it(`${loc}: document templates`, () => {
      const tr = localeFile(loc, "docs.templates") as Record<string, string> | undefined;
      expect(tr, `missing src/locales/${loc}/docs.templates.json`).toBeTruthy();
      expect(Object.keys(tr!).sort()).toEqual(Object.keys(TEMPLATE_HTML_EN).sort());
      for (const [k, html] of Object.entries(tr!)) {
        expect(typeof html, k).toBe("string");
        expect(html.includes("{date}") || !TEMPLATE_HTML_EN[k as keyof typeof TEMPLATE_HTML_EN]().includes(String(new Date().getFullYear())), `${k}: keeps {date}`).toBe(true);
      }
    });
    it(`${loc}: presentation templates`, () => {
      const tr = localeFile(loc, "slides.templates");
      expect(tr, `missing src/locales/${loc}/slides.templates.json`).toBeTruthy();
      expect(shape(tr)).toEqual(shape(TEMPLATE_TEXTS_EN));
    });
  }

  it("no stray translation files", () => {
    const ids = new Set([...entries.map(([, m]) => m.id), "docs.templates", "slides.templates"]);
    const stray = Object.keys(localeFiles).filter((p) => {
      const m = /^\/src\/locales\/([^/]+)\/(.+)\.json$/.exec(p);
      return !m || !(EXTRA as readonly string[]).includes(m[1]) || !ids.has(m[2]);
    });
    expect(stray).toEqual([]);
  });
});
