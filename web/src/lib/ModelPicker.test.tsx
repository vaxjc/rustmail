import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { ModelPicker, ModelsBar, NO_KEY_HINT, SEARCH_THRESHOLD, modelOptions, modelsReady, pickDefault, type ModelInfo, type ModelsState } from "./ModelPicker";

const noop = () => {};
const st = (status: ModelsState["status"], models: ModelInfo[] = [], error: string | null = null): ModelsState => ({ status, models, error, reload: noop });
const render = (value: string, state: ModelsState, extra: { emptyLabel?: string } = {}) =>
  renderToStaticMarkup(<ModelPicker label="Modelo" value={value} onChange={noop} state={state} {...extra} />);

const MODELS: ModelInfo[] = [
  { id: "claude-opus-5-5", name: "Claude Opus 5.5" },
  { id: "claude-haiku-5-5", name: "Claude Haiku 5.5" },
];

describe("ModelPicker", () => {
  it("sin clave: desactivado y con la pista", () => {
    const html = render("", st("idle"));
    expect(html).toMatch(/<select[^>]*disabled/);
    expect(html).toContain(NO_KEY_HINT);
    expect(html).toContain("Escribir el nombre a mano");
    expect(renderToStaticMarkup(<ModelsBar state={st("idle")} />)).toContain(NO_KEY_HINT);
  });

  it("cargando: desactivado y lo dice", () => {
    expect(render("", st("loading"))).toMatch(/<select[^>]*disabled/);
    expect(renderToStaticMarkup(<ModelsBar state={st("loading")} />)).toContain("Cargando modelos");
  });

  it("con la lista: nombre e id, seleccionado y sin desactivar", () => {
    const html = render("claude-haiku-5-5", st("ready", MODELS));
    expect(html).not.toMatch(/<select[^>]*disabled/);
    expect(html).toContain("Claude Opus 5.5 · claude-opus-5-5");
    expect(html).toMatch(/<option value="claude-haiku-5-5" selected="">/);
    expect(html).toContain("Escribir el nombre a mano…");
    expect(renderToStaticMarkup(<ModelsBar state={st("ready", MODELS)} />)).toContain("2 modelos disponibles");
  });

  it("conserva un modelo guardado que ya no está como «(no disponible)»", () => {
    const html = render("claude-viejo", st("ready", MODELS));
    expect(html).toMatch(/<option value="claude-viejo" selected="">claude-viejo \(no disponible\)<\/option>/);
    // Antes de cargar se ve tal cual, sin la marca.
    expect(render("claude-viejo", st("idle"))).toContain(">claude-viejo<");
  });

  it("modelo rápido: opción vacía «el mismo que el principal»", () => {
    const html = render("", st("ready", MODELS), { emptyLabel: "El mismo que el principal" });
    expect(html).toMatch(/<option value="" selected="">El mismo que el principal<\/option>/);
  });

  it("muchos modelos: combobox con búsqueda", () => {
    const many = Array.from({ length: SEARCH_THRESHOLD + 5 }, (_, i) => ({ id: `m-${i}` }));
    const html = render("m-3", st("ready", many));
    expect(html).toContain('role="combobox"');
    expect(html).toContain('aria-expanded="false"');
    expect(html).toContain('value="m-3"');
    expect(html).not.toContain("<select");
  });

  it("error: mensaje y botón de recargar", () => {
    const bar = renderToStaticMarkup(<ModelsBar state={st("error", [], "OpenAI respondió 401: la clave de API no es válida")} />);
    expect(bar).toContain("la clave de API no es válida");
    expect(bar).toContain('aria-label="Recargar modelos"');
    expect(render("", st("error"))).toContain("Escribir el nombre a mano");
  });
});

describe("ayudantes", () => {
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
    expect(o[0]).toMatchObject({ id: "b", unavailable: true, label: "b (no disponible)" });
    expect(o[1]).toMatchObject({ id: "a", label: "a", secondary: null });
  });
});
