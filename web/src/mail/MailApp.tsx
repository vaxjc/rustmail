import { QuotaBanner } from "./features/QuotaBanner";
import { Fragment, useCallback, useEffect, useState, type JSX } from "react";
import { Navigate, NavLink, useLocation, useNavigate, useParams, useSearchParams } from "react-router-dom";
import {
  AlarmClock, AlertOctagon, BookUser, Archive, Bookmark, Filter, Inbox, Layers, Pencil, Plus, Send, Star, Trash2,
} from "lucide-react";
import { api, type Category, type Counts, type Folder, type Label, type Thread, type ThreadAction } from "../api";
import { AppShell } from "../shell/AppShell";
import { useRealtime } from "../lib/realtime";
import { useHotkeys } from "../lib/hotkeys";
import { useToast } from "../lib/toast";
import { useMedia } from "../lib/useMedia";
import { LabelNav, MailSettingsButton, VacationBanner } from "./MailboxChrome";
import { LabelDialog } from "./settings/LabelDialog";
import { MailPrefsProvider, useDesktopNotifications, useMailPrefs } from "./settings/prefs";
import { mbox } from "./settings/mailboxApi";
import { ComposeProvider, useCompose } from "./Compose";
import { ThreadList } from "./ThreadList";
import { mergeLocalSearch } from "../vault/store";
import { ThreadView, type ReplyMode } from "./ThreadView";
import { ShortcutsHelp } from "./ShortcutsHelp";
import { COMPOSE_VIEWS, ComposeNavItems, DraftList, type ComposeView } from "./compose/DraftList";
import { useAiStatus, useAiSummaries, useOrganizeSettings, useSmartNotifications, useTriageInfo } from "./ai/organize/hooks";
import { FOLLOWUP_VIEW, FollowupList } from "./ai/organize/FollowupList";
import { AI_BASE, AI_VIEWS, type AiView } from "./ai/organize/AiUi";
import { AiNav } from "./ai/organize/AiNav";
import { DigestPage } from "./ai/organize/DigestPage";
import { CleanupPage } from "./ai/organize/CleanupPage";
import { AI_QUERY_PARAM, AiSearchChip } from "./ai/organize/AiSearch";
import { useT as useTabT } from "./tabTitle.i18n";
import { useT, t as tGlobal } from "./i18n";

// Names are catalogue keys, translated when rendering (so they follow a language switch).
const FOLDERS = [
  { id: "inbox", nameKey: "folder.inbox", icon: <Inbox size={18} /> },
  { id: "starred", nameKey: "folder.starred", icon: <Star size={18} /> },
  { id: "snoozed", nameKey: "folder.snoozed", icon: <AlarmClock size={18} /> },
  { id: "important", nameKey: "folder.important", icon: <Bookmark size={18} /> },
  { id: "sent", nameKey: "folder.sent", icon: <Send size={18} /> },
  { id: "archive", nameKey: "folder.archive", icon: <Archive size={18} /> },
  { id: "spam", nameKey: "folder.spam", icon: <AlertOctagon size={18} /> },
  { id: "trash", nameKey: "folder.trash", icon: <Trash2 size={18} /> },
  { id: "all", nameKey: "folder.all", icon: <Layers size={18} /> },
] as const satisfies readonly { id: Folder; nameKey: string; icon: JSX.Element }[];
const FOLDER_IDS = FOLDERS.map((f) => f.id) as string[];
/** Minimum width for the reading pane. */
const WIDE = "(min-width: 1100px)";

export function MailApp() {
  return (
    <MailPrefsProvider>
      <ComposeProvider>
        <MailInner />
      </ComposeProvider>
    </MailPrefsProvider>
  );
}

