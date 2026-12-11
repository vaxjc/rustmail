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
import { t as tGlobal, useT } from "./i18n";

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
  const t = useT();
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
      // As in classic clients: unread ones and the last one are expanded.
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
      setError(e instanceof Error ? e.message : tGlobal("thread.openFailed"));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [p.threadId]);

  useEffect(() => {
    void load();
  }, [load]);
  // A send with "Undo" or a scheduled one arrives later: reload when mail changes.
  useRealtime("mail_changed", () => void load());

  // Saved reply draft (on this or another device): resumed inline.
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
        // If I sent the last one, "reply" goes to the original recipients.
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
      // Chosen text (quick reply or AI-written): goes before the signature and the quote.
      if (prefill) draft = { ...draft, html: plainToHtml(prefill) + draft.html };
      const key = Date.now();
      setReply({ mode, draft, key });
      // Forward keeps the original attachments (they can be removed before sending).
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

  // r / a / f shortcuts coming from MailApp.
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
          <IconButton label={t("thread.back")} onClick={p.onBack}>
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
  // Most recent sender that isn't me: for "Filter messages like this" and "Block".
  const sender = [...data.messages].reverse().find((m) => m.from.email.toLowerCase() !== (user?.email ?? "").toLowerCase())?.from ?? null;
  const stateChanged = () => {
    void load();
    p.onChanged();
  };

  return (
    <div className="thread-view">
      <div className="toolbar" role="toolbar" aria-label={t("thread.actions")}>
        <IconButton label={t("thread.backToListKey")} onClick={p.onBack}>
          <ArrowLeft size={18} />
        </IconButton>
        {p.folder === "archive" || p.folder === "trash" ? (
          <IconButton label={t("act.moveToInbox")} onClick={() => p.onAction("inbox")}>
            <ArchiveRestore size={18} />
          </IconButton>
        ) : (
          <IconButton label={t("act.archiveKey")} onClick={() => p.onAction("archive")}>
            <Archive size={18} />
          </IconButton>
        )}
        {p.folder === "spam" ? (
          <IconButton label={t("act.notSpam")} onClick={() => p.onAction("not_spam")}>
            <Inbox size={18} />
          </IconButton>
        ) : (
          <IconButton label={t("act.markSpam")} onClick={() => p.onAction("spam")}>
            <AlertOctagon size={18} />
          </IconButton>
        )}
        <IconButton label={t("act.deleteKey")} onClick={() => p.onAction("trash")}>
          <Trash2 size={18} />
        </IconButton>
        <span className="toolbar-sep" />
        <IconButton label={t("act.markUnreadKey")} onClick={() => p.onAction("unread")}>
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
              {t("thread.position", { index: p.position.index + 1, total: p.position.total })}
            </span>
          )}
          <IconButton label={t("thread.newerKey")} onClick={p.onPrev} disabled={!p.onPrev}>
            <ChevronLeft size={18} />
          </IconButton>
          <IconButton label={t("thread.olderKey")} onClick={p.onNext} disabled={!p.onNext}>
            <ChevronRight size={18} />
          </IconButton>
        </div>
      </div>

      <div className="thread-scroll">
        <div className="thread-head">
          <h1>{(data.subject ?? vaultSubject) || t("list.noSubject")}</h1>
          {data.important && <span className="mset-chip important">{t("list.important")}</span>}
          {data.muted && <span className="mset-chip">{t("list.muted")}</span>}
          {!!data.snoozed_until && (
            <span className="mset-chip snoozed">
              {t("thread.snoozedUntil", { date: fullDate(data.snoozed_until) })}
            </span>
          )}
          {labels.map((l) => (
            <span key={l.id} className="label-chip" style={{ background: (l.color ?? "#64748b") + "22", color: l.color ?? "#475569" }}>
              {l.name}
              <button type="button" aria-label={t("thread.removeLabel", { name: l.name })} onClick={() => {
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
            aria-label={starred ? t("act.unstar") : t("act.star")}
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
                <span>{reply.mode === "forward" ? t("act.forward") : reply.mode === "replyAll" ? t("act.replyAll") : t("act.reply")}</span>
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
            <AiReplyBar threadId={p.threadId} last={last} meEmail={user?.email ?? ""} onUse={(text) => startReply("reply", undefined, text)} />
            <div className="reply-buttons">
              <button type="button" className="btn outline" onClick={() => startReply("reply")}>
                <Reply size={16} /> {t("act.reply")}
              </button>
              {last && last.to.length + last.cc.length > 1 && (
                <button type="button" className="btn outline" onClick={() => startReply("replyAll")}>
                  <ReplyAll size={16} /> {t("act.replyAll")}
                </button>
              )}
              <button type="button" className="btn outline" onClick={() => startReply("forward")}>
                <Forward size={16} /> {t("act.forward")}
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
  const t = useT();
  const name = displayName(m.from);
  // Vault / OpenPGP: downloaded and decrypted in the browser (see vault/MessageVault.tsx).
  const vv = useVaultMessage(m, open);
  const toList = m.to.map((a) => (a.toLowerCase() === meEmail.toLowerCase() ? t("thread.meObject") : a));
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
              <span className="auth-ok" title={t("thread.verified")}>
                <ShieldCheck size={14} />
              </span>
            )}
          </div>
          <div className="muted small">
            {t("thread.to", { list: toList.join(", ") })}
            {m.cc.length > 0 && <> · cc {m.cc.join(", ")}</>}
          </div>
          {/* Alias that received it, expiry and protection. */}
          <MessageSecurityChips threadId={m.thread_id} messageId={m.id} />
        </div>
        <span className="msg-date small muted">{fullDate(when)}</span>
        <span className="msg-actions" onClick={(e) => e.stopPropagation()}>
          <IconButton label={t("act.reply")} onClick={() => onReply("reply")}>
            <Reply size={18} />
          </IconButton>
        </span>
      </header>
      {/* Sender warnings: authentication, spoofing, lookalike domains, first time, Reply-To. */}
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
            {t("thread.attachments", { count: m.attachments.length })}
          </div>
          <div className="attachment-chips">
            {m.attachments.map((a) => (
              <span key={a.index} className="drv-att">
                {/* Warning and confirmation if the content doesn't match the type or can run code. */}
                <AttachmentChip a={a} href={api.attachmentUrl(m.id, a.index)} />
                {/* RustMail Drive: save the attachment to a folder. */}
                <SaveToDriveButton messageId={m.id} index={a.index} filename={a.filename || t("att.fallbackName", { n: a.index + 1 })} />
              </span>
            ))}
          </div>
        </div>
      )}
    </article>
  );
}

/**
 * HTML already sanitized by the server, isolated in an iframe:
 * no scripts (sandbox without allow-scripts), a CSP that blocks everything except inline styles and images from
 * our own origin (remote ones arrive rewritten to the RustMail proxy: nothing is requested directly from the sender),
 * and links open in a new tab. allow-same-origin is only used to measure the height.
 */
function HtmlBody({ html }: { html: string }) {
  const t = useT();
  const ref = useRef<HTMLIFrameElement>(null);
  // Links: without tracking parameters (server) and confirmation if they're suspicious (see privacy/).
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
      // Late-loading images change the height.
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
      title={t("thread.bodyFrame")}
      className="html-body"
      sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox"
      srcDoc={srcDoc}
      style={{ height }}
    />
    {guard.dialog}
    </>
  );
}
