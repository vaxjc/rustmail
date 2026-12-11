// Tasks outside /tasks: side panel (Mail and Calendar) with its top bar button,
// "Add to Tasks" from a conversation, task dialog (Calendar) and due-time reminders.
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { Link, useNavigate } from "react-router-dom";
import { ArrowUpRight, ListChecks, ListPlus, ListTodo, X } from "lucide-react";
import { useAuth } from "../lib/auth";
import { useRealtime } from "../lib/realtime";
import { chime, useToast } from "../lib/toast";
import { IconButton, Spinner } from "../lib/ui";
import { MOBILE, useMedia } from "../lib/useMedia";
import { TaskBoard } from "./TaskBoard";
import { TaskDetail } from "./TaskDetail";
import { addDaysIso, parseIso, todayIso } from "./taskDates";
import { tasksApi, type Task } from "./tasksApi";
import { useTaskStore } from "./useTaskStore";
import { parseScope, scopeKey, scopeName } from "./views";
import { t as translate, useT } from "./i18n";
import "./tasks.css";

// ---------- Panel state (shared by the button and the panel) ----------

type PanelState = { open: boolean; taskId: string | null };
const PANEL_KEY = "rustmail.tasksPanel";
let panel: PanelState = { open: typeof localStorage !== "undefined" && localStorage.getItem(PANEL_KEY) === "open", taskId: null };
const listeners = new Set<() => void>();

function setPanel(p: Partial<PanelState>) {
  panel = { ...panel, ...p };
  localStorage.setItem(PANEL_KEY, panel.open ? "open" : "closed");
  listeners.forEach((l) => l());
}

export const tasksPanel = {
  open: (taskId: string | null = null) => setPanel({ open: true, taskId }),
  close: () => setPanel({ open: false, taskId: null }),
  toggle: () => setPanel({ open: !panel.open, taskId: null }),
};

function useTasksPanel(): PanelState {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => panel,
  );
}

/** "Tasks" button in the top bar (Mail and Calendar). */
export function TasksPanelButton() {
  const { open } = useTasksPanel();
  const tr = useT();
  return (
    <IconButton label={open ? tr("panel.hide") : tr("panel.show")} active={open} onClick={tasksPanel.toggle} className="tsk-topbtn">
      <ListTodo size={20} />
    </IconButton>
  );
}

/** Tasks side panel (collapsible). On mobile it takes the whole screen. */
export function TasksSidePanel() {
  const { open, taskId } = useTasksPanel();
  const { user } = useAuth();
  if (!open || !user) return null;
  return <PanelInner taskId={taskId} />;
}

const SCOPE_KEY = "rustmail.tasksPanel.scope";

function PanelInner({ taskId }: { taskId: string | null }) {
  const store = useTaskStore();
  const tr = useT();
  const mobile = useMedia(MOBILE);
  const [scopeV, setScopeV] = useState(() => localStorage.getItem(SCOPE_KEY));
  const scope = useMemo(() => parseScope(scopeV, store.lists), [scopeV, store.lists]);
  useEffect(() => {
    if (scopeV) localStorage.setItem(SCOPE_KEY, scopeV);
  }, [scopeV]);
  const task = taskId ? store.tasks.find((t) => t.id === taskId) ?? null : null;
  const ref = useRef<HTMLElement>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || document.querySelector(".dialog-backdrop")) return;
      const inPanel = ref.current?.contains(document.activeElement);
      if (!inPanel && !mobile) return;
      if (taskId) tasksPanel.open();
      else tasksPanel.close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [taskId, mobile]);

  return (
    <>
      {mobile && <div className="tsk-side-backdrop" onClick={tasksPanel.close} aria-hidden="true" />}
      <aside className={`tsk-side${mobile ? " mobile" : ""}`} aria-label={tr("app.tasks")} ref={ref}>
        <div className="tsk-side-head">
          <ListTodo size={18} className="tsk-side-icon" aria-hidden="true" />
          <select className="tsk-side-select" aria-label={tr("panel.viewSelect")} value={scopeKey(scope)} onChange={(e) => setScopeV(e.target.value)}>
            <optgroup label={tr("panel.lists")}>
              {(store.lists ?? []).map((l) => (
                <option key={l.id} value={`list:${l.id}`}>
                  {l.name}
                </option>
              ))}
            </optgroup>
            <optgroup label={tr("panel.views")}>
              {(["all", "starred", "today", "week"] as const).map((k) => (
                <option key={k} value={k}>
                  {scopeName(k)}
                </option>
              ))}
            </optgroup>
          </select>
          <Link to={`/tasks?v=${encodeURIComponent(scopeKey(scope))}${taskId ? `&t=${encodeURIComponent(taskId)}` : ""}`} className="icon-btn" aria-label={tr("panel.openInTasks")} title={tr("panel.openInTasks")}>
            <ArrowUpRight size={18} />
          </Link>
          <IconButton label={tr("panel.close")} onClick={tasksPanel.close}>
            <X size={18} />
          </IconButton>
        </div>
        {!store.lists && !store.error ? (
          <div className="empty">
            <Spinner />
          </div>
        ) : task ? (
          <TaskDetail task={task} store={store} back onClose={() => tasksPanel.open()} onOpenTask={(id) => tasksPanel.open(id)} />
        ) : (
          <TaskBoard store={store} scope={scope} selectedId={null} onSelect={(id) => tasksPanel.open(id)} compact />
        )}
      </aside>
    </>
  );
}

