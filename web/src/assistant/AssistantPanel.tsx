import { AiIcon } from "../lib/AiIcon";
// RustMail Assistant side panel (full-screen sheet on mobile): chat with live response,
// tool steps, action cards awaiting confirmation, conversation history and a stop button.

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
import { formatTime, intlLocale } from "../lib/i18n";
import { t as tr, useT } from "./i18n";

type Chip = { id: string; name: string; label: string; status: string; title?: string };
type Item =
  | { key: string; kind: "user"; text: string }
  | { key: string; kind: "assistant"; text: string; chips: Chip[]; streaming?: boolean }
  | { key: string; kind: "action"; action: PendingAction; busy?: boolean }
  | { key: string; kind: "notice"; text: string; tone: "info" | "error" };

const STARTERS = [
  { key: "starter.today", send: true },
  { key: "starter.unread", send: true },
  { key: "starter.meeting", send: false },
  { key: "starter.reply", send: false },
  { key: "starter.filter", send: false },
] as const;

let seq = 0;
const nextKey = () => `k${++seq}`;

const STATUS_KEY = {
  pending: "action.status.pending",
  running: "action.status.running",
  done: "action.status.done",
  failed: "action.status.failed",
  cancelled: "action.status.cancelled",
  edited: "action.status.edited",
} as const;

function fmtDate(t: number) {
  const d = new Date(t * 1000);
  const today = new Date();
  return d.toDateString() === today.toDateString()
    ? formatTime(d)
    : d.toLocaleDateString(intlLocale(), { day: "numeric", month: "short" });
}

/** Saved history → chat items (steps from the same response are grouped). */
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
  const t = useT();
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
    status && (!status.available ? status.reason || t("unavailable.ai") : !status.features.assistant ? t("unavailable.disabled") : null);

  useEffect(() => {
    assistantApi
      .status()
      .then(setStatus)
      .catch((e) => setStatus({ available: false, reason: e instanceof Error ? e.message : tr("unavailable.checkFailed"), features: { writing: false, triage: false, digest: false, assistant: false, meetings: false } }));
  }, []);

  // Conversation remembered in this tab.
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
      } else toast(e instanceof Error ? e.message : tr("error.openConversation"));
    }
  }, [toast]);

  useEffect(() => {
    if (convId) void loadConv(convId);
    // Only when the panel opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    inputRef.current?.focus();
  }, [view]);

  // Esc closes; on unmount the response in progress is stopped.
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
          const chip = { id: e.id, name: e.name, label: e.ok ? e.summary : tr("tool.failed", { summary: e.summary }), status: e.ok ? "ok" : "error" };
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
        setItems((all) => [...all, { key: nextKey(), kind: "notice", text: tr("notice.stopped"), tone: "info" }]);
      } else {
        setItems((all) => [...all, { key: nextKey(), kind: "notice", text: e instanceof Error ? e.message : tr("error.connection"), tone: "error" }]);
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
        toast(e instanceof Error ? e.message : tr("error.startConversation"));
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

  const starter = (s: (typeof STARTERS)[number]) => {
    const text = t(s.key);
    if (s.send) void send(text);
    else {
      setInput(text.replace(" …", " "));
      requestAnimationFrame(() => {
        const el = inputRef.current;
        if (!el) return;
        el.focus();
        const pos = text.indexOf(" …") + 1;
        el.setSelectionRange(pos, pos);
      });
    }
  };

  const ctxLabel = context
    ? context.kind === "thread"
      ? t("context.thread")
      : context.label
        ? t("context.eventNamed", { label: context.label })
        : t("context.eventOpen")
    : null;

  return (
    <>
      {mobile && <div className="ast-backdrop" aria-hidden="true" onClick={onClose} />}
      <aside className={`ast-panel${mobile ? " mobile" : ""}`} role="dialog" aria-label={t("name")} ref={panelRef}>
        <header className="ast-head">
          <span className="ast-title">
            <AiIcon size={18} aria-hidden="true" /> {t("name")}
          </span>
          <div className="ast-head-actions">
            <button type="button" className={`icon-btn${view === "history" ? " active" : ""}`} aria-label={t("head.history")} title={t("head.historyTitle")} onClick={() => setView(view === "history" ? "chat" : "history")}>
              <History size={18} />
            </button>
            <button type="button" className="icon-btn" aria-label={t("head.new")} title={t("head.new")} onClick={newChat}>
              <MessageSquarePlus size={18} />
            </button>
            <button type="button" className="icon-btn" aria-label={t("head.close")} title={t("head.closeTitle", { shortcut: SHORTCUT_LABEL })} onClick={onClose}>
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
                  <p className="ast-welcome-title">{t("welcome.title")}</p>
                  <p className="muted small">{t("welcome.text")}</p>
                  <div className="ast-starters">
                    {STARTERS.map((s) => (
                      <button key={s.key} type="button" className="ast-starter" onClick={() => starter(s)} disabled={!status}>
                        {t(s.key)}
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
                    {it.text ? <Markdown text={it.text} /> : it.streaming && !it.chips.some((c) => c.status === "running") ? <span className="ast-typing" aria-label={t("typing")}><i /><i /><i /></span> : null}
                  </div>
                );
              })}
              {streaming && items[items.length - 1]?.kind !== "assistant" && (
                <span className="ast-typing" aria-label={t("thinking")}><i /><i /><i /></span>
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
                    <strong>{t("unavailable.title")}</strong>
                    <div>{unavailable}</div>
                  </div>
                </div>
              )}
              {context && ctxLabel && !unavailable && (
                <div className={`ast-context${useContextOn ? "" : " off"}`}>
                  {context.kind === "thread" ? <Mail size={14} aria-hidden="true" /> : <CalendarDays size={14} aria-hidden="true" />}
                  <span className="ast-context-text">{useContextOn ? t("context.on", { label: ctxLabel }) : t("context.off")}</span>
                  <button type="button" className="ast-context-btn" onClick={() => setUseContextOn((v) => !v)}>
                    {useContextOn ? t("context.remove") : t("context.use")}
                  </button>
                </div>
              )}
              <div className="ast-inputrow">
                <textarea
                  ref={inputRef}
                  value={input}
                  onChange={(e) => setInput(e.target.value)}
                  onKeyDown={onKeyDown}
                  placeholder={unavailable ? t("unavailable.placeholder") : t("input.placeholder")}
                  aria-label={t("input.label")}
                  rows={1}
                  maxLength={8000}
                  disabled={!!unavailable}
                />
                {streaming ? (
                  <button type="button" className="ast-send stop" onClick={stop} aria-label={t("send.stop")} title={t("send.stopTitle")}>
                    <Square size={16} />
                  </button>
                ) : (
                  <button type="submit" className="ast-send" aria-label={t("send.label")} title={t("send.title")} disabled={!input.trim() || !!unavailable}>
                    <ArrowUp size={18} />
                  </button>
                )}
              </div>
              <div className="ast-hint muted small">{t("disclaimer")}</div>
            </form>
          </>
        )}
      </aside>
    </>
  );
}

