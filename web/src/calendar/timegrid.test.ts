import { describe, expect, it } from "vitest";
import type { CalEvent } from "../api";
import { layoutDay } from "./TimeGrid";

const at = (d: number, h: number, m = 0) => new Date(2026, 11, d, h, m).getTime() / 1000;
const ev = (id: string, start: number, end: number) => ({ id, title: id, start_at: start, end_at: end, all_day: false }) as unknown as CalEvent;

describe("layoutDay", () => {
  // Saturday 12 and Sunday 13 December 2026.
  const sat = new Date(2026, 11, 12);
  const sun = new Date(2026, 11, 13);

  it("doesn't repeat an earlier day's event at midnight", () => {
    const standup = ev("standup", at(12, 1), at(12, 2));
    expect(layoutDay(sat, [standup]).map((p) => p.ev.id)).toEqual(["standup"]);
    expect(layoutDay(sun, [standup])).toEqual([]);
  });

  it("shows an overnight event on both days", () => {
    const late = ev("late", at(12, 23), at(13, 1));
    expect(layoutDay(sat, [late])).toHaveLength(1);
    expect(layoutDay(sun, [late])).toHaveLength(1);
  });

  it("keeps a zero-length event on its own day", () => {
    const point = ev("point", at(13, 9), at(13, 9));
    expect(layoutDay(sat, [point])).toEqual([]);
    expect(layoutDay(sun, [point])).toHaveLength(1);
  });
});