// ---------- "Add to Tasks" from a conversation ----------

export function AddToTasksButton({ threadId, subject }: { threadId: string; subject: string | null }) {
  const toast = useToast();
  const tr = useT();
  const [existing, setExisting] = useState<Task | null | undefined>(undefined);
  const [busy, setBusy] = useState(false);
  const check = useCallback(() => {
    tasksApi
      .list({ thread_id: threadId, completed: false, limit: 1 })
      .then((r) => setExisting(r.tasks[0] ?? null))
      .catch(() => setExisting(null));
  }, [threadId]);
  useEffect(check, [check]);
  useRealtime("tasks_changed", check);

  const run = async () => {
    if (existing) return tasksPanel.open(existing.id);
    if (busy) return;
    setBusy(true);
    try {
      const { task } = await tasksApi.create({ title: (subject ?? "").trim() || translate("mail.noSubject"), thread_id: threadId });
      setExisting(task);
      toast(translate("mail.added"), { label: translate("mail.view"), run: () => tasksPanel.open(task.id) });
    } catch (e) {
      toast(e instanceof Error ? e.message : translate("mail.createFailed"));
    } finally {
      setBusy(false);
    }
  };
  return (
    <IconButton label={existing ? tr("mail.viewInTasks") : tr("mail.addToTasks")} active={!!existing} onClick={() => void run()} disabled={busy}>
      {existing ? <ListChecks size={18} /> : <ListPlus size={18} />}
    </IconButton>
  );
}

// ---------- Task dialog (from Calendar) ----------

export function TaskDialog({ id, onClose }: { id: string; onClose: () => void }) {
  const store = useTaskStore();
  const tr = useT();
  const mobile = useMedia(MOBILE);
  const task = store.tasks.find((t) => t.id === id) ?? null;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);
  const gone = !!store.lists && !task;
  useEffect(() => {
    if (gone) onClose();
  }, [gone, onClose]);
  return (
    <div className="dialog-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className={`dialog tsk-dialog${mobile ? " sheet" : ""}`} role="dialog" aria-modal="true" aria-label={task?.title ?? tr("dialog.task")}>
        {task ? (
          <TaskDetail task={task} store={store} onClose={onClose} />
        ) : (
          <div className="empty">
            <Spinner />
          </div>
        )}
      </div>
    </div>
  );
}

// ---------- Due-time reminders ----------

const NOTIFIED_KEY = "rustmail.tasks.notified";

function wasNotified(key: string): boolean {
  try {
    return (JSON.parse(localStorage.getItem(NOTIFIED_KEY) ?? "[]") as string[]).includes(key);
  } catch {
    return false;
  }
}

function markNotified(key: string) {
  try {
    const list = (JSON.parse(localStorage.getItem(NOTIFIED_KEY) ?? "[]") as string[]).filter((k) => k !== key);
    list.push(key);
    localStorage.setItem(NOTIFIED_KEY, JSON.stringify(list.slice(-200)));
  } catch {
    /* no storage */
  }
}

/** Notifies when a task with a time is due: desktop notification if allowed and the tab isn't visible;
 *  otherwise, in-app notice with sound. One notice per task and time (even with several tabs). */
export function TaskReminders() {
  const { user } = useAuth();
  const toast = useToast();
  const navigate = useNavigate();
  const timers = useRef<number[]>([]);
  const [tick, setTick] = useState(0);
  useRealtime("tasks_changed", () => setTick((n) => n + 1));

  useEffect(() => {
    if (!user) return;
    const id = window.setInterval(() => setTick((n) => n + 1), 10 * 60_000);
    return () => window.clearInterval(id);
  }, [user]);

  useEffect(() => {
    if (!user) return;
    let alive = true;
    const today = todayIso();
    tasksApi
      .list({ completed: false, due_from: addDaysIso(today, -1), due_to: addDaysIso(today, 1), limit: 500 })
      .then(({ tasks }) => {
        if (!alive) return;
        timers.current.forEach((t) => window.clearTimeout(t));
        timers.current = [];
        for (const t of tasks) {
          if (!t.due_date || !t.due_time) continue;
          const key = `${t.id}@${t.due_date}T${t.due_time}`;
          if (wasNotified(key)) continue;
          const delay = parseIso(t.due_date, t.due_time).getTime() - Date.now();
          // Due more than 10 minutes ago (e.g. with the computer off): no late reminder.
          if (delay < -10 * 60_000 || delay > 26 * 3600_000) continue;
          timers.current.push(
            window.setTimeout(() => {
              if (wasNotified(key)) return;
              markNotified(key);
              const open = () => navigate(`/tasks?t=${encodeURIComponent(t.id)}`);
              if (document.hidden && typeof Notification !== "undefined" && Notification.permission === "granted") {
                try {
                  const n = new Notification(translate("reminder.title", { title: t.title }), { body: translate("reminder.body", { time: t.due_time }), icon: "/icon-192.png", tag: key });
                  n.onclick = () => {
                    window.focus();
                    open();
                    n.close();
                  };
                  return;
                } catch {
                  /* some mobile browsers don't allow notifications outside a service worker */
                }
              }
              chime();
              toast(translate("reminder.toast", { title: t.title }), { label: translate("mail.view"), run: open }, { duration: 12_000 });
            }, Math.max(0, delay)),
          );
        }
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [user, tick, navigate, toast]);

  useEffect(() => () => timers.current.forEach((t) => window.clearTimeout(t)), []);
  return null;
}
