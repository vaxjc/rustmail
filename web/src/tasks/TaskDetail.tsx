// Task detail: title, notes, date and time, repeat, list, subtasks and links.
import { useEffect, useRef, useState, type RefObject } from "react";
import { Link } from "react-router-dom";
import { AlignLeft, ArrowLeft, CalendarDays, Clock, List, Mail, Repeat, Star, Trash2, X } from "lucide-react";
import { IconButton } from "../lib/ui";
import { TaskCheck } from "./TaskItem";
import { addDaysIso, dueLabel, isoDate, nextMondayIso, parseIso, repeatLabel, todayIso } from "./taskDates";
import type { RepeatFreq, Task } from "./tasksApi";
import { childrenOf, type TaskStore } from "./useTaskStore";
import { formatDate } from "../lib/i18n";
import { useT } from "./i18n";

const FREQS = [
  ["daily", "freq.daily"],
  ["weekly", "freq.weekly"],
  ["monthly", "freq.monthly"],
  ["yearly", "freq.yearly"],
] as const satisfies readonly (readonly [RepeatFreq, string])[];

/** Textarea that grows with the content. */
function useAutosize(ref: RefObject<HTMLTextAreaElement | null>, value: string) {
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 360)}px`;
  }, [ref, value]);
}

export function TaskDetail({
  task,
  store,
  onClose,
  onOpenTask,
  back,
}: {
  task: Task;
  store: TaskStore;
  onClose: () => void;
  /** Open another task (e.g. a subtask's parent). */
  onOpenTask?: (id: string) => void;
  /** Show "back" instead of "close" (side panel). */
  back?: boolean;
}) {
  const tr = useT();
  const [title, setTitle] = useState(task.title);
  const [notes, setNotes] = useState(task.notes);
  const [newSub, setNewSub] = useState("");
  const notesRef = useRef<HTMLTextAreaElement>(null);
  const titleRef = useRef<HTMLTextAreaElement>(null);
  useAutosize(notesRef, notes);
  useAutosize(titleRef, title);

  // Another task or external changes: synced unless that field is being edited.
  useEffect(() => {
    if (document.activeElement !== titleRef.current) setTitle(task.title);
    if (document.activeElement !== notesRef.current) setNotes(task.notes);
  }, [task.id, task.title, task.notes]);

  const lists = store.lists ?? [];
  const subs = childrenOf(store.tasks, task.id);
  const parent = task.parent_id ? store.tasks.find((t) => t.id === task.parent_id) : null;

  const saveTitle = () => {
    const t = title.trim();
    if (!t) return setTitle(task.title);
    if (t !== task.title) void store.update(task.id, { title: t });
  };
  const saveNotes = () => {
    if (notes !== task.notes) void store.update(task.id, { notes });
  };
  const setDue = (date: string | null, time: string | null = date ? task.due_time : null) =>
    void store.update(task.id, { due_date: date, due_time: date ? time : null });

  const addSub = async () => {
    const t = newSub.trim();
    if (!t) return;
    setNewSub("");
    await store.create({ title: t, parent_id: task.id });
  };

  const today = todayIso();
  const quick: [string, string][] = [
    [tr("detail.quickToday"), today],
    [tr("detail.quickTomorrow"), addDaysIso(today, 1)],
    [tr("detail.quickNextWeek"), nextMondayIso()],
  ];

  return (
    <div className="tsk-detail" role="region" aria-label={tr("detail.region")}>
      <div className="tsk-detail-head">
        {back ? (
          <IconButton label={tr("detail.backToList")} onClick={onClose}>
            <ArrowLeft size={18} />
          </IconButton>
        ) : (
          <span className="tsk-detail-kicker">{parent ? tr("detail.subtask") : tr("detail.task")}</span>
        )}
        <div className="tsk-detail-head-actions">
          <IconButton label={task.starred ? tr("row.unstar") : tr("row.star")} active={task.starred} onClick={() => void store.update(task.id, { starred: !task.starred })}>
            <Star size={18} fill={task.starred ? "currentColor" : "none"} />
          </IconButton>
          <IconButton
            label={tr("detail.delete")}
            onClick={() => {
              store.remove(task);
              onClose();
            }}
          >
            <Trash2 size={18} />
          </IconButton>
          {!back && (
            <IconButton label={tr("detail.closeEsc")} onClick={onClose}>
              <X size={18} />
            </IconButton>
          )}
        </div>
      </div>

      <div className="tsk-detail-body">
        {parent && (
          <button type="button" className="tsk-parent-link" onClick={() => onOpenTask?.(parent.id)}>
            ↰ {parent.title}
          </button>
        )}
        <div className="tsk-detail-title-row">
          <TaskCheck done={task.completed} label={task.title} onToggle={() => void store.setDone(task, !task.completed)} />
          <textarea
            ref={titleRef}
            className={`tsk-detail-title${task.completed ? " is-done" : ""}`}
            value={title}
            rows={1}
            aria-label={tr("detail.title")}
            placeholder={tr("detail.title")}
            onChange={(e) => setTitle(e.target.value.replace(/\n/g, " "))}
            onBlur={saveTitle}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                (e.target as HTMLTextAreaElement).blur();
              }
              if (e.key === "Escape") {
                e.stopPropagation();
                setTitle(task.title);
                (e.target as HTMLTextAreaElement).blur();
              }
            }}
          />
        </div>

        <label className="tsk-field">
          <AlignLeft size={18} className="tsk-field-icon" aria-hidden="true" />
          <textarea
            ref={notesRef}
            className="tsk-notes"
            value={notes}
            rows={2}
            placeholder={tr("detail.notesPlaceholder")}
            aria-label={tr("detail.notes")}
            onChange={(e) => setNotes(e.target.value)}
            onBlur={saveNotes}
          />
        </label>

        <div className="tsk-field">
          <CalendarDays size={18} className="tsk-field-icon" aria-hidden="true" />
          <div className="tsk-field-body">
            <div className="tsk-due-row">
              <input
                type="date"
                className="tsk-input"
                aria-label={tr("detail.date")}
                value={task.due_date ?? ""}
                onChange={(e) => setDue(e.target.value || null)}
              />
              {task.due_date && (
                <span className="tsk-time-wrap">
                  <Clock size={15} aria-hidden="true" />
                  <input
                    type="time"
                    className="tsk-input"
                    aria-label={tr("detail.time")}
                    value={task.due_time ?? ""}
                    onChange={(e) => setDue(task.due_date, e.target.value || null)}
                  />
                </span>
              )}
              {task.due_date && (
                <IconButton label={tr("detail.removeDate")} className="small" onClick={() => setDue(null)}>
                  <X size={14} />
                </IconButton>
              )}
            </div>
            <div className="tsk-quick">
              {quick.map(([label, d]) => (
                <button key={label} type="button" className={`tsk-pill${task.due_date === d ? " on" : ""}`} onClick={() => setDue(d)}>
                  {label}
                </button>
              ))}
            </div>
            {task.due_date && (
              <div className="tsk-hint">
                {dueLabel(task.due_date, task.due_time, true)}
                {task.due_time && parseIso(task.due_date, task.due_time).getTime() > Date.now() && ` · ${tr("detail.remindAt")}`}
              </div>
            )}
          </div>
        </div>

        <div className="tsk-field">
          <Repeat size={18} className="tsk-field-icon" aria-hidden="true" />
          <div className="tsk-field-body tsk-repeat">
            <select
              className="tsk-input"
              aria-label={tr("detail.repeat")}
              value={task.repeat ? "custom" : "none"}
              onChange={(e) =>
                void store.update(task.id, {
                  repeat: e.target.value === "none" ? null : { freq: "weekly", interval: 1 },
                  ...(e.target.value !== "none" && !task.due_date ? { due_date: today } : {}),
                })
              }
            >
              <option value="none">{tr("detail.noRepeat")}</option>
              <option value="custom">{task.repeat ? repeatLabel(task.repeat) : tr("detail.repeats")}</option>
            </select>
            {task.repeat && (
              <span className="tsk-repeat-every">
                {tr("detail.every")}
                <input
                  type="number"
                  min={1}
                  max={999}
                  className="tsk-input tsk-num"
                  aria-label={tr("detail.interval")}
                  value={task.repeat.interval}
                  onChange={(e) => {
                    const n = Math.max(1, Math.min(999, Number(e.target.value) || 1));
                    void store.update(task.id, { repeat: { freq: task.repeat!.freq, interval: n } });
                  }}
                />
                <select
                  className="tsk-input"
                  aria-label={tr("detail.unit")}
                  value={task.repeat.freq}
                  onChange={(e) => void store.update(task.id, { repeat: { freq: e.target.value as RepeatFreq, interval: task.repeat!.interval } })}
                >
                  {FREQS.map(([f, k]) => (
                    <option key={f} value={f}>
                      {tr(k, { count: task.repeat!.interval })}
                    </option>
                  ))}
                </select>
              </span>
            )}
          </div>
        </div>

        {!task.parent_id && (
          <label className="tsk-field">
            <List size={18} className="tsk-field-icon" aria-hidden="true" />
            <select
              className="tsk-input"
              aria-label={tr("detail.list")}
              value={task.list_id}
              onChange={(e) => void store.move(task.id, { list_id: e.target.value, parent_id: null, after_id: null })}
            >
              {lists.map((l) => (
                <option key={l.id} value={l.id}>
                  {l.name}
                </option>
              ))}
            </select>
          </label>
        )}

        {(task.thread_id || task.event_id) && (
          <div className="tsk-links">
            {task.thread_id && (
              <Link className="tsk-link-card" to={`/mail/all/${encodeURIComponent(task.thread_id)}`}>
                <Mail size={18} aria-hidden="true" />
                <span>
                  <span className="tsk-link-kicker">{tr("detail.mail")}</span>
                  <span className="tsk-link-title">{task.thread_subject || tr("detail.conversationUnavailable")}</span>
                </span>
              </Link>
            )}
            {task.event_id && task.event_start_at && (
              <Link className="tsk-link-card" to={`/calendar?view=day&date=${isoDate(new Date(task.event_start_at * 1000))}`}>
                <CalendarDays size={18} aria-hidden="true" />
                <span>
                  <span className="tsk-link-kicker">{tr("detail.event")}</span>
                  <span className="tsk-link-title">{task.event_title}</span>
                </span>
              </Link>
            )}
          </div>
        )}

        {!task.parent_id && (
          <div className="tsk-subs">
            <div className="tsk-subs-title">{tr("detail.subtasks")}</div>
            {subs.map((s) => (
              <div key={s.id} className={`tsk-sub-row${s.completed ? " is-done" : ""}`}>
                <TaskCheck small done={s.completed} label={s.title} onToggle={() => void store.setDone(s, !s.completed, { animate: false, undo: false })} />
                <SubTitle task={s} store={store} />
                <IconButton label={tr("detail.deleteItem", { title: s.title })} className="small" onClick={() => store.remove(s)}>
                  <X size={14} />
                </IconButton>
              </div>
            ))}
            <form
              className="tsk-sub-add"
              onSubmit={(e) => {
                e.preventDefault();
                void addSub();
              }}
            >
              <span className="tsk-sub-plus" aria-hidden="true">+</span>
              <input value={newSub} onChange={(e) => setNewSub(e.target.value)} placeholder={tr("detail.addSubtask")} aria-label={tr("detail.addSubtask")} maxLength={1000} />
            </form>
          </div>
        )}

        <div className="tsk-detail-foot muted small">
          {tr("detail.createdOn", { date: formatDate(task.created_at * 1000, { day: "numeric", month: "long", year: "numeric" }) })}
          {task.completed && task.completed_at && ` · ${tr("detail.completedOn", { date: formatDate(task.completed_at * 1000, { day: "numeric", month: "long" }) })}`}
        </div>
      </div>
    </div>
  );
}

function SubTitle({ task, store }: { task: Task; store: TaskStore }) {
  const tr = useT();
  const [v, setV] = useState(task.title);
  useEffect(() => setV(task.title), [task.title]);
  return (
    <input
      className="tsk-sub-title"
      value={v}
      aria-label={tr("detail.subtaskTitle")}
      onChange={(e) => setV(e.target.value)}
      onBlur={() => {
        const t = v.trim();
        if (!t) setV(task.title);
        else if (t !== task.title) void store.update(task.id, { title: t });
      }}
      onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
    />
  );
}
