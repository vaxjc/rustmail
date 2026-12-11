import {
  createContext, forwardRef, useCallback, useContext, useEffect, useImperativeHandle, useMemo, useRef, useState,
  type DragEvent, type KeyboardEvent, type ReactNode,
} from "react";
import { Link, useNavigate } from "react-router-dom";
import {
  Check, ChevronDown, Clock, ExternalLink, FileText, Image as ImageIcon, Maximize2, Minimize2, Minus, Paperclip,
  PenLine, Send, Trash2, Type, Upload as UploadIcon, X,
} from "lucide-react";
import { ApiError, composeApi, type SendDraftResult, type ServerDraft, type Upload } from "../api";
import { isEmail } from "../lib/format";
import { useToast } from "../lib/toast";
import { Dialog, IconButton } from "../lib/ui";
import { initialBody, isBlankHtml, normalizeLegacyMarks, QUOTE_ATTR, replaceSignature, scheduleLabel, SIG_ATTR, sizeLabel, textToHtml } from "./compose/html";
import { RecipientInput } from "./compose/RecipientInput";
import { ManyRecipientsHint } from "./compose/ManyRecipientsHint";
import { RichEditor, type RichEditorHandle } from "./compose/RichEditor";
import { ScheduleDialog } from "./compose/ScheduleDialog";
import { ensureComposeData, getComposeData, refreshComposeData, signatureById, useComposeData } from "./compose/store";
import { useDraftSync, type Draft } from "./compose/useDraftSync";
import { useComposeAi } from "./ai/write/ComposeAi";
import { useComposeSecurity } from "./protected/ComposeSecurity";
import { useVaultCompose } from "../vault/ComposeVault";
import { InsertFromDriveButton } from "../drive/mailIntegration";
import { formatNumber } from "../lib/i18n";
import { t as tGlobal, useT } from "./compose.i18n";

export type { Draft } from "./compose/useDraftSync";

/** Where signatures and templates are managed (Mail settings, Compose tab). */
export const COMPOSE_SETTINGS_PATH = "/mail/settings/redactar";

export const emptyDraft = (): Draft => ({ from: null, to: [], cc: [], bcc: [], subject: "", html: "<div><br></div>", attachments: [] });

/** New draft with the default signature (for new messages or for replies). */
export function newDraft(kind: "new" | "reply", d: Partial<Draft> = {}, quote = ""): Draft {
  const data = getComposeData();
  const sig = signatureById(kind === "new" ? data.prefs.default_signature_new : data.prefs.default_signature_reply);
  return { ...emptyDraft(), html: initialBody(sig?.html ?? null, quote), signatureId: sig?.id ?? null, ...d };
}

export function fromServer(d: ServerDraft): Draft {
  const html = d.html != null ? normalizeLegacyMarks(d.html) : textToHtml(d.text);
  const sigEl = html.includes(SIG_ATTR);
  return {
    id: d.id,
    from: d.from,
    to: d.to,
    cc: d.cc,
    bcc: d.bcc,
    subject: d.subject,
    html,
    replyToMessageId: d.reply_to_message_id ?? undefined,
    attachments: d.attachments,
    signatureId: sigEl ? undefined : null,
  };
}

type WinState = "normal" | "min" | "max";
type Win = { key: number; draft: Draft; state: WinState; kind: "new" | "reply" };

type ComposeCtxValue = {
  /** Opens a window. Without a body, with the signature for new messages. */
  open: (d?: Partial<Draft>, kind?: "new" | "reply") => void;
  /** Opens a saved draft (from Drafts, when undoing a send…). */
  openDraft: (id: string) => Promise<void>;
  /** After sending: notice with "Undo" or "View message". */
  afterSend: (r: SendDraftResult) => void;
};

const ComposeCtx = createContext<ComposeCtxValue | null>(null);

