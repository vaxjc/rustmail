import { describe, expect, it } from "vitest";
import { formatValue } from "./format";
import { sheetConventions } from "../model/locale";
import { LOCALES } from "../../lib/i18n";

// 2026-12-11 as a spreadsheet serial date.
const SERIAL = 46367;

describe("template formats in every interface language", () => {
  for (const loc of LOCALES) {
    const c = sheetConventions(loc);
    const fl = { decimal: c.decimal, lang: c.lang } as const;
    it(`${loc}: money and date`, () => {
      const money = formatValue(2100.5, c.money, fl).text;
      expect(money).toMatch(/2.?100[.,]50/);
      const date = formatValue(SERIAL, c.date, fl).text;
      expect(date).toMatch(/2026/);
      expect(date).toMatch(/12/);
      expect(date).toMatch(/11/);
    });
  }
});
