// Task row: checkbox with an animation on completion, title, date, links and star.
import type { PointerEvent as RPointerEvent } from "react";
import { Link } from "react-router-dom";
import { AlignLeft, CalendarDays, GripVertical, Mail, Repeat, Star } from "lucide-react";
import { dueLabel, dueTone, repeatLabel } from "./taskDates";
import type { Task } from "./tasksApi";
import { useT } from "./i18n";

export function TaskCheck({ done, onToggle, label, small }: { done: boolean; onToggle: () => void; label: string; small?: boolean }) {
  const t = useT();
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={done}
      aria-label={label}
      title={done ? t("row.markPending") : t("row.markDone")}
      className={`tsk-check${done ? " done" : ""}${small ? " small" : ""}`}
      onClick={(e) => {
        e.stopPropagation();
        onToggle();
      }}
    >
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <circle className="tsk-check-ring" cx="12" cy="12" r="9.25" />
        <path className="tsk-check-mark" d="M7.5 12.4l3 3 6-6.4" />
      </svg>
      <span className="tsk-check-burst" aria-hidden="true" />
    </button>
  );
}

export function DueChip({ task, long }: { task: Pick<Task, "due_date" | "due_time" | "completed">; long?: boolean }) {
  useT(); // re-render on a language change
  if (!task.due_date) return null;
  const tone = dueTone(task);
  return (
    <span className={`tsk-due ${tone ?? ""}`}>
      <CalendarDays size={13} aria-hidden="true" />
      {dueLabel(task.due_date, task.due_time, long)}
    </span>
  );
}

type Props = {
  task: Task;
  subtasks?: { total: number; done: number };
  selected?: boolean;
  completing?: boolean;
  /** List name (in views that mix lists). */
  listName?: string;
  /** Parent task's title (if a subtask is shown on its own). */
  parentTitle?: string;
  sub?: boolean;
  compact?: boolean;
  dragging?: boolean;
  onOpen: () => void;
  onToggle: () => void;
  onStar: () => void;
  onDragStart?: (e: RPointerEvent<HTMLElement>) => void;
  group?: string;
};

export function TaskRow(p: Props) {
  const tr = useT();
  const t = p.task;
  const done = t.completed && !p.completing;
  const hasMeta = !!(t.due_date || t.repeat || t.notes || t.thread_id || t.event_id || p.subtasks?.total || p.listName || p.parentTitle);
  return (
    <div
      className={`tsk-row${p.selected ? " selected" : ""}${p.completing ? " completing" : ""}${done ? " is-done" : ""}${p.sub ? " sub" : ""}${p.compact ? " compact" : ""}${p.dragging ? " dragging" : ""}`}
      data-task-row={t.id}
      data-group={p.group}
      onClick={p.onOpen}
      role="listitem"
      aria-current={p.selected ? "true" : undefined}
    >
      {p.onDragStart ? (
        <span className="tsk-grip" onPointerDown={p.onDragStart} onClick={(e) => e.stopPropagation()} aria-hidden="true" title={tr("row.dragToReorder")}>
          <GripVertical size={16} />
        </span>
      ) : (
        !p.compact && <span className="tsk-grip-spacer" />
      )}
      <TaskCheck done={t.completed || !!p.completing} onToggle={p.onToggle} label={t.title} small={p.sub} />
      <div className="tsk-row-main">
        <button
          type="button"
          className="tsk-title"
          onClick={(e) => {
            e.stopPropagation();
            p.onOpen();
          }}
        >
          {t.title || tr("row.untitled")}
        </button>
        {hasMeta && (
          <div className="tsk-meta">
            {p.parentTitle && <span className="tsk-meta-item muted">↳ {p.parentTitle}</span>}
            <DueChip task={t} />
            {t.repeat && (
              <span className="tsk-meta-item" title={repeatLabel(t.repeat)}>
                <Repeat size={13} aria-label={repeatLabel(t.repeat)} />
              </span>
            )}
            {!!p.subtasks?.total && (
              <span className="tsk-meta-item">
                {p.subtasks.done}/{p.subtasks.total}
              </span>
            )}
            {t.notes && !p.compact && (
              <span className="tsk-meta-item tsk-notes-snippet" title={t.notes}>
                <AlignLeft size={13} aria-hidden="true" />
                <span>{t.notes.split("\n")[0]}</span>
              </span>
            )}
            {t.thread_id && (
              <Link to={`/mail/all/${encodeURIComponent(t.thread_id)}`} className="tsk-link-chip" onClick={(e) => e.stopPropagation()} title={tr("row.openMail")}>
                <Mail size={13} aria-hidden="true" />
                <span>{t.thread_subject || tr("row.mail")}</span>
              </Link>
            )}
            {p.listName && <span className="tsk-meta-item tsk-list-name">{p.listName}</span>}
          </div>
        )}
      </div>
      <button
        type="button"
        className={`tsk-star${t.starred ? " on" : ""}`}
        aria-label={t.starred ? tr("row.unstar") : tr("row.star")}
        aria-pressed={t.starred}
        title={t.starred ? tr("row.unstar") : tr("row.star")}
        onClick={(e) => {
          e.stopPropagation();
          p.onStar();
        }}
      >
        <Star size={17} fill={t.starred ? "currentColor" : "none"} />
      </button>
    </div>
  );
}
