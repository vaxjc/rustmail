// Detalle de una tarea: título, notas, fecha y hora, repetición, lista, subtareas y enlaces.
import { useEffect, useRef, useState, type RefObject } from "react";
import { Link } from "react-router-dom";
import { AlignLeft, ArrowLeft, CalendarDays, Clock, List, Mail, Repeat, Star, Trash2, X } from "lucide-react";
import { IconButton } from "../lib/ui";
import { TaskCheck } from "./TaskItem";
import { addDaysIso, dueLabel, isoDate, nextMondayIso, parseIso, repeatLabel, todayIso } from "./taskDates";
import type { RepeatFreq, Task } from "./tasksApi";
import { childrenOf, type TaskStore } from "./useTaskStore";

const FREQS: [RepeatFreq, string][] = [
  ["daily", "día(s)"],
  ["weekly", "semana(s)"],
  ["monthly", "mes(es)"],
  ["yearly", "año(s)"],
];

/** Textarea que crece con el contenido. */
function useAutosize(ref: RefObject<HTMLTextAreaElement>, value: string) {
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
  /** Abrir otra tarea (p. ej. la madre de una subtarea). */
  onOpenTask?: (id: string) => void;
  /** Mostrar «volver» en lugar de «cerrar» (panel lateral). */
  back?: boolean;
}) {
  const [title, setTitle] = useState(task.title);
  const [notes, setNotes] = useState(task.notes);
  const [newSub, setNewSub] = useState("");
  const notesRef = useRef<HTMLTextAreaElement>(null);
  const titleRef = useRef<HTMLTextAreaElement>(null);
  useAutosize(notesRef, notes);
  useAutosize(titleRef, title);

  // Otra tarea o cambios desde fuera: se sincroniza salvo que se esté editando ese campo.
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
    ["Hoy", today],
    ["Mañana", addDaysIso(today, 1)],
    ["La semana que viene", nextMondayIso()],
  ];

  return (
    <div className="tsk-detail" role="region" aria-label="Detalle de la tarea">
      <div className="tsk-detail-head">
        {back ? (
          <IconButton label="Volver a la lista" onClick={onClose}>
            <ArrowLeft size={18} />
          </IconButton>
        ) : (
          <span className="tsk-detail-kicker">{parent ? "Subtarea" : "Tarea"}</span>
        )}
        <div className="tsk-detail-head-actions">
          <IconButton label={task.starred ? "Quitar de destacadas" : "Destacar"} active={task.starred} onClick={() => void store.update(task.id, { starred: !task.starred })}>
            <Star size={18} fill={task.starred ? "currentColor" : "none"} />
          </IconButton>
          <IconButton
            label="Eliminar tarea"
            onClick={() => {
              store.remove(task);
              onClose();
            }}
          >
            <Trash2 size={18} />
          </IconButton>
          {!back && (
            <IconButton label="Cerrar (Esc)" onClick={onClose}>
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
            aria-label="Título"
            placeholder="Título"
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
            placeholder="Añadir notas"
            aria-label="Notas"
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
                aria-label="Fecha"
                value={task.due_date ?? ""}
                onChange={(e) => setDue(e.target.value || null)}
              />
              {task.due_date && (
                <span className="tsk-time-wrap">
                  <Clock size={15} aria-hidden="true" />
                  <input
                    type="time"
                    className="tsk-input"
                    aria-label="Hora"
                    value={task.due_time ?? ""}
                    onChange={(e) => setDue(task.due_date, e.target.value || null)}
                  />
                </span>
              )}
              {task.due_date && (
                <IconButton label="Quitar la fecha" className="small" onClick={() => setDue(null)}>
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
                {task.due_time && parseIso(task.due_date, task.due_time).getTime() > Date.now() && " · te avisaremos a esa hora"}
              </div>
            )}
          </div>
        </div>

        <div className="tsk-field">
          <Repeat size={18} className="tsk-field-icon" aria-hidden="true" />
          <div className="tsk-field-body tsk-repeat">
            <select
              className="tsk-input"
              aria-label="Repetir"
              value={task.repeat ? "custom" : "none"}
              onChange={(e) =>
                void store.update(task.id, {
                  repeat: e.target.value === "none" ? null : { freq: "weekly", interval: 1 },
                  ...(e.target.value !== "none" && !task.due_date ? { due_date: today } : {}),
                })
              }
            >
              <option value="none">No se repite</option>
              <option value="custom">{task.repeat ? repeatLabel(task.repeat) : "Se repite…"}</option>
            </select>
            {task.repeat && (
              <span className="tsk-repeat-every">
                cada
                <input
                  type="number"
                  min={1}
                  max={999}
                  className="tsk-input tsk-num"
                  aria-label="Intervalo"
                  value={task.repeat.interval}
                  onChange={(e) => {
                    const n = Math.max(1, Math.min(999, Number(e.target.value) || 1));
                    void store.update(task.id, { repeat: { freq: task.repeat!.freq, interval: n } });
                  }}
                />
                <select
                  className="tsk-input"
                  aria-label="Unidad"
                  value={task.repeat.freq}
                  onChange={(e) => void store.update(task.id, { repeat: { freq: e.target.value as RepeatFreq, interval: task.repeat!.interval } })}
                >
                  {FREQS.map(([f, l]) => (
                    <option key={f} value={f}>
                      {l}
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
              aria-label="Lista"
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
                  <span className="tsk-link-kicker">Correo</span>
                  <span className="tsk-link-title">{task.thread_subject || "Conversación no disponible"}</span>
                </span>
              </Link>
            )}
            {task.event_id && task.event_start_at && (
              <Link className="tsk-link-card" to={`/calendar?view=day&date=${isoDate(new Date(task.event_start_at * 1000))}`}>
                <CalendarDays size={18} aria-hidden="true" />
                <span>
                  <span className="tsk-link-kicker">Evento</span>
                  <span className="tsk-link-title">{task.event_title}</span>
                </span>
              </Link>
            )}
          </div>
        )}

        {!task.parent_id && (
          <div className="tsk-subs">
            <div className="tsk-subs-title">Subtareas</div>
            {subs.map((s) => (
              <div key={s.id} className={`tsk-sub-row${s.completed ? " is-done" : ""}`}>
                <TaskCheck small done={s.completed} label={s.title} onToggle={() => void store.setDone(s, !s.completed, { animate: false, undo: false })} />
                <SubTitle task={s} store={store} />
                <IconButton label={`Eliminar ${s.title}`} className="small" onClick={() => store.remove(s)}>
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
              <input value={newSub} onChange={(e) => setNewSub(e.target.value)} placeholder="Añadir subtarea" aria-label="Añadir subtarea" maxLength={1000} />
            </form>
          </div>
        )}

        <div className="tsk-detail-foot muted small">
          Creada el {new Date(task.created_at * 1000).toLocaleDateString("es", { day: "numeric", month: "long", year: "numeric" })}
          {task.completed && task.completed_at && ` · completada el ${new Date(task.completed_at * 1000).toLocaleDateString("es", { day: "numeric", month: "long" })}`}
        </div>
      </div>
    </div>
  );
}

function SubTitle({ task, store }: { task: Task; store: TaskStore }) {
  const [v, setV] = useState(task.title);
  useEffect(() => setV(task.title), [task.title]);
  return (
    <input
      className="tsk-sub-title"
      value={v}
      aria-label="Título de la subtarea"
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
