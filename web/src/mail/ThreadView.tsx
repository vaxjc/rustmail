import { useCallback, useEffect, useRef, useState } from "react";
import {
  AlertOctagon, Archive, ArchiveRestore, ArrowLeft, ChevronLeft, ChevronRight, Forward,
  Inbox, Mail as MailIcon, Reply, ReplyAll, ShieldCheck, Star, Trash2, X,
} from "lucide-react";
import { api, composeApi, type Folder, type Label, type Message, type ThreadAction } from "../api";
import { useAuth } from "../lib/auth";
import { displayName, fullDate, listDate } from "../lib/format";
import { Avatar, IconButton, Spinner } from "../lib/ui";
import { ComposeForm, fromServer, newDraft, useCompose, type Draft } from "./Compose";
import { forwardBlock, replyQuote } from "./compose/html";
import { useRealtime } from "../lib/realtime";
import { LabelButton, MoreButton, MoveToButton, SnoozeButton } from "./MailboxActions";
import { AiReplyBar, MessageAiTools, ThreadSummary } from "./ai/write/ThreadAi";
import { plainToHtml } from "./ai/write/text";
import { AddToTasksButton } from "../tasks/TasksPanel";
import { SaveToDriveButton } from "../drive/mailIntegration";
import { PrivacyBody, SenderWarnings, useLinkGuard } from "./privacy/PrivacyView";
import { MessageSecurityChips, MessageSecurityPanel } from "./protected/MessageExtras";
import { AttachmentChip } from "./AttachmentChip";
import { useVaultMessage, useVaultThreadSubject, vaultSnippet, VaultBody } from "../vault/MessageVault";

export type ReplyMode = "reply" | "replyAll" | "forward";

type Props = {
  threadId: string;
  labels: Label[];
  folder: Folder;
  replyRequest: { mode: ReplyMode; n: number } | null;
  position: { index: number; total: number } | null;
  onBack: () => void;
  onPrev?: () => void;
  onNext?: () => void;
  onAction: (a: ThreadAction, labelId?: string) => void;
  onChanged: () => void;
};

