import { describe, expect, it } from "vitest";
import * as Y from "yjs";
import { inSpanish } from "../../lib/i18n/test-utils";
import { TEMPLATES } from "./templates";
import { initBlankWorkbook, WorkbookModel } from "./workbook";

describe("model texts in the interface language", () => {
  it("template names when read", () => {
    const budget = TEMPLATES.find((t) => t.id === "budget")!;
    expect(budget.name).toBe("Budget");
    inSpanish(() => expect(budget.name).toBe("Presupuesto"));
  });

  it("templates are created in the active language and their formulas use the same texts", () => {
    const en = TEMPLATES.find((t) => t.id === "budget")!.build();
    expect(en.sheets[0].name).toBe("Budget");
    expect(en.sheets[0].cells.some((c) => typeof c.raw === "string" && c.raw.includes('"<>Income"'))).toBe(true);
    const es = inSpanish(() => TEMPLATES.find((t) => t.id === "todo")!.build());
    expect(es.sheets[0].name).toBe("Tareas");
    expect(es.sheets[0].validations?.[1].rule).toMatchObject({ type: "list", values: ["Pendiente", "En curso", "Hecho"] });
  });

  it("new sheet names and copies", () => {
    const d = new Y.Doc();
    initBlankWorkbook(d);
    const m = new WorkbookModel(d);
    const s1 = m.sheetIds()[0];
    expect(m.view(s1)!.name).toBe("Sheet 1");
    const s2 = m.addSheet();
    expect(m.view(s2)!.name).toBe("Sheet 2");
    const s3 = inSpanish(() => m.duplicateSheet(s1)!);
    expect(m.view(s3)!.name).toBe("Copia de Sheet 1");
    m.destroy();
  });
});
