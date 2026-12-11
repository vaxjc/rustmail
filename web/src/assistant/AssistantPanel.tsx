import { AiIcon } from "../lib/AiIcon";
// Panel lateral del Asistente RustMail (hoja a pantalla completa en móvil): chat con respuesta en directo,
// pasos de herramientas, tarjetas de acciones por confirmar, historial de conversaciones y botón para detener.

import { useCallback, useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { AlertTriangle, ArrowUp, CalendarDays, Check, CircleSlash, History, Loader2, Mail, MessageSquarePlus, Pencil, Square, Trash2, X } from "lucide-react";
import { ApiError } from "../api";
import { useToast } from "../lib/toast";
import { MOBILE, useMedia } from "../lib/useMedia";
import { Markdown } from "./Markdown";
import {
  SHORTCUT_LABEL, assistantApi, decideAction, sendMessage,
  type AiStatus, type AssistantContext, type Conversation, type PendingAction, type StreamEvent,
} from "./assistantApi";

type Chip = { id: string; name: string; label: string; status: string; title?: string };
type Item =
  | { key: string; kind: "user"; text: string }
  | { key: string; kind: "assistant"; text: string; chips: Chip[]; streaming?: boolean }
  | { key: string; kind: "action"; action: PendingAction; busy?: boolean }
  | { key: string; kind: "notice"; text: string; tone: "info" | "error" };

const STARTERS: { text: string; send: boolean }[] = [
  { text: "¿Qué tengo pendiente hoy?", send: true },
  { text: "Resume los correos sin leer", send: true },
  { text: "Agenda una reunión con … el jueves", send: false },
  { text: "Redacta una respuesta a …", send: false },
  { text: "Crea un filtro para …", send: false },
];

let seq = 0;
const nextKey = () => `k${++seq}`;

const STATUS_LABEL: Record<string, string> = {
  pending: "Pendiente de confirmar",
  running: "Ejecutando…",
  done: "Hecho",
  failed: "Falló",
  cancelled: "Cancelada",
  edited: "Abierta en Redactar",
};

function fmtDate(t: number) {
  const d = new Date(t * 1000);
  const today = new Date();
  return d.toDateString() === today.toDateString()
    ? d.toLocaleTimeString("es", { hour: "2-digit", minute: "2-digit" })
    : d.toLocaleDateString("es", { day: "numeric", month: "short" });
}

/** Historial guardado → elementos del chat (los pasos de una misma respuesta se agrupan). */
function toItems(messages: Awaited<ReturnType<typeof assistantApi.get>>["messages"], actions: PendingAction[]): Item[] {
  const items: Item[] = [];
  const byTool = new Map(actions.map((a) => [a.tool_use_id, a]));
  for (const m of messages) {
    if (m.role === "user") {
      items.push({ key: `m${m.id}`, kind: "user", text: m.text });
      continue;
    }
    const chips: Chip[] = m.tools.filter((t) => !byTool.has(t.id)).map((t) => ({ id: t.id, name: t.name, label: t.title, status: t.status }));
    const last = items[items.length - 1];
    if (last && last.kind === "assistant") {
      last.chips.push(...chips);
      if (m.text) last.text = last.text ? `${last.text}\n\n${m.text}` : m.text;
    } else if (chips.length || m.text) {
      items.push({ key: `m${m.id}`, kind: "assistant", text: m.text, chips });
    }
    for (const t of m.tools) {
      const a = byTool.get(t.id);
      if (a) items.push({ key: `a${a.id}`, kind: "action", action: a });
    }
  }
  return items;
}

export function AssistantPanel({ context, onClose }: { context: AssistantContext | null; onClose: () => void }) {
  const mobile = useMedia(MOBILE);
  const toast = useToast();
  const navigate = useNavigate();
  const location = useLocation();
  const [status, setStatus] = useState<AiStatus | null>(null);
  const [view, setView] = useState<"chat" | "history">("chat");
  const [convs, setConvs] = useState<Conversation[] | null>(null);
  const [convId, setConvId] = useState<string | null>(() => sessionStorage.getItem("rustmail.assistant.conv"));
  const [items, setItems] = useState<Item[]>([]);
  const [input, setInput] = useState("");
  const [streaming, setStreaming] = useState(false);
  const [useContextOn, setUseContextOn] = useState(true);
  const abortRef = useRef<AbortController | null>(null);
  const currentRef = useRef<string | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);

  const unavailable =
    status && (!status.available ? status.reason || "La IA no está disponible." : !status.features.assistant ? "El asistente está desactivado en este servidor o en tu cuenta." : null);

  useEffect(() => {
    assistantApi
      .status()
      .then(setStatus)
      .catch((e) => setStatus({ available: false, reason: e instanceof Error ? e.message : "No se pudo comprobar la IA", features: { writing: false, triage: false, digest: false, assistant: false } }));
  }, []);

  // Conversación recordada en esta pestaña.
  useEffect(() => {
    if (convId) sessionStorage.setItem("rustmail.assistant.conv", convId);
    else sessionStorage.removeItem("rustmail.assistant.conv");
  }, [convId]);

  const loadConv = useCallback(async (id: string) => {
    try {
      const r = await assistantApi.get(id);
      setConvId(id);
      setItems(toItems(r.messages, r.actions));
    } catch (e) {
      if (e instanceof ApiError && e.status === 404) {
        setConvId(null);
        setItems([]);
      } else toast(e instanceof Error ? e.message : "No se pudo abrir la conversación");
    }
  }, [toast]);

  useEffect(() => {
    if (convId) void loadConv(convId);
    // Solo al abrir el panel.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    inputRef.current?.focus();
  }, [view]);

  // Esc cierra; al desmontar se detiene la respuesta en curso.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && panelRef.current?.contains(document.activeElement)) onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      abortRef.current?.abort();
    };
  }, [onClose]);

  useEffect(() => {
    const el = listRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [items]);

  const refreshList = useCallback(() => {
    assistantApi.list().then((r) => setConvs(r.conversations)).catch(() => setConvs([]));
  }, []);

  useEffect(() => {
    if (view === "history") refreshList();
  }, [view, refreshList]);

  const patchAssistant = (fn: (it: Extract<Item, { kind: "assistant" }>) => Extract<Item, { kind: "assistant" }>) => {
    setItems((all) => {
      let key = currentRef.current;
      if (!key || !all.some((i) => i.key === key)) {
        key = nextKey();
        currentRef.current = key;
        all = [...all, { key, kind: "assistant", text: "", chips: [], streaming: true }];
      }
      return all.map((i) => (i.key === key && i.kind === "assistant" ? fn(i) : i));
    });
  };

  const openDraft = (id: string) => {
    if (mobile) onClose();
    if (location.pathname.startsWith("/mail")) {
      window.dispatchEvent(new CustomEvent("rustmail:open-draft", { detail: { id } }));
    } else {
      sessionStorage.setItem("rustmail.openDraft", id);
      navigate("/mail/drafts");
    }
  };

  const onEvent = (e: StreamEvent) => {
    switch (e.type) {
      case "text":
        patchAssistant((it) => ({ ...it, text: it.text + e.delta }));
        break;
      case "tool":
        patchAssistant((it) => ({ ...it, chips: [...it.chips, { id: e.id, name: e.name, label: e.label, status: "running", title: e.title }] }));
        break;
      case "tool_done":
        patchAssistant((it) => {
          const has = it.chips.some((c) => c.id === e.id);
          const chip = { id: e.id, name: e.name, label: e.ok ? e.summary : `No se pudo: ${e.summary}`, status: e.ok ? "ok" : "error" };
          const done = (c: Chip) => ({ ...c, status: chip.status, label: e.ok ? `${c.title ?? e.name} · ${e.summary}` : chip.label });
          return { ...it, chips: has ? it.chips.map((c) => (c.id === e.id ? done(c) : c)) : [...it.chips, chip] };
        });
        break;
      case "pending":
        setItems((all) => [...all.map((i) => (i.kind === "assistant" ? { ...i, streaming: false } : i)), { key: `a${e.action.id}`, kind: "action", action: e.action }]);
        currentRef.current = null;
        break;
      case "action":
        setItems((all) => all.map((i) => (i.kind === "action" && i.action.id === e.id ? { ...i, busy: false, action: { ...i.action, status: e.status, result: e.message } } : i)));
        currentRef.current = null;
        break;
      case "draft":
        openDraft(e.draft_id);
        break;
      case "notice":
        setItems((all) => [...all, { key: nextKey(), kind: "notice", text: e.text, tone: "info" }]);
        currentRef.current = null;
        break;
      case "error":
        setItems((all) => [...all, { key: nextKey(), kind: "notice", text: e.message, tone: "error" }]);
        currentRef.current = null;
        break;
      default:
        break;
    }
  };

  const run = async (fn: (signal: AbortSignal) => Promise<void>) => {
    const ctl = new AbortController();
    abortRef.current = ctl;
    currentRef.current = null;
    setStreaming(true);
    try {
      await fn(ctl.signal);
    } catch (e) {
      if (ctl.signal.aborted) {
        setItems((all) => [...all, { key: nextKey(), kind: "notice", text: "Respuesta detenida.", tone: "info" }]);
      } else {
        setItems((all) => [...all, { key: nextKey(), kind: "notice", text: e instanceof Error ? e.message : "Error de conexión", tone: "error" }]);
      }
    } finally {
      setItems((all) => all.filter((i) => !(i.kind === "assistant" && !i.text && !i.chips.length)).map((i) => (i.kind === "assistant" && i.streaming ? { ...i, streaming: false } : i)));
      if (abortRef.current === ctl) abortRef.current = null;
      currentRef.current = null;
      setStreaming(false);
      inputRef.current?.focus();
    }
  };

  const send = async (raw: string) => {
    const text = raw.trim();
    if (!text || streaming || unavailable) return;
    const ctx = useContextOn ? context : null;
    let id = convId;
    if (!id) {
      try {
        id = (await assistantApi.create(ctx)).conversation.id;
        setConvId(id);
      } catch (e) {
        toast(e instanceof Error ? e.message : "No se pudo empezar la conversación");
        return;
      }
    }
    setInput("");
    setItems((all) => [
      ...all.map((i) => (i.kind === "action" && i.action.status === "pending" ? { ...i, action: { ...i.action, status: "cancelled" as const } } : i)),
      { key: nextKey(), kind: "user", text },
    ]);
    const convIdFinal = id;
    await run((signal) => sendMessage(convIdFinal, text, ctx, onEvent, signal));
  };

  const decide = async (a: PendingAction, decision: "confirm" | "cancel" | "edit") => {
    if (streaming) return;
    setItems((all) => all.map((i) => (i.kind === "action" && i.action.id === a.id ? { ...i, busy: true } : i)));
    await run((signal) => decideAction(a.id, decision, onEvent, signal));
    setItems((all) => all.map((i) => (i.kind === "action" && i.action.id === a.id ? { ...i, busy: false } : i)));
  };

  const stop = () => abortRef.current?.abort();

  const newChat = () => {
    abortRef.current?.abort();
    setConvId(null);
    setItems([]);
    setUseContextOn(true);
    setView("chat");
  };

  const onKeyDown = (e: ReactKeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      void send(input);
    }
  };

  const starter = (s: { text: string; send: boolean }) => {
    if (s.send) void send(s.text);
    else {
      setInput(s.text.replace(" …", " "));
      requestAnimationFrame(() => {
        const el = inputRef.current;
        if (!el) return;
        el.focus();
        const pos = s.text.indexOf(" …") + 1;
        el.setSelectionRange(pos, pos);
      });
    }
  };

  const ctxLabel = context
    ? context.kind === "thread"
      ? "la conversación de correo abierta"
      : `el evento ${context.label ? `«${context.label}»` : "abierto"}`
    : null;

  return (
    <>
      {mobile && <div className="ast-backdrop" aria-hidden="true" onClick={onClose} />}
      <aside className={`ast-panel${mobile ? " mobile" : ""}`} role="dialog" aria-label="Asistente RustMail" ref={panelRef}>
        <header className="ast-head">
          <span className="ast-title">
            <AiIcon size={18} aria-hidden="true" /> Asistente RustMail
          </span>
          <div className="ast-head-actions">
            <button type="button" className={`icon-btn${view === "history" ? " active" : ""}`} aria-label="Historial de conversaciones" title="Historial" onClick={() => setView(view === "history" ? "chat" : "history")}>
              <History size={18} />
            </button>
            <button type="button" className="icon-btn" aria-label="Nueva conversación" title="Nueva conversación" onClick={newChat}>
              <MessageSquarePlus size={18} />
            </button>
            <button type="button" className="icon-btn" aria-label="Cerrar el asistente" title={`Cerrar (${SHORTCUT_LABEL})`} onClick={onClose}>
              <X size={18} />
            </button>
          </div>
        </header>

        {view === "history" ? (
          <HistoryList
            convs={convs}
            current={convId}
            onOpen={(id) => {
              setView("chat");
              void loadConv(id);
            }}
            onChanged={refreshList}
            onDeleted={(id) => {
              if (id === convId) newChat();
              refreshList();
            }}
          />
        ) : (
          <>
            <div className="ast-body" ref={listRef} aria-live="polite">
              {items.length === 0 && !unavailable && (
                <div className="ast-welcome">
                  <div className="ast-welcome-icon" aria-hidden="true">
                    <AiIcon size={26} />
                  </div>
                  <p className="ast-welcome-title">¿En qué te ayudo?</p>
                  <p className="muted small">Busco en tu correo, reviso tu calendario y preparo acciones. Nada se envía ni se cambia sin que lo confirmes.</p>
                  <div className="ast-starters">
                    {STARTERS.map((s) => (
                      <button key={s.text} type="button" className="ast-starter" onClick={() => starter(s)} disabled={!status}>
                        {s.text}
                      </button>
                    ))}
                  </div>
                </div>
              )}
              {items.map((it) => {
                if (it.kind === "user") return <div key={it.key} className="ast-msg user">{it.text}</div>;
                if (it.kind === "notice")
                  return (
                    <div key={it.key} className={`ast-notice ${it.tone}`} role={it.tone === "error" ? "alert" : undefined}>
                      {it.tone === "error" && <AlertTriangle size={14} aria-hidden="true" />} {it.text}
                    </div>
                  );
                if (it.kind === "action")
                  return <ActionCard key={it.key} action={it.action} busy={!!it.busy} disabled={streaming} onDecide={(d) => void decide(it.action, d)} />;
                return (
                  <div key={it.key} className="ast-msg assistant">
                    {it.chips.length > 0 && (
                      <div className="ast-chips">
                        {it.chips.map((c) => (
                          <span key={c.id} className={`ast-chip ${c.status}`}>
                            {c.status === "running" ? <Loader2 size={12} className="ast-spin" aria-hidden="true" /> : c.status === "error" ? <CircleSlash size={12} aria-hidden="true" /> : <Check size={12} aria-hidden="true" />}
                            <span className="ast-chip-text">{c.label}</span>
                          </span>
                        ))}
                      </div>
                    )}
                    {it.text ? <Markdown text={it.text} /> : it.streaming && !it.chips.some((c) => c.status === "running") ? <span className="ast-typing" aria-label="Escribiendo"><i /><i /><i /></span> : null}
                  </div>
                );
              })}
              {streaming && items[items.length - 1]?.kind !== "assistant" && (
                <span className="ast-typing" aria-label="Pensando"><i /><i /><i /></span>
              )}
            </div>

            <form
              className="ast-compose"
              onSubmit={(e) => {
                e.preventDefault();
                void send(input);
              }}
            >
              {unavailable && (
                <div className="ast-unavailable" role="alert">
                  <AlertTriangle size={18} aria-hidden="true" />
                  <div>
                    <strong>El asistente no está disponible.</strong>
                    <div>{unavailable}</div>
                  </div>
                </div>
              )}
              {context && ctxLabel && !unavailable && (
                <div className={`ast-context${useContextOn ? "" : " off"}`}>
                  {context.kind === "thread" ? <Mail size={14} aria-hidden="true" /> : <CalendarDays size={14} aria-hidden="true" />}
                  <span className="ast-context-text">{useContextOn ? `Contexto: ${ctxLabel}` : "Sin contexto"}</span>
                  <button type="button" className="ast-context-btn" onClick={() => setUseContextOn((v) => !v)}>
                    {useContextOn ? "Quitar" : "Usar"}
                  </button>
                </div>
              )}
              <div className="ast-inputrow">
                <textarea
                  ref={inputRef}
                  value={input}
                  onChange={(e) => setInput(e.target.value)}
                  onKeyDown={onKeyDown}
                  placeholder={unavailable ? "Asistente no disponible" : "Pregunta o pide algo…"}
                  aria-label="Mensaje para el asistente"
                  rows={1}
                  maxLength={8000}
                  disabled={!!unavailable}
                />
                {streaming ? (
                  <button type="button" className="ast-send stop" onClick={stop} aria-label="Detener la respuesta" title="Detener">
                    <Square size={16} />
                  </button>
                ) : (
                  <button type="submit" className="ast-send" aria-label="Enviar" title="Enviar (Intro)" disabled={!input.trim() || !!unavailable}>
                    <ArrowUp size={18} />
                  </button>
                )}
              </div>
              <div className="ast-hint muted small">El asistente puede equivocarse. Revisa cada acción antes de confirmarla.</div>
            </form>
          </>
        )}
      </aside>
    </>
  );
}

