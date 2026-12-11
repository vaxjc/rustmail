import { describe, expect, it } from "vitest";
import { inSpanish } from "../lib/i18n/test-utils";
import { humanSize, roleLabel, typeLabel } from "./fileTypes";
import { KINDS } from "../office/kinds";

describe("drive file types", () => {
  it("labels types and roles in the active language", () => {
    const pdf = { kind: "file", mime: "application/pdf", name: "a.pdf" };
    const zip = { kind: "file", mime: "application/zip", name: "a.zip" };
    expect(typeLabel(pdf)).toBe("PDF");
    expect(typeLabel(zip)).toBe("Compressed file");
    expect(roleLabel("commenter")).toBe("Commenter");
    expect(roleLabel(null)).toBe("Viewer");
    expect(inSpanish(() => typeLabel(zip))).toBe("Archivo comprimido");
    expect(inSpanish(() => roleLabel("owner"))).toBe("Propietario");
  });

  it("formats sizes with the locale's decimal separator", () => {
    expect(humanSize(512)).toBe("512 B");
    expect(humanSize(1.5 * 1024 * 1024)).toBe("1.5 MB");
    expect(humanSize(200 * 1024 * 1024)).toBe("200 MB");
    expect(inSpanish(() => humanSize(1.5 * 1024 * 1024))).toBe("1,5 MB");
  });

  it("reads editor kind names when used, not at module load", () => {
    expect(KINDS.sheet.untitled).toBe("Untitled spreadsheet");
    expect(inSpanish(() => KINDS.sheet.untitled)).toBe("Hoja de cálculo sin título");
    expect(inSpanish(() => KINDS.doc.app)).toBe("Documentos");
  });
});