function MailInner() {
  const params = useParams<{ folder?: string; labelId?: string; threadId?: string }>();
  const [search, setSearch] = useSearchParams();
  const navigate = useNavigate();
  const toast = useToast();
  const t = useT();
  const { open: openCompose } = useCompose();
  const { prefs } = useMailPrefs();
  // Other apps open a prefilled message by navigating here with `state.compose` (e.g. a meeting summary).
  const location = useLocation();
  const prefill = (location.state as { compose?: { to?: string[]; subject?: string; html?: string } } | null)?.compose;
  useEffect(() => {
    if (!prefill) return;
    openCompose({ to: prefill.to ?? [], subject: prefill.subject ?? "", ...(prefill.html ? { html: prefill.html } : {}) });
    navigate(location.pathname + location.search, { replace: true, state: null });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [prefill]);
  const PAGE = prefs.page_size;
  // Reading pane (wide screens only): list and conversation side by side.
  const wide = useMedia(WIDE);
  const split = wide && prefs.reading_pane !== "none" ? prefs.reading_pane : null;

  const labelId = params.labelId ?? null;
  const folder: Folder = labelId ? "all" : FOLDER_IDS.includes(params.folder ?? "") ? (params.folder as Folder) : "inbox";
  // RustMail AI: its own views under /mail/ia/<view> (Today's summary, Follow-ups, Cleanup).
  const aiView: AiView | null =
    !labelId && params.folder === "ia" ? (AI_VIEWS.includes(params.threadId as AiView) ? (params.threadId as AiView) : "resumen") : null;
  const threadId = aiView ? null : params.threadId ?? null;
  // Drafts and Scheduled: Compose's own views.
  const composeView = !labelId && COMPOSE_VIEWS.includes(params.folder as ComposeView) ? (params.folder as ComposeView) : null;
  // The AI views replace the list (like Drafts and Scheduled).
  const followupView = !!aiView;
  const q = search.get("q") ?? "";
  const tabParam = search.get("tab");
  const category: Category =
    tabParam === "promotions" ? "promotions" : tabParam === "notifications" && prefs.notifications_tab ? "notifications" : "primary";
  const showTabs = folder === "inbox" && !q && !labelId && prefs.inbox_tabs;
  const sort = folder === "inbox" && !q && !labelId && prefs.inbox_type !== "default" ? prefs.inbox_type : undefined;
  const perMessage = !prefs.conversation_view && folder !== "snoozed";

  const [counts, setCounts] = useState<Counts | null>(null);
  const [labels, setLabels] = useState<Label[]>([]);
  const [threads, setThreads] = useState<Thread[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [cursors, setCursors] = useState<(number | null)[]>([null]); // cursor stack for "previous"
  const [nextCursor, setNextCursor] = useState<number | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [focus, setFocus] = useState(0);
  const [help, setHelp] = useState(false);
  const [newLabel, setNewLabel] = useState(false);
  const [editLabel, setEditLabel] = useState<Label | null>(null);
  const [replyRequest, setReplyRequest] = useState<{ mode: ReplyMode; n: number } | null>(null);

  const listKey = `${folder}|${labelId}|${q}|${showTabs ? category : ""}|${sort ?? ""}|${perMessage}|${PAGE}`;
  const cursor = cursors[cursors.length - 1];

  const base = labelId ? `/mail/label/${labelId}` : `/mail/${folder}`;
  const keepSearch = search.toString() ? `?${search.toString()}` : "";

  const loadCounts = useCallback(() => {
    api.counts().then(setCounts).catch(() => {});
  }, []);
  const loadLabels = useCallback(() => {
    api.labels().then((r) => setLabels(r.labels)).catch(() => {});
  }, []);

  const loadThreads = useCallback(
    async (quiet = false) => {
      if (!quiet) setLoading(true);
      try {
        const r = await api.threads({
          folder,
          category: showTabs ? category : undefined,
          label: labelId ?? undefined,
          q: q || undefined,
          cursor,
          limit: PAGE,
          sort,
          view: perMessage ? "messages" : undefined,
        });
        // Vault: server search can't see the content; the browser's local index is added.
        setThreads(q && !cursor ? await mergeLocalSearch(q, r.threads) : r.threads);
        setNextCursor(r.next_cursor);
        setError(null);
      } catch (e) {
        setError(e instanceof Error ? e.message : tGlobal("list.loadFailed"));
      } finally {
        setLoading(false);
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [listKey, cursor],
  );

  // Folder/search change: go back to the first page and clear the selection.
  useEffect(() => {
    setCursors([null]);
    setSelected(new Set());
    setFocus(0);
  }, [listKey]);

  useEffect(() => {
    void loadThreads();
  }, [loadThreads]);
  useEffect(() => {
    loadCounts();
    loadLabels();
  }, [loadCounts, loadLabels]);

  const refreshAll = useCallback(() => {
    void loadThreads(true);
    loadCounts();
    loadLabels(); // unread counters per label
  }, [loadThreads, loadCounts, loadLabels]);
  useRealtime("mail_changed", refreshAll);

  // AI: classification in the list and notifications only for what's important (if the user asked for it).
  const { status: aiStatus } = useAiStatus();
  const aiOn = !!aiStatus?.available;
  const aiSettings = useOrganizeSettings(aiOn);
  const smartNotify = aiOn && !!aiSettings?.notify_only_important && prefs.desktop_notifications;
  useSmartNotifications(smartNotify);
  const triage = useTriageInfo(threads, aiOn && !!aiStatus?.features.triage);
  const [aiSummaries] = useAiSummaries();

  useDesktopNotifications(counts?.inbox_unread, prefs.desktop_notifications && !smartNotify);

  // Tab title with unread count.
  const tTab = useTabT();
  useEffect(() => {
    const n = counts?.inbox_unread ?? 0;
    document.title = n ? tTab("tab.unread", { count: n }) : "RustMail";
  }, [counts, tTab]);

  const act = useCallback(
    async (ids: string[], action: ThreadAction, label_id?: string) => {
      if (!ids.length) return;
      // Optimistic: remove from the list what no longer belongs to this view.
      const leaves: ThreadAction[] = ["archive", "trash", "spam", "delete_forever"];
      if (folder === "inbox" && leaves.includes(action)) setThreads((t) => t.filter((x) => !ids.includes(x.id)));
      else if ((folder === "spam" && action === "not_spam") || (folder === "trash" && action === "inbox") || (folder === "archive" && action === "inbox"))
        setThreads((t) => t.filter((x) => !ids.includes(x.id)));
      else if (leaves.includes(action) && folder !== "all") setThreads((t) => t.filter((x) => !ids.includes(x.id)));
      else
        setThreads((t) =>
          t.map((x) =>
            !ids.includes(x.id)
              ? x
              : action === "read"
                ? { ...x, unread: false }
                : action === "unread"
                  ? { ...x, unread: true }
                  : action === "star"
                    ? { ...x, starred: true }
                    : action === "unstar"
                      ? { ...x, starred: false }
                      : action === "add_label" && label_id
                        ? { ...x, labels: [...new Set([...x.labels, label_id])] }
                        : action === "remove_label" && label_id
                          ? { ...x, labels: x.labels.filter((l) => l !== label_id) }
                          : x,
          ),
        );
      setSelected(new Set());
      try {
        await api.threadActions(ids, action, label_id);
        const undo: Partial<Record<ThreadAction, ThreadAction>> = { archive: "inbox", trash: "inbox", spam: "not_spam" };
        const msgs: Partial<Record<ThreadAction, string>> = {
          archive: tGlobal("toast.archived", { count: ids.length }),
          trash: tGlobal("toast.trashed", { count: ids.length }),
          spam: tGlobal("toast.spam"),
          not_spam: tGlobal("toast.movedToInbox"),
          delete_forever: tGlobal("toast.deletedForever"),
          inbox: tGlobal("toast.movedToInbox"),
        };
        if (msgs[action]) {
          const u = undo[action];
          toast(msgs[action]!, u ? { label: tGlobal("toast.undo"), run: () => void api.threadActions(ids, u).then(refreshAll) } : undefined);
        }
      } catch (e) {
        toast(e instanceof Error ? e.message : tGlobal("toast.actionFailed"));
      } finally {
        refreshAll();
      }
    },
    [folder, refreshAll, toast],
  );

  const openThread = (id: string) => navigate(`${base}/${id}${keepSearch}`);
  const backToList = () => navigate(`${base}${keepSearch}`);

  const focusedId = threads[Math.min(focus, threads.length - 1)]?.id;
  const currentIndex = threadId ? threads.findIndex((t) => t.id === threadId) : -1;
  const targetIds = selected.size ? [...selected] : threadId ? [threadId] : focusedId ? [focusedId] : [];

  const afterRemoveFromView = () => {
    if (!threadId || split) return;
    // As in classic clients: after archiving/deleting, go back to the list.
    backToList();
  };

  useHotkeys({
    c: () => openCompose(),
    "/": () => document.getElementById("mail-search")?.focus(),
    "?": () => setHelp(true),
    j: () => {
      if (threadId) {
        const next = threads[currentIndex + 1];
        if (next) openThread(next.id);
      } else setFocus((f) => Math.min(threads.length - 1, f + 1));
    },
    k: () => {
      if (threadId) {
        const prev = threads[currentIndex - 1];
        if (prev) openThread(prev.id);
      } else setFocus((f) => Math.max(0, f - 1));
    },
    o: () => !threadId && focusedId && openThread(focusedId),
    Enter: () => !threadId && focusedId && openThread(focusedId),
    u: () => threadId && backToList(),
    x: () => {
      if (threadId || !focusedId) return;
      setSelected((s) => {
        const n = new Set(s);
        if (n.has(focusedId)) n.delete(focusedId);
        else n.add(focusedId);
        return n;
      });
    },
    e: () => {
      void act(targetIds, folder === "archive" ? "inbox" : "archive");
      afterRemoveFromView();
    },
    "#": () => {
      void act(targetIds, "trash");
      afterRemoveFromView();
    },
    s: () => {
      const id = threadId ?? focusedId;
      const t = threads.find((x) => x.id === id);
      if (id) void act([id], t?.starred ? "unstar" : "star");
    },
    I: () => void act(targetIds, "read"),
    U: () => {
      void act(targetIds, "unread");
      if (threadId) backToList();
    },
    r: () => threadId && setReplyRequest({ mode: "reply", n: Date.now() }),
    a: () => threadId && setReplyRequest({ mode: "replyAll", n: Date.now() }),
    f: () => threadId && setReplyRequest({ mode: "forward", n: Date.now() }),
  }, !composeView && !followupView && prefs.keyboard_shortcuts);
  // In Drafts/Scheduled the list is different: only "c" is kept.
  useHotkeys({ c: () => openCompose() }, (!!composeView || followupView) && prefs.keyboard_shortcuts);

  const title = labelId
    ? labels.find((l) => l.id === labelId)?.name ?? t("title.label")
    : q
      ? t("title.results", { q })
      : (() => {
          const f = FOLDERS.find((x) => x.id === folder);
          return f ? t(f.nameKey) : "";
        })();

  const sidebar = (
    <>
      <button type="button" className="compose-btn" onClick={() => openCompose()}>
        <Pencil size={20} /> <span className="label-text">{t("nav.compose")}</span>
      </button>
      <ul className="nav-list">
        {FOLDERS.map((f) => {
          const count = f.id === "inbox" ? counts?.inbox_unread : f.id === "spam" ? counts?.spam_unread : 0;
          return (
            <Fragment key={f.id}>
            <li>
              <NavLink to={`/mail/${f.id}`} className={() => `nav-item${!labelId && !q && !composeView && !followupView && folder === f.id ? " active" : ""}`}>
                {f.icon}
                <span className="label-text">{t(f.nameKey)}</span>
                {!!count && <span className="nav-count">{count}</span>}
              </NavLink>
            </li>
            {f.id === "sent" && <ComposeNavItems active={composeView} />}
            </Fragment>
          );
        })}
        {/* The address book has its own page (also in the app switcher). */}
        <li>
          <NavLink to="/contacts" className="nav-item">
            <BookUser size={18} />
            <span className="label-text">{t("app.contacts")}</span>
          </NavLink>
        </li>
      </ul>
      <AiNav status={aiStatus} active={aiView} />
      <div className="nav-section">
        <span className="label-text">{t("nav.labels")}</span>
        <button type="button" className="icon-btn small" aria-label={t("nav.createLabel")} title={t("nav.createLabel")} onClick={() => setNewLabel(true)}>
          <Plus size={16} />
        </button>
      </div>
      <LabelNav labels={labels} activeId={labelId} onEdit={setEditLabel} />
    </>
  );

  // Old Follow-ups route.
  if (!labelId && params.folder === FOLLOWUP_VIEW) return <Navigate to={`${AI_BASE}/seguimiento`} replace />;

  return (
    <AppShell app="mail" sidebar={sidebar} headerActions={<MailSettingsButton />}>
      <button type="button" className="fab" aria-label={t("nav.compose")} onClick={() => openCompose()}>
        <Pencil size={22} />
      </button>
      <VacationBanner />
      <QuotaBanner />
      <div className={`mail-pane${split && !composeView && !followupView ? ` mset-split mset-split-${split}` : ""}`}>
        {aiView === "seguimiento" ? (
          <FollowupList available={aiOn && !!aiStatus?.features.triage} reason={aiStatus?.reason} />
        ) : aiView === "limpieza" ? (
          <CleanupPage onChanged={refreshAll} />
        ) : aiView === "resumen" ? (
          <DigestPage enabled={aiOn && !!aiStatus?.features.digest} reason={aiStatus?.reason} />
        ) : composeView ? (
          <DraftList view={composeView} />
        ) : threadId && !split ? (
          <ThreadView
            key={threadId}
            threadId={threadId}
            labels={labels}
            replyRequest={replyRequest}
            position={currentIndex >= 0 ? { index: currentIndex, total: threads.length } : null}
            onBack={backToList}
            onPrev={currentIndex > 0 ? () => openThread(threads[currentIndex - 1].id) : undefined}
            onNext={currentIndex >= 0 && currentIndex < threads.length - 1 ? () => openThread(threads[currentIndex + 1].id) : undefined}
            onAction={(action, label_id) => {
              void act([threadId], action, label_id);
              if (["archive", "trash", "spam", "delete_forever", "unread"].includes(action)) afterRemoveFromView();
            }}
            onChanged={refreshAll}
            folder={folder}
          />
        ) : (
          <>
          <ThreadList
            title={title}
            searching={!!q}
            folder={folder}
            threads={threads}
            labels={labels}
            loading={loading}
            error={error}
            selected={selected}
            setSelected={setSelected}
            focus={focus}
            setFocus={setFocus}
            onOpen={openThread}
            onAction={act}
            onRefresh={() => void loadThreads()}
            showTabs={showTabs}
            showNotificationsTab={prefs.notifications_tab}
            category={category}
            counts={counts}
            onCategory={(c) => {
              const s = new URLSearchParams(search);
              if (c === "primary") s.delete("tab");
              else s.set("tab", c);
              setSearch(s);
            }}
            page={{
              index: cursors.length - 1,
              size: PAGE,
              hasNext: nextCursor !== null,
              hasPrev: cursors.length > 1,
              next: () => nextCursor !== null && setCursors((c) => [...c, nextCursor]),
              prev: () => setCursors((c) => (c.length > 1 ? c.slice(0, -1) : c)),
            }}
            onChanged={refreshAll}
            activeId={split ? threadId : null}
            ai={triage}
            aiSummaries={aiSummaries}
            extra={
              q ? (
                <>
                  {search.get(AI_QUERY_PARAM) && (
                    <AiSearchChip
                      query={q}
                      asked={search.get(AI_QUERY_PARAM) ?? ""}
                      onDismiss={() => {
                        const s = new URLSearchParams(search);
                        s.delete(AI_QUERY_PARAM);
                        setSearch(s, { replace: true });
                      }}
                    />
                  )}
                  <div className="mset-search-bar">
                    <button type="button" className="btn text small" onClick={() => navigate(`/mail/settings/filtros?q=${encodeURIComponent(q)}`)}>
                      <Filter size={16} /> {t("search.createFilter")}
                    </button>
                  </div>
                </>
              ) : null
            }
          />
          {split && (
            <div className="mset-reader">
              {threadId ? (
                <ThreadView
                  key={threadId}
                  threadId={threadId}
                  labels={labels}
                  replyRequest={replyRequest}
                  position={currentIndex >= 0 ? { index: currentIndex, total: threads.length } : null}
                  onBack={backToList}
                  onPrev={currentIndex > 0 ? () => openThread(threads[currentIndex - 1].id) : undefined}
                  onNext={currentIndex >= 0 && currentIndex < threads.length - 1 ? () => openThread(threads[currentIndex + 1].id) : undefined}
                  onAction={(action, label_id) => {
                    void act([threadId], action, label_id);
                    if (["archive", "trash", "spam", "delete_forever"].includes(action)) backToList();
                  }}
                  onChanged={refreshAll}
                  folder={folder}
                />
              ) : (
                <div className="mset-reader-empty muted">{t("reader.empty")}</div>
              )}
            </div>
          )}
          </>
        )}
      </div>
      {help && <ShortcutsHelp onClose={() => setHelp(false)} />}
      {(newLabel || editLabel) && (
        <LabelDialog
          label={editLabel}
          labels={labels}
          onClose={() => {
            setNewLabel(false);
            setEditLabel(null);
          }}
          onSaved={(l) => {
            toast(editLabel ? t("label.saved") : t("label.created", { name: l.name }));
            setNewLabel(false);
            setEditLabel(null);
            loadLabels();
          }}
          onDelete={
            editLabel
              ? async () => {
                  const l = editLabel;
                  if (!confirm(t("label.deleteConfirm", { name: l.name }))) return;
                  setEditLabel(null);
                  await mbox.deleteLabel(l.id).catch(() => toast(t("label.deleteFailed")));
                  loadLabels();
                  if (labelId === l.id) navigate("/mail/inbox");
                }
              : undefined
          }
        />
      )}
    </AppShell>
  );
}
