// Tasks views: which tasks are shown, in which groups and in what order.
import { addDaysIso, dayHeading, todayIso } from "./taskDates";
import type { Task, TaskInput, TaskList } from "./tasksApi";
import { childrenOf, topLevel } from "./useTaskStore";
import { t as tr } from "./i18n";

export type Scope = { kind: "all" } | { kind: "starred" } | { kind: "today" } | { kind: "week" } | { kind: "list"; id: string };

export type Group = {
  key: string;
  title?: string;
  /** List the tasks come from (list views: manual order and dragging). */
  listId?: string;
  sortable: boolean;
  /** Standalone tasks (including subtasks) instead of top-level ones with their subtasks below. */
  flat: boolean;
  items: Task[];
  tone?: "overdue";
};

const SCOPE_NAME_KEYS = {
  all: "scope.all",
  starred: "scope.starred",
  today: "scope.today",
  week: "scope.week",
} as const satisfies Record<Exclude<Scope["kind"], "list">, string>;

/** A view's name in the active language (translated when rendering, not when the module loads). */
export function scopeName(kind: Exclude<Scope["kind"], "list">): string {
  return tr(SCOPE_NAME_KEYS[kind]);
}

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

/** Pending groups and completed list of a view. */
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
  // "Flat" views: include pending subtasks whose parent is still pending.
  const parentDone = (t: Task) => !!t.parent_id && !!tasks.find((p) => p.id === t.parent_id)?.completed;
  const matching = tasks.filter((t) => inScope(t, s, today) && !parentDone(t));
  const open = matching.filter(pending).sort(byDue);
  const completed = matching.filter((t) => t.completed).sort((a, b) => (b.completed_at ?? 0) - (a.completed_at ?? 0));
  if (s.kind === "starred") return { groups: [{ key: "starred", sortable: false, flat: true, items: open }], completed };
  const overdue = open.filter((t) => t.due_date! < today);
  const groups: Group[] = [];
  if (overdue.length) groups.push({ key: "overdue", title: tr("group.overdue"), sortable: false, flat: true, items: overdue, tone: "overdue" });
  if (s.kind === "today") {
    groups.push({ key: "today", title: overdue.length ? tr("group.today") : undefined, sortable: false, flat: true, items: open.filter((t) => t.due_date === today) });
  } else {
    for (let i = 0; i < 7; i++) {
      const d = addDaysIso(today, i);
      groups.push({ key: `day:${d}`, title: dayHeading(d), sortable: false, flat: true, items: open.filter((t) => t.due_date === d) });
    }
  }
  return { groups, completed };
}

/** Pending count per view for the sidebar (not counting subtasks in lists). */
export function scopeCount(tasks: Task[], s: Scope): number {
  const today = todayIso();
  if (s.kind === "list") return tasks.filter((t) => t.list_id === s.id && !t.parent_id && !t.completed).length;
  if (s.kind === "all") return tasks.filter((t) => !t.parent_id && !t.completed).length;
  return tasks.filter((t) => !t.completed && inScope(t, s, today)).length;
}

/** Visible order (for moving with j/k): top-level tasks and, below, their pending subtasks. */
export function visibleOrder(groups: Group[], tasks: Task[]): string[] {
  const out: string[] = [];
  for (const g of groups)
    for (const t of g.items) {
      out.push(t.id);
      if (!g.flat) for (const c of childrenOf(tasks, t.id)) out.push(c.id);
    }
  return out;
}

/** Defaults for a new task created from the view. */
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
