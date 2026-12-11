import { describe, expect, it } from "vitest";
import { inSpanish } from "../lib/i18n/test-utils";
import { t } from "./i18n";
import { scheduleLabel } from "./compose/html";
import { snoozePresets } from "./MailboxActions";

describe("mail i18n", () => {
  it("inbox tab badge uses a proper plural", () => {
    expect(t("tabs.new", { count: 1 })).toBe("1 new");
    expect(t("tabs.new", { count: 10 })).toBe("10 new");
    expect(inSpanish(() => t("tabs.new", { count: 1 }))).toBe("1 nuevo");
    expect(inSpanish(() => t("tabs.new", { count: 10 }))).toBe("10 nuevos");
  });

  it("schedule labels follow the language", () => {
    const now = new Date(2026, 11, 7, 9, 0); // Monday
    const tomorrow = Math.floor(new Date(2026, 11, 8, 8, 0).getTime() / 1000);
    expect(scheduleLabel(tomorrow, now)).toMatch(/^tomorrow, /);
    expect(inSpanish(() => scheduleLabel(tomorrow, now))).toMatch(/^mañana, /);
  });

  it("snooze presets carry keys, translated at render time", () => {
    const presets = snoozePresets(new Date(2026, 11, 7, 9, 0));
    expect(presets.map((p) => t(p.labelKey))).toEqual(["Later today", "Tomorrow", "This weekend", "Next week"]);
    expect(inSpanish(() => presets.map((p) => t(p.labelKey)))).toEqual(["Más tarde hoy", "Mañana", "Este fin de semana", "La próxima semana"]);
  });
});
