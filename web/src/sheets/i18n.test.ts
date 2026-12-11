import { describe, expect, it } from "vitest";
import { exportsFor } from "../office";
import { inSpanish } from "../lib/i18n/test-utils";
import { kbd, t } from "./i18n";
import { importDelimited } from "./io/csv";
import "./formats";

describe("sheets i18n", () => {
  it("shortcut labels use the active language's key names", () => {
    expect(kbd("Ctrl+Shift+V")).toBe("Ctrl+Shift+V");
    expect(inSpanish(() => kbd("Ctrl+Shift+V"))).toBe("Ctrl+Mayús+V");
    expect(inSpanish(() => kbd("Ctrl+Arrow / Del / Alt+Enter / Shift+Space"))).toBe("Ctrl+flecha / Supr / Alt+Intro / Mayús+Espacio");
  });

  it("row/column menu labels agree in number", () => {
    expect(t("cmd.deleteRows", { count: 1 })).toBe("Delete row");
    expect(t("cmd.deleteRows", { count: 3 })).toBe("Delete 3 rows");
    expect(inSpanish(() => t("cmd.insertColsLeft", { count: 1 }))).toBe("Insertar una columna a la izquierda");
    expect(inSpanish(() => t("cmd.insertColsLeft", { count: 2 }))).toBe("Insertar 2 columnas a la izquierda");
  });

  it("export format labels follow a language switch", () => {
    const csv = exportsFor("sheet").find((f) => f.id === "csv")!;
    expect(csv.label).toBe("Comma-separated values (.csv, current sheet)");
    expect(inSpanish(() => csv.label)).toBe("Valores separados por comas (.csv, hoja actual)");
  });

  it("an imported CSV without a usable name gets a default sheet name", () => {
    expect(importDelimited("1,2\n", ".csv").sheets[0].name).toBe("Sheet 1");
    expect(inSpanish(() => importDelimited("1,2\n", ".csv").sheets[0].name)).toBe("Hoja 1");
  });
});
