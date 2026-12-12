// Tasks state for a view: lists and tasks, optimistic changes, completion animation,
// "Undo" and real-time reload (tasks_changed event).
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useRealtime } from "../lib/realtime";
import { useToast } from "../lib/toast";
import { t as tr } from "./i18n";
import { tasksApi, type MoveInput, type Task, type TaskInput, type TaskList, type TaskPatch } from "./tasksApi";

/** How long the completion animation lasts before the task moves to "Completed". */
export const COMPLETE_ANIM_MS = 650;
const UNDO_MS = 5000;

const byPosition = (a: Task, b: Task) => a.position - b.position || a.created_at - b.created_at;

export function childrenOf(tasks: Task[], id: string): Task[] {
  return tasks.filter((t) => t.parent_id === id).sort(byPosition);
}

export function topLevel(tasks: Task[], listId: string): Task[] {
  return tasks.filter((t) => t.list_id === listId && !t.parent_id).sort(byPosition);
}

export type TaskStore = ReturnType<typeof useTaskStore>;

/** The server names the default list "My tasks" (older versions: "Mis tareas"); shown in the user's language until renamed. */
const DEFAULT_LIST_NAMES = new Set(["My tasks", "Mis tareas"]);
function localizeDefault(l: TaskList): TaskList {
  return l.is_default && DEFAULT_LIST_NAMES.has(l.name) ? { ...l, name: tr("list.defaultName") } : l;
}

