import { Fragment, useCallback, useEffect, useState } from "react";
import { Navigate, NavLink, useNavigate, useParams, useSearchParams } from "react-router-dom";
import {
  AlarmClock, AlertOctagon, Archive, Bookmark, Filter, Inbox, Layers, Pencil, Plus, Send, Star, Trash2,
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

const FOLDERS: { id: Folder; name: string; icon: JSX.Element }[] = [
  { id: "inbox", name: "Recibidos", icon: <Inbox size={18} /> },
  { id: "starred", name: "Destacados", icon: <Star size={18} /> },
  { id: "snoozed", name: "Pospuestos", icon: <AlarmClock size={18} /> },
  { id: "important", name: "Importantes", icon: <Bookmark size={18} /> },
  { id: "sent", name: "Enviados", icon: <Send size={18} /> },
  { id: "archive", name: "Archivo", icon: <Archive size={18} /> },
  { id: "spam", name: "Spam", icon: <AlertOctagon size={18} /> },
  { id: "trash", name: "Papelera", icon: <Trash2 size={18} /> },
  { id: "all", name: "Todos", icon: <Layers size={18} /> },
];
const FOLDER_IDS = FOLDERS.map((f) => f.id) as string[];
/** Ancho mínimo para el panel de lectura. */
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
  const { open: openCompose } = useCompose();
  const { prefs } = useMailPrefs();
  const PAGE = prefs.page_size;
  // Panel de lectura (solo en pantallas anchas): lista y conversación a la vez.
  const wide = useMedia(WIDE);
  const split = wide && prefs.reading_pane !== "none" ? prefs.reading_pane : null;

  const labelId = params.labelId ?? null;
  const folder: Folder = labelId ? "all" : FOLDER_IDS.includes(params.folder ?? "") ? (params.folder as Folder) : "inbox";
  // RustMail IA: vistas propias en /mail/ia/<vista> (Resumen de hoy, Seguimiento, Limpieza).
  const aiView: AiView | null =
    !labelId && params.folder === "ia" ? (AI_VIEWS.includes(params.threadId as AiView) ? (params.threadId as AiView) : "resumen") : null;
  const threadId = aiView ? null : params.threadId ?? null;
  // Borradores y Programados: vistas propias de Redactar.
  const composeView = !labelId && COMPOSE_VIEWS.includes(params.folder as ComposeView) ? (params.folder as ComposeView) : null;
  // Las vistas de IA reemplazan a la lista (como Borradores y Programados).
  const followupView = !!aiView;
  const q = search.get("q") ?? "";
  const category: Category = search.get("tab") === "promotions" ? "promotions" : "primary";
  const showTabs = folder === "inbox" && !q && !labelId && prefs.inbox_tabs;
  const sort = folder === "inbox" && !q && !labelId && prefs.inbox_type !== "default" ? prefs.inbox_type : undefined;
  const perMessage = !prefs.conversation_view && folder !== "snoozed";

  const [counts, setCounts] = useState<Counts | null>(null);
  const [labels, setLabels] = useState<Label[]>([]);
  const [threads, setThreads] = useState<Thread[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [cursors, setCursors] = useState<(number | null)[]>([null]); // pila de cursores para "anterior"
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
        // Bóveda: la búsqueda del servidor no ve el contenido; se suma el índice local del navegador.
        setThreads(q && !cursor ? await mergeLocalSearch(q, r.threads) : r.threads);
        setNextCursor(r.next_cursor);
        setError(null);
      } catch (e) {
        setError(e instanceof Error ? e.message : "No se pudo cargar el correo");
      } finally {
        setLoading(false);
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [listKey, cursor],
  );

  // Cambio de carpeta/búsqueda: volver a la primera página y limpiar selección.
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
    loadLabels(); // contadores de no leídos por etiqueta
  }, [loadThreads, loadCounts, loadLabels]);
  useRealtime("mail_changed", refreshAll);

  // IA: clasificación en la lista y avisos solo de lo importante (si el usuario lo pidió).
  const { status: aiStatus } = useAiStatus();
  const aiOn = !!aiStatus?.available;
  const aiSettings = useOrganizeSettings(aiOn);
  const smartNotify = aiOn && !!aiSettings?.notify_only_important && prefs.desktop_notifications;
  useSmartNotifications(smartNotify);
  const triage = useTriageInfo(threads, aiOn && !!aiStatus?.features.triage);
  const [aiSummaries] = useAiSummaries();

  useDesktopNotifications(counts?.inbox_unread, prefs.desktop_notifications && !smartNotify);

  // Título de la pestaña con no leídos.
  useEffect(() => {
    const n = counts?.inbox_unread ?? 0;
    document.title = n ? `Recibidos (${n}) · RustMail` : "RustMail";
  }, [counts]);

  const act = useCallback(
    async (ids: string[], action: ThreadAction, label_id?: string) => {
      if (!ids.length) return;
      // Optimista: quitar de la lista lo que deja de pertenecer a esta vista.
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
          archive: ids.length > 1 ? "Conversaciones archivadas" : "Conversación archivada",
          trash: ids.length > 1 ? "Conversaciones enviadas a la papelera" : "Conversación enviada a la papelera",
          spam: "Marcado como spam",
          not_spam: "Movido a Recibidos",
          delete_forever: "Eliminado definitivamente",
          inbox: "Movido a Recibidos",
        };
        if (msgs[action]) {
          const u = undo[action];
          toast(msgs[action]!, u ? { label: "Deshacer", run: () => void api.threadActions(ids, u).then(refreshAll) } : undefined);
        }
      } catch (e) {
        toast(e instanceof Error ? e.message : "La acción falló");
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
    // Como en los clientes clásicos: tras archivar/borrar se vuelve a la lista.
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
  // En Borradores/Programados la lista es otra: solo se mantiene «c».
  useHotkeys({ c: () => openCompose() }, (!!composeView || followupView) && prefs.keyboard_shortcuts);

  const title = labelId
    ? labels.find((l) => l.id === labelId)?.name ?? "Etiqueta"
    : q
      ? `Resultados de «${q}»`
      : FOLDERS.find((f) => f.id === folder)?.name ?? "";

  const sidebar = (
    <>
      <button type="button" className="compose-btn" onClick={() => openCompose()}>
        <Pencil size={20} /> <span className="label-text">Redactar</span>
      </button>
      <ul className="nav-list">
        {FOLDERS.map((f) => {
          const count = f.id === "inbox" ? counts?.inbox_unread : f.id === "spam" ? counts?.spam_unread : 0;
          return (
            <Fragment key={f.id}>
            <li>
              <NavLink to={`/mail/${f.id}`} className={() => `nav-item${!labelId && !q && !composeView && !followupView && folder === f.id ? " active" : ""}`}>
                {f.icon}
                <span className="label-text">{f.name}</span>
                {!!count && <span className="nav-count">{count}</span>}
              </NavLink>
            </li>
            {f.id === "sent" && <ComposeNavItems active={composeView} />}
            </Fragment>
          );
        })}
      </ul>
      <AiNav status={aiStatus} active={aiView} />
      <div className="nav-section">
        <span className="label-text">Etiquetas</span>
        <button type="button" className="icon-btn small" aria-label="Crear etiqueta" title="Crear etiqueta" onClick={() => setNewLabel(true)}>
          <Plus size={16} />
        </button>
      </div>
      <LabelNav labels={labels} activeId={labelId} onEdit={setEditLabel} />
    </>
  );

  // Ruta antigua de Seguimiento.
  if (!labelId && params.folder === FOLLOWUP_VIEW) return <Navigate to={`${AI_BASE}/seguimiento`} replace />;

  return (
    <AppShell app="mail" sidebar={sidebar} headerActions={<MailSettingsButton />}>
      <button type="button" className="fab" aria-label="Redactar" onClick={() => openCompose()}>
        <Pencil size={22} />
      </button>
      <VacationBanner />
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
                      <Filter size={16} /> Crear filtro con esta búsqueda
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
                <div className="mset-reader-empty muted">Ninguna conversación seleccionada</div>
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
            toast(editLabel ? "Etiqueta guardada" : `Etiqueta «${l.name}» creada`);
            setNewLabel(false);
            setEditLabel(null);
            loadLabels();
          }}
          onDelete={
            editLabel
              ? async () => {
                  const l = editLabel;
                  if (!confirm(`¿Eliminar la etiqueta «${l.name}» y sus subetiquetas? Las conversaciones no se borran.`)) return;
                  setEditLabel(null);
                  await mbox.deleteLabel(l.id).catch(() => toast("No se pudo eliminar"));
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