function ActionCard({ action, busy, disabled, onDecide }: { action: PendingAction; busy: boolean; disabled: boolean; onDecide: (d: "confirm" | "cancel" | "edit") => void }) {
  const p = action.preview;
  const pending = action.status === "pending";
  return (
    <div className={`ast-card${p.danger ? " danger" : ""}${pending ? " pending" : ""}`} role="group" aria-label={`Acción: ${p.title}`}>
      <div className="ast-card-head">
        <span className="ast-card-title">{p.title}</span>
        <span className={`ast-card-status ${action.status}`}>{STATUS_LABEL[action.status] ?? action.status}</span>
      </div>
      {p.fields.length > 0 && (
        <dl className="ast-card-fields">
          {p.fields.map((f, i) => (
            <div key={i} className="ast-card-field">
              <dt>{f.label}</dt>
              <dd>{f.value}</dd>
            </div>
          ))}
        </dl>
      )}
      {p.body && <div className="ast-card-body">{p.body}</div>}
      {pending && p.notes.length > 0 && (
        <ul className="ast-card-notes">
          {p.notes.map((n, i) => (
            <li key={i}>{n}</li>
          ))}
        </ul>
      )}
      {!pending && action.status === "failed" && action.result && <div className="ast-card-result">{action.result}</div>}
      {pending && (
        <div className="ast-card-actions">
          <button type="button" className={`btn small ${p.danger ? "danger-solid" : "primary"}`} disabled={busy || disabled} onClick={() => onDecide("confirm")}>
            {busy ? <Loader2 size={14} className="ast-spin" /> : <Check size={14} />} Confirmar
          </button>
          <button type="button" className="btn small outline" disabled={busy || disabled} onClick={() => onDecide("cancel")}>
            Cancelar
          </button>
          {p.can_edit && (
            <button type="button" className="btn small text" disabled={busy || disabled} onClick={() => onDecide("edit")}>
              <Pencil size={14} /> Editar
            </button>
          )}
        </div>
      )}
    </div>
  );
}