export function ComposeProvider({ children }: { children: ReactNode }) {
  const [wins, setWins] = useState<Win[]>([]);
  const toast = useToast();
  const navigate = useNavigate();
  const sentTimers = useRef(new Map<string, number>());

  useEffect(() => {
    void ensureComposeData();
  }, []);

  const addWin = useCallback((draft: Draft, kind: "new" | "reply") => {
    setWins((w) => {
      if (draft.id && w.some((x) => x.draft.id === draft.id)) {
        return w.map((x) => (x.draft.id === draft.id ? { ...x, state: "normal" } : x));
      }
      // At most 3 windows: the oldest one is closed (its draft is already saved).
      const next = [...w.map((x) => ({ ...x, state: x.state === "max" ? ("normal" as const) : x.state })), { key: Date.now() + Math.random(), draft, state: "normal" as const, kind }];
      return next.slice(-3);
    });
  }, []);

  const open = useCallback(
    (d?: Partial<Draft>, kind: "new" | "reply" = "new") => {
      if (d?.html !== undefined) {
        addWin({ ...emptyDraft(), ...d }, kind);
        return;
      }
      void ensureComposeData().then(() => addWin(newDraft(kind, d ?? {}), kind));
    },
    [addWin],
  );

  const openDraft = useCallback(
    async (id: string) => {
      try {
        const r = await composeApi.draft(id);
        if (r.draft.status !== "draft") {
          toast(tGlobal("draft.scheduledCantEdit"));
          return;
        }
        addWin(fromServer(r.draft), r.draft.reply_to_message_id ? "reply" : "new");
      } catch (e) {
        toast(e instanceof Error ? e.message : tGlobal("draft.openFailed"));
      }
    },
    [addWin, toast],
  );

  // The RustMail Assistant asks to open a draft in Compose ("Edit" on a send card).
  useEffect(() => {
    const pendingId = sessionStorage.getItem("rustmail.openDraft");
    if (pendingId) {
      sessionStorage.removeItem("rustmail.openDraft");
      void openDraft(pendingId);
    }
    const onOpen = (e: Event) => {
      const id = (e as CustomEvent<{ id?: string }>).detail?.id;
      if (id) void openDraft(id);
    };
    window.addEventListener("rustmail:open-draft", onOpen);
    return () => window.removeEventListener("rustmail:open-draft", onOpen);
  }, [openDraft]);

  const undo = useCallback(
    async (id: string) => {
      const t = sentTimers.current.get(id);
      if (t) window.clearTimeout(t);
      sentTimers.current.delete(id);
      try {
        await composeApi.cancelDraft(id);
        await openDraft(id);
        toast(tGlobal("send.undone"));
      } catch (e) {
        toast(e instanceof ApiError && e.status === 409 ? tGlobal("send.tooLate") : e instanceof Error ? e.message : tGlobal("send.undoFailed"));
      }
    },
    [openDraft, toast],
  );

  const afterSend = useCallback(
    (r: SendDraftResult) => {
      if (r.status === "sent") {
        toast(tGlobal("send.sent"), { label: tGlobal("send.viewMessage"), run: () => navigate(`/mail/sent/${r.thread_id}`) });
        return;
      }
      if (r.schedule_kind === "later") {
        toast(tGlobal("send.scheduledFor", { when: scheduleLabel(r.send_at) }), { label: tGlobal("send.undo"), run: () => void undo(r.draft_id) }, { duration: 8000 });
        return;
      }
      const ms = Math.max(1000, r.send_at * 1000 - Date.now());
      toast(tGlobal("send.sending"), { label: tGlobal("send.undo"), run: () => void undo(r.draft_id) }, { duration: ms });
      sentTimers.current.set(
        r.draft_id,
        window.setTimeout(() => {
          sentTimers.current.delete(r.draft_id);
          toast(tGlobal("send.sent"));
        }, ms + 600),
      );
    },
    [navigate, toast, undo],
  );

  const close = (key: number) => setWins((w) => w.filter((x) => x.key !== key));
  const setState = (key: number, state: WinState) => setWins((w) => w.map((x) => (x.key === key ? { ...x, state } : x)));
  const setDraft = (key: number, draft: Draft) => setWins((w) => w.map((x) => (x.key === key ? { ...x, draft } : x)));
  const value = useMemo(() => ({ open, openDraft, afterSend }), [open, openDraft, afterSend]);

  return (
    <ComposeCtx.Provider value={value}>
      {children}
      {wins.some((w) => w.state === "max") && <div className="cmp-backdrop" onClick={() => setWins((w) => w.map((x) => (x.state === "max" ? { ...x, state: "normal" } : x)))} />}
      <div className="compose-dock">
        {wins.map((w) => (
          <ComposeWindow
            key={w.key}
            win={w}
            onDraft={(d) => setDraft(w.key, d)}
            onClose={() => close(w.key)}
            onState={(s) => setState(w.key, s)}
          />
        ))}
      </div>
    </ComposeCtx.Provider>
  );
}

