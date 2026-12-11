// Presentations i18n: template content is created in the active language; labels follow a switch.
import { describe, expect, it } from "vitest";
import { inSpanish } from "../../lib/i18n/test-utils";
import { deckText } from "../data/session";
import { layoutName, placeholderPrompt } from "../model/layouts";
import { TEMPLATES, templateName } from "../model/templates";
import { shapeName } from "../render/shapes";
import { themeLabel } from "../i18n";
import { themeById } from "../model/themes";

const proposal = TEMPLATES.find((t) => t.id === "proposal")!;

describe("slides i18n", () => {
  it("builds template content in English by default and in Spanish for Spanish users", () => {
    expect(deckText(proposal.build())).toContain("Proposal for [Client]");
    const es = inSpanish(() => deckText(proposal.build()));
    expect(es).toContain("Propuesta para [Cliente]");
    expect(es).not.toContain("Proposal for");
  });

  it("every template has content in both languages", () => {
    for (const t of TEMPLATES) {
      const en = deckText(t.build());
      const es = inSpanish(() => deckText(t.build()));
      if (t.id !== "blank") expect(en, t.id).not.toBe(es);
    }
  });

  it("labels are looked up at call time", () => {
    expect(templateName(proposal)).toBe("Sales proposal");
    expect(inSpanish(() => templateName(proposal))).toBe("Propuesta comercial");
    expect(layoutName("two-columns")).toBe("Two columns");
    expect(inSpanish(() => layoutName("two-columns"))).toBe("Dos columnas");
    expect(shapeName("callout")).toBe("Speech bubble");
    expect(placeholderPrompt("title")).toBe("Click to add a title");
    expect(inSpanish(() => placeholderPrompt("title"))).toBe("Haz clic para añadir un título");
    expect(themeLabel(themeById("medianoche"))).toBe("Midnight");
    expect(themeLabel({ id: "custom", name: "Mi tema" })).toBe("Mi tema");
  });
});
