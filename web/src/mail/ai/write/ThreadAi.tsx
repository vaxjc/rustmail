import { AiIcon } from "../../../lib/AiIcon";
// AI while reading: conversation summary, quick replies, "Reply with AI",
// message translation and action extraction. It only shows results: replying,
// creating an event, etc. is always the user's call with a click.

import { useEffect, useRef, useState, type ReactNode } from "react";
import { CalendarPlus, ChevronDown, ChevronUp, Languages, ListChecks, RefreshCw, X } from "lucide-react";
import type { Message } from "../../../api";
import { EventDialog, type EventDraft } from "../../../calendar/EventDialog";
import { addDays, DEFAULT_EVENT_COLOR, parseLocal, startOfDay } from "../../../calendar/dates";
import { useToast } from "../../../lib/toast";
import { aiWrite, useWritingAi, type Actions, type Meeting, type SummaryResult, type Translation } from "./aiWriteApi";
import { LANGUAGES, userLanguage } from "./languages";
import "./aiWrite.css";
import { formatDate, formatDateTime } from "../../../lib/i18n";
import { inlineLanguage, languageLabel, t as tr, useT } from "../ai.i18n";

const errText = (e: unknown, fallback: string) => (e instanceof Error ? e.message : fallback);

// ---------- Conversation summary ----------

export function ThreadSummary({ threadId, lastMessageId }: { threadId: string; lastMessageId?: string }) {
  const on = useWritingAi();
  const toast = useToast();
  const t = useT();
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
      toast(errText(e, t("summary.failed")));
    } finally {
      setBusy(false);
    }
  };

  const s = data?.summary;
  if (!s)
    return (
      <div className="aiw-summary-bar">
        <button type="button" className="btn outline small aiw-chip-btn" disabled={busy || !data} onClick={() => void summarize(false)}>
          <AiIcon size={14} className="aiw-accent" /> {busy ? t("summary.summarizing") : t("summary.summarize")}
        </button>
      </div>
    );

  return (
    <section className="aiw-summary" aria-label={t("summary.aria")}>
      <div className="aiw-summary-head">
        <AiIcon size={16} className="aiw-accent" />
        <h2>{t("summary.title")}</h2>
        {!data.fresh && <span className="aiw-stale">{t("summary.stale")}</span>}
        <span className="grow" />
        <button type="button" className="btn text small" disabled={busy} onClick={() => void summarize(true)} title={t("summary.again")}>
          <RefreshCw size={14} className={busy ? "aiw-spin" : undefined} /> <span className="aiw-hide-xs">{busy ? t("summary.summarizing") : t("summary.again")}</span>
        </button>
        <button type="button" className="icon-btn aiw-x" aria-label={open ? t("summary.hide") : t("summary.show")} title={open ? t("summary.hide") : t("summary.show")} aria-expanded={open} onClick={() => setOpen((v) => !v)}>
          {open ? <ChevronUp size={16} /> : <ChevronDown size={16} />}
        </button>
      </div>
      {open && (
        <div className="aiw-summary-body">
          {s.overview && <p className="aiw-overview">{s.overview}</p>}
          {s.key_points.length > 0 && (
            <>
              <h3>{t("summary.keyPoints")}</h3>
              <ul>
                {s.key_points.map((k, i) => (
                  <li key={i}>{k}</li>
                ))}
              </ul>
            </>
          )}
          {s.decisions.length > 0 && (
            <>
              <h3>{t("summary.decisions")}</h3>
              <ul>
                {s.decisions.map((k, i) => (
                  <li key={i}>{k}</li>
                ))}
              </ul>
            </>
          )}
          {s.open_questions.length > 0 && (
            <>
              <h3>{t("summary.openQuestions")}</h3>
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
          <p className="aiw-note">{t("summary.note")}</p>
        </div>
      )}
    </section>
  );
}

// ---------- Quick replies and "Reply with AI" ----------

export function AiReplyBar({
  threadId,
  last,
  meEmail,
  onUse,
}: {
  threadId: string;
  last?: Message;
  meEmail: string;
  /** Opens the inline reply with this text. */
  onUse: (text: string) => void;
}) {
  const on = useWritingAi();
  const toast = useToast();
  const t = useT();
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
        { delta: (chunk) => setGen((g) => (g ? { ...g, text: g.text + chunk } : g)) },
        ac.signal,
      );
      if (!ac.signal.aborted) setGen({ status: "done", text: r.text });
    } catch (e) {
      if (ac.signal.aborted) return;
      toast(errText(e, t("reply.failed")));
      setGen(null);
    }
  };

  const discard = () => {
    abort.current?.abort();
    setGen(null);
  };

  if (gen)
    return (
      <section className="aiw-panel aiw-reply-panel" aria-label={t("reply.aria")}>
        <div className="aiw-panel-head">
          <AiIcon size={16} className="aiw-accent" />
          <span className="aiw-panel-title">{t("reply.title")}</span>
          <button type="button" className="icon-btn aiw-x" aria-label={t("action.close")} title={t("action.close")} onClick={discard}>
            <X size={16} />
          </button>
        </div>
        <div className="aiw-output" aria-live="polite" aria-busy={gen.status === "streaming"}>
          {gen.text}
          {gen.status === "streaming" && <span className="aiw-caret" aria-hidden="true" />}
          {gen.status === "streaming" && !gen.text && <span className="muted"> {t("writing")}</span>}
        </div>
        <div className="aiw-actions">
          {gen.status === "streaming" ? (
            <button type="button" className="btn text" onClick={discard}>
              {t("stop")}
            </button>
          ) : (
            <>
              <button type="button" className="btn text" onClick={discard}>
                {t("discard")}
              </button>
              <button type="button" className="btn text" onClick={() => void write()}>
                {t("tryAgain")}
              </button>
              <span className="grow" />
              <button
                type="button"
                className="btn primary"
                onClick={() => {
                  const text = gen.text;
                  setGen(null);
                  onUse(text);
                }}
              >
                {t("reply.use")}
              </button>
            </>
          )}
        </div>
        <p className="aiw-note">{t("reply.note")}</p>
      </section>
    );

  return (
    <div className="aiw-quick" role="group" aria-label={t("reply.suggestions")}>
      {!fromMe && chips === null && <span className="aiw-chip aiw-chip-loading" aria-label={t("reply.loadingSuggestions")} />}
      {chips?.map((c) => (
        <button key={c} type="button" className="aiw-chip" onClick={() => onUse(c)} title={t("reply.useChip")}>
          {c}
        </button>
      ))}
      <button type="button" className="aiw-chip aiw-chip-ai" onClick={() => void write()}>
        <AiIcon size={14} /> {t("reply.title")}
      </button>
    </div>
  );
}

