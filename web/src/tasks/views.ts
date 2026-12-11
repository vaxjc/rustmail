// Vistas de Tareas: qué tareas se ven, en qué grupos y en qué orden.
import { addDaysIso, dayHeading, todayIso } from "./taskDates";
import type { Task, TaskInput, TaskList } from "./tasksApi";
import { childrenOf, topLevel } from "./useTaskStore";

export type Scope = { kind: "all" } | { kind: "starred" } | { kind: "today" } | { kind: "week" } | { kind: "list"; id: string };

export type Group = {
  key: string;
  title?: string;
  /** Lista de la que salen las tareas (vistas por lista: orden manual y arrastrar). */
  listId?: string;
  sortable: boolean;
  /** Tareas sueltas (incluidas subtareas) en vez de principales con sus subtareas debajo. */
  flat: boolean;
  items: Task[];
  tone?: "overdue";
};

export const SCOPE_NAMES: Record<Exclude<Scope["kind"], "list">, string> = {
  all: "Todas las tareas",
  starred: "Destacadas",
  today: "Hoy",
  week: "Próximos 7 días",
};

export function scopeKey(s: Scope): string {
  return s.kind === "list" ? `list:${s.id}` : s.kind;
}

export function parseScope(v: string | null, lists: TaskList[] | null): Scope {
  if (v === "all" || v === "starred" || v === "today" || v === "week") return { kind: v };
  if (v?.startsWith("list:")) return { kind: "list", id: v.slice(5) };
  const def = lists?.find((l) => l.is_default) ?? lists?.[0];
  return def ? { kind: "list", id: def.id } : { kind: "all" };
}

const byDue = (a: Task, b: Task) =>
  (a.due_date ?? "9999").localeCompare(b.due_date ?? "9999") || (a.due_time ?? "99").localeCompare(b.due_time ?? "99") || a.position - b.position;

function inScope(t: Task, s: Scope, today: string): boolean {
  switch (s.kind) {
    case "all":
      return true;
    case "list":
      return t.list_id === s.id;
    case "starred":
      return t.starred;
    case "today":
      return !!t.due_date && t.due_date <= today;
    case "week":
      return !!t.due_date && t.due_date <= addDaysIso(today, 6);
  }
}

/** Grupos de pendientes y lista de completadas de una vista. */
export function buildView(tasks: Task[], lists: TaskList[], s: Scope): { groups: Group[]; completed: Task[] } {
  const today = todayIso();
  const pending = (t: Task) => !t.completed;
  if (s.kind === "list") {
    const items = topLevel(tasks, s.id).filter(pending);
    const completed = topLevel(tasks, s.id)
      .filter((t) => t.completed)
      .sort((a, b) => (b.completed_at ?? 0) - (a.completed_at ?? 0));
    return { groups: [{ key: `list:${s.id}`, listId: s.id, sortable: true, flat: false, items }], completed };
  }
  if (s.kind === "all") {
    const groups = lists.map((l) => ({ key: `list:${l.id}`, title: l.name, listId: l.id, sortable: true, flat: false, items: topLevel(tasks, l.id).filter(pending) }));
    const completed = tasks.filter((t) => t.completed && !t.parent_id).sort((a, b) => (b.completed_at ?? 0) - (a.completed_at ?? 0));
    return { groups, completed };
  }
  // Vistas «sueltas»: incluyen subtareas pendientes cuya madre sigue pendiente.
  const parentDone = (t: Task) => !!t.parent_id && !!tasks.find((p) => p.id === t.parent_id)?.completed;
  const matching = tasks.filter((t) => inScope(t, s, today) && !parentDone(t));
  const open = matching.filter(pending).sort(byDue);
  const completed = matching.filter((t) => t.completed).sort((a, b) => (b.completed_at ?? 0) - (a.completed_at ?? 0));
  if (s.kind === "starred") return { groups: [{ key: "starred", sortable: false, flat: true, items: open }], completed };
  const overdue = open.filter((t) => t.due_date! < today);
  const groups: Group[] = [];
  if (overdue.length) groups.push({ key: "overdue", title: "Vencidas", sortable: false, flat: true, items: overdue, tone: "overdue" });
  if (s.kind === "today") {
    groups.push({ key: "today", title: overdue.length ? "Hoy" : undefined, sortable: false, flat: true, items: open.filter((t) => t.due_date === today) });
  } else {
    for (let i = 0; i < 7; i++) {
      const d = addDaysIso(today, i);
      groups.push({ key: `day:${d}`, title: dayHeading(d), sortable: false, flat: true, items: open.filter((t) => t.due_date === d) });
    }
  }
  return { groups, completed };
}

/** Pendientes de cada vista para la barra lateral (sin contar subtareas en las listas). */
export function scopeCount(tasks: Task[], s: Scope): number {
  const today = todayIso();
  if (s.kind === "list") return tasks.filter((t) => t.list_id === s.id && !t.parent_id && !t.completed).length;
  if (s.kind === "all") return tasks.filter((t) => !t.parent_id && !t.completed).length;
  return tasks.filter((t) => !t.completed && inScope(t, s, today)).length;
}

/** Orden visible (para moverse con j/k): principales y, debajo, sus subtareas pendientes. */
export function visibleOrder(groups: Group[], tasks: Task[]): string[] {
  const out: string[] = [];
  for (const g of groups)
    for (const t of g.items) {
      out.push(t.id);
      if (!g.flat) for (const c of childrenOf(tasks, t.id)) out.push(c.id);
    }
  return out;
}

/** Valores por defecto de una tarea nueva creada desde la vista. */
export function addDefaults(s: Scope, defaultListId: string | undefined): Partial<TaskInput> {
  switch (s.kind) {
    case "list":
      return { list_id: s.id };
    case "starred":
      return { list_id: defaultListId, starred: true };
    case "today":
    case "week":
      return { list_id: defaultListId, due_date: todayIso() };
    default:
      return { list_id: defaultListId };
  }
}