function HistoryList({
  convs, current, onOpen, onChanged, onDeleted,
}: {
  convs: Conversation[] | null;
  current: string | null;
  onOpen: (id: string) => void;
  onChanged: () => void;
  onDeleted: (id: string) => void;
}) {
  const toast = useToast();
  const [editing, setEditing] = useState<string | null>(null);
  const [title, setTitle] = useState("");
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  if (!convs) return <div className="ast-body"><Loader2 className="ast-spin" size={20} aria-label="Cargando" /></div>;
  if (convs.length === 0) return <div className="ast-body"><p className="muted ast-empty">Todavía no tienes conversaciones con el asistente.</p></div>;
  const rename = async (id: string) => {
    try {
      await assistantApi.rename(id, title);
      setEditing(null);
      onChanged();
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo renombrar");
    }
  };
  const remove = async (id: string) => {
    try {
      await assistantApi.remove(id);
      setConfirmDelete(null);
      onDeleted(id);
      toast("Conversación borrada.");
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo borrar");
    }
  };
  return (
    <div className="ast-body ast-history">
      {convs.map((c) => (
        <div key={c.id} className={`ast-hist-row${c.id === current ? " on" : ""}`}>
          {editing === c.id ? (
            <form
              className="ast-hist-edit"
              onSubmit={(e) => {
                e.preventDefault();
                void rename(c.id);
              }}
            >
              <input value={title} onChange={(e) => setTitle(e.target.value)} aria-label="Nuevo título" autoFocus maxLength={80} />
              <button type="submit" className="icon-btn" aria-label="Guardar título"><Check size={16} /></button>
              <button type="button" className="icon-btn" aria-label="Cancelar" onClick={() => setEditing(null)}><X size={16} /></button>
            </form>
          ) : confirmDelete === c.id ? (
            <div className="ast-hist-edit">
              <span className="ast-hist-title">¿Borrar «{c.title}»?</span>
              <button type="button" className="btn small text danger" onClick={() => void remove(c.id)}>Borrar</button>
              <button type="button" className="btn small text" onClick={() => setConfirmDelete(null)}>No</button>
            </div>
          ) : (
            <>
              <button type="button" className="ast-hist-open" onClick={() => onOpen(c.id)}>
                <span className="ast-hist-title">{c.title}</span>
                <span className="ast-hist-meta muted small">
                  {fmtDate(c.updated_at)}
                  {c.pending_actions > 0 && <span className="ast-hist-badge">{c.pending_actions} por confirmar</span>}
                </span>
              </button>
              <button type="button" className="icon-btn" aria-label={`Renombrar «${c.title}»`} title="Renombrar" onClick={() => { setEditing(c.id); setTitle(c.title); }}>
                <Pencil size={16} />
              </button>
              <button type="button" className="icon-btn" aria-label={`Borrar «${c.title}»`} title="Borrar" onClick={() => setConfirmDelete(c.id)}>
                <Trash2 size={16} />
              </button>
            </>
          )}
        </div>
      ))}
    </div>
  );
}
