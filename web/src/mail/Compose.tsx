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

export type { Draft } from "./compose/useDraftSync";

/** Dónde se gestionan firmas y plantillas (Ajustes del correo, pestaña Redactar). */
export const COMPOSE_SETTINGS_PATH = "/mail/settings/redactar";

export const emptyDraft = (): Draft => ({ from: null, to: [], cc: [], bcc: [], subject: "", html: "<div><br></div>", attachments: [] });

/** Borrador nuevo con la firma predeterminada (para mensajes nuevos o para respuestas). */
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
  /** Abre una ventana. Sin cuerpo, con la firma para mensajes nuevos. */
  open: (d?: Partial<Draft>, kind?: "new" | "reply") => void;
  /** Abre un borrador guardado (desde Borradores, al deshacer un envío…). */
  openDraft: (id: string) => Promise<void>;
  /** Tras enviar: aviso con «Deshacer» o «Ver mensaje». */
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
      // Como máximo 3 ventanas: la más antigua se cierra (su borrador ya está guardado).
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
          toast("Este mensaje está programado. Cancela el envío para editarlo.");
          return;
        }
        addWin(fromServer(r.draft), r.draft.reply_to_message_id ? "reply" : "new");
      } catch (e) {
        toast(e instanceof Error ? e.message : "No se pudo abrir el borrador");
      }
    },
    [addWin, toast],
  );

  // El Asistente RustMail pide abrir un borrador en Redactar («Editar» en una tarjeta de envío).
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
        toast("Envío cancelado. El mensaje sigue en Borradores.");
      } catch (e) {
        toast(e instanceof ApiError && e.status === 409 ? "Demasiado tarde: el mensaje ya se ha enviado." : e instanceof Error ? e.message : "No se pudo deshacer");
      }
    },
    [openDraft, toast],
  );

  const afterSend = useCallback(
    (r: SendDraftResult) => {
      if (r.status === "sent") {
        toast("Mensaje enviado.", { label: "Ver mensaje", run: () => navigate(`/mail/sent/${r.thread_id}`) });
        return;
      }
      if (r.schedule_kind === "later") {
        toast(`Envío programado para ${scheduleLabel(r.send_at)}.`, { label: "Deshacer", run: () => void undo(r.draft_id) }, { duration: 8000 });
        return;
      }
      const ms = Math.max(1000, r.send_at * 1000 - Date.now());
      toast("Enviando…", { label: "Deshacer", run: () => void undo(r.draft_id) }, { duration: ms });
      sentTimers.current.set(
        r.draft_id,
        window.setTimeout(() => {
          sentTimers.current.delete(r.draft_id);
          toast("Mensaje enviado.");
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
  if (!v) throw new Error("useCompose fuera de ComposeProvider");
  return v;
}

export type ComposeFormHandle = { saveAndClose: () => Promise<void> };

function ComposeWindow({ win, onDraft, onClose, onState }: { win: Win; onDraft: (d: Draft) => void; onClose: () => void; onState: (s: WinState) => void }) {
  const form = useRef<ComposeFormHandle>(null);
  const title = win.draft.subject.trim() || "Mensaje nuevo";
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
          <IconButton label={min ? "Restaurar" : "Minimizar"} onClick={() => onState(min ? "normal" : "min")}>
            {min ? <Maximize2 size={14} /> : <Minus size={16} />}
          </IconButton>
          {!min && (
            <IconButton className="desktop-only" label={win.state === "max" ? "Salir de pantalla completa" : "Pantalla completa"} onClick={() => onState(win.state === "max" ? "normal" : "max")}>
              {win.state === "max" ? <Minimize2 size={14} /> : <Maximize2 size={14} />}
            </IconButton>
          )}
          <IconButton label="Guardar y cerrar (Esc)" onClick={close}>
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

/** Formulario compartido por la ventana flotante y las respuestas en línea. */
export const ComposeForm = forwardRef<
  ComposeFormHandle,
  {
    draft: Draft;
    onChange: (d: Draft) => void;
    /** Enviado, descartado o guardado y cerrado. */
    onDone: (reason: "sent" | "discarded" | "closed") => void;
    showSubject: boolean;
    autoFocus?: boolean;
    /** Respuesta en línea → ventana flotante. */
    onPopOut?: (d: Draft) => void;
  }
>(function ComposeForm({ draft, onChange, onDone, showSubject, autoFocus, onPopOut }, ref) {
  const toast = useToast();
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
  // IA para escribir: botón en el pie y panel bajo el cuerpo (ver ai/write/ComposeAi.tsx).
  const ai = useComposeAi({ editor, getDraft: () => latest.current, set, showSubject });

  // Menús: se cierran con un clic fuera o con Esc.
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
  // Caducidad, protección con contraseña y alias aleatorios (ver protected/ComposeSecurity.tsx).
  const sec = useComposeSecurity({ draft, getDraft: () => latest.current, set, identities, editor });
  // Cifrado de extremo a extremo con OpenPGP (ver vault/ComposeVault.tsx).
  const e2ee = useVaultCompose({ draft, from: fromValue, identities });

  // ---- Adjuntos ----
  const attach = useCallback(
    (files: File[]) => {
      for (const file of files) {
        const p: Pending = { key: Date.now() + Math.random(), name: file.name || "archivo", size: file.size, progress: 0, abort: new AbortController() };
        setPending((x) => [...x, p]);
        composeApi
          .upload(file, (f) => setPending((x) => x.map((y) => (y.key === p.key ? { ...y, progress: f } : y))), p.abort.signal)
          .then((up) => set({ attachments: [...latest.current.attachments, up] }))
          .catch((e) => {
            if (!p.abort.signal.aborted) toast(`No se pudo adjuntar «${p.name}»: ${e instanceof Error ? e.message : "error"}`);
          })
          .finally(() => setPending((x) => x.filter((y) => y.key !== p.key)));
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [toast],
  );

  const removeAttachment = (a: Upload) => {
    set({ attachments: latest.current.attachments.filter((x) => x.id !== a.id) });
    // Si no estaba en un borrador guardado, no queda referenciado: se borra.
    if (!sync.id()) void composeApi.deleteUpload(a.id).catch(() => {});
  };

  // ---- Firma ----
  const currentSig = draft.signatureId;
  const pickSignature = (id: string | null) => {
    setMenu(null);
    const sig = signatureById(id);
    const html = replaceSignature(editor.current?.getHtml() ?? latest.current.html, sig?.html ?? null);
    editor.current?.setHtml(html);
    set({ html, signatureId: sig?.id ?? null });
  };

  // ---- Plantillas ----
  const insertTemplate = (id: string) => {
    setMenu(null);
    const t = data.templates.find((x) => x.id === id);
    if (!t) return;
    editor.current?.insertHtml(t.html);
    const html = editor.current?.getHtml() ?? latest.current.html;
    set({ html, subject: latest.current.subject.trim() ? latest.current.subject : t.subject });
  };

  // ---- Enviar ----
  const checkBeforeSend = (): boolean => {
    const d = latest.current;
    const all = [...d.to, ...d.cc, ...d.bcc];
    if (!all.length) {
      toast("Añade al menos un destinatario.");
      return false;
    }
    const bad = all.find((a) => !isEmail(a));
    if (bad) {
      toast(`La dirección «${bad}» no es válida.`);
      return false;
    }
    if (pending.length) {
      toast("Espera a que terminen de subirse los adjuntos.");
      return false;
    }
    const body = d.html.replace(new RegExp(`<div ${SIG_ATTR}[\\s\\S]*$`), "");
    if (!d.subject.trim() && isBlankHtml(body) && !confirm("¿Enviar el mensaje sin asunto ni texto?")) return false;
    if (!d.subject.trim() && !isBlankHtml(body) && !confirm("¿Enviar el mensaje sin asunto?")) return false;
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
        // Se cifra y envía desde el navegador; el borrador (en claro en el servidor) se borra.
        await e2ee.send(latest.current, html ?? latest.current.html);
        await sync.discard().catch(() => {});
        onDone("sent");
        toast("Mensaje cifrado enviado.");
        return;
      }
      const id = await sync.flush(true);
      await sec.beforeSend(id);
      const r = await composeApi.sendDraft(id, sendAt ? { send_at: sendAt } : {});
      sync.markClosed();
      onDone("sent");
      ctx?.afterSend(r);
    } catch (e) {
      toast(e instanceof Error ? `No se pudo enviar: ${e.message}` : "No se pudo enviar");
    } finally {
      setSending(false);
    }
  };

  const discard = async () => {
    pending.forEach((p) => p.abort.abort());
    const had = !!sync.id();
    await sync.discard();
    onDone("discarded");
    if (had) toast("Borrador descartado.");
  };

  const saveAndClose = async () => {
    pending.forEach((p) => p.abort.abort());
    const wasDirty = sync.dirty;
    try {
      await sync.flush();
    } catch {
      toast("No se pudo guardar el borrador.");
      return;
    }
    sync.markClosed();
    onDone("closed");
    if (wasDirty || sync.id()) toast("Borrador guardado en Borradores.");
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
    sync.status === "saving" ? "Guardando…" : sync.status === "saved" ? "Borrador guardado" : sync.status === "error" ? "No se pudo guardar" : "";
  const sigLabel = currentSig === undefined ? "Firma" : (signatureById(currentSig)?.name ?? "Sin firma");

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
            De
          </label>
          <select id={`from-${draft.id ?? "nuevo"}`} className="cmp-from" value={fromValue} onChange={(e) => set({ from: e.target.value })}>
            {identities.map((i) => (
              <option key={i.email} value={i.email}>
                {i.hidden ? "Alias oculto" : i.name} &lt;{i.email}&gt;
              </option>
            ))}
          </select>
          {sec.aliasButton}
        </div>
      )}
      <div className="compose-row">
        <span className="compose-label">Para</span>
        <RecipientInput label="Para" value={draft.to} onChange={(v) => set({ to: v })} autoFocus={autoFocus && !draft.to.length} />
        <span className="cmp-ccbtns">
          {!showCc && (
            <button type="button" className="btn text small" onClick={() => setShowCc(true)} aria-label="Añadir destinatarios en copia (Cc)">
              Cc
            </button>
          )}
          {!showBcc && (
            <button type="button" className="btn text small" onClick={() => setShowBcc(true)} aria-label="Añadir destinatarios en copia oculta (Cco)">
              Cco
            </button>
          )}
        </span>
      </div>
      {showCc && (
        <div className="compose-row">
          <span className="compose-label">Cc</span>
          <RecipientInput label="Cc" value={draft.cc} onChange={(v) => set({ cc: v })} autoFocus={!draft.cc.length} />
        </div>
      )}
      {/* Más de 5 direcciones visibles: sugerencia (no bloquea) de pasarlas a Cco. */}
      <ManyRecipientsHint draft={draft} set={set} onShowBcc={() => setShowBcc(true)} />
      {showBcc && (
        <div className="compose-row">
          <span className="compose-label">Cco</span>
          <RecipientInput label="Cco" value={draft.bcc} onChange={(v) => set({ bcc: v })} />
        </div>
      )}
      {showSubject && (
        <div className="compose-row">
          <input className="compose-subject" placeholder="Asunto" aria-label="Asunto" value={draft.subject} maxLength={998} onChange={(e) => set({ subject: e.target.value })} />
        </div>
      )}
      <div className="cmp-body">
        <RichEditor
          ref={editor}
          initialHtml={draft.html}
          onChange={(html) => html !== latest.current.html && set({ html })}
          onFiles={attach}
          showToolbar={showFormat}
          label="Cuerpo del mensaje"
          autoFocus={autoFocus && draft.to.length > 0}
        />
        {(draft.attachments.length > 0 || pending.length > 0) && (
          <ul className="cmp-atts" aria-label="Archivos adjuntos">
            {draft.attachments.map((a) => (
              <li key={a.id} className="cmp-att">
                {a.content_type.startsWith("image/") ? <ImageIcon size={16} /> : <FileText size={16} />}
                <a className="cmp-att-name" href={composeApi.uploadUrl(a.id)} target="_blank" rel="noreferrer" title={a.filename}>
                  {a.filename}
                </a>
                <span className="cmp-att-size">{sizeLabel(a.size)}</span>
                <button type="button" className="cmp-att-x" aria-label={`Quitar ${a.filename}`} onClick={() => removeAttachment(a)}>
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
                <span className="cmp-att-size">{Math.round(p.progress * 100)} %</span>
                <button type="button" className="cmp-att-x" aria-label={`Cancelar la subida de ${p.name}`} onClick={() => p.abort.abort()}>
                  <X size={14} />
                </button>
                <span className="cmp-att-bar" style={{ width: `${Math.round(p.progress * 100)}%` }} />
              </li>
            ))}
          </ul>
        )}
        {dragging && (
          <div className="cmp-drop" aria-hidden="true">
            <Paperclip size={22} /> Suelta los archivos para adjuntarlos
          </div>
        )}
      </div>
      {ai.panel}
      {sec.panel}
      {e2ee.panel}
      <div className="compose-foot cmp-foot" ref={footRef}>
        <div className="cmp-send">
          <button type="button" className="btn primary cmp-send-main" onClick={() => void send()} disabled={sending} title="Enviar (Ctrl/⌘ + Intro)">
            <Send size={16} /> {sending ? "Enviando…" : "Enviar"}
          </button>
          <button
            type="button"
            className="btn primary cmp-send-more"
            aria-label="Más opciones de envío"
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
                <Clock size={16} /> Programar envío
              </button>
            </div>
          )}
        </div>
        <IconButton label={showFormat ? "Ocultar opciones de formato" : "Opciones de formato"} active={showFormat} onClick={() => setShowFormat((v) => !v)}>
          <Type size={18} />
        </IconButton>
        <IconButton label="Adjuntar archivos" onClick={() => fileInput.current?.click()}>
          <Paperclip size={18} />
        </IconButton>
        {/* RustMail Drive: adjuntar una copia o insertar el enlace. */}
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
          <IconButton label={`Insertar firma (${sigLabel})`} active={menu === "sig"} onClick={() => setMenu(menu === "sig" ? null : "sig")}>
            <PenLine size={18} />
          </IconButton>
          {menu === "sig" && (
            <div className="cmp-menu" role="menu" aria-label="Firma">
              <div className="menu-title">Firma</div>
              <button type="button" role="menuitemradio" aria-checked={currentSig === null} className="menu-item" onClick={() => pickSignature(null)}>
                <span className="cmp-check">{currentSig === null && <Check size={16} />}</span> Sin firma
              </button>
              {data.signatures.map((s) => (
                <button key={s.id} type="button" role="menuitemradio" aria-checked={currentSig === s.id} className="menu-item" onClick={() => pickSignature(s.id)}>
                  <span className="cmp-check">{currentSig === s.id && <Check size={16} />}</span> <span className="cmp-ellipsis">{s.name}</span>
                </button>
              ))}
              <Link className="menu-item cmp-menu-link" to={COMPOSE_SETTINGS_PATH} role="menuitem">
                <span className="cmp-check" /> Gestionar firmas
              </Link>
            </div>
          )}
        </div>
        <div className="cmp-pop">
          <IconButton label="Plantillas" active={menu === "tpl"} onClick={() => setMenu(menu === "tpl" ? null : "tpl")}>
            <FileText size={18} />
          </IconButton>
          {menu === "tpl" && (
            <div className="cmp-menu" role="menu" aria-label="Plantillas">
              <div className="menu-title">Insertar plantilla</div>
              {data.templates.length === 0 && <div className="cmp-menu-empty">Aún no tienes plantillas.</div>}
              {data.templates.map((t) => (
                <button key={t.id} type="button" role="menuitem" className="menu-item" onClick={() => insertTemplate(t.id)}>
                  <span className="cmp-ellipsis">{t.name}</span>
                </button>
              ))}
              <div className="cmp-menu-sep" />
              <button type="button" role="menuitem" className="menu-item" onClick={() => (setMenu(null), setSaveTpl(true))}>
                Guardar mensaje como plantilla
              </button>
              <Link className="menu-item cmp-menu-link" to={COMPOSE_SETTINGS_PATH} role="menuitem">
                Gestionar plantillas
              </Link>
            </div>
          )}
        </div>
        {ai.button}
        {sec.button}
        {onPopOut && (
          <IconButton
            label="Abrir en una ventana"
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
        <IconButton label="Descartar borrador" onClick={() => void discard()}>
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

/** El cuerpo sin firma ni cita: lo que se guarda como plantilla. */
function bodyWithoutExtras(html: string): string {
  const doc = new DOMParser().parseFromString(`<body>${html}</body>`, "text/html");
  doc.body.querySelectorAll(`[${SIG_ATTR}], [${QUOTE_ATTR}]`).forEach((n) => n.remove());
  return doc.body.innerHTML.replace(/(<div><br><\/div>)+$/, "");
}

function SaveTemplateDialog({ draft, onClose }: { draft: Draft; onClose: () => void }) {
  const toast = useToast();
  const [name, setName] = useState(draft.subject.replace(/^(re|fwd?|rv):\s*/i, "").slice(0, 80));
  const [err, setErr] = useState<string | null>(null);
  const save = async () => {
    try {
      await composeApi.createTemplate({ name: name.trim(), subject: draft.subject, html: bodyWithoutExtras(draft.html) });
      await refreshComposeData();
      toast("Plantilla guardada.");
      onClose();
    } catch (e) {
      setErr(e instanceof Error ? e.message : "No se pudo guardar");
    }
  };
  return (
    <Dialog
      title="Guardar como plantilla"
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" disabled={!name.trim()} onClick={() => void save()}>
            Guardar
          </button>
        </>
      }
    >
      <label className="field">
        <span>Nombre de la plantilla</span>
        <input value={name} maxLength={80} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && name.trim() && void save()} />
      </label>
      <p className="muted small">Se guardan el asunto y el texto (sin la firma ni el mensaje citado).</p>
      {err && <p className="form-error">{err}</p>}
    </Dialog>
  );
}