export function useTaskStore() {
  const toast = useToast();
  const [lists, setLists] = useState<TaskList[] | null>(null);
  const [raw, setRaw] = useState<Task[]>([]);
  const [error, setError] = useState<string | null>(null);
  /** Tasks mid-completion animation: still shown as pending. */
  const [completing, setCompleting] = useState<Set<string>>(new Set());
  /** Deleted with "Undo" pending: hidden until they're really deleted. */
  const [hidden, setHidden] = useState<Set<string>>(new Set());
  const reloadTimer = useRef<number | undefined>(undefined);

  const reload = useCallback(async () => {
    try {
      const [l, t] = await Promise.all([tasksApi.lists(), tasksApi.list()]);
      setLists(l.lists.map(localizeDefault));
      setRaw(t.tasks);
      setError(null);
    } catch (e) {
      setError(e instanceof Error ? e.message : tr("store.loadFailed"));
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);
  // Changes from another tab, the CLI, the assistant or the side panel.
  useRealtime("tasks_changed", () => {
    window.clearTimeout(reloadTimer.current);
    reloadTimer.current = window.setTimeout(() => void reload(), 250);
  });
  useEffect(() => () => window.clearTimeout(reloadTimer.current), []);

  const tasks = useMemo(() => {
    const visible = raw.filter((t) => !hidden.has(t.id) && !(t.parent_id && hidden.has(t.parent_id)));
    if (!completing.size) return visible;
    return visible.map((t) => (completing.has(t.id) ? { ...t, completed: false } : t));
  }, [raw, hidden, completing]);

  const fail = useCallback(
    (e: unknown) => {
      toast(e instanceof Error ? e.message : tr("store.saveFailed"));
      void reload();
    },
    [toast, reload],
  );

  const local = (id: string, p: Partial<Task>) => setRaw((all) => all.map((t) => (t.id === id ? { ...t, ...p } : t)));
  const upsert = (t: Task) => setRaw((all) => (all.some((x) => x.id === t.id) ? all.map((x) => (x.id === t.id ? t : x)) : [...all, t]));

  const create = useCallback(
    async (input: TaskInput) => {
      try {
        const { task } = await tasksApi.create(input);
        upsert(task);
        return task;
      } catch (e) {
        fail(e);
        return null;
      }
    },
    [fail],
  );

  const update = useCallback(
    async (id: string, p: TaskPatch) => {
      const rest: Partial<Task> = { ...(p as Partial<Task>) };
      delete rest.completed;
      delete rest.list_id;
      local(id, rest);
      try {
        const { task } = await tasksApi.update(id, p);
        upsert(task);
        return task;
      } catch (e) {
        fail(e);
        return null;
      }
    },
    [fail],
  );

  const setDone = useCallback(
    async (t: Task, done: boolean, opts: { animate?: boolean; undo?: boolean } = {}) => {
      if (!done) {
        local(t.id, { completed: false, completed_at: null });
        if (t.parent_id) local(t.parent_id, { completed: false, completed_at: null });
        try {
          upsert((await tasksApi.uncomplete(t.id)).task);
        } catch (e) {
          fail(e);
        }
        return;
      }
      const animate = opts.animate ?? true;
      if (animate) setCompleting((s) => new Set(s).add(t.id));
      const now = Math.floor(Date.now() / 1000);
      local(t.id, { completed: true, completed_at: now });
      setRaw((all) => all.map((x) => (x.parent_id === t.id && !x.completed ? { ...x, completed: true, completed_at: now } : x)));
      if (animate)
        window.setTimeout(
          () =>
            setCompleting((s) => {
              const n = new Set(s);
              n.delete(t.id);
              return n;
            }),
          COMPLETE_ANIM_MS,
        );
      try {
        const r = await tasksApi.complete(t.id);
        upsert(r.task);
        if (r.next) upsert(r.next);
        if (opts.undo !== false)
          toast(
            r.next ? tr("store.completedRepeats") : tr("store.completed"),
            {
              label: tr("store.undo"),
              run: () => {
                void tasksApi
                  .uncomplete(t.id)
                  .then(() => (r.next ? tasksApi.remove(r.next.id) : null))
                  .then(() => reload())
                  .catch(fail);
              },
            },
          );
      } catch (e) {
        fail(e);
      }
    },
    [fail, reload, toast],
  );

  const remove = useCallback(
    (t: Task) => {
      setHidden((h) => new Set(h).add(t.id));
      let undone = false;
      const timer = window.setTimeout(() => {
        if (undone) return;
        tasksApi
          .remove(t.id)
          .then(() => setRaw((all) => all.filter((x) => x.id !== t.id && x.parent_id !== t.id)))
          .catch(fail)
          .finally(() =>
            setHidden((h) => {
              const n = new Set(h);
              n.delete(t.id);
              return n;
            }),
          );
      }, UNDO_MS);
      toast(
        tr("store.deleted"),
        {
          label: tr("store.undo"),
          run: () => {
            undone = true;
            window.clearTimeout(timer);
            setHidden((h) => {
              const n = new Set(h);
              n.delete(t.id);
              return n;
            });
          },
        },
        { duration: UNDO_MS },
      );
    },
    [fail, toast],
  );

  /** Moves with an optimistic order change: `order` is the final order of the target siblings. */
  const move = useCallback(
    async (id: string, m: MoveInput, order?: string[]) => {
      setRaw((all) => {
        const cur = all.find((t) => t.id === id);
        if (!cur) return all;
        const list_id = m.list_id ?? cur.list_id;
        const parent_id = m.parent_id !== undefined ? m.parent_id : cur.parent_id;
        const pos = new Map((order ?? []).map((x, i) => [x, i]));
        return all.map((t) => {
          let n = t;
          if (t.id === id) n = { ...t, list_id, parent_id };
          else if (t.parent_id === id) n = { ...t, list_id };
          if (pos.has(n.id)) n = { ...n, position: pos.get(n.id)! };
          else if (!order && t.id === id) n = { ...n, position: -1e9 };
          return n;
        });
      });
      try {
        await tasksApi.move(id, m);
      } catch (e) {
        fail(e);
      }
    },
    [fail],
  );

  const createList = useCallback(
    async (name: string) => {
      try {
        const { list } = await tasksApi.createList(name);
        setLists((l) => [...(l ?? []), list]);
        return list;
      } catch (e) {
        fail(e);
        return null;
      }
    },
    [fail],
  );

  const renameList = useCallback(
    async (id: string, name: string) => {
      setLists((l) => l?.map((x) => (x.id === id ? { ...x, name } : x)) ?? l);
      try {
        await tasksApi.renameList(id, name);
      } catch (e) {
        fail(e);
      }
    },
    [fail],
  );

  const deleteList = useCallback(
    async (id: string) => {
      try {
        await tasksApi.deleteList(id);
        setLists((l) => l?.filter((x) => x.id !== id) ?? l);
        setRaw((all) => all.filter((t) => t.list_id !== id));
        return true;
      } catch (e) {
        fail(e);
        return false;
      }
    },
    [fail],
  );

  const clearCompleted = useCallback(
    async (listId: string) => {
      try {
        const r = await tasksApi.clearCompleted(listId);
        setRaw((all) => {
          const gone = new Set(all.filter((t) => t.list_id === listId && t.completed).map((t) => t.id));
          return all.filter((t) => !gone.has(t.id) && !(t.parent_id && gone.has(t.parent_id)));
        });
        toast(tr("store.clearedCompleted", { count: r.deleted }));
      } catch (e) {
        fail(e);
      }
    },
    [fail, toast],
  );

  const defaultList = lists?.find((l) => l.is_default) ?? lists?.[0] ?? null;

  return { lists, tasks, error, completing, reload, create, update, setDone, remove, move, createList, renameList, deleteList, clearCompleted, defaultList };
}
