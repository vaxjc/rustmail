import { useEffect, useRef } from "react";
import {
  AlertOctagon, Archive, ArchiveRestore, ChevronLeft, ChevronRight, Inbox, MailOpen, Mail as MailIcon,
  Paperclip, RotateCw, ShoppingBag, Bell, Star, Trash2, Bookmark, AlarmClock, BellOff,
} from "lucide-react";
import type { Category, Counts, Folder, Label, Thread, ThreadAction } from "../api";
import { useAuth } from "../lib/auth";
import { displayName, listDate } from "../lib/format";
import { IconButton, Spinner } from "../lib/ui";
import { LabelButton, MoreButton, MoveToButton, SnoozeButton } from "./MailboxActions";
import { useMailPrefs } from "./settings/prefs";
import type { TriageInfo } from "./ai/organize/organizeApi";
import { useVaultThreads } from "../vault/MessageVault";
import { PriorityDot, ReplyChip } from "./ai/organize/TriageMarks";
import { useT, type MailKey } from "./i18n";

type Props = {
  title: string;
  /** Search results (changes the empty-list text). */
  searching?: boolean;
  folder: Folder;
  threads: Thread[];
  labels: Label[];
  loading: boolean;
  error: string | null;
  selected: Set<string>;
  setSelected: (s: Set<string>) => void;
  focus: number;
  setFocus: (n: number) => void;
  onOpen: (id: string) => void;
  onAction: (ids: string[], a: ThreadAction, labelId?: string) => void;
  onRefresh: () => void;
  showTabs: boolean;
  /** Third inbox tab for automated mail (receipts, alerts, sign-in codes…). */
  showNotificationsTab?: boolean;
  category: Category;
  counts: Counts | null;
  onCategory: (c: Category) => void;
  page: { index: number; size: number; hasNext: boolean; hasPrev: boolean; next: () => void; prev: () => void };
  /** After snoozing, muting, moving… (reloads list and counters). */
  onChanged?: () => void;
  /** Thread open in the reading pane (highlighted in the list). */
  activeId?: string | null;
  /** Extra bar under the title (e.g. "Create filter from this search"). */
  extra?: React.ReactNode;
  /** AI classification per conversation (priority, summary, "Needs reply"). */
  ai?: Record<string, TriageInfo>;
  /** Show the AI summary instead of the snippet. */
  aiSummaries?: boolean;
};

