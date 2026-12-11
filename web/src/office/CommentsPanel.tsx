// Anchored comments (generic): threads, replies, resolve/reopen, edit, delete and @mentions.
// Each editor provides a `CommentAnchorAdapter` that knows how to capture the selection and return to it.
import { useCallback, useEffect, useMemo, useState } from "react";
import { Check, MessageSquarePlus, MoreVertical, RotateCcw, Trash2, Pencil, X } from "lucide-react";
import { Avatar, Spinner } from "../lib/ui";
import { relative } from "../lib/format";
import { useAuth } from "../lib/auth";
import { useToast } from "../lib/toast";
import { errText } from "../drive/driveApi";
import { officeApi, type OfficeComment } from "./officeApi";
import type { OfficeProvider } from "./collab";
import { DropMenu } from "./Menubar";
import { useT } from "./i18n";

export type CommentAnchorAdapter = {
  /** Anchor and quoted text of the current selection; `null` if nothing is selected. */
  capture(): { anchor: string; quote: string } | null;
  /** Does the anchored text still exist? (if not, the thread is shown as "deleted text"). */
  exists?(anchor: string): boolean;
  /** Brings the anchor into view and selects it. */
  focus?(anchor: string): void;
  /** Open threads and the active one, to highlight them in the document. */
  highlight?(threads: { id: string; anchor: string }[], active: string | null): void;
};

export type Thread = { root: OfficeComment; replies: OfficeComment[] };

export function groupThreads(list: OfficeComment[]): Thread[] {
  const roots = list.filter((c) => !c.parent_id);
  return roots.map((root) => ({ root, replies: list.filter((c) => c.parent_id === root.id) }));
}

/** Loads the comments and reloads them when the server notifies (`{t: "comments"}`). */
export function useComments(itemId: string, provider: OfficeProvider | null) {
  const [list, setList] = useState<OfficeComment[] | null>(null);
  const reload = useCallback(() => {
    officeApi
      .comments(itemId)
      .then((r) => setList(r.comments))
      .catch(() => setList((l) => l ?? []));
  }, [itemId]);
  useEffect(reload, [reload]);
  useEffect(() => provider?.onControl((m) => m.t === "comments" && reload()), [provider, reload]);
  return { list, reload };
}

function MentionHint({ text }: { text: string }) {
  const t = useT();
  if (!/@\S*$/.test(text)) return null;
  return <div className="ofc-hint">{t("comments.mentionHint")}</div>;
}

function Composer({ placeholder, onSubmit, onCancel, autoFocus, initial = "" }: { placeholder: string; onSubmit: (t: string) => Promise<void>; onCancel?: () => void; autoFocus?: boolean; initial?: string }) {
  const t = useT();
  const [text, setText] = useState(initial);
  const [busy, setBusy] = useState(false);
  const submit = async () => {
    if (!text.trim() || busy) return;
    setBusy(true);
    try {
      await onSubmit(text.trim());
      setText("");
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="ofc-composer">
      <textarea
        value={text}
        placeholder={placeholder}
        autoFocus={autoFocus}
        rows={2}
        aria-label={placeholder}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) void submit();
          if (e.key === "Escape") onCancel?.();
        }}
      />
      <MentionHint text={text} />
      <div className="ofc-composer-actions">
        {onCancel && (
          <button type="button" className="btn text" onClick={onCancel}>
            {t("action.cancel")}
          </button>
        )}
        <button type="button" className="btn primary small" disabled={!text.trim() || busy} onClick={() => void submit()}>
          {t("comments.comment")}
        </button>
      </div>
    </div>
  );
}

function CommentBody({ c, itemId, canEdit, canDelete, onChanged }: { c: OfficeComment; itemId: string; canEdit: boolean; canDelete: boolean; onChanged: () => void }) {
  const t = useT();
  const [editing, setEditing] = useState(false);
  const toast = useToast();
  return (
    <div className="ofc-comment">
      <div className="ofc-comment-head">
        <Avatar name={c.author_name || c.author_email} src={c.avatar_url ?? null} size={28} />
        <div className="ofc-comment-who">
          <strong>{c.author_name || c.author_email}</strong>
          <span className="muted">{relative(c.created_at)}</span>
        </div>
        {(canEdit || canDelete) && (
          <DropMenu
            label={t("comments.moreOptions")}
            align="right"
            trigger={<MoreVertical size={16} />}
            items={[
              { label: t("action.edit"), icon: <Pencil size={16} />, hidden: !canEdit, onClick: () => setEditing(true) },
              {
                label: t("action.delete"),
                icon: <Trash2 size={16} />,
                hidden: !canDelete,
                onClick: () => {
                  if (!confirm(c.parent_id ? t("comments.deleteReplyConfirm") : t("comments.deleteThreadConfirm"))) return;
                  officeApi.deleteComment(itemId, c.id).then(onChanged, (e) => toast(errText(e)));
                },
              },
            ]}
          />
        )}
      </div>
      {editing ? (
        <Composer
          placeholder={t("comments.edit")}
          initial={c.body}
          autoFocus
          onCancel={() => setEditing(false)}
          onSubmit={async (body) => {
            await officeApi.updateComment(itemId, c.id, { body }).catch((e) => toast(errText(e)));
            setEditing(false);
            onChanged();
          }}
        />
      ) : (
        <div className="ofc-comment-text">{c.body}</div>
      )}
    </div>
  );
}