export function useCompose() {
  const v = useContext(ComposeCtx);
  if (!v) throw new Error("useCompose must be used inside ComposeProvider");
  return v;
}

export type ComposeFormHandle = { saveAndClose: () => Promise<void> };

function ComposeWindow({ win, onDraft, onClose, onState }: { win: Win; onDraft: (d: Draft) => void; onClose: () => void; onState: (s: WinState) => void }) {
  const t = useT();
  const form = useRef<ComposeFormHandle>(null);
  const title = win.draft.subject.trim() || t("win.newMessage");
  const min = win.state === "min";
  const close = () => void form.current?.saveAndClose();
  return (
    <div
      className={`compose-win cmp-win${win.state === "max" ? " max" : ""}${min ? " min" : ""}`}
      role="dialog"
      aria-label={title}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.defaultPrevented) return;
        e.preventDefault();
        if (win.state === "max") onState("normal");
        else close();
      }}
    >
      <div className="compose-head" onClick={() => onState(min ? "normal" : "min")}>
        <span>{title}</span>
        <span className="compose-head-actions" onClick={(e) => e.stopPropagation()}>
          <IconButton label={min ? t("win.restore") : t("win.minimize")} onClick={() => onState(min ? "normal" : "min")}>
            {min ? <Maximize2 size={14} /> : <Minus size={16} />}
          </IconButton>
          {!min && (
            <IconButton className="desktop-only" label={win.state === "max" ? t("win.exitFullscreen") : t("win.fullscreen")} onClick={() => onState(win.state === "max" ? "normal" : "max")}>
              {win.state === "max" ? <Minimize2 size={14} /> : <Maximize2 size={14} />}
            </IconButton>
          )}
          <IconButton label={t("win.saveClose")} onClick={close}>
            <X size={16} />
          </IconButton>
        </span>
      </div>
      <div className="cmp-win-body" hidden={min}>
        <ComposeForm ref={form} draft={win.draft} onChange={onDraft} onDone={onClose} showSubject autoFocus />
      </div>
    </div>
  );
}

type Pending = { key: number; name: string; size: number; progress: number; abort: AbortController };

/** Form shared by the floating window and inline replies. */
export const ComposeForm = forwardRef<
  ComposeFormHandle,
  {
    draft: Draft;
    onChange: (d: Draft) => void;
    /** Sent, discarded or saved and closed. */
    onDone: (reason: "sent" | "discarded" | "closed") => void;
    showSubject: boolean;
    autoFocus?: boolean;
    /** Inline reply → floating window. */
    onPopOut?: (d: Draft) => void;
  }