export function ThreadList(p: Props) {
  const { user } = useAuth();
  const t = useT();
  // Vault: subject and snippet decrypted in the browser.
  const shownThreads = useVaultThreads(p.threads, p.folder);
  const ids = p.threads.map((t) => t.id);
  const allSelected = ids.length > 0 && ids.every((id) => p.selected.has(id));
  const someSelected = p.selected.size > 0;
  const sel = [...p.selected];
  const listRef = useRef<HTMLDivElement>(null);
  const { prefs } = useMailPrefs();
  const afterState = (clear: boolean) => {
    if (clear) p.setSelected(new Set());
    (p.onChanged ?? p.onRefresh)();
  };
  // Common sender of the selection (if they're all from the same one and it isn't me).
  const selSenders = new Set(
    sel.flatMap((id) => {
      const t = p.threads.find((x) => x.id === id);
      const other = t?.participants.find((x) => x.email.toLowerCase() !== (user?.email ?? "").toLowerCase());
      return other ? [other.email.toLowerCase()] : [];
    }),
  );
  const selSender =
    selSenders.size === 1
      ? (() => {
          const email = [...selSenders][0];
          const t = p.threads.find((x) => sel.includes(x.id));
          return { email, name: t?.participants.find((x) => x.email.toLowerCase() === email)?.name ?? null };
        })()
      : null;

  useEffect(() => {
    listRef.current?.querySelector<HTMLElement>(`[data-index="${p.focus}"]`)?.scrollIntoView({ block: "nearest" });
  }, [p.focus]);

  const toggle = (id: string) => {
    const n = new Set(p.selected);
    if (n.has(id)) n.delete(id);
    else n.add(id);
    p.setSelected(n);
  };

  const who = (th: Thread) => {
    const names = th.participants.map((x) => (user && x.email === user.email ? t("list.me") : displayName(x)));
    const uniq = [...new Set(names)];
    const shown = uniq.length > 3 ? [uniq[0], "…", ...uniq.slice(-2)] : uniq;
    return shown.join(", ") || t("list.noSender");
  };

  const from = p.page.index * p.page.size + (p.threads.length ? 1 : 0);
  const to = p.page.index * p.page.size + p.threads.length;
  const labelName = (id: string) => p.labels.find((l) => l.id === id);

  return (
    <div className="thread-list-wrap">
      <div className="toolbar" role="toolbar" aria-label={t("word.actions")}>
        <input
          type="checkbox"
          className="check"
          aria-label={t("list.selectAll")}
          checked={allSelected}
          ref={(el) => {
            if (el) el.indeterminate = someSelected && !allSelected;
          }}
          onChange={() => p.setSelected(allSelected ? new Set() : new Set(ids))}
        />
        {!someSelected ? (
          <IconButton label={t("action.refresh")} onClick={p.onRefresh}>
            <RotateCw size={18} />
          </IconButton>
        ) : (
          <>
            {p.folder === "archive" || p.folder === "trash" ? (
              <IconButton label={t("act.moveToInbox")} onClick={() => p.onAction(sel, "inbox")}>
                <ArchiveRestore size={18} />
              </IconButton>
            ) : (
              <IconButton label={t("act.archiveKey")} onClick={() => p.onAction(sel, "archive")}>
                <Archive size={18} />
              </IconButton>
            )}
            {p.folder === "spam" ? (
              <IconButton label={t("act.notSpam")} onClick={() => p.onAction(sel, "not_spam")}>
                <Inbox size={18} />
              </IconButton>
            ) : (
              <IconButton label={t("act.markSpam")} onClick={() => p.onAction(sel, "spam")}>
                <AlertOctagon size={18} />
              </IconButton>
            )}
            {p.folder === "trash" ? (
              <button
                type="button"
                className="btn text danger"
                onClick={() => confirm(t("act.deleteForeverConfirm")) && p.onAction(sel, "delete_forever")}
              >
                {t("act.deleteForever")}
              </button>
            ) : (
              <IconButton label={t("act.deleteKey")} onClick={() => p.onAction(sel, "trash")}>
                <Trash2 size={18} />
              </IconButton>
            )}
            <span className="toolbar-sep" />
            <IconButton label={t("act.markRead")} onClick={() => p.onAction(sel, "read")}>
              <MailOpen size={18} />
            </IconButton>
            <IconButton label={t("act.markUnread")} onClick={() => p.onAction(sel, "unread")}>
              <MailIcon size={18} />
            </IconButton>
            {p.folder !== "trash" && p.folder !== "spam" && <SnoozeButton threadIds={sel} onDone={() => afterState(true)} />}
            <MoveToButton labels={p.labels} threadIds={sel} onDone={() => afterState(true)} />
            <LabelButton
              labels={p.labels}
              applied={(id) => sel.every((x) => p.threads.find((t) => t.id === x)?.labels.includes(id))}
              onToggle={(id, add) => p.onAction(sel, add ? "add_label" : "remove_label", id)}
            />
            <MoreButton
              threadIds={sel}
              important={sel.every((x) => p.threads.find((t) => t.id === x)?.important)}
              muted={sel.every((x) => p.threads.find((t) => t.id === x)?.muted)}
              snoozed={p.folder === "snoozed"}
              sender={selSender}
              onDone={() => afterState(false)}
            />
          </>
        )}
        <div className="toolbar-right">
          {p.threads.length > 0 && (
            <span className="muted small">
              {from}–{to}
            </span>
          )}
          <IconButton label={t("list.newer")} onClick={p.page.prev} disabled={!p.page.hasPrev}>
            <ChevronLeft size={18} />
          </IconButton>
          <IconButton label={t("list.older")} onClick={p.page.next} disabled={!p.page.hasNext}>
            <ChevronRight size={18} />
          </IconButton>
        </div>
      </div>

      {p.showTabs && (
        <div className="tabs" role="tablist">
          <button type="button" role="tab" aria-selected={p.category === "primary"} className={`tab${p.category === "primary" ? " on" : ""}`} onClick={() => p.onCategory("primary")}>
            <Inbox size={18} /> <span className="tab-label">{t("tabs.primary")}</span>
            {!!p.counts?.primary_unread && <TabBadge className="tab-badge" count={p.counts.primary_unread} label={t("tabs.new", { count: p.counts.primary_unread })} />}
          </button>
          <button type="button" role="tab" aria-selected={p.category === "promotions"} className={`tab promo${p.category === "promotions" ? " on" : ""}`} onClick={() => p.onCategory("promotions")}>
            <ShoppingBag size={18} /> <span className="tab-label">{t("tabs.promotions")}</span>
            {!!p.counts?.promotions_unread && <TabBadge className="tab-badge promo" count={p.counts.promotions_unread} label={t("tabs.new", { count: p.counts.promotions_unread })} />}
          </button>
          {p.showNotificationsTab && (
            <button type="button" role="tab" aria-selected={p.category === "notifications"} className={`tab notif${p.category === "notifications" ? " on" : ""}`} onClick={() => p.onCategory("notifications")}>
              <Bell size={18} /> <span className="tab-label">{t("tabs.notifications")}</span>
              {!!p.counts?.notifications_unread && <TabBadge className="tab-badge notif" count={p.counts.notifications_unread} label={t("tabs.new", { count: p.counts.notifications_unread })} />}
            </button>
          )}
        </div>
      )}

      {!p.showTabs && <h1 className="list-title">{p.title}</h1>}
      {p.extra}

      <div
        className={`thread-list mset-density-${prefs.density}${prefs.show_snippets ? "" : " mset-no-snippets"}`}
        ref={listRef}
        role="list"
      >
        {p.loading && p.threads.length === 0 ? (
          <div className="empty">
            <Spinner />
          </div>
        ) : p.error ? (
          <div className="empty error">
            {p.error} <button type="button" className="btn text" onClick={p.onRefresh}>{t("action.retry")}</button>
          </div>
        ) : p.threads.length === 0 ? (
          <div className="empty">{t(emptyKey(p.folder, !!p.searching))}</div>
        ) : (
          shownThreads.map((th, i) => (
            <div
              key={th.message_id ?? th.id}
              role="listitem"
              data-index={i}
              aria-current={p.activeId === th.id ? "true" : undefined}
              className={`thread-row${th.unread ? " unread" : ""}${p.selected.has(th.id) ? " selected" : ""}${i === p.focus ? " focused" : ""}${p.activeId === th.id ? " mset-active" : ""}`}
              onClick={() => {
                p.setFocus(i);
                p.onOpen(th.id);
              }}
            >
              {i === p.focus && <span className="focus-bar" aria-hidden="true" />}
              <input
                type="checkbox"
                className="check"
                aria-label={t("act.selectConversation")}
                checked={p.selected.has(th.id)}
                onClick={(e) => e.stopPropagation()}
                onChange={() => toggle(th.id)}
              />
              <button
                type="button"
                className={`star${th.starred ? " on" : ""}`}
                aria-label={th.starred ? t("act.unstar") : t("act.star")}
                aria-pressed={th.starred}
                onClick={(e) => {
                  e.stopPropagation();
                  p.onAction([th.id], th.starred ? "unstar" : "star");
                }}
              >
                <Star size={18} fill={th.starred ? "currentColor" : "none"} />
              </button>
              {prefs.importance_markers && (
                <span className={`mset-imp${th.important ? " on" : ""}`} title={th.important ? t("list.important") : undefined}>
                  {th.important ? <Bookmark size={16} fill="currentColor" aria-label={t("list.important")} /> : null}
                </span>
              )}
              <span className="row-from">
                {who(th)}
                {th.message_count > 1 && <span className="row-count"> {th.message_count}</span>}
              </span>
              <span className="row-main">
                {th.labels.map((id) => {
                  const l = labelName(id);
                  return l ? (
                    <span key={id} className="label-chip" style={{ background: (l.color ?? "#64748b") + "22", color: l.color ?? "#475569" }}>
                      {l.name}
                    </span>
                  ) : null;
                })}
                {th.muted && <BellOff size={14} className="mset-row-icon" aria-label={t("list.muted")} />}
                <PriorityDot info={p.ai?.[th.id]} />
                <ReplyChip info={p.ai?.[th.id]} />
                <span className="row-subject">{th.subject || t("list.noSubject")}</span>
                {p.aiSummaries && p.ai?.[th.id]?.summary ? (
                  <span className="row-snippet aio-summary" title={t("list.aiSummary")}> — {p.ai[th.id].summary}</span>
                ) : (
                  th.snippet && <span className="row-snippet"> — {th.snippet}</span>
                )}
              </span>
              {th.has_attachments && <Paperclip size={16} className="row-clip" aria-label={t("list.hasAttachments")} />}
              {p.folder === "snoozed" && th.snoozed_until ? (
                <span className="row-date mset-snooze-date" title={t("list.snoozeReturns")}>
                  <AlarmClock size={14} aria-hidden="true" /> {listDate(th.snoozed_until)}
                </span>
              ) : (
                <span className="row-date">{listDate(th.last_message_at)}</span>
              )}
              <span className="row-hover-actions" onClick={(e) => e.stopPropagation()}>
                <IconButton label={t("act.archive")} onClick={() => p.onAction([th.id], p.folder === "archive" ? "inbox" : "archive")}>
                  <Archive size={18} />
                </IconButton>
                <IconButton label={t("action.delete")} onClick={() => p.onAction([th.id], "trash")}>
                  <Trash2 size={18} />
                </IconButton>
                <IconButton label={th.unread ? t("act.markRead") : t("act.markUnread")} onClick={() => p.onAction([th.id], th.unread ? "read" : "unread")}>
                  {th.unread ? <MailOpen size={18} /> : <MailIcon size={18} />}
                </IconButton>
              </span>
            </div>
          ))
        )}
      </div>
    </div>
  );
}

function emptyKey(folder: Folder, searching: boolean): MailKey {
  if (searching) return "empty.search";
  switch (folder) {
    case "inbox":
      return "empty.inbox";
    case "starred":
      return "empty.starred";
    case "spam":
      return "empty.spam";
    case "trash":
      return "empty.trash";
    case "snoozed":
      return "empty.snoozed";
    case "important":
      return "empty.important";
    default:
      return "empty.default";
  }
}

/** Unread badge on an inbox tab: "4 new" on wide screens, just "4" on narrow ones (the label is kept for screen readers). */
function TabBadge({ className, count, label }: { className: string; count: number; label: string }) {
  return (
    <span className={className} aria-label={label}>
      <span className="tab-badge-full" aria-hidden="true">{label}</span>
      <span className="tab-badge-count" aria-hidden="true">{count}</span>
    </span>
  );
}
