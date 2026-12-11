// Cliente de /api/tasks (ver src/tasks.rs). Fechas «flotantes»: due_date AAAA-MM-DD y due_time HH:MM locales.
import { req } from "../api";

export type RepeatFreq = "daily" | "weekly" | "monthly" | "yearly";
export type Repeat = { freq: RepeatFreq; interval: number };

export type TaskList = {
  id: string;
  name: string;
  position: number;
  is_default: boolean;
  count: number;
  completed_count: number;
  created_at: number;
  updated_at: number;
};

export type Task = {
  id: string;
  list_id: string;
  parent_id: string | null;
  title: string;
  notes: string;
  due_date: string | null;
  due_time: string | null;
  starred: boolean;
  completed: boolean;
  completed_at: number | null;
  position: number;
  repeat: Repeat | null;
  thread_id: string | null;
  thread_subject: string | null;
  event_id: string | null;
  event_title: string | null;
  event_start_at: number | null;
  created_at: number;
  updated_at: number;
};

export type TaskInput = {
  title: string;
  notes?: string;
  list_id?: string;
  parent_id?: string;
  due_date?: string | null;
  due_time?: string | null;
  starred?: boolean;
  repeat?: Repeat | null;
  thread_id?: string;
  event_id?: string;
  after_id?: string;
};

export type TaskPatch = Partial<{
  title: string;
  notes: string;
  due_date: string | null;
  due_time: string | null;
  starred: boolean;
  repeat: Repeat | null;
  thread_id: string | null;
  event_id: string | null;
  completed: boolean;
  list_id: string;
}>;

export type MoveInput = { list_id?: string; parent_id?: string | null; after_id?: string | null };

export type TaskQuery = Partial<{ list_id: string; starred: boolean; completed: boolean; due_from: string; due_to: string; thread_id: string; limit: number }>;

function qs(q: TaskQuery): string {
  const p = new URLSearchParams();
  for (const [k, v] of Object.entries(q)) if (v !== undefined && v !== null) p.set(k, String(v));
  const s = p.toString();
  return s ? `?${s}` : "";
}

export const tasksApi = {
  lists: () => req<{ lists: TaskList[] }>("GET", "/api/tasks/lists"),
  createList: (name: string) => req<{ list: TaskList }>("POST", "/api/tasks/lists", { name }),
  renameList: (id: string, name: string) => req<{ list: TaskList }>("PATCH", `/api/tasks/lists/${encodeURIComponent(id)}`, { name }),
  deleteList: (id: string) => req<{ ok: true }>("DELETE", `/api/tasks/lists/${encodeURIComponent(id)}`),
  clearCompleted: (id: string) => req<{ ok: true; deleted: number }>("POST", `/api/tasks/lists/${encodeURIComponent(id)}/clear-completed`),
  list: (q: TaskQuery = {}) => req<{ tasks: Task[] }>("GET", `/api/tasks${qs(q)}`),
  get: (id: string) => req<{ task: Task }>("GET", `/api/tasks/${encodeURIComponent(id)}`),
  create: (t: TaskInput) => req<{ task: Task }>("POST", "/api/tasks", t),
  update: (id: string, p: TaskPatch) => req<{ task: Task }>("PATCH", `/api/tasks/${encodeURIComponent(id)}`, p),
  remove: (id: string) => req<{ ok: true }>("DELETE", `/api/tasks/${encodeURIComponent(id)}`),
  move: (id: string, m: MoveInput) => req<{ task: Task }>("POST", `/api/tasks/${encodeURIComponent(id)}/move`, m),
  complete: (id: string) => req<{ task: Task; next: Task | null }>("POST", `/api/tasks/${encodeURIComponent(id)}/complete`),
  uncomplete: (id: string) => req<{ task: Task }>("POST", `/api/tasks/${encodeURIComponent(id)}/uncomplete`),
};