export function CommentsPanel({
  itemId,
  provider,
  adapter,
  canComment,
  canEditDoc,
  draft,
  onDraftDone,
  active,
  onActive,
  onClose,
}: {
  itemId: string;
  provider: OfficeProvider | null;
  adapter?: CommentAnchorAdapter;
  canComment: boolean;
  canEditDoc: boolean;
  /** New comment being prepared (anchor captured from the selection). */
  draft: { anchor: string; quote: string } | null;
  onDraftDone: () => void;
  active: string | null;
  onActive: (id: string | null) => void;
  onClose: () => void;
}) {
  const t = useT();
  const { user } = useAuth();
  const toast = useToast();
  const { list, reload } = useComments(itemId, provider);
  const [showResolved, setShowResolved] = useState(false);
  const threads = useMemo(() => groupThreads(list ?? []), [list]);
  const open = useMemo(() => threads.filter((th) => !th.root.resolved_at), [threads]);
  const shown = showResolved ? threads : open;
  // Only when the threads or the active one change (highlighting can re-render the editor).
  const anchors = useMemo(() => open.map((th) => ({ id: th.root.id, anchor: th.root.anchor })), [open]);

  useEffect(() => {
    adapter?.highlight?.(anchors, active);
  }, [adapter, anchors, active]);
  useEffect(() => () => adapter?.highlight?.([], null), [adapter]);

  const add = async (body: string, extra: { anchor?: string; quote?: string; parent_id?: string }) => {
    try {
      const r = await officeApi.addComment(itemId, { body, ...extra });
      if (r.mentioned_without_access.length) toast(t("comments.noAccess", { emails: r.mentioned_without_access.join(", ") }));
      else if (r.notified.length) toast(t("comments.notified", { emails: r.notified.join(", ") }));
      reload();
      return r.comment;
    } catch (e) {
      toast(errText(e));
      throw e;
    }
  };

  return (
    <aside className="ofc-side" aria-label={t("comments.title")}>
      <div className="ofc-side-head">
        <h2>{t("comments.title")}</h2>
        <label className="ofc-side-toggle">
          <input type="checkbox" checked={showResolved} onChange={(e) => setShowResolved(e.target.checked)} /> {t("comments.resolved")}
        </label>
        <button type="button" className="icon-btn" aria-label={t("comments.close")} title={t("action.close")} onClick={onClose}>
          <X size={18} />
        </button>
      </div>
      <div className="ofc-side-body">
        {draft && (
          <div className="ofc-thread on">
            {draft.quote && <blockquote className="ofc-quote">{draft.quote}</blockquote>}
            <Composer
              placeholder={t("comments.write")}
              autoFocus
              onCancel={onDraftDone}
              onSubmit={async (body) => {
                const c = await add(body, { anchor: draft.anchor, quote: draft.quote });
                onDraftDone();
                onActive(c.id);
              }}
            />
          </div>
        )}
        {list === null && <Spinner />}
        {list !== null && shown.length === 0 && !draft && (
          <div className="ofc-empty">
            <MessageSquarePlus size={32} />
            <p>{canComment ? t("comments.emptyCanComment") : t("comments.empty")}</p>
          </div>
        )}
        {shown.map((th) => {
          const gone = adapter?.exists && th.root.anchor ? !adapter.exists(th.root.anchor) : false;
          const isActive = active === th.root.id;
          return (
            <div
              key={th.root.id}
              className={`ofc-thread${isActive ? " on" : ""}${th.root.resolved_at ? " resolved" : ""}`}
              onClick={() => {
                onActive(th.root.id);
                if (th.root.anchor && !gone) adapter?.focus?.(th.root.anchor);
              }}
            >
              <div className="ofc-thread-top">
                {th.root.quote && <blockquote className={`ofc-quote${gone ? " gone" : ""}`}>{th.root.quote}</blockquote>}
                {canComment && (
                  <button
                    type="button"
                    className="icon-btn"
                    aria-label={th.root.resolved_at ? t("comments.reopen") : t("comments.resolve")}
                    title={th.root.resolved_at ? t("comments.reopen") : t("comments.markResolved")}
                    onClick={(e) => {
                      e.stopPropagation();
                      officeApi.updateComment(itemId, th.root.id, { resolved: !th.root.resolved_at }).then(reload, (er) => toast(errText(er)));
                    }}
                  >
                    {th.root.resolved_at ? <RotateCcw size={16} /> : <Check size={16} />}
                  </button>
                )}
              </div>
              {gone && <div className="ofc-hint">{t("comments.textDeleted")}</div>}
              {[th.root, ...th.replies].map((c) => (
                <CommentBody key={c.id} c={c} itemId={itemId} canEdit={c.author_id === user?.id} canDelete={c.author_id === user?.id || canEditDoc} onChanged={reload} />
              ))}
              {th.root.resolved_at && <div className="ofc-hint">{t("comments.resolvedBy", { name: th.root.resolved_by_name ?? t("comments.someone"), when: relative(th.root.resolved_at) })}</div>}
              {isActive && canComment && <Composer placeholder={t("comments.reply")} onSubmit={async (b) => void (await add(b, { parent_id: th.root.id }))} />}
            </div>
          );
        })}
      </div>
    </aside>
  );
}
