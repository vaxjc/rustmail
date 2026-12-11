// Fechas de tareas: «AAAA-MM-DD» locales (sin zona horaria) y etiquetas en español.
import type { Repeat, Task } from "./tasksApi";

export function isoDate(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

export function todayIso(): string {
  return isoDate(new Date());
}

export function addDaysIso(iso: string, n: number): string {
  const [y, m, d] = iso.split("-").map(Number);
  return isoDate(new Date(y, m - 1, d + n));
}

export function parseIso(iso: string, time?: string | null): Date {
  const [y, m, d] = iso.split("-").map(Number);
  const [hh, mm] = (time ?? "00:00").split(":").map(Number);
  return new Date(y, m - 1, d, hh, mm);
}

/** Próximo lunes (para «La semana que viene»). */
export function nextMondayIso(): string {
  const d = new Date();
  const dow = (d.getDay() + 6) % 7;
  return isoDate(new Date(d.getFullYear(), d.getMonth(), d.getDate() + (7 - dow)));
}

export type DueTone = "overdue" | "today" | "soon" | "later";

export function dueTone(t: Pick<Task, "due_date" | "due_time" | "completed">): DueTone | null {
  if (!t.due_date) return null;
  const today = todayIso();
  if (!t.completed) {
    if (t.due_date < today) return "overdue";
    if (t.due_date === today && t.due_time && parseIso(t.due_date, t.due_time).getTime() < Date.now()) return "overdue";
  }
  if (t.due_date === today) return "today";
  if (t.due_date <= addDaysIso(today, 6)) return "soon";
  return "later";
}

/** «Hoy», «Mañana», «Ayer», «jue», «11 dic», «11 dic 2027» (+ hora). */
export function dueLabel(date: string, time?: string | null, long = false): string {
  const today = todayIso();
  let s: string;
  if (date === today) s = "Hoy";
  else if (date === addDaysIso(today, 1)) s = "Mañana";
  else if (date === addDaysIso(today, -1)) s = "Ayer";
  else {
    const d = parseIso(date);
    const sameYear = d.getFullYear() === new Date().getFullYear();
    const inWeek = date > today && date <= addDaysIso(today, 6);
    s = long
      ? d.toLocaleDateString("es", { weekday: "long", day: "numeric", month: "long", ...(sameYear ? {} : { year: "numeric" }) })
      : inWeek
        ? d.toLocaleDateString("es", { weekday: "long" })
        : d.toLocaleDateString("es", { day: "numeric", month: "short", ...(sameYear ? {} : { year: "numeric" }) }).replace(".", "");
    s = s.charAt(0).toUpperCase() + s.slice(1);
  }
  return time ? `${s}, ${time}` : s;
}

export function dayHeading(date: string): string {
  const today = todayIso();
  const d = parseIso(date);
  const full = d.toLocaleDateString("es", { weekday: "long", day: "numeric", month: "long" });
  if (date === today) return `Hoy · ${full}`;
  if (date === addDaysIso(today, 1)) return `Mañana · ${full}`;
  return full.charAt(0).toUpperCase() + full.slice(1);
}

const UNIT: Record<Repeat["freq"], [string, string]> = {
  daily: ["día", "días"],
  weekly: ["semana", "semanas"],
  monthly: ["mes", "meses"],
  yearly: ["año", "años"],
};

export function repeatLabel(r: Repeat): string {
  const [one, many] = UNIT[r.freq];
  return r.interval <= 1 ? `Cada ${one}` : `Cada ${r.interval} ${many}`;
}
