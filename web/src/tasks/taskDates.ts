// Task dates: local "YYYY-MM-DD" (no time zone) and labels in the active language.
import type { Repeat, Task } from "./tasksApi";
import { formatDate } from "../lib/i18n";
import { t as tr } from "./i18n";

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

/** Next Monday (for "Next week"). */
export function nextMondayIso(): string {
  const d = new Date();
  const dow = (d.getDay() + 6) % 7;
  return isoDate(new Date(d.getFullYear(), d.getMonth(), d.getDate() + (7 - dow)));
}

export type DueTone = "overdue" | "today" | "soon" | "later";

export function dueTone(task: Pick<Task, "due_date" | "due_time" | "completed">): DueTone | null {
  if (!task.due_date) return null;
  const today = todayIso();
  if (!task.completed) {
    if (task.due_date < today) return "overdue";
    if (task.due_date === today && task.due_time && parseIso(task.due_date, task.due_time).getTime() < Date.now()) return "overdue";
  }
  if (task.due_date === today) return "today";
  if (task.due_date <= addDaysIso(today, 6)) return "soon";
  return "later";
}

/** "Today", "Tomorrow", "Yesterday", "Thu", "Dec 11", "Dec 11, 2027" (+ time). */
export function dueLabel(date: string, time?: string | null, long = false): string {
  const today = todayIso();
  let s: string;
  if (date === today) s = tr("due.today");
  else if (date === addDaysIso(today, 1)) s = tr("due.tomorrow");
  else if (date === addDaysIso(today, -1)) s = tr("due.yesterday");
  else {
    const d = parseIso(date);
    const sameYear = d.getFullYear() === new Date().getFullYear();
    const inWeek = date > today && date <= addDaysIso(today, 6);
    s = long
      ? formatDate(d, { weekday: "long", day: "numeric", month: "long", ...(sameYear ? {} : { year: "numeric" }) })
      : inWeek
        ? formatDate(d, { weekday: "long" })
        : formatDate(d, { day: "numeric", month: "short", ...(sameYear ? {} : { year: "numeric" }) }).replace(".", "");
    s = s.charAt(0).toUpperCase() + s.slice(1);
  }
  return time ? tr("due.withTime", { date: s, time }) : s;
}

export function dayHeading(date: string): string {
  const today = todayIso();
  const d = parseIso(date);
  const full = formatDate(d, { weekday: "long", day: "numeric", month: "long" });
  if (date === today) return tr("day.today", { date: full });
  if (date === addDaysIso(today, 1)) return tr("day.tomorrow", { date: full });
  return full.charAt(0).toUpperCase() + full.slice(1);
}

const REPEAT_KEY = {
  daily: "repeat.daily",
  weekly: "repeat.weekly",
  monthly: "repeat.monthly",
  yearly: "repeat.yearly",
} as const satisfies Record<Repeat["freq"], string>;

export function repeatLabel(r: Repeat): string {
  return tr(REPEAT_KEY[r.freq], { count: Math.max(1, r.interval) });
}
