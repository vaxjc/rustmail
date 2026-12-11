// Estado de Tareas para una vista: listas y tareas, cambios optimistas, animación de completar,
// «Deshacer» y recarga en tiempo real (evento tasks_changed).
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useRealtime } from "../lib/realtime";
import { useToast } from "../lib/toast";
import { tasksApi, type MoveInput, type Task, type TaskInput, type TaskList, type TaskPatch } from "./tasksApi";

/** Lo que dura la animación de completar antes de que la tarea pase a «Completadas». */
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

export function useTaskStore() {
  const toast = useToast();
  const [lists, setLists] = useState<TaskList[] | null>(null);
  const [raw, setRaw] = useState<Task[]>([]);
  const [error, setError] = useState<string | null>(null);
  /** Tareas en plena animación de completar: se siguen mostrando como pendientes. */
  const [completing, setCompleting] = useState<Set<string>>(new Set());
  /** Borradas con «Deshacer» pendiente: ocultas hasta que se borran de verdad. */
  const [hidden, setHidden] = useState<Set<string>>(new Set());
  const reloadTimer = useRef<number>();

  const reload = useCallback(async () => {
    try {
      const [l, t] = await Promise.all([tasksApi.lists(), tasksApi.list()]);
      setLists(l.lists);
      setRaw(t.tasks);
      setError(null);
    } catch (e) {
      setError(e instanceof Error ? e.message : "No se pudieron cargar las tareas");
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);
  // Cambios desde otra pestaña, la CLI, el asistente o el panel lateral.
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
      toast(e instanceof Error ? e.message : "No se pudo guardar el cambio");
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
            r.next ? "Tarea completada; se repetirá" : "Tarea completada",
            {
              label: "Deshacer",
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
        "Tarea eliminada",
        {
          label: "Deshacer",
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

  /** Mueve con cambio optimista del orden: `order` es el orden final de las hermanas de destino. */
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
        toast(r.deleted === 1 ? "Se eliminó 1 tarea completada" : `Se eliminaron ${r.deleted} tareas completadas`);
      } catch (e) {
        fail(e);
      }
    },
    [fail, toast],
  );

  const defaultList = lists?.find((l) => l.is_default) ?? lists?.[0] ?? null;

  return { lists, tasks, error, completing, reload, create, update, setDone, remove, move, createList, renameList, deleteList, clearCompleted, defaultList };
}
