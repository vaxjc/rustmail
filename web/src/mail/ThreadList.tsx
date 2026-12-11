import { useEffect, useRef } from "react";
import {
  AlertOctagon, Archive, ArchiveRestore, ChevronLeft, ChevronRight, Inbox, MailOpen, Mail as MailIcon,
  Paperclip, RotateCw, ShoppingBag, Star, Trash2, Bookmark, AlarmClock, BellOff,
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

type Props = {
  title: string;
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
  category: Category;
  counts: Counts | null;
  onCategory: (c: Category) => void;
  page: { index: number; size: number; hasNext: boolean; hasPrev: boolean; next: () => void; prev: () => void };
  /** Tras posponer, silenciar, mover… (recarga lista y contadores). */
  onChanged?: () => void;
  /** Hilo abierto en el panel de lectura (se resalta en la lista). */
  activeId?: string | null;
  /** Barra extra bajo el título (p. ej. «Crear filtro con esta búsqueda»). */
  extra?: React.ReactNode;
  /** Clasificación con IA por conversación (prioridad, resumen, «Requiere respuesta»). */
  ai?: Record<string, TriageInfo>;
  /** Mostrar el resumen de la IA en lugar del fragmento. */
  aiSummaries?: boolean;
};

export function ThreadList(p: Props) {
  const { user } = useAuth();
  // Bóveda: asunto y fragmento descifrados en el navegador.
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
  // Remitente común de la selección (si todas son del mismo y no soy yo).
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

  const who = (t: Thread) => {
    const names = t.participants.map((x) => (user && x.email === user.email ? "yo" : displayName(x)));
    const uniq = [...new Set(names)];
    const shown = uniq.length > 3 ? [uniq[0], "…", ...uniq.slice(-2)] : uniq;
    return shown.join(", ") || "(sin remitente)";
  };

  const from = p.page.index * p.page.size + (p.threads.length ? 1 : 0);
  const to = p.page.index * p.page.size + p.threads.length;
  const labelName = (id: string) => p.labels.find((l) => l.id === id);

  return (
    <div className="thread-list-wrap">
      <div className="toolbar" role="toolbar" aria-label="Acciones">
        <input
          type="checkbox"
          className="check"
          aria-label="Seleccionar todo"
          checked={allSelected}
          ref={(el) => {
            if (el) el.indeterminate = someSelected && !allSelected;
          }}
          onChange={() => p.setSelected(allSelected ? new Set() : new Set(ids))}
        />
        {!someSelected ? (
          <IconButton label="Actualizar" onClick={p.onRefresh}>
            <RotateCw size={18} />
          </IconButton>
        ) : (
          <>
            {p.folder === "archive" || p.folder === "trash" ? (
              <IconButton label="Mover a Recibidos" onClick={() => p.onAction(sel, "inbox")}>
                <ArchiveRestore size={18} />
              </IconButton>
            ) : (
              <IconButton label="Archivar (e)" onClick={() => p.onAction(sel, "archive")}>
                <Archive size={18} />
              </IconButton>
            )}
            {p.folder === "spam" ? (
              <IconButton label="No es spam" onClick={() => p.onAction(sel, "not_spam")}>
                <Inbox size={18} />
              </IconButton>
            ) : (
              <IconButton label="Marcar como spam" onClick={() => p.onAction(sel, "spam")}>
                <AlertOctagon size={18} />
              </IconButton>
            )}
            {p.folder === "trash" ? (
              <button
                type="button"
                className="btn text danger"
                onClick={() => confirm("¿Eliminar definitivamente? No se puede deshacer.") && p.onAction(sel, "delete_forever")}
              >
                Eliminar definitivamente
              </button>
            ) : (
              <IconButton label="Eliminar (#)" onClick={() => p.onAction(sel, "trash")}>
                <Trash2 size={18} />
              </IconButton>
            )}
            <span className="toolbar-sep" />
            <IconButton label="Marcar como leído" onClick={() => p.onAction(sel, "read")}>
              <MailOpen size={18} />
            </IconButton>
            <IconButton label="Marcar como no leído" onClick={() => p.onAction(sel, "unread")}>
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
          <IconButton label="Más recientes" onClick={p.page.prev} disabled={!p.page.hasPrev}>
            <ChevronLeft size={18} />
          </IconButton>
          <IconButton label="Más antiguos" onClick={p.page.next} disabled={!p.page.hasNext}>
            <ChevronRight size={18} />
          </IconButton>
        </div>
      </div>

      {p.showTabs && (
        <div className="tabs" role="tablist">
          <button type="button" role="tab" aria-selected={p.category === "primary"} className={`tab${p.category === "primary" ? " on" : ""}`} onClick={() => p.onCategory("primary")}>
            <Inbox size={18} /> Principal
            {!!p.counts?.primary_unread && <span className="tab-badge">{p.counts.primary_unread} nuevos</span>}
          </button>
          <button type="button" role="tab" aria-selected={p.category === "promotions"} className={`tab promo${p.category === "promotions" ? " on" : ""}`} onClick={() => p.onCategory("promotions")}>
            <ShoppingBag size={18} /> Promociones
            {!!p.counts?.promotions_unread && <span className="tab-badge promo">{p.counts.promotions_unread} nuevos</span>}
          </button>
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
            {p.error} <button type="button" className="btn text" onClick={p.onRefresh}>Reintentar</button>
          </div>
        ) : p.threads.length === 0 ? (
          <div className="empty">{emptyText(p.folder, p.title)}</div>
        ) : (
          shownThreads.map((t, i) => (
            <div
              key={t.message_id ?? t.id}
              role="listitem"
              data-index={i}
              aria-current={p.activeId === t.id ? "true" : undefined}
              className={`thread-row${t.unread ? " unread" : ""}${p.selected.has(t.id) ? " selected" : ""}${i === p.focus ? " focused" : ""}${p.activeId === t.id ? " mset-active" : ""}`}
              onClick={() => {
                p.setFocus(i);
                p.onOpen(t.id);
              }}
            >
              {i === p.focus && <span className="focus-bar" aria-hidden="true" />}
              <input
                type="checkbox"
                className="check"
                aria-label="Seleccionar conversación"
                checked={p.selected.has(t.id)}
                onClick={(e) => e.stopPropagation()}
                onChange={() => toggle(t.id)}
              />
              <button
                type="button"
                className={`star${t.starred ? " on" : ""}`}
                aria-label={t.starred ? "Quitar destacado" : "Destacar"}
                aria-pressed={t.starred}
                onClick={(e) => {
                  e.stopPropagation();
                  p.onAction([t.id], t.starred ? "unstar" : "star");
                }}
              >
                <Star size={18} fill={t.starred ? "currentColor" : "none"} />
              </button>
              {prefs.importance_markers && (
                <span className={`mset-imp${t.important ? " on" : ""}`} title={t.important ? "Importante" : undefined}>
                  {t.important ? <Bookmark size={16} fill="currentColor" aria-label="Importante" /> : null}
                </span>
              )}
              <span className="row-from">
                {who(t)}
                {t.message_count > 1 && <span className="row-count"> {t.message_count}</span>}
              </span>
              <span className="row-main">
                {t.labels.map((id) => {
                  const l = labelName(id);
                  return l ? (
                    <span key={id} className="label-chip" style={{ background: (l.color ?? "#64748b") + "22", color: l.color ?? "#475569" }}>
                      {l.name}
                    </span>
                  ) : null;
                })}
                {t.muted && <BellOff size={14} className="mset-row-icon" aria-label="Silenciada" />}
                <PriorityDot info={p.ai?.[t.id]} />
                <ReplyChip info={p.ai?.[t.id]} />
                <span className="row-subject">{t.subject || "(sin asunto)"}</span>
                {p.aiSummaries && p.ai?.[t.id]?.summary ? (
                  <span className="row-snippet aio-summary" title="Resumen de la IA"> — {p.ai[t.id].summary}</span>
                ) : (
                  t.snippet && <span className="row-snippet"> — {t.snippet}</span>
                )}
              </span>
              {t.has_attachments && <Paperclip size={16} className="row-clip" aria-label="Con adjuntos" />}
              {p.folder === "snoozed" && t.snoozed_until ? (
                <span className="row-date mset-snooze-date" title="Vuelve a Recibidos">
                  <AlarmClock size={14} aria-hidden="true" /> {listDate(t.snoozed_until)}
                </span>
              ) : (
                <span className="row-date">{listDate(t.last_message_at)}</span>
              )}
              <span className="row-hover-actions" onClick={(e) => e.stopPropagation()}>
                <IconButton label="Archivar" onClick={() => p.onAction([t.id], p.folder === "archive" ? "inbox" : "archive")}>
                  <Archive size={18} />
                </IconButton>
                <IconButton label="Eliminar" onClick={() => p.onAction([t.id], "trash")}>
                  <Trash2 size={18} />
                </IconButton>
                <IconButton label={t.unread ? "Marcar como leído" : "Marcar como no leído"} onClick={() => p.onAction([t.id], t.unread ? "read" : "unread")}>
                  {t.unread ? <MailOpen size={18} /> : <MailIcon size={18} />}
                </IconButton>
              </span>
            </div>
          ))
        )}
      </div>
    </div>
  );
}

function emptyText(folder: Folder, title: string): string {
  if (title.startsWith("Resultados")) return "No hay mensajes que coincidan con tu búsqueda.";
  switch (folder) {
    case "inbox":
      return "¡Todo al día! No hay conversaciones aquí.";
    case "starred":
      return "No hay conversaciones destacadas. Destaca mensajes para encontrarlos aquí.";
    case "spam":
      return "¡Bien! No hay spam.";
    case "trash":
      return "No hay conversaciones en la papelera.";
    case "snoozed":
      return "No hay conversaciones pospuestas. Pospón una para que vuelva a Recibidos cuando la necesites.";
    case "important":
      return "No hay conversaciones importantes.";
    default:
      return "No hay conversaciones.";
  }
}