// ---------- Translate and extract actions in each message ----------

export function MessageAiTools({ m, subject, children }: { m: Message; subject: string | null; children: ReactNode }) {
  const on = useWritingAi();
  const toast = useToast();
  const t = useT();
  const [trn, setTr] = useState<Translation | null>(null);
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
        toast(t("tr.same", { language: inlineLanguage(r.language, t) }));
        return;
      }
      setTr(r);
      setShowing("translated");
    } catch (e) {
      toast(errText(e, t("tr.failed")));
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
      toast(errText(e, t("actions.failed")));
    } finally {
      setBusy(null);
    }
  };

  const translated = trn && showing === "translated";

  return (
    <>
      {trn && (
        <div className="aiw-tr-bar">
          <Languages size={16} className="aiw-accent" />
          <span>
            {translated ? (
              <>
                {trn.detected_language
                  ? t("tr.fromTo", { from: inlineLanguage(trn.detected_language, t), to: inlineLanguage(trn.language, t) })
                  : t("tr.to", { to: inlineLanguage(trn.language, t) })}
              </>
            ) : (
              t("tr.showingOriginal")
            )}
          </span>
          <button type="button" className="btn text small" onClick={() => setShowing(translated ? "original" : "translated")}>
            {translated ? t("tr.viewOriginal") : t("tr.viewTranslation")}
          </button>
          <select
            className="aiw-tr-lang"
            aria-label={t("tr.otherLanguage")}
            value={trn.language}
            disabled={busy === "translate"}
            onChange={(e) => void translate(e.target.value)}
          >
            {(LANGUAGES.includes(trn.language) ? LANGUAGES : [trn.language, ...LANGUAGES]).map((l) => (
              <option key={l} value={l}>
                {languageLabel(l, t)}
              </option>
            ))}
          </select>
        </div>
      )}
      {translated ? (
        <div className="msg-body aiw-translated">
          <pre className="text-body">
            {trn.text}
          </pre>
          {trn.truncated && <p className="aiw-note">{t("tr.truncated")}</p>}
        </div>
      ) : (
        children
      )}
      <div className="aiw-msg-tools">
        {!trn && (
          <button type="button" className="btn text small" disabled={busy !== null} onClick={() => void translate(userLanguage())}>
            <Languages size={14} /> {busy === "translate" ? t("tr.translating") : t("tr.translate")}
          </button>
        )}
        <button type="button" className="btn text small" disabled={busy !== null} aria-expanded={!!actions} onClick={() => void extract()}>
          <ListChecks size={14} /> {busy === "actions" ? t("actions.searching") : actions ? t("actions.hide") : t("actions.extract")}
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
    ? formatDateTime(d, { weekday: "short", day: "numeric", month: "short", hour: "numeric", minute: "2-digit" })
    : formatDate(d, { weekday: "short", day: "numeric", month: "short" });
}

