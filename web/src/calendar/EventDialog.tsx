import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { AlignLeft, Clock, Copy, MapPin, Pencil, Trash2, Users, Video, X } from "lucide-react";
import { api, type CalEvent, type EventInput } from "../api";
import { ChipsInput } from "../lib/ChipsInput";
import { isEmail } from "../lib/format";
import { useToast } from "../lib/toast";
import { Dialog, IconButton } from "../lib/ui";
import { useAssistantContext } from "../assistant/AssistantProvider";
import { addDays, dateInput, DEFAULT_EVENT_COLOR, EVENT_COLORS, fromUnix, parseLocal, startOfDay, timeInput, toUnix } from "./dates";

export type EventDraft = {
  id?: string;
  title: string;
  description: string;
  location: string;
  start: Date;
  end: Date;
  allDay: boolean;
  color: string;
  attendees: string[];
  withMeet: boolean;
  hasMeet: boolean;
};

export function draftFromEvent(e: CalEvent): EventDraft {
  const start = fromUnix(e.start_at);
  // Para "todo el día" el fin es exclusivo: en el formulario se muestra el último día incluido.
  const end = e.all_day ? addDays(fromUnix(e.end_at), -1) : fromUnix(e.end_at);
  return {
    id: e.id,
    title: e.title,
    description: e.description ?? "",
    location: e.location ?? "",
    start,
    end,
    allDay: e.all_day,
    color: e.color ?? DEFAULT_EVENT_COLOR,
    attendees: e.attendees.map((a) => a.email),
    withMeet: !!e.meet_code,
    hasMeet: !!e.meet_code,
  };
}

export function EventDialog({ initial, onClose, onSaved }: { initial: EventDraft; onClose: () => void; onSaved: () => void }) {
  const toast = useToast();
  const [d, setD] = useState<EventDraft>(initial);
  // Con un evento existente abierto, el asistente lo toma como «contexto actual».
  useAssistantContext(initial.id ? { kind: "event", id: initial.id, label: initial.title } : null);
  const [busy, setBusy] = useState(false);
  const set = <K extends keyof EventDraft>(k: K, v: EventDraft[K]) => setD((x) => ({ ...x, [k]: v }));

  const save = async () => {
    let start = d.start;
    let end = d.end;
    if (d.allDay) {
      start = startOfDay(d.start);
      end = addDays(startOfDay(d.end), 1);
    }
    if (end <= start) return toast("La hora de fin debe ser posterior a la de inicio.");
    const bad = d.attendees.find((a) => !isEmail(a));
    if (bad) return toast(`La dirección «${bad}» no es válida.`);
    const body: EventInput = {
      title: d.title.trim() || "(sin título)",
      description: d.description || null,
      location: d.location || null,
      start_at: toUnix(start),
      end_at: toUnix(end),
      all_day: d.allDay,
      color: d.color,
      attendees: d.attendees,
      with_meet: d.withMeet,
    };
    setBusy(true);
    try {
      if (d.id) await api.updateEvent(d.id, body);
      else await api.createEvent(body);
      toast(d.attendees.length && !d.id ? "Evento guardado. Se ha enviado la invitación." : "Evento guardado.");
      onSaved();
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo guardar");
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={d.id ? "Editar evento" : "Nuevo evento"}
      onClose={onClose}
      width={560}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" disabled={busy} onClick={() => void save()}>
            Guardar
          </button>
        </>
      }
    >
      <div className="event-form" onKeyDown={(e) => (e.metaKey || e.ctrlKey) && e.key === "Enter" && void save()}>
        <input className="event-title-input" placeholder="Añade un título" aria-label="Título" value={d.title} onChange={(e) => set("title", e.target.value)} autoFocus />
        <div className="ef-row">
          <Clock size={18} className="ef-icon" />
          <div className="ef-times">
            <input type="date" aria-label="Fecha de inicio" value={dateInput(d.start)} onChange={(e) => {
              if (!e.target.value) return;
              const ns = parseLocal(e.target.value, timeInput(d.start));
              const dur = d.end.getTime() - d.start.getTime();
              setD((x) => ({ ...x, start: ns, end: new Date(ns.getTime() + dur) }));
            }} />
            {!d.allDay && <input type="time" step={900} aria-label="Hora de inicio" value={timeInput(d.start)} onChange={(e) => {
              const ns = parseLocal(dateInput(d.start), e.target.value);
              const dur = d.end.getTime() - d.start.getTime();
              setD((x) => ({ ...x, start: ns, end: new Date(ns.getTime() + dur) }));
            }} />}
            <span>–</span>
            {!d.allDay && <input type="time" step={900} aria-label="Hora de fin" value={timeInput(d.end)} onChange={(e) => set("end", parseLocal(dateInput(d.end), e.target.value))} />}
            <input type="date" aria-label="Fecha de fin" value={dateInput(d.end)} onChange={(e) => e.target.value && set("end", parseLocal(e.target.value, timeInput(d.end)))} />
          </div>
        </div>
        <label className="ef-check">
          <input type="checkbox" checked={d.allDay} onChange={(e) => set("allDay", e.target.checked)} /> Todo el día
        </label>
        <div className="ef-row">
          <Users size={18} className="ef-icon" />
          <ChipsInput label="Invitados" placeholder="Añadir invitados (correo)" value={d.attendees} onChange={(v) => set("attendees", v)} />
        </div>
        <div className="ef-row">
          <Video size={18} className="ef-icon" />
          {d.hasMeet ? (
            <span className="muted">Este evento tiene videollamada de RustMail</span>
          ) : (
            <label className="ef-check inline">
              <input type="checkbox" checked={d.withMeet} onChange={(e) => set("withMeet", e.target.checked)} /> Añadir videollamada de RustMail
            </label>
          )}
        </div>
        <div className="ef-row">
          <MapPin size={18} className="ef-icon" />
          <input placeholder="Añadir ubicación" aria-label="Ubicación" value={d.location} onChange={(e) => set("location", e.target.value)} />
        </div>
        <div className="ef-row">
          <AlignLeft size={18} className="ef-icon" />
          <textarea placeholder="Añadir descripción" aria-label="Descripción" rows={3} value={d.description} onChange={(e) => set("description", e.target.value)} />
        </div>
        <div className="ef-row">
          <span className="ef-icon" />
          <div className="swatches" role="radiogroup" aria-label="Color del evento">
            {EVENT_COLORS.map((c) => (
              <button key={c} type="button" role="radio" aria-checked={c === d.color} aria-label={`Color ${c}`} className={`swatch${c === d.color ? " on" : ""}`} style={{ background: c }} onClick={() => set("color", c)} />
            ))}
          </div>
        </div>
      </div>
    </Dialog>
  );
}

