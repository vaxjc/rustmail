// Tareas con fecha dentro del Calendario: se pintan como eventos «de mentira» (id `task:<id>`), todo el
// día si no tienen hora o como un bloque de 30 minutos a su hora.
import { useCallback, useEffect, useState } from "react";
import type { CalEvent } from "../api";
import { useRealtime } from "../lib/realtime";
import { isoDate, parseIso } from "./taskDates";
import { tasksApi, type Task } from "./tasksApi";

export const TASK_EVENT_PREFIX = "task:";
export const TASK_COLOR = "#2563eb";
const SHOW_KEY = "rustmail.calendar.showTasks";

export function isTaskEvent(e: CalEvent): boolean {
  return e.id.startsWith(TASK_EVENT_PREFIX);
}

export function taskIdOf(e: CalEvent): string {
  return e.id.slice(TASK_EVENT_PREFIX.length);
}

function toEvent(t: Task): CalEvent {
  const start = parseIso(t.due_date!, t.due_time);
  const startS = Math.floor(start.getTime() / 1000);
  const end = t.due_time ? startS + 30 * 60 : Math.floor(new Date(start.getFullYear(), start.getMonth(), start.getDate() + 1).getTime() / 1000);
  return {
    id: `${TASK_EVENT_PREFIX}${t.id}`,
    title: `${t.completed ? "✓ " : ""}${t.title}`,
    description: t.notes || null,
    location: null,
    start_at: startS,
    end_at: end,
    all_day: !t.due_time,
    color: t.completed ? "#94a3b8" : TASK_COLOR,
    meet_code: null,
    attendees: [],
    owner: { name: null, email: "" },
    is_owner: true,
  };
}

/** «Tareas» visible en el calendario (se recuerda en este navegador). */
export function useShowTasks(): [boolean, (v: boolean) => void] {
  const [show, setShow] = useState(() => localStorage.getItem(SHOW_KEY) !== "0");
  const set = useCallback((v: boolean) => {
    localStorage.setItem(SHOW_KEY, v ? "1" : "0");
    setShow(v);
  }, []);
  return [show, set];
}

/** Tareas con fecha en [from, to) (segundos Unix del calendario) convertidas en eventos. */
export function useCalendarTasks(from: number, to: number, enabled: boolean): CalEvent[] {
  const [events, setEvents] = useState<CalEvent[]>([]);
  const load = useCallback(() => {
    if (!enabled) return setEvents([]);
    const f = isoDate(new Date(from * 1000));
    const t = isoDate(new Date((to - 1) * 1000));
    tasksApi
      .list({ due_from: f, due_to: t, limit: 2000 })
      .then((r) => setEvents(r.tasks.filter((x) => x.due_date).map(toEvent)))
      .catch(() => setEvents([]));
  }, [from, to, enabled]);
  useEffect(load, [load]);
  useRealtime("tasks_changed", load);
  return events;
}
