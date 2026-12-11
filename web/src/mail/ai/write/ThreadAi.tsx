import { AiIcon } from "../../../lib/AiIcon";
// IA en la lectura: resumen de la conversación, respuestas rápidas, «Responder con IA»,
// traducción de mensajes y extracción de acciones. Solo muestra resultados: responder,
// crear un evento, etc. siempre lo decide el usuario con un clic.

import { useEffect, useRef, useState, type ReactNode } from "react";
import { CalendarPlus, ChevronDown, ChevronUp, Languages, ListChecks, RefreshCw, X } from "lucide-react";
import type { Message } from "../../../api";
import { EventDialog, type EventDraft } from "../../../calendar/EventDialog";
import { addDays, DEFAULT_EVENT_COLOR, parseLocal, startOfDay } from "../../../calendar/dates";
import { useToast } from "../../../lib/toast";
import { aiWrite, useWritingAi, type Actions, type Meeting, type SummaryResult, type Translation } from "./aiWriteApi";
import { LANGUAGES, userLanguage } from "./languages";
import "./aiWrite.css";

const errText = (e: unknown, fallback: string) => (e instanceof Error ? e.message : fallback);

// ---------- Resumen de la conversación ----------

export function ThreadSummary({ threadId, lastMessageId }: { threadId: string; lastMessageId?: string }) {
  const on = useWritingAi();
  const toast = useToast();
  const [data, setData] = useState<SummaryResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState(true);

  useEffect(() => {
    if (!on) return;
    let live = true;
    setData(null);
    aiWrite
      .summary(threadId)
      .then((r) => live && setData(r))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [on, threadId, lastMessageId]);

  if (!on) return null;

  const summarize = async (force: boolean) => {
    setBusy(true);
    try {
      setData(await aiWrite.summarize(threadId, force));
      setOpen(true);
    } catch (e) {
      toast(errText(e, "No se pudo resumir la conversación"));
    } finally {
      setBusy(false);
    }
  };

  const s = data?.summary;
  if (!s)
    return (
      <div className="aiw-summary-bar">
        <button type="button" className="btn outline small aiw-chip-btn" disabled={busy || !data} onClick={() => void summarize(false)}>
          <AiIcon size={14} className="aiw-accent" /> {busy ? "Resumiendo…" : "Resumir conversación"}
        </button>
      </div>
    );

  return (
    <section className="aiw-summary" aria-label="Resumen de la conversación">
      <div className="aiw-summary-head">
        <AiIcon size={16} className="aiw-accent" />
        <h2>Resumen</h2>
        {!data.fresh && <span className="aiw-stale">Hay mensajes nuevos desde este resumen</span>}
        <span className="grow" />
        <button type="button" className="btn text small" disabled={busy} onClick={() => void summarize(true)} title="Volver a resumir">
          <RefreshCw size={14} className={busy ? "aiw-spin" : undefined} /> <span className="aiw-hide-xs">{busy ? "Resumiendo…" : "Volver a resumir"}</span>
        </button>
        <button type="button" className="icon-btn aiw-x" aria-label={open ? "Ocultar resumen" : "Mostrar resumen"} title={open ? "Ocultar resumen" : "Mostrar resumen"} aria-expanded={open} onClick={() => setOpen((v) => !v)}>
          {open ? <ChevronUp size={16} /> : <ChevronDown size={16} />}
        </button>
      </div>
      {open && (
        <div className="aiw-summary-body">
          {s.overview && <p className="aiw-overview">{s.overview}</p>}
          {s.key_points.length > 0 && (
            <>
              <h3>Puntos clave</h3>
              <ul>
                {s.key_points.map((k, i) => (
                  <li key={i}>{k}</li>
                ))}
              </ul>
            </>
          )}
          {s.decisions.length > 0 && (
            <>
              <h3>Decisiones</h3>
              <ul>
                {s.decisions.map((k, i) => (
                  <li key={i}>{k}</li>
                ))}
              </ul>
            </>
          )}
          {s.open_questions.length > 0 && (
            <>
              <h3>Preguntas pendientes</h3>
              <ul>
                {s.open_questions.map((q, i) => (
                  <li key={i}>
                    {q.question}
                    {q.asked_by && <span className="muted"> — {q.asked_by}</span>}
                  </li>
                ))}
              </ul>
            </>
          )}
          <p className="aiw-note">Resumen generado con IA. Puede contener errores.</p>
        </div>
      )}
    </section>
  );
}

// ---------- Respuestas rápidas y «Responder con IA» ----------

export function AiReplyBar({
  threadId,
  last,
  meEmail,
  onUse,
}: {
  threadId: string;
  last?: Message;
  meEmail: string;
  /** Abre la respuesta en línea con este texto. */
  onUse: (text: string) => void;
}) {
  const on = useWritingAi();
  const toast = useToast();
  const [chips, setChips] = useState<string[] | null>(null);
  const [gen, setGen] = useState<{ status: "streaming" | "done"; text: string } | null>(null);
  const abort = useRef<AbortController | null>(null);
  const fromMe = !!last && last.from.email.toLowerCase() === meEmail.toLowerCase();

  useEffect(() => {
    setChips(null);
    if (!on || !last || fromMe) return;
    let live = true;
    aiWrite
      .quickReplies(threadId)
      .then((r) => live && setChips(r.suggestions))
      .catch(() => live && setChips([]));
    return () => {
      live = false;
    };
  }, [on, threadId, last?.id, fromMe]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => () => abort.current?.abort(), []);

  if (!on || !last) return null;

  const write = async () => {
    abort.current?.abort();
    const ac = new AbortController();
    abort.current = ac;
    setGen({ status: "streaming", text: "" });
    try {
      const r = await aiWrite.compose(
        { instruction: "", thread_id: threadId, reply_to_message_id: last.id },
        { delta: (t) => setGen((g) => (g ? { ...g, text: g.text + t } : g)) },
        ac.signal,
      );
      if (!ac.signal.aborted) setGen({ status: "done", text: r.text });
    } catch (e) {
      if (ac.signal.aborted) return;
      toast(errText(e, "No se pudo escribir la respuesta"));
      setGen(null);
    }
  };

  const discard = () => {
    abort.current?.abort();
    setGen(null);
  };

  if (gen)
    return (
      <section className="aiw-panel aiw-reply-panel" aria-label="Respuesta escrita con IA">
        <div className="aiw-panel-head">
          <AiIcon size={16} className="aiw-accent" />
          <span className="aiw-panel-title">Responder con IA</span>
          <button type="button" className="icon-btn aiw-x" aria-label="Cerrar" title="Cerrar" onClick={discard}>
            <X size={16} />
          </button>
        </div>
        <div className="aiw-output" aria-live="polite" aria-busy={gen.status === "streaming"}>
          {gen.text}
          {gen.status === "streaming" && <span className="aiw-caret" aria-hidden="true" />}
          {gen.status === "streaming" && !gen.text && <span className="muted"> Escribiendo…</span>}
        </div>
        <div className="aiw-actions">
          {gen.status === "streaming" ? (
            <button type="button" className="btn text" onClick={discard}>
              Detener
            </button>
          ) : (
            <>
              <button type="button" className="btn text" onClick={discard}>
                Descartar
              </button>
              <button type="button" className="btn text" onClick={() => void write()}>
                Volver a intentar
              </button>
              <span className="grow" />
              <button
                type="button"
                className="btn primary"
                onClick={() => {
                  const t = gen.text;
                  setGen(null);
                  onUse(t);
                }}
              >
                Usar esta respuesta
              </button>
            </>
          )}
        </div>
        <p className="aiw-note">Se abrirá como borrador para que lo revises antes de enviarlo.</p>
      </section>
    );

  return (
    <div className="aiw-quick" role="group" aria-label="Respuestas sugeridas">
      {!fromMe && chips === null && <span className="aiw-chip aiw-chip-loading" aria-label="Cargando sugerencias" />}
      {chips?.map((c) => (
        <button key={c} type="button" className="aiw-chip" onClick={() => onUse(c)} title="Responder con este texto">
          {c}
        </button>
      ))}
      <button type="button" className="aiw-chip aiw-chip-ai" onClick={() => void write()}>
        <AiIcon size={14} /> Responder con IA
      </button>
    </div>
  );
}

// ---------- Traducir y extraer acciones en cada mensaje ----------

export function MessageAiTools({ m, subject, children }: { m: Message; subject: string | null; children: ReactNode }) {
  const on = useWritingAi();
  const toast = useToast();
  const [tr, setTr] = useState<Translation | null>(null);
  const [showing, setShowing] = useState<"translated" | "original">("original");
  const [busy, setBusy] = useState<null | "translate" | "actions">(null);
  const [actions, setActions] = useState<Actions | null>(null);
  const [event, setEvent] = useState<EventDraft | null>(null);

  if (!on) return <>{children}</>;

  const translate = async (language: string) => {
    setBusy("translate");
    try {
      const r = await aiWrite.translate(m.id, language);
      if (r.same_language) {
        toast(`El mensaje ya está en ${r.language}.`);
        return;
      }
      setTr(r);
      setShowing("translated");
    } catch (e) {
      toast(errText(e, "No se pudo traducir el mensaje"));
    } finally {
      setBusy(null);
    }
  };

  const extract = async () => {
    if (actions) {
      setActions(null);
      return;
    }
    setBusy("actions");
    try {
      setActions(await aiWrite.actions(m.id));
    } catch (e) {
      toast(errText(e, "No se pudieron extraer las acciones"));
    } finally {
      setBusy(null);
    }
  };

  const translated = tr && showing === "translated";

  return (
    <>
      {tr && (
        <div className="aiw-tr-bar">
          <Languages size={16} className="aiw-accent" />
          <span>
            {translated ? (
              <>
                Traducido {tr.detected_language ? `del ${tr.detected_language} ` : ""}al {tr.language}
              </>
            ) : (
              "Mostrando el original"
            )}
          </span>
          <button type="button" className="btn text small" onClick={() => setShowing(translated ? "original" : "translated")}>
            {translated ? "Ver original" : "Ver traducción"}
          </button>
          <select
            className="aiw-tr-lang"
            aria-label="Traducir a otro idioma"
            value={tr.language}
            disabled={busy === "translate"}
            onChange={(e) => void translate(e.target.value)}
          >
            {(LANGUAGES.includes(tr.language) ? LANGUAGES : [tr.language, ...LANGUAGES]).map((l) => (
              <option key={l} value={l}>
                {l[0].toUpperCase() + l.slice(1)}
              </option>
            ))}
          </select>
        </div>
      )}
      {translated ? (
        <div className="msg-body aiw-translated">
          <pre className="text-body">
            {tr.text}
          </pre>
          {tr.truncated && <p className="aiw-note">El mensaje es muy largo: solo se ha traducido la primera parte.</p>}
        </div>
      ) : (
        children
      )}
      <div className="aiw-msg-tools">
        {!tr && (
          <button type="button" className="btn text small" disabled={busy !== null} onClick={() => void translate(userLanguage())}>
            <Languages size={14} /> {busy === "translate" ? "Traduciendo…" : "Traducir"}
          </button>
        )}
        <button type="button" className="btn text small" disabled={busy !== null} aria-expanded={!!actions} onClick={() => void extract()}>
          <ListChecks size={14} /> {busy === "actions" ? "Buscando…" : actions ? "Ocultar acciones" : "Extraer acciones"}
        </button>
      </div>
      {actions && <ActionsPanel a={actions} onEvent={(mt) => setEvent(eventDraft(mt, m, subject))} onClose={() => setActions(null)} />}
      {event && <EventDialog initial={event} onClose={() => setEvent(null)} onSaved={() => setEvent(null)} />}
    </>
  );
}

function fmtWhen(s: string): string {
  if (!s) return "";
  const d = s.length > 10 ? parseLocal(s.slice(0, 10), s.slice(11, 16)) : parseLocal(s, "00:00");
  if (isNaN(d.getTime())) return s;
  return s.length > 10
    ? d.toLocaleString("es", { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" })
    : d.toLocaleDateString("es", { weekday: "short", day: "numeric", month: "short" });
}

function ActionsPanel({ a, onEvent, onClose }: { a: Actions; onEvent: (m: Meeting) => void; onClose: () => void }) {
  const empty = !a.tasks.length && !a.meetings.length && !a.deadlines.length;
  return (
    <section className="aiw-actions-panel" aria-label="Acciones del mensaje">
      <div className="aiw-panel-head">
        <ListChecks size={16} className="aiw-accent" />
        <span className="aiw-panel-title">Acciones del mensaje</span>
        <button type="button" className="icon-btn aiw-x" aria-label="Cerrar" title="Cerrar" onClick={onClose}>
          <X size={16} />
        </button>
      </div>
      {empty && <p className="muted small">No se han encontrado tareas, reuniones ni plazos.</p>}
      {a.meetings.length > 0 && (
        <>
          <h3>Reuniones</h3>
          <ul className="aiw-list">
            {a.meetings.map((mt, i) => (
              <li key={i} className="aiw-meeting">
                <div className="aiw-meeting-text">
                  <strong>{mt.title}</strong>
                  <span className="muted small">
                    {[fmtWhen(mt.start) || "Sin fecha concreta", mt.location].filter(Boolean).join(" · ")}
                  </span>
                </div>
                <button type="button" className="btn outline small" onClick={() => onEvent(mt)}>
                  <CalendarPlus size={14} /> Crear evento
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
      {a.tasks.length > 0 && (
        <>
          <h3>Tareas</h3>
          <ul className="aiw-list">
            {a.tasks.map((t, i) => (
              <li key={i}>
                {t.text}
                {t.due && <span className="muted small"> · {fmtWhen(t.due)}</span>}
              </li>
            ))}
          </ul>
        </>
      )}
      {a.deadlines.length > 0 && (
        <>
          <h3>Plazos</h3>
          <ul className="aiw-list">
            {a.deadlines.map((d, i) => (
              <li key={i}>
                {d.text}
                {d.date && <span className="muted small"> · {fmtWhen(d.date)}</span>}
              </li>
            ))}
          </ul>
        </>
      )}
      <p className="aiw-note">Extraído con IA. Comprueba fechas y horas antes de crear un evento.</p>
    </section>
  );
}

/** Borrador del diálogo del calendario a partir de una reunión detectada (no se guarda hasta que el usuario pulsa Guardar). */
function eventDraft(mt: Meeting, m: Message, subject: string | null): EventDraft {
  let start: Date;
  let end: Date;
  let allDay = false;
  if (mt.start.length > 10) {
    start = parseLocal(mt.start.slice(0, 10), mt.start.slice(11, 16));
    end = mt.end.length > 10 ? parseLocal(mt.end.slice(0, 10), mt.end.slice(11, 16)) : new Date(start.getTime() + 3600_000);
    if (end <= start) end = new Date(start.getTime() + 3600_000);
  } else if (mt.start) {
    allDay = true;
    start = parseLocal(mt.start, "09:00");
    end = mt.end ? parseLocal(mt.end.slice(0, 10), "10:00") : start;
  } else {
    // Sin fecha: mañana a las 10, para que el usuario la ajuste.
    start = new Date(addDays(startOfDay(new Date()), 1).getTime() + 10 * 3600_000);
    end = new Date(start.getTime() + 3600_000);
  }
  const from = m.from.name ? `${m.from.name} <${m.from.email}>` : m.from.email;
  return {
    title: mt.title,
    description: `Del correo «${subject ?? m.subject ?? "(sin asunto)"}» de ${from}.`,
    location: mt.location,
    start,
    end,
    allDay,
    color: DEFAULT_EVENT_COLOR,
    attendees: mt.attendees,
    withMeet: false,
    hasMeet: false,
  };
}
