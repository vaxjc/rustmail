import { describe, expect, it } from "vitest";
import { fromPreset, fromRrule, noRepeat, nthOfMonth, presetOf, toRrule } from "./repeat";

// Tuesday 8 December 2026: the second Tuesday of the month.
const start = new Date(2026, 11, 8, 10, 0);

describe("repeat", () => {
  it("builds rules from the presets", () => {
    const cur = noRepeat(start);
    expect(toRrule(fromPreset("none", start, cur), start)).toBe("");
    expect(toRrule(fromPreset("daily", start, cur), start)).toBe("FREQ=DAILY");
    expect(toRrule(fromPreset("weekly", start, cur), start)).toBe("FREQ=WEEKLY");
    expect(toRrule(fromPreset("weekdays", start, cur), start)).toBe("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR");
    expect(toRrule(fromPreset("monthlyNth", start, cur), start)).toBe("FREQ=MONTHLY;BYDAY=2TU");
    expect(toRrule(fromPreset("yearly", start, cur), start)).toBe("FREQ=YEARLY");
  });

  it("custom repeats with an end", () => {
    const r = { ...noRepeat(start), freq: "weekly" as const, interval: 2, byDay: ["FR", "MO"] as ("MO" | "FR")[], ends: "count" as const, count: 6 };
    expect(toRrule(r, start)).toBe("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,FR;COUNT=6");
    expect(toRrule({ ...r, ends: "until", until: "2027-03-01" }, start)).toBe("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,FR;UNTIL=20270301");
    expect(presetOf(r, start)).toBe("custom");
  });

  it("reads rules back", () => {
    for (const rule of ["FREQ=DAILY", "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", "FREQ=MONTHLY;BYDAY=2TU", "FREQ=WEEKLY;INTERVAL=3;COUNT=4"]) {
      expect(toRrule(fromRrule(rule, start), start)).toBe(rule);
    }
    expect(presetOf(fromRrule("FREQ=MONTHLY;BYDAY=2TU", start), start)).toBe("monthlyNth");
    expect(fromRrule("FREQ=DAILY;UNTIL=20270101T225959Z", start).until).toBe("2027-01-01");
    // Rules the form can't show are kept as they are.
    const odd = "FREQ=MONTHLY;BYDAY=MO,TU;BYSETPOS=-1";
    expect(fromRrule(odd, start).raw).toBe(odd);
    expect(toRrule(fromRrule(odd, start), start)).toBe(odd);
    expect(presetOf(fromRrule(odd, start), start)).toBe("custom");
  });

  it("knows the last weekday of a month", () => {
    expect(nthOfMonth(new Date(2026, 11, 29))).toBe(-1);
    expect(nthOfMonth(new Date(2026, 11, 1))).toBe(1);
  });
});
