import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { defineCatalog } from "./catalog";
import { detectBrowserLocale, formatNumber, getLocale, setLocale } from "./core";
import { inSpanish, withLocale } from "./test-utils";

const { t, useT } = defineCatalog({
  en: {
    hello: "Hello, {name}",
    items: { zero: "No items", one: "{count} item", other: "{count, number} items" },
    link: "Read the <a>guide</a> now",
  },
  es: {
    hello: "Hola, {name}",
    items: { zero: "Ningún elemento", one: "{count} elemento", other: "{count, number} elementos" },
    link: "Lee la <a>guía</a> ya",
  },
}, "test");

function Hello() {
  const t = useT();
  return <p>{t("hello", { name: "Ana" })} · {t("action.save")}</p>;
}

describe("i18n runtime", () => {
  it("defaults to English in tests", () => {
    expect(getLocale()).toBe("en");
    expect(t("hello", { name: "Ana" })).toBe("Hello, Ana");
  });

  it("interpolates and pluralises", () => {
    expect(t("items", { count: 0 })).toBe("No items");
    expect(t("items", { count: 1 })).toBe("1 item");
    expect(t("items", { count: 1234 })).toBe("1,234 items");
    expect(inSpanish(() => t("items", { count: 1234 }))).toBe("1234 elementos");
    expect(inSpanish(() => t("items", { count: 12345 }))).toBe("12.345 elementos");
    expect(inSpanish(() => t("items", { count: 1 }))).toBe("1 elemento");
  });

  it("falls back to the shared catalogue", () => {
    expect(t("action.cancel")).toBe("Cancel");
    expect(inSpanish(() => t("action.cancel"))).toBe("Cancelar");
  });

  it("renders rich text", () => {
    const html = renderToStaticMarkup(<>{t.rich("link", { a: (c) => <a href="/g">{c}</a> })}</>);
    expect(html).toBe('Read the <a href="/g">guide</a> now');
  });

  it("components follow the active locale", () => {
    expect(renderToStaticMarkup(<Hello />)).toBe("<p>Hello, Ana · Save</p>");
    expect(inSpanish(() => renderToStaticMarkup(<Hello />))).toBe("<p>Hola, Ana · Guardar</p>");
    expect(getLocale()).toBe("en");
  });

  it("withLocale restores after async work", async () => {
    await withLocale("es", async () => {
      expect(formatNumber(1.5)).toBe("1,5");
    });
    expect(getLocale()).toBe("en");
  });

  it("detects the browser language", () => {
    expect(detectBrowserLocale(["es-MX", "en"])).toBe("es");
    expect(detectBrowserLocale(["en-GB", "es"])).toBe("en");
    expect(detectBrowserLocale(["fr"])).toBe("fr");
    expect(detectBrowserLocale(["pt-BR"])).toBe("pt");
    expect(detectBrowserLocale(["zh-CN", "en"])).toBe("zh");
    expect(detectBrowserLocale(["ja", "de-AT"])).toBe("de");
    expect(detectBrowserLocale(["ja"])).toBe("en");
    expect(detectBrowserLocale([])).toBe("en");
  });

  it("setLocale notifies", () => {
    setLocale("es", { persist: false });
    expect(t("hello", { name: "x" })).toBe("Hola, x");
  });
});

describe("downloaded languages", () => {
  it("loads German on demand and falls back to English for nothing", async () => {
    const { loadLocale, isLocaleLoaded, intlLocale } = await import("./core");
    const tasks = await import("../../tasks/i18n");
    const key = Object.keys(tasks.messages.en).find((k) => typeof tasks.messages.en[k as keyof typeof tasks.messages.en] === "string" && !/[{<]/.test(String(tasks.messages.en[k as keyof typeof tasks.messages.en])))!;
    await loadLocale("de");
    expect(isLocaleLoaded("de")).toBe(true);
    setLocale("de", { persist: false });
    try {
      const de = (await import("../../locales/de/tasks.json")).default as unknown as Record<string, string>;
      expect(tasks.t(key as never)).toBe(de[key]);
      // Words shared by every module (common catalogue) come from German too.
      expect(tasks.t("action.save" as never)).toBe("Speichern");
      setLocale("zh", { persist: false });
      await loadLocale("zh");
      setLocale("zh", { persist: false });
      expect(getLocale()).toBe("zh");
      expect(intlLocale()).toBe("zh-CN");
    } finally {
      setLocale("en", { persist: false });
    }
  });
});
