// Calendar day and month names: they come from Intl with the active language and the week starts on Monday.
import { describe, expect, it } from "vitest";
import { inSpanish } from "../lib/i18n/test-utils";
import { hourLabel, rangeTitle, weekdayNames } from "./dates";

describe("calendar dates", () => {
  it("names weekdays from Monday in English", () => {
    expect(weekdayNames()).toEqual(["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]);
    expect(weekdayNames("narrow")[0]).toBe("M");
    expect(rangeTitle("month", new Date(2026, 0, 15))).toBe("January 2026");
    expect(hourLabel(9)).toMatch(/^9\sAM$/);
  });

  it("keeps the Spanish names", () => {
    expect(inSpanish(() => weekdayNames())).toEqual(["lun", "mar", "mié", "jue", "vie", "sáb", "dom"]);
    expect(inSpanish(() => weekdayNames("narrow"))).toEqual(["L", "M", "X", "J", "V", "S", "D"]);
    expect(inSpanish(() => rangeTitle("month", new Date(2026, 0, 15)))).toBe("enero de 2026");
    expect(inSpanish(() => hourLabel(9))).toBe("09:00");
  });
});
