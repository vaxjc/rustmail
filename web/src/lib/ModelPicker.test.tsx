import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { inSpanish } from "./i18n/test-utils";
import { ModelPicker, ModelsBar, NO_KEY_HINT, noKeyHint, SEARCH_THRESHOLD, modelOptions, modelsReady, pickDefault, type ModelInfo, type ModelsState } from "./ModelPicker";

const noop = () => {};
const st = (status: ModelsState["status"], models: ModelInfo[] = [], error: string | null = null): ModelsState => ({ status, models, error, reload: noop });
const render = (value: string, state: ModelsState, extra: { emptyLabel?: string } = {}) =>
  renderToStaticMarkup(<ModelPicker label="Modelo" value={value} onChange={noop} state={state} {...extra} />);

const MODELS: ModelInfo[] = [
  { id: "claude-opus-5-5", name: "Claude Opus 5.5" },
  { id: "claude-haiku-5-5", name: "Claude Haiku 5.5" },
];

describe("ModelPicker", () => {
  it("no key: disabled and with the hint", () => {
    const html = render("", st("idle"));
    expect(html).toMatch(/<select[^>]*disabled/);
    expect(html).toContain("Enter your key to see the models");
    expect(html).not.toContain(NO_KEY_HINT);
    expect(html).toContain("Type the name manually");
    expect(renderToStaticMarkup(<ModelsBar state={st("idle")} />)).toContain(noKeyHint());
  });

  it("loading: disabled and says so", () => {
    expect(render("", st("loading"))).toMatch(/<select[^>]*disabled/);
    expect(renderToStaticMarkup(<ModelsBar state={st("loading")} />)).toContain("Loading models");
  });

  it("with the list: name and id, selected and not disabled", () => {
    const html = render("claude-haiku-5-5", st("ready", MODELS));
    expect(html).not.toMatch(/<select[^>]*disabled/);
    expect(html).toContain("Claude Opus 5.5 · claude-opus-5-5");
    expect(html).toMatch(/<option value="claude-haiku-5-5" selected="">/);
    expect(html).toContain("Type the name manually…");
    expect(renderToStaticMarkup(<ModelsBar state={st("ready", MODELS)} />)).toContain("2 models available");
  });

  it("keeps a saved model that is no longer listed as «(no disponible)»", () => {
    const html = render("claude-viejo", st("ready", MODELS));
    expect(html).toMatch(/<option value="claude-viejo" selected="">claude-viejo \(unavailable\)<\/option>/);
    // Before loading it's shown as is, without the marker.
    expect(render("claude-viejo", st("idle"))).toContain(">claude-viejo<");
  });

  it("fast model: empty option «el mismo que el principal»", () => {
    const html = render("", st("ready", MODELS), { emptyLabel: "El mismo que el principal" });
    expect(html).toMatch(/<option value="" selected="">El mismo que el principal<\/option>/);
  });

  it("many models: combobox with search", () => {
    const many = Array.from({ length: SEARCH_THRESHOLD + 5 }, (_, i) => ({ id: `m-${i}` }));
    const html = render("m-3", st("ready", many));
    expect(html).toContain('role="combobox"');
    expect(html).toContain('aria-expanded="false"');
    expect(html).toContain('value="m-3"');
    expect(html).not.toContain("<select");
  });

  it("error: message and reload button", () => {
    const bar = renderToStaticMarkup(<ModelsBar state={st("error", [], "OpenAI respondió 401: la clave de API no es válida")} />);
    expect(bar).toContain("la clave de API no es válida");
    expect(bar).toContain('aria-label="Reload models"');
    expect(render("", st("error"))).toContain("Type the name manually");
  });
});

describe("helpers", () => {
  it("modelsReady", () => {
    expect(modelsReady({ needsKey: true, keyTyped: false, savedKeyUsable: false, baseUrl: "https://api.openai.com/v1" })).toBe(false);
    expect(modelsReady({ needsKey: true, keyTyped: true, savedKeyUsable: false, baseUrl: "https://api.openai.com/v1" })).toBe(true);
    expect(modelsReady({ needsKey: true, keyTyped: false, savedKeyUsable: true, baseUrl: "https://api.anthropic.com" })).toBe(true);
    expect(modelsReady({ needsKey: false, keyTyped: false, savedKeyUsable: false, baseUrl: "http://localhost:11434/v1" })).toBe(true);
    expect(modelsReady({ needsKey: false, keyTyped: true, savedKeyUsable: false, baseUrl: " " })).toBe(false);
  });

  it("pickDefault", () => {
    expect(pickDefault(MODELS, "claude-haiku-5-5", "first")).toBe("claude-haiku-5-5");
    expect(pickDefault(MODELS, "no-esta", "first")).toBe("claude-opus-5-5");
    expect(pickDefault(MODELS, "no-esta", "none")).toBe("");
    expect(pickDefault([], undefined, "first")).toBe("");
  });

  it("modelOptions", () => {
    expect(modelOptions(MODELS, "", true).map((o) => o.id)).toEqual(["claude-opus-5-5", "claude-haiku-5-5"]);
    const o = modelOptions([{ id: "a" }], "b", true);
    expect(o[0]).toMatchObject({ id: "b", unavailable: true, label: "b (unavailable)" });
    expect(o[1]).toMatchObject({ id: "a", label: "a", secondary: null });
  });
});

describe("in Spanish", () => {
  it("keeps the original text", () => {
    inSpanish(() => {
      const html = render("claude-viejo", st("ready", MODELS));
      expect(html).toContain("claude-viejo (no disponible)");
      expect(html).toContain("Escribir el nombre a mano…");
      expect(renderToStaticMarkup(<ModelsBar state={st("ready", MODELS)} />)).toContain("2 modelos disponibles");
      expect(renderToStaticMarkup(<ModelsBar state={st("ready", MODELS.slice(0, 1))} />)).toContain("1 modelo disponible");
      expect(renderToStaticMarkup(<ModelsBar state={st("idle")} />)).toContain("Pon tu clave para ver los modelos");
    });
  });
});
