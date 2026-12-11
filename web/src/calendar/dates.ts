import { formatDate, formatTime, intlLocale } from "../lib/i18n";
export const DAY_MS = 86400000;

// Day and month names: always from Intl with the active language (never fixed lists, which would stay
// in the language at load time). Weeks start on Monday in every language.

/** Any Monday (January 5, 2026) to get the day names from Intl. */
const MONDAY = new Date(2026, 0, 5);

/** Weekdays starting on Monday: «lun»… / "Mon"… (`short`) or «L»… / "M"… (`narrow`). */
export function weekdayNames(width: "short" | "narrow" = "short"): string[] {
  return Array.from({ length: 7 }, (_, i) => formatDate(addDays(MONDAY, i), { weekday: width }));
}
/** Short weekday name of a date («mié» / "Wed"). */
export function weekdayShort(d: Date): string {
  return formatDate(d, { weekday: "short" });
}
/** «enero de 2026» / "January 2026". */
export function monthYearLabel(d: Date): string {
  return formatDate(d, { month: "long", year: "numeric" });
}

export function startOfDay(d: Date): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate());
}
export function addDays(d: Date, n: number): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() + n, d.getHours(), d.getMinutes());
}
/** Weeks start on Monday. */
export function startOfWeek(d: Date): Date {
  const s = startOfDay(d);
  const dow = (s.getDay() + 6) % 7;
  return addDays(s, -dow);
}
export function startOfMonth(d: Date): Date {
  return new Date(d.getFullYear(), d.getMonth(), 1);
}
export function addMonths(d: Date, n: number): Date {
  return new Date(d.getFullYear(), d.getMonth() + n, 1);
}
export function sameDay(a: Date, b: Date): boolean {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}
/** 6 weeks × 7 days covering the month. */
export function monthMatrix(d: Date): Date[] {
  const first = startOfWeek(startOfMonth(d));
  return Array.from({ length: 42 }, (_, i) => addDays(first, i));
}
export const toUnix = (d: Date) => Math.floor(d.getTime() / 1000);
export const fromUnix = (s: number) => new Date(s * 1000);

export function timeLabel(d: Date): string {
  // «09:00» with a 24-hour clock; "9:00 AM" (no leading zero) with a 12-hour clock.
  return formatTime(d, { hour: twelveHour() ? "numeric" : "2-digit", minute: "2-digit" });
}
function twelveHour(): boolean {
  const hc = new Intl.DateTimeFormat(intlLocale(), { hour: "numeric" }).resolvedOptions().hourCycle;
  return hc === "h11" || hc === "h12";
}
/** Label for the hour: «09:00» with a 24-hour clock, "9 AM" with a 12-hour clock (depending on the language). */
export function hourLabel(h: number): string {
  const d = new Date(2000, 0, 1, h);
  return twelveHour() ? formatTime(d, { hour: "numeric" }) : formatTime(d, { hour: "2-digit", minute: "2-digit" });
}
/** "yyyy-mm-dd" in local time for <input type="date">. */
export function dateInput(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}
export function timeInput(d: Date): string {
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}
export function parseLocal(date: string, time: string): Date {
  const [y, m, d] = date.split("-").map(Number);
  const [hh, mm] = (time || "00:00").split(":").map(Number);
  return new Date(y, m - 1, d, hh, mm);
}
export function rangeTitle(view: "day" | "week" | "month", anchor: Date): string {
  if (view === "month") return monthYearLabel(anchor);
  if (view === "day") return formatDate(anchor, { weekday: "long", day: "numeric", month: "long", year: "numeric" });
  const s = startOfWeek(anchor);
  const e = addDays(s, 6);
  if (s.getMonth() === e.getMonth()) return monthYearLabel(s);
  // «ene–feb 2026», «dic 2025 – ene 2026» / "Jan – Feb 2026", "Dec 2025 – Jan 2026".
  return new Intl.DateTimeFormat(intlLocale(), { month: "short", year: "numeric" }).formatRange(s, e);
}
export const EVENT_COLORS = ["#6d5dfc", "#0d9488", "#db2777", "#ea580c", "#2563eb", "#65a30d", "#9333ea", "#64748b"];
export const DEFAULT_EVENT_COLOR = EVENT_COLORS[0];