>(function ComposeForm({ draft, onChange, onDone, showSubject, autoFocus, onPopOut }, ref) {
  const toast = useToast();
  const t = useT();
  const ctx = useContext(ComposeCtx);
  const data = useComposeData();
  const editor = useRef<RichEditorHandle>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const latest = useRef(draft);
  latest.current = draft;
  const sync = useDraftSync(draft, (id) => onChange({ ...latest.current, id }));
  const [showCc, setShowCc] = useState(draft.cc.length > 0);
  const [showBcc, setShowBcc] = useState(draft.bcc.length > 0);
  const [showFormat, setShowFormat] = useState(() => !window.matchMedia("(max-width: 760px)").matches);
  const [sending, setSending] = useState(false);
  const [pending, setPending] = useState<Pending[]>([]);
  const [menu, setMenu] = useState<null | "send" | "sig" | "tpl">(null);
  const [schedule, setSchedule] = useState(false);
  const [saveTpl, setSaveTpl] = useState(false);
  const [dragging, setDragging] = useState(false);
  const footRef = useRef<HTMLDivElement>(null);

  const set = (patch: Partial<Draft>) => {
    const next = { ...latest.current, ...patch, id: latest.current.id ?? sync.id() };
    latest.current = next;
    onChange(next);
  };
  // AI for writing: button in the footer and panel under the body (see ai/write/ComposeAi.tsx).
  const ai = useComposeAi({ editor, getDraft: () => latest.current, set, showSubject });

  // Menus: closed with a click outside or Esc.
  useEffect(() => {
    if (!menu) return;
    const onDown = (e: MouseEvent) => {
      if (!footRef.current?.contains(e.target as Node)) setMenu(null);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [menu]);

  const identities = data.identities;
  const fromValue = draft.from ?? identities.find((i) => i.primary)?.email ?? "";
  // Expiry, password protection and random aliases (see protected/ComposeSecurity.tsx).
  const sec = useComposeSecurity({ draft, getDraft: () => latest.current, set, identities, editor });
  // End-to-end encryption with OpenPGP (see vault/ComposeVault.tsx).
  const e2ee = useVaultCompose({ draft, from: fromValue, identities });

  // ---- Attachments ----
  const attach = useCallback(
    (files: File[]) => {
      for (const file of files) {
        const p: Pending = { key: Date.now() + Math.random(), name: file.name || tGlobal("att.fallbackName"), size: file.size, progress: 0, abort: new AbortController() };
        setPending((x) => [...x, p]);
        composeApi
          .upload(file, (f) => setPending((x) => x.map((y) => (y.key === p.key ? { ...y, progress: f } : y))), p.abort.signal)
          .then((up) => set({ attachments: [...latest.current.attachments, up] }))
          .catch((e) => {
            if (!p.abort.signal.aborted) toast(tGlobal("att.failed", { name: p.name, error: e instanceof Error ? e.message : tGlobal("att.unknownError") }));
          })
          .finally(() => setPending((x) => x.filter((y) => y.key !== p.key)));
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [toast],
  );

  const removeAttachment = (a: Upload) => {
    set({ attachments: latest.current.attachments.filter((x) => x.id !== a.id) });
    // If it wasn't in a saved draft, nothing references it: delete it.
    if (!sync.id()) void composeApi.deleteUpload(a.id).catch(() => {});
  };

  // ---- Signature ----
  const currentSig = draft.signatureId;
  const pickSignature = (id: string | null) => {
    setMenu(null);
    const sig = signatureById(id);
    const html = replaceSignature(editor.current?.getHtml() ?? latest.current.html, sig?.html ?? null);
    editor.current?.setHtml(html);
    set({ html, signatureId: sig?.id ?? null });
  };

  // ---- Templates ----
  const insertTemplate = (id: string) => {
    setMenu(null);
    const tpl = data.templates.find((x) => x.id === id);
    if (!tpl) return;
    editor.current?.insertHtml(tpl.html);
    const html = editor.current?.getHtml() ?? latest.current.html;
    set({ html, subject: latest.current.subject.trim() ? latest.current.subject : tpl.subject });
  };

  // ---- Send ----
  const checkBeforeSend = (): boolean => {
    const d = latest.current;
    const all = [...d.to, ...d.cc, ...d.bcc];
    if (!all.length) {
      toast(t("send.needRecipient"));
      return false;
    }
    const bad = all.find((a) => !isEmail(a));
    if (bad) {
      toast(t("send.badAddress", { address: bad }));
      return false;
    }
    if (pending.length) {
      toast(t("send.waitUploads"));
      return false;
    }
    const body = d.html.replace(new RegExp(`<div ${SIG_ATTR}[\\s\\S]*$`), "");
    if (!d.subject.trim() && isBlankHtml(body) && !confirm(t("send.confirmEmpty"))) return false;
    if (!d.subject.trim() && !isBlankHtml(body) && !confirm(t("send.confirmNoSubject"))) return false;
    return true;
  };

  const send = async (sendAt?: number) => {
    if (sending || !checkBeforeSend()) return;
    setSending(true);
    setMenu(null);
    try {
      const html = editor.current?.getHtml();
      if (html !== undefined && html !== latest.current.html) set({ html });
      if (e2ee.active) {
        // Encrypted and sent from the browser; the draft (in clear on the server) is deleted.
        await e2ee.send(latest.current, html ?? latest.current.html);
        await sync.discard().catch(() => {});
        onDone("sent");
        toast(t("send.encryptedSent"));
        return;
      }
      const id = await sync.flush(true);
      await sec.beforeSend(id);
      const r = await composeApi.sendDraft(id, sendAt ? { send_at: sendAt } : {});
      sync.markClosed();
      onDone("sent");
      ctx?.afterSend(r);
    } catch (e) {
      toast(e instanceof Error ? t("send.failedWith", { error: e.message }) : t("send.failed"));
    } finally {
      setSending(false);
    }
  };

  const discard = async () => {
    pending.forEach((p) => p.abort.abort());
    const had = !!sync.id();
    await sync.discard();
    onDone("discarded");
    if (had) toast(t("draft.discarded"));
  };

  const saveAndClose = async () => {
    pending.forEach((p) => p.abort.abort());
    const wasDirty = sync.dirty;
    try {
      await sync.flush();
    } catch {
      toast(t("draft.saveFailed"));
      return;
    }
    sync.markClosed();
    onDone("closed");
    if (wasDirty || sync.id()) toast(t("draft.savedToDrafts"));
  };

  useImperativeHandle(ref, () => ({ saveAndClose }));

  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
      e.preventDefault();
      void send();
    } else if (e.key === "Escape" && menu) {
      e.preventDefault();
      setMenu(null);
    }
  };

  const onDrop = (e: DragEvent) => {
    if (!e.dataTransfer.types.includes("Files")) return;
    e.preventDefault();
    setDragging(false);
    attach([...e.dataTransfer.files]);
  };

  const statusText =
    sync.status === "saving" ? t("action.saving") : sync.status === "saved" ? t("draft.statusSaved") : sync.status === "error" ? t("draft.statusError") : "";
  const sigLabel = currentSig === undefined ? t("sig.label") : (signatureById(currentSig)?.name ?? t("sig.none"));

  return (
    <div
      className={`compose-form cmp-form${dragging ? " dragging" : ""}`}
      onKeyDown={keys}
      onDragEnter={(e) => e.dataTransfer.types.includes("Files") && setDragging(true)}
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes("Files")) {
          e.preventDefault();
          e.dataTransfer.dropEffect = "copy";
        }
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node)) setDragging(false);
      }}
      onDrop={onDrop}
    >
      {(identities.length > 1 || sec.aliasesOn) && (
        <div className="compose-row">
          <label className="compose-label" htmlFor={`from-${draft.id ?? "nuevo"}`}>
            {t("field.from")}
          </label>
          <select id={`from-${draft.id ?? "nuevo"}`} className="cmp-from" value={fromValue} onChange={(e) => set({ from: e.target.value })}>
            {identities.map((i) => (
              <option key={i.email} value={i.email}>
                {i.hidden ? t("field.hiddenAlias") : i.name} &lt;{i.email}&gt;
              </option>
            ))}
          </select>
          {sec.aliasButton}
        </div>
      )}
      <div className="compose-row">
        <span className="compose-label">{t("field.to")}</span>
        <RecipientInput label={t("field.to")} value={draft.to} onChange={(v) => set({ to: v })} autoFocus={autoFocus && !draft.to.length} />
        <span className="cmp-ccbtns">
          {!showCc && (
            <button type="button" className="btn text small" onClick={() => setShowCc(true)} aria-label={t("field.addCc")}>
              {t("field.cc")}
            </button>
          )}
          {!showBcc && (
            <button type="button" className="btn text small" onClick={() => setShowBcc(true)} aria-label={t("field.addBcc")}>
              {t("field.bcc")}
            </button>
          )}
        </span>
      </div>
      {showCc && (
        <div className="compose-row">
          <span className="compose-label">{t("field.cc")}</span>
          <RecipientInput label={t("field.cc")} value={draft.cc} onChange={(v) => set({ cc: v })} autoFocus={!draft.cc.length} />
        </div>
      )}
      {/* More than 5 visible addresses: suggestion (non-blocking) to move them to Bcc. */}
      <ManyRecipientsHint draft={draft} set={set} onShowBcc={() => setShowBcc(true)} />
      {showBcc && (
        <div className="compose-row">
          <span className="compose-label">{t("field.bcc")}</span>
          <RecipientInput label={t("field.bcc")} value={draft.bcc} onChange={(v) => set({ bcc: v })} />
        </div>
      )}
      {showSubject && (
        <div className="compose-row">
          <input className="compose-subject" placeholder={t("field.subject")} aria-label={t("field.subject")} value={draft.subject} maxLength={998} onChange={(e) => set({ subject: e.target.value })} />
        </div>
      )}
      <div className="cmp-body">
        <RichEditor
          ref={editor}
          initialHtml={draft.html}
          onChange={(html) => html !== latest.current.html && set({ html })}
          onFiles={attach}
          showToolbar={showFormat}
          label={t("field.body")}
          autoFocus={autoFocus && draft.to.length > 0}
        />
        {(draft.attachments.length > 0 || pending.length > 0) && (
          <ul className="cmp-atts" aria-label={t("att.list")}>
            {draft.attachments.map((a) => (
              <li key={a.id} className="cmp-att">
                {a.content_type.startsWith("image/") ? <ImageIcon size={16} /> : <FileText size={16} />}
                <a className="cmp-att-name" href={composeApi.uploadUrl(a.id)} target="_blank" rel="noreferrer" title={a.filename}>
                  {a.filename}
                </a>
                <span className="cmp-att-size">{sizeLabel(a.size)}</span>
                <button type="button" className="cmp-att-x" aria-label={t("att.remove", { name: a.filename })} onClick={() => removeAttachment(a)}>
                  <X size={14} />
                </button>
              </li>
            ))}
            {pending.map((p) => (
              <li key={p.key} className="cmp-att uploading" aria-busy="true">
                <UploadIcon size={16} />
                <span className="cmp-att-name" title={p.name}>
                  {p.name}
                </span>
                <span className="cmp-att-size">{formatNumber(p.progress, { style: "percent", maximumFractionDigits: 0 })}</span>
                <button type="button" className="cmp-att-x" aria-label={t("att.cancelUpload", { name: p.name })} onClick={() => p.abort.abort()}>
                  <X size={14} />
                </button>
                <span className="cmp-att-bar" style={{ width: `${Math.round(p.progress * 100)}%` }} />
              </li>
            ))}
          </ul>
        )}
        {dragging && (
          <div className="cmp-drop" aria-hidden="true">
            <Paperclip size={22} /> {t("att.drop")}
          </div>
        )}
      </div>
      {ai.panel}
      {sec.panel}
      {e2ee.panel}
      <div className="compose-foot cmp-foot" ref={footRef}>
        <div className="cmp-send">
          <button type="button" className="btn primary cmp-send-main" onClick={() => void send()} disabled={sending} title={t("send.title")}>
            <Send size={16} /> {sending ? t("send.sending") : t("send.button")}
          </button>
          <button
            type="button"
            className="btn primary cmp-send-more"
            aria-label={t("send.more")}
            aria-haspopup="menu"
            aria-expanded={menu === "send"}
            disabled={sending}
            onClick={() => setMenu(menu === "send" ? null : "send")}
          >
            <ChevronDown size={16} />
          </button>
          {menu === "send" && (
            <div className="cmp-menu" role="menu">
              <button type="button" role="menuitem" className="menu-item" onClick={() => (setMenu(null), setSchedule(true))}>
                <Clock size={16} /> {t("send.schedule")}
              </button>
            </div>
          )}
        </div>
        <IconButton label={showFormat ? t("format.hide") : t("format.show")} active={showFormat} onClick={() => setShowFormat((v) => !v)}>
          <Type size={18} />
        </IconButton>
        <IconButton label={t("att.attachFiles")} onClick={() => fileInput.current?.click()}>
          <Paperclip size={18} />
        </IconButton>
        {/* RustMail Drive: attach a copy or insert the link. */}
        <InsertFromDriveButton
          onAttach={(up) => set({ attachments: [...latest.current.attachments, up] })}
          onInsertHtml={(html) => {
            editor.current?.insertHtml(html);
            set({ html: editor.current?.getHtml() ?? latest.current.html });
          }}
        />
        <input
          ref={fileInput}
          type="file"
          multiple
          hidden
          aria-hidden="true"
          tabIndex={-1}
          onChange={(e) => {
            attach([...(e.target.files ?? [])]);
            e.target.value = "";
          }}
        />
        <div className="cmp-pop">
          <IconButton label={t("sig.insert", { name: sigLabel })} active={menu === "sig"} onClick={() => setMenu(menu === "sig" ? null : "sig")}>
            <PenLine size={18} />
          </IconButton>
          {menu === "sig" && (
            <div className="cmp-menu" role="menu" aria-label={t("sig.label")}>
              <div className="menu-title">{t("sig.label")}</div>
              <button type="button" role="menuitemradio" aria-checked={currentSig === null} className="menu-item" onClick={() => pickSignature(null)}>
                <span className="cmp-check">{currentSig === null && <Check size={16} />}</span> {t("sig.none")}
              </button>
              {data.signatures.map((s) => (
                <button key={s.id} type="button" role="menuitemradio" aria-checked={currentSig === s.id} className="menu-item" onClick={() => pickSignature(s.id)}>
                  <span className="cmp-check">{currentSig === s.id && <Check size={16} />}</span> <span className="cmp-ellipsis">{s.name}</span>
                </button>
              ))}
              <Link className="menu-item cmp-menu-link" to={COMPOSE_SETTINGS_PATH} role="menuitem">
                <span className="cmp-check" /> {t("sig.manage")}
              </Link>
            </div>
          )}
        </div>
        <div className="cmp-pop">
          <IconButton label={t("tpl.label")} active={menu === "tpl"} onClick={() => setMenu(menu === "tpl" ? null : "tpl")}>
            <FileText size={18} />
          </IconButton>
          {menu === "tpl" && (
            <div className="cmp-menu" role="menu" aria-label={t("tpl.label")}>
              <div className="menu-title">{t("tpl.insert")}</div>
              {data.templates.length === 0 && <div className="cmp-menu-empty">{t("tpl.none")}</div>}
              {data.templates.map((tpl) => (
                <button key={tpl.id} type="button" role="menuitem" className="menu-item" onClick={() => insertTemplate(tpl.id)}>
                  <span className="cmp-ellipsis">{tpl.name}</span>
                </button>
              ))}
              <div className="cmp-menu-sep" />
              <button type="button" role="menuitem" className="menu-item" onClick={() => (setMenu(null), setSaveTpl(true))}>
                {t("tpl.saveAs")}
              </button>
              <Link className="menu-item cmp-menu-link" to={COMPOSE_SETTINGS_PATH} role="menuitem">
                {t("tpl.manage")}
              </Link>
            </div>
          )}
        </div>
        {ai.button}
        {sec.button}
        {onPopOut && (
          <IconButton
            label={t("draft.popOut")}
            onClick={async () => {
              const id = await sync.flush(true).catch(() => "");
              sync.markClosed();
              onPopOut({ ...latest.current, id: id || latest.current.id, html: editor.current?.getHtml() ?? latest.current.html });
            }}
          >
            <ExternalLink size={18} />
          </IconButton>
        )}
        <span className="grow" />
        <span className="cmp-status" aria-live="polite">
          {statusText}
        </span>
        <IconButton label={t("draft.discard")} onClick={() => void discard()}>
          <Trash2 size={18} />
        </IconButton>
      </div>
      {schedule && (
        <ScheduleDialog
          onClose={() => setSchedule(false)}
          onPick={(at) => {
            setSchedule(false);
            void send(at);
          }}
        />
      )}
      {saveTpl && <SaveTemplateDialog draft={latest.current} onClose={() => setSaveTpl(false)} />}
    </div>
  );
});

