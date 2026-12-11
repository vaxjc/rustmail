import { describe, expect, it } from "vitest";
import { fullDate, listDate, relative } from "./format";
import { inSpanish } from "./i18n/test-utils";

const now = new Date(2026, 11, 11, 15, 0);
const sec = (d: Date) => d.getTime() / 1000;

describe("format follows the active locale", () => {
  it("listDate", () => {
    expect(listDate(sec(new Date(2026, 8, 3)), now)).toBe("Sep 3");
    expect(inSpanish(() => listDate(sec(new Date(2026, 8, 3)), now))).toBe("3 sept");
    expect(listDate(sec(new Date(2025, 11, 3)), now)).toBe("12/3/25");
    expect(inSpanish(() => listDate(sec(new Date(2025, 11, 3)), now))).toBe("3/12/25");
  });

  it("relative", () => {
    const t = now.getTime();
    expect(relative(t / 1000 - 7200, t)).toBe("2 hours ago");
    expect(inSpanish(() => relative(t / 1000 - 7200, t))).toBe("hace 2 horas");
  });

  it("fullDate includes the relative part", () => {
    expect(fullDate(Date.now() / 1000 - 60)).toMatch(/\(1 minute ago\)$/);
  });
});