export function ThreadView(p: Props) {
  const { user } = useAuth();
  const [data, setData] = useState<{
    subject: string | null;
    labels: string[];
    messages: Message[];
    important?: boolean;
    muted?: boolean;
    snoozed_until?: number | null;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [reply, setReply] = useState<{ mode: ReplyMode; draft: Draft; key: number; restored?: boolean } | null>(null);
  const compose = useCompose();
  const vaultSubject = useVaultThreadSubject(data?.messages);
  const handled = useRef<number | null>(null);
  const bottomRef = useRef<HTMLDivElement>(null);

  const load = useCallback(async () => {
    try {
      const r = await api.thread(p.threadId);
      setData({
        subject: r.thread.subject,
        labels: r.thread.labels,
        messages: r.messages,
        important: r.thread.important,
        muted: r.thread.muted,
        snoozed_until: r.thread.snoozed_until,
      });
      // Como en los clientes clásicos: se abren los no leídos y el último.
      setExpanded((prev) => {
        if (prev.size) return prev;
        const s = new Set(r.messages.filter((m) => !m.is_read).map((m) => m.id));
        const last = r.messages[r.messages.length - 1];
        if (last) s.add(last.id);
        return s;
      });
      if (r.messages.some((m) => !m.is_read)) {
        await api.threadActions([p.threadId], "read").catch(() => {});
        p.onChanged();
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : "No se pudo abrir la conversación");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [p.threadId]);

  useEffect(() => {
    void load();
  }, [load]);
  // Un envío con «Deshacer» o programado llega más tarde: se recarga al cambiar el correo.
  useRealtime("mail_changed", () => void load());

  // Borrador de respuesta guardado (en este u otro dispositivo): se retoma en línea.
  useEffect(() => {
    let live = true;
    composeApi
      .drafts({ thread_id: p.threadId, limit: 1 })
      .then((r) => {
        const d = r.drafts[0];
        if (live && d) setReply((cur) => cur ?? { mode: "reply", draft: fromServer(d), key: Date.now(), restored: true });
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [p.threadId]);

  const last = data?.messages[data.messages.length - 1];

  const startReply = useCallback(
    (mode: ReplyMode, m?: Message, prefill?: string) => {
      const msg = m ?? last;
      if (!msg || !user) return;
      const me = user.email.toLowerCase();
      const subj = data?.subject ?? msg.subject ?? "";
      let draft: Draft;
      if (mode === "forward") {
        draft = newDraft("reply", { subject: /^(fwd?|rv):/i.test(subj) ? subj : `Fwd: ${subj}` }, forwardBlock(msg));
      } else {
        const fromMe = msg.from.email.toLowerCase() === me;
        // Si el último lo envié yo, "responder" va a los destinatarios originales.
        const to = fromMe ? msg.to : [msg.from.email];
        const cc =
          mode === "replyAll"
            ? [...msg.to, ...msg.cc].filter((a) => a.toLowerCase() !== me && !to.map((x) => x.toLowerCase()).includes(a.toLowerCase()))
            : [];
        draft = newDraft(
          "reply",
          {
            to: [...new Set(to.map((x) => x.toLowerCase()))],
            cc: [...new Set(cc.map((x) => x.toLowerCase()))],
            subject: /^re:/i.test(subj) ? subj : `Re: ${subj}`,
            replyToMessageId: msg.id,
          },
          replyQuote(msg),
        );
      }
      // Texto elegido (respuesta rápida o escrita con IA): va antes de la firma y la cita.
      if (prefill) draft = { ...draft, html: plainToHtml(prefill) + draft.html };
      const key = Date.now();
      setReply({ mode, draft, key });
      // Reenviar conserva los adjuntos originales (se pueden quitar antes de enviar).
      if (mode === "forward")
        for (const a of msg.attachments)
          composeApi
            .uploadFromMessage(msg.id, a.index)
            .then(({ upload }) =>
              setReply((r) => (r && r.key === key ? { ...r, draft: { ...r.draft, attachments: [...r.draft.attachments, upload] } } : r)),
            )
            .catch(() => {});
      window.setTimeout(() => bottomRef.current?.scrollIntoView({ behavior: "smooth", block: "end" }), 50);
    },
    [data, last, user],
  );

  // Atajos r / a / f que llegan desde MailApp.
  useEffect(() => {
    if (p.replyRequest && p.replyRequest.n !== handled.current && data) {
      handled.current = p.replyRequest.n;
      startReply(p.replyRequest.mode);
    }
  }, [p.replyRequest, data, startReply]);

  if (error)
    return (
      <div className="thread-view">
        <div className="toolbar">
          <IconButton label="Volver" onClick={p.onBack}>
            <ArrowLeft size={18} />
          </IconButton>
        </div>
        <div className="empty error">{error}</div>
      </div>
    );
  if (!data)
    return (
      <div className="thread-view">
        <div className="empty">
          <Spinner />
        </div>
      </div>
    );

  const starred = data.messages.some((m) => m.is_starred);
  const labels = data.labels.map((id) => p.labels.find((l) => l.id === id)).filter((l): l is Label => !!l);
  // Remitente más reciente que no soy yo: para «Filtrar mensajes como este» y «Bloquear».
  const sender = [...data.messages].reverse().find((m) => m.from.email.toLowerCase() !== (user?.email ?? "").toLowerCase())?.from ?? null;
  const stateChanged = () => {
    void load();
    p.onChanged();
  };

  return (
    <div className="thread-view">
      <div className="toolbar" role="toolbar" aria-label="Acciones de la conversación">
        <IconButton label="Volver a la lista (u)" onClick={p.onBack}>
          <ArrowLeft size={18} />
        </IconButton>
        {p.folder === "archive" || p.folder === "trash" ? (
          <IconButton label="Mover a Recibidos" onClick={() => p.onAction("inbox")}>
            <ArchiveRestore size={18} />
          </IconButton>
        ) : (
          <IconButton label="Archivar (e)" onClick={() => p.onAction("archive")}>
            <Archive size={18} />
          </IconButton>
        )}
        {p.folder === "spam" ? (
          <IconButton label="No es spam" onClick={() => p.onAction("not_spam")}>
            <Inbox size={18} />
          </IconButton>
        ) : (
          <IconButton label="Marcar como spam" onClick={() => p.onAction("spam")}>
            <AlertOctagon size={18} />
          </IconButton>
        )}
        <IconButton label="Eliminar (#)" onClick={() => p.onAction("trash")}>
          <Trash2 size={18} />
        </IconButton>
        <span className="toolbar-sep" />
        <IconButton label="Marcar como no leído (Shift+U)" onClick={() => p.onAction("unread")}>
          <MailIcon size={18} />
        </IconButton>
        {p.folder !== "trash" && p.folder !== "spam" && (
          <SnoozeButton
            threadIds={[p.threadId]}
            onDone={() => {
              p.onChanged();
              p.onBack();
            }}
          />
        )}
        <MoveToButton
          labels={p.labels}
          threadIds={[p.threadId]}
          onDone={() => {
            p.onChanged();
            p.onBack();
          }}
        />
        <LabelButton
          labels={p.labels}
          applied={(id) => data.labels.includes(id)}
          onToggle={(id, add) => {
            p.onAction(add ? "add_label" : "remove_label", id);
            setData((d) => (d ? { ...d, labels: add ? [...d.labels, id] : d.labels.filter((x) => x !== id) } : d));
          }}
        />
        <MoreButton
          threadIds={[p.threadId]}
          important={!!data.important}
          muted={!!data.muted}
          snoozed={!!data.snoozed_until}
          sender={sender}
          onDone={stateChanged}
        />
        <AddToTasksButton threadId={p.threadId} subject={data.subject} />
        <div className="toolbar-right">
          {p.position && (
            <span className="muted small">
              {p.position.index + 1} de {p.position.total}
            </span>
          )}
          <IconButton label="Más reciente (k)" onClick={p.onPrev} disabled={!p.onPrev}>
            <ChevronLeft size={18} />
          </IconButton>
          <IconButton label="Más antiguo (j)" onClick={p.onNext} disabled={!p.onNext}>
            <ChevronRight size={18} />
          </IconButton>
        </div>
      </div>

      <div className="thread-scroll">
        <div className="thread-head">
          <h1>{(data.subject ?? vaultSubject) || "(sin asunto)"}</h1>
          {data.important && <span className="mset-chip important">Importante</span>}
          {data.muted && <span className="mset-chip">Silenciada</span>}
          {!!data.snoozed_until && (
            <span className="mset-chip snoozed">
              Pospuesta hasta {fullDate(data.snoozed_until)}
            </span>
          )}
          {labels.map((l) => (
            <span key={l.id} className="label-chip" style={{ background: (l.color ?? "#64748b") + "22", color: l.color ?? "#475569" }}>
              {l.name}
              <button type="button" aria-label={`Quitar etiqueta ${l.name}`} onClick={() => {
                p.onAction("remove_label", l.id);
                setData((d) => (d ? { ...d, labels: d.labels.filter((x) => x !== l.id) } : d));
              }}>
                <X size={12} />
              </button>
            </span>
          ))}
          <button
            type="button"
            className={`star big${starred ? " on" : ""}`}
            aria-label={starred ? "Quitar destacado" : "Destacar"}
            onClick={() => {
              p.onAction(starred ? "unstar" : "star");
              setData((d) => (d ? { ...d, messages: d.messages.map((m) => ({ ...m, is_starred: !starred && m.id === last?.id ? true : false })) } : d));
            }}
          >
            <Star size={20} fill={starred ? "currentColor" : "none"} />
          </button>
        </div>

        <ThreadSummary threadId={p.threadId} lastMessageId={last?.id} />

        {data.messages.map((m) => (
          <MessageCard
            key={m.id}
            m={m}
            meEmail={user?.email ?? ""}
            open={expanded.has(m.id)}
            onToggle={() =>
              setExpanded((s) => {
                const n = new Set(s);
                if (n.has(m.id)) n.delete(m.id);
                else n.add(m.id);
                return n;
              })
            }
            onReply={(mode) => startReply(mode, m)}
          />
        ))}

        <div ref={bottomRef} className="reply-area">
          {reply ? (
            <div className="inline-compose">
              <div className="inline-compose-head">
                {reply.mode === "forward" ? <Forward size={16} /> : reply.mode === "replyAll" ? <ReplyAll size={16} /> : <Reply size={16} />}
                <span>{reply.mode === "forward" ? "Reenviar" : reply.mode === "replyAll" ? "Responder a todos" : "Responder"}</span>
              </div>
              <ComposeForm
                key={reply.key}
                draft={reply.draft}
                onChange={(d) => setReply((r) => (r ? { ...r, draft: d } : r))}
                onDone={(reason) => {
                  setReply(null);
                  if (reason === "sent") {
                    void load();
                    p.onChanged();
                  }
                }}
                onPopOut={(d) => {
                  setReply(null);
                  compose.open(d, "reply");
                }}
                showSubject={reply.mode === "forward"}
                autoFocus={!reply.restored}
              />
            </div>
          ) : (
            <>
            <AiReplyBar threadId={p.threadId} last={last} meEmail={user?.email ?? ""} onUse={(t) => startReply("reply", undefined, t)} />
            <div className="reply-buttons">
              <button type="button" className="btn outline" onClick={() => startReply("reply")}>
                <Reply size={16} /> Responder
              </button>
              {last && last.to.length + last.cc.length > 1 && (
                <button type="button" className="btn outline" onClick={() => startReply("replyAll")}>
                  <ReplyAll size={16} /> Responder a todos
                </button>
              )}
              <button type="button" className="btn outline" onClick={() => startReply("forward")}>
                <Forward size={16} /> Reenviar
              </button>
            </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

function MessageCard({
  m,
  meEmail,
  open,
  onToggle,
  onReply,
}: {
  m: Message;
  meEmail: string;
  open: boolean;
  onToggle: () => void;
  onReply: (mode: ReplyMode) => void;
}) {
  const name = displayName(m.from);
  // Bóveda / OpenPGP: se descarga y descifra en el navegador (ver vault/MessageVault.tsx).
  const vv = useVaultMessage(m, open);
  const toList = m.to.map((t) => (t.toLowerCase() === meEmail.toLowerCase() ? "mí" : t));
  const verified = m.dmarc === "pass";
  const when = m.sent_at ?? m.received_at;

  if (!open)
    return (
      <div className="msg collapsed" role="button" tabIndex={0} onClick={onToggle} onKeyDown={(e) => e.key === "Enter" && onToggle()}>
        <Avatar name={name} src={m.from.avatar_url ?? null} size={36} />
        <span className="msg-from">{name}</span>
        <span className="msg-snippet">{vaultSnippet(m, vv)}</span>
        <span className="msg-date">{listDate(when)}</span>
      </div>
    );

  return (
    <article className="msg">
      <header className="msg-head" onClick={onToggle}>
        <Avatar name={name} src={m.from.avatar_url ?? null} size={40} />
        <div className="msg-meta">
          <div>
            <strong>{name}</strong> <span className="muted small">&lt;{m.from.email}&gt;</span>
            {verified && (
              <span className="auth-ok" title="Remitente verificado (DMARC)">
                <ShieldCheck size={14} />
              </span>
            )}
          </div>
          <div className="muted small">
            para {toList.join(", ")}
            {m.cc.length > 0 && <> · cc {m.cc.join(", ")}</>}
          </div>
          {/* Alias que lo recibió, caducidad y protección. */}
          <MessageSecurityChips threadId={m.thread_id} messageId={m.id} />
        </div>
        <span className="msg-date small muted">{fullDate(when)}</span>
        <span className="msg-actions" onClick={(e) => e.stopPropagation()}>
          <IconButton label="Responder" onClick={() => onReply("reply")}>
            <Reply size={18} />
          </IconButton>
        </span>
      </header>
      {/* Avisos sobre el remitente: autenticación, suplantación, dominios parecidos, primera vez, Reply-To. */}
      <SenderWarnings m={m} />
      <MessageSecurityPanel threadId={m.thread_id} messageId={m.id} />
      {vv ? (
        <VaultBody m={m} vv={vv} renderHtml={(html) => <HtmlBody html={html} />} />
      ) : (
      <MessageAiTools m={m} subject={m.subject}>
        <div className="msg-body">
          {m.html_body ? <PrivacyBody m={m} render={(html) => <HtmlBody html={html} />} /> : <pre className="text-body">{m.text_body ?? ""}</pre>}
        </div>
      </MessageAiTools>
      )}
      {!vv && m.attachments.length > 0 && (
        <div className="attachments">
          <div className="muted small">
            {m.attachments.length} {m.attachments.length === 1 ? "archivo adjunto" : "archivos adjuntos"}
          </div>
          <div className="attachment-chips">
            {m.attachments.map((a) => (
              <span key={a.index} className="drv-att">
                {/* Aviso y confirmación si el contenido no coincide con el tipo o puede ejecutar código. */}
                <AttachmentChip a={a} href={api.attachmentUrl(m.id, a.index)} />
                {/* RustMail Drive: guardar el adjunto en una carpeta. */}
                <SaveToDriveButton messageId={m.id} index={a.index} filename={a.filename || `adjunto-${a.index + 1}`} />
              </span>
            ))}
          </div>
        </div>
      )}
    </article>
  );
}

/**
 * HTML ya saneado por el servidor, aislado en un iframe:
 * sin scripts (sandbox sin allow-scripts), CSP que bloquea todo salvo estilos en línea e imágenes del
 * propio origen (las remotas llegan reescritas al proxy de RustMail: nada se pide directamente al remitente),
 * y los enlaces abren en pestaña nueva. allow-same-origin solo sirve para medir la altura.
 */
function HtmlBody({ html }: { html: string }) {
  const ref = useRef<HTMLIFrameElement>(null);
  // Enlaces: sin parámetros de seguimiento (servidor) y confirmación si son sospechosos (ver privacy/).
  const guard = useLinkGuard();
  const [height, setHeight] = useState(120);
  const srcDoc = `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; font-src data:"><base target="_blank"><style>body{margin:0;font:14px/1.5 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;color:#1f2937;word-wrap:break-word;overflow-wrap:anywhere}img{max-width:100%;height:auto}table{max-width:100%}pre{white-space:pre-wrap}</style></head><body>${html}</body></html>`;

  const measure = () => {
    const doc = ref.current?.contentDocument;
    if (doc?.documentElement) setHeight(Math.max(60, doc.documentElement.scrollHeight + 4));
  };

  useEffect(() => {
    const frame = ref.current;
    if (!frame) return;
    let ro: ResizeObserver | null = null;
    let unguard = () => {};
    const onLoad = () => {
      unguard();
      unguard = guard.attach(frame.contentDocument);
      measure();
      const body = frame.contentDocument?.body;
      if (body) {
        ro = new ResizeObserver(measure);
        ro.observe(body);
      }
      // Imágenes que cargan tarde cambian la altura.
      frame.contentDocument?.querySelectorAll("img").forEach((img) => img.addEventListener("load", measure));
    };
    frame.addEventListener("load", onLoad);
    return () => {
      frame.removeEventListener("load", onLoad);
      ro?.disconnect();
      unguard();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [html]);

  return (
    <>
    <iframe
      ref={ref}
      title="Contenido del mensaje"
      className="html-body"
      sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox"
      srcDoc={srcDoc}
      style={{ height }}
    />
    {guard.dialog}
    </>
  );
}