/** The body without signature or quote: what is saved as a template. */
function bodyWithoutExtras(html: string): string {
  const doc = new DOMParser().parseFromString(`<body>${html}</body>`, "text/html");
  doc.body.querySelectorAll(`[${SIG_ATTR}], [${QUOTE_ATTR}]`).forEach((n) => n.remove());
  return doc.body.innerHTML.replace(/(<div><br><\/div>)+$/, "");
}

function SaveTemplateDialog({ draft, onClose }: { draft: Draft; onClose: () => void }) {
  const toast = useToast();
  const t = useT();
  const [name, setName] = useState(draft.subject.replace(/^(re|fwd?|rv):\s*/i, "").slice(0, 80));
  const [err, setErr] = useState<string | null>(null);
  const save = async () => {
    try {
      await composeApi.createTemplate({ name: name.trim(), subject: draft.subject, html: bodyWithoutExtras(draft.html) });
      await refreshComposeData();
      toast(t("tpl.saved"));
      onClose();
    } catch (e) {
      setErr(e instanceof Error ? e.message : t("draft.statusError"));
    }
  };
  return (
    <Dialog
      title={t("tpl.dialogTitle")}
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={!name.trim()} onClick={() => void save()}>
            {t("action.save")}
          </button>
        </>
      }
    >
      <label className="field">
        <span>{t("tpl.name")}</span>
        <input value={name} maxLength={80} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && name.trim() && void save()} />
      </label>
      <p className="muted small">{t("tpl.hint")}</p>
      {err && <p className="form-error">{err}</p>}
    </Dialog>
  );
}