const STATUS: Record<string, string> = { accepted: "Asistirá", declined: "No asistirá", tentative: "Quizás", needs_action: "Pendiente" };

export function EventPopover({
  ev,
  anchor,
  onClose,
  onEdit,
  onDeleted,
}: {
  ev: CalEvent;
  anchor: DOMRect;
  onClose: () => void;
  onEdit: () => void;
  onDeleted: () => void;
}) {
  const toast = useToast();
  // El evento que se está mirando pasa a ser el «contexto actual» del asistente.
  useAssistantContext({ kind: "event", id: ev.id, label: ev.title });
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number }>({ left: anchor.right + 8, top: anchor.top });

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    let left = anchor.right + 8;
    if (left + w > window.innerWidth - 8) left = Math.max(8, anchor.left - w - 8);
    const top = Math.min(Math.max(8, anchor.top), window.innerHeight - h - 8);
    setPos({ left, top });
  }, [anchor]);

  useEffect(() => {
    const onDown = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && onClose();
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    const t = window.setTimeout(() => document.addEventListener("mousedown", onDown), 0);
    document.addEventListener("keydown", onKey);
    return () => {
      window.clearTimeout(t);
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [onClose]);

  const s = fromUnix(ev.start_at);
  const e = fromUnix(ev.end_at);
  const when = ev.all_day
    ? s.toLocaleDateString("es", { weekday: "long", day: "numeric", month: "long" })
    : `${s.toLocaleDateString("es", { weekday: "long", day: "numeric", month: "long" })} · ${s.toLocaleTimeString("es", { hour: "2-digit", minute: "2-digit" })} – ${e.toLocaleTimeString("es", { hour: "2-digit", minute: "2-digit" })}`;
  const meetUrl = ev.meet_code ? `${location.origin}/meet/${ev.meet_code}` : null;

  return (
    <div className="event-popover" ref={ref} style={pos} role="dialog" aria-label={ev.title}>
      <div className="ep-actions">
        {ev.is_owner && (
          <>
            <IconButton label="Editar evento" onClick={onEdit}>
              <Pencil size={18} />
            </IconButton>
            <IconButton
              label="Eliminar evento"
              onClick={async () => {
                if (!confirm("¿Eliminar este evento?")) return;
                try {
                  await api.deleteEvent(ev.id);
                  toast("Evento eliminado.");
                  onDeleted();
                } catch (err) {
                  toast(err instanceof Error ? err.message : "No se pudo eliminar");
                }
              }}
            >
              <Trash2 size={18} />
            </IconButton>
          </>
        )}
        <IconButton label="Cerrar" onClick={onClose}>
          <X size={18} />
        </IconButton>
      </div>
      <div className="ep-title">
        <span className="ep-color" style={{ background: ev.color ?? DEFAULT_EVENT_COLOR }} />
        <div>
          <h3>{ev.title || "(sin título)"}</h3>
          <div className="muted small">{when}</div>
        </div>
      </div>
      {meetUrl && (
        <div className="ep-row">
          <Video size={18} />
          <div>
            <Link to={`/meet/${ev.meet_code}`} className="btn primary small">
              Unirse a la reunión
            </Link>
            <div className="ep-link">
              <span className="muted small">{meetUrl}</span>
              <IconButton
                label="Copiar enlace"
                className="small"
                onClick={() => void navigator.clipboard.writeText(meetUrl).then(() => toast("Enlace copiado."))}
              >
                <Copy size={14} />
              </IconButton>
            </div>
          </div>
        </div>
      )}
      {ev.location && (
        <div className="ep-row">
          <MapPin size={18} />
          <span>{ev.location}</span>
        </div>
      )}
      {ev.description && (
        <div className="ep-row">
          <AlignLeft size={18} />
          <span className="ep-desc">{ev.description}</span>
        </div>
      )}
      {ev.attendees.length > 0 && (
        <div className="ep-row">
          <Users size={18} />
          <div>
            <div className="small">{ev.attendees.length + 1} invitados</div>
            <ul className="ep-attendees">
              <li>
                {ev.owner.name || ev.owner.email} <span className="muted small">· Organizador</span>
              </li>
              {ev.attendees.map((a) => (
                <li key={a.email}>
                  {a.email} <span className="muted small">· {STATUS[a.status] ?? a.status}</span>
                </li>
              ))}
            </ul>
          </div>
        </div>
      )}
    </div>
  );
}