function ActionsPanel({ a, onEvent, onClose }: { a: Actions; onEvent: (m: Meeting) => void; onClose: () => void }) {
  const t = useT();
  const empty = !a.tasks.length && !a.meetings.length && !a.deadlines.length;
  return (
    <section className="aiw-actions-panel" aria-label={t("actions.aria")}>
      <div className="aiw-panel-head">
        <ListChecks size={16} className="aiw-accent" />
        <span className="aiw-panel-title">{t("actions.aria")}</span>
        <button type="button" className="icon-btn aiw-x" aria-label={t("action.close")} title={t("action.close")} onClick={onClose}>
          <X size={16} />
        </button>
      </div>
      {empty && <p className="muted small">{t("actions.empty")}</p>}
      {a.meetings.length > 0 && (
        <>
          <h3>{t("actions.meetings")}</h3>
          <ul className="aiw-list">
            {a.meetings.map((mt, i) => (
              <li key={i} className="aiw-meeting">
                <div className="aiw-meeting-text">
                  <strong>{mt.title}</strong>
                  <span className="muted small">
                    {[fmtWhen(mt.start) || t("actions.noDate"), mt.location].filter(Boolean).join(" · ")}
                  </span>
                </div>
                <button type="button" className="btn outline small" onClick={() => onEvent(mt)}>
                  <CalendarPlus size={14} /> {t("actions.createEvent")}
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
      {a.tasks.length > 0 && (
        <>
          <h3>{t("actions.tasks")}</h3>
          <ul className="aiw-list">
            {a.tasks.map((task, i) => (
              <li key={i}>
                {task.text}
                {task.due && <span className="muted small"> · {fmtWhen(task.due)}</span>}
              </li>
            ))}
          </ul>
        </>
      )}
      {a.deadlines.length > 0 && (
        <>
          <h3>{t("actions.deadlines")}</h3>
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
      <p className="aiw-note">{t("actions.note")}</p>
    </section>
  );
}

/** Calendar dialog draft from a detected meeting (not saved until the user clicks Save). */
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
    // No date: tomorrow at 10, for the user to adjust.
    start = new Date(addDays(startOfDay(new Date()), 1).getTime() + 10 * 3600_000);
    end = new Date(start.getTime() + 3600_000);
  }
  const from = m.from.name ? `${m.from.name} <${m.from.email}>` : m.from.email;
  return {
    title: mt.title,
    description: tr("actions.eventDescription", { subject: subject ?? m.subject ?? tr("noSubject"), from }),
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
