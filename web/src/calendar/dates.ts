export const DAY_MS = 86400000;
export const WEEKDAYS_SHORT = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"];
export const WEEKDAYS_LETTER = ["L", "M", "X", "J", "V", "S", "D"];
export const MONTHS = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];

export function startOfDay(d: Date): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate());
}
export function addDays(d: Date, n: number): Date {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() + n, d.getHours(), d.getMinutes());
}
/** Las semanas empiezan en lunes. */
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
/** 6 semanas × 7 días que cubren el mes. */
export function monthMatrix(d: Date): Date[] {
  const first = startOfWeek(startOfMonth(d));
  return Array.from({ length: 42 }, (_, i) => addDays(first, i));
}
export const toUnix = (d: Date) => Math.floor(d.getTime() / 1000);
export const fromUnix = (s: number) => new Date(s * 1000);

export function timeLabel(d: Date): string {
  return d.toLocaleTimeString("es", { hour: "2-digit", minute: "2-digit" });
}
export function hourLabel(h: number): string {
  return `${String(h).padStart(2, "0")}:00`;
}
/** "yyyy-mm-dd" en hora local para <input type="date">. */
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
  if (view === "month") return `${MONTHS[anchor.getMonth()]} de ${anchor.getFullYear()}`;
  if (view === "day") return anchor.toLocaleDateString("es", { weekday: "long", day: "numeric", month: "long", year: "numeric" });
  const s = startOfWeek(anchor);
  const e = addDays(s, 6);
  if (s.getMonth() === e.getMonth()) return `${MONTHS[s.getMonth()]} de ${s.getFullYear()}`;
  if (s.getFullYear() === e.getFullYear()) return `${MONTHS[s.getMonth()].slice(0, 3)} – ${MONTHS[e.getMonth()].slice(0, 3)} de ${e.getFullYear()}`;
  return `${MONTHS[s.getMonth()].slice(0, 3)} ${s.getFullYear()} – ${MONTHS[e.getMonth()].slice(0, 3)} ${e.getFullYear()}`;
}
export const EVENT_COLORS = ["#6d5dfc", "#0d9488", "#db2777", "#ea580c", "#2563eb", "#65a30d", "#9333ea", "#64748b"];
export const DEFAULT_EVENT_COLOR = EVENT_COLORS[0];