function ActionCard({ action, busy, disabled, onDecide }: { action: PendingAction; busy: boolean; disabled: boolean; onDecide: (d: "confirm" | "cancel" | "edit") => void }) {
  const t = useT();
  const p = action.preview;
  const pending = action.status === "pending";
  return (
    <div className={`ast-card${p.danger ? " danger" : ""}${pending ? " pending" : ""}`} role="group" aria-label={t("action.label", { title: p.title })}>
      <div className="ast-card-head">
        <span className="ast-card-title">{p.title}</span>
        <span className={`ast-card-status ${action.status}`}>{action.status in STATUS_KEY ? t(STATUS_KEY[action.status]) : action.status}</span>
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
            {busy ? <Loader2 size={14} className="ast-spin" /> : <Check size={14} />} {t("action.confirm")}
          </button>
          <button type="button" className="btn small outline" disabled={busy || disabled} onClick={() => onDecide("cancel")}>
            {t("action.cancel")}
          </button>
          {p.can_edit && (
            <button type="button" className="btn small text" disabled={busy || disabled} onClick={() => onDecide("edit")}>
              <Pencil size={14} /> {t("action.edit")}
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
  const t = useT();
  const toast = useToast();
  const [editing, setEditing] = useState<string | null>(null);
  const [title, setTitle] = useState("");
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  if (!convs) return <div className="ast-body"><Loader2 className="ast-spin" size={20} aria-label={t("state.loading")} /></div>;
  if (convs.length === 0) return <div className="ast-body"><p className="muted ast-empty">{t("history.empty")}</p></div>;
  const rename = async (id: string) => {
    try {
      await assistantApi.rename(id, title);
      setEditing(null);
      onChanged();
    } catch (e) {
      toast(e instanceof Error ? e.message : t("error.rename"));
    }
  };
  const remove = async (id: string) => {
    try {
      await assistantApi.remove(id);
      setConfirmDelete(null);
      onDeleted(id);
      toast(t("history.deleted"));
    } catch (e) {
      toast(e instanceof Error ? e.message : t("error.delete"));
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
              <input value={title} onChange={(e) => setTitle(e.target.value)} aria-label={t("history.newTitle")} autoFocus maxLength={80} />
              <button type="submit" className="icon-btn" aria-label={t("history.saveTitle")}><Check size={16} /></button>
              <button type="button" className="icon-btn" aria-label={t("action.cancel")} onClick={() => setEditing(null)}><X size={16} /></button>
            </form>
          ) : confirmDelete === c.id ? (
            <div className="ast-hist-edit">
              <span className="ast-hist-title">{t("history.deleteConfirm", { title: c.title })}</span>
              <button type="button" className="btn small text danger" onClick={() => void remove(c.id)}>{t("history.delete")}</button>
              <button type="button" className="btn small text" onClick={() => setConfirmDelete(null)}>{t("word.no")}</button>
            </div>
          ) : (
            <>
              <button type="button" className="ast-hist-open" onClick={() => onOpen(c.id)}>
                <span className="ast-hist-title">{c.title}</span>
                <span className="ast-hist-meta muted small">
                  {fmtDate(c.updated_at)}
                  {c.pending_actions > 0 && <span className="ast-hist-badge">{t("history.pending", { count: c.pending_actions })}</span>}
                </span>
              </button>
              <button type="button" className="icon-btn" aria-label={t("history.renameLabel", { title: c.title })} title={t("history.rename")} onClick={() => { setEditing(c.id); setTitle(c.title); }}>
                <Pencil size={16} />
              </button>
              <button type="button" className="icon-btn" aria-label={t("history.deleteLabel", { title: c.title })} title={t("history.delete")} onClick={() => setConfirmDelete(c.id)}>
                <Trash2 size={16} />
              </button>
            </>
          )}
        </div>
      ))}
    </div>
  );
}
