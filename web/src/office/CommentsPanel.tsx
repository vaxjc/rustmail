// Comentarios anclados (genérico): hilos, respuestas, resolver/reabrir, editar, borrar y @menciones.
// Cada editor aporta un `CommentAnchorAdapter` que sabe capturar la selección y volver a ella.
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

export type CommentAnchorAdapter = {
  /** Ancla y texto citado de la selección actual; `null` si no hay nada seleccionado. */
  capture(): { anchor: string; quote: string } | null;
  /** ¿Sigue existiendo el texto anclado? (si no, el hilo se muestra como «texto borrado»). */
  exists?(anchor: string): boolean;
  /** Lleva la vista al ancla y la selecciona. */
  focus?(anchor: string): void;
  /** Hilos abiertos y el activo, para resaltarlos en el documento. */
  highlight?(threads: { id: string; anchor: string }[], active: string | null): void;
};

export type Thread = { root: OfficeComment; replies: OfficeComment[] };

export function groupThreads(list: OfficeComment[]): Thread[] {
  const roots = list.filter((c) => !c.parent_id);
  return roots.map((root) => ({ root, replies: list.filter((c) => c.parent_id === root.id) }));
}

/** Carga los comentarios y los recarga cuando el servidor avisa (`{t: "comments"}`). */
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
  if (!/@\S*$/.test(text)) return null;
  return <div className="ofc-hint">Menciona con @correo completo (p. ej. @ana@empresa.com): recibirá un aviso por correo.</div>;
}

function Composer({ placeholder, onSubmit, onCancel, autoFocus, initial = "" }: { placeholder: string; onSubmit: (t: string) => Promise<void>; onCancel?: () => void; autoFocus?: boolean; initial?: string }) {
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
            Cancelar
          </button>
        )}
        <button type="button" className="btn primary small" disabled={!text.trim() || busy} onClick={() => void submit()}>
          Comentar
        </button>
      </div>
    </div>
  );
}

function CommentBody({ c, itemId, canEdit, canDelete, onChanged }: { c: OfficeComment; itemId: string; canEdit: boolean; canDelete: boolean; onChanged: () => void }) {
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
            label="Más opciones"
            align="right"
            trigger={<MoreVertical size={16} />}
            items={[
              { label: "Editar", icon: <Pencil size={16} />, hidden: !canEdit, onClick: () => setEditing(true) },
              {
                label: "Borrar",
                icon: <Trash2 size={16} />,
                hidden: !canDelete,
                onClick: () => {
                  if (!confirm(c.parent_id ? "¿Borrar esta respuesta?" : "¿Borrar el comentario y sus respuestas?")) return;
                  officeApi.deleteComment(itemId, c.id).then(onChanged, (e) => toast(errText(e)));
                },
              },
            ]}
          />
        )}
      </div>
      {editing ? (
        <Composer
          placeholder="Editar comentario"
          initial={c.body}
          autoFocus
          onCancel={() => setEditing(false)}
          onSubmit={async (t) => {
            await officeApi.updateComment(itemId, c.id, { body: t }).catch((e) => toast(errText(e)));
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
  /** Comentario nuevo en preparación (ancla capturada de la selección). */
  draft: { anchor: string; quote: string } | null;
  onDraftDone: () => void;
  active: string | null;
  onActive: (id: string | null) => void;
  onClose: () => void;
}) {
  const { user } = useAuth();
  const toast = useToast();
  const { list, reload } = useComments(itemId, provider);
  const [showResolved, setShowResolved] = useState(false);
  const threads = useMemo(() => groupThreads(list ?? []), [list]);
  const open = useMemo(() => threads.filter((t) => !t.root.resolved_at), [threads]);
  const shown = showResolved ? threads : open;
  // Solo cuando cambian los hilos o el activo (resaltar puede volver a pintar el editor).
  const anchors = useMemo(() => open.map((t) => ({ id: t.root.id, anchor: t.root.anchor })), [open]);

  useEffect(() => {
    adapter?.highlight?.(anchors, active);
  }, [adapter, anchors, active]);
  useEffect(() => () => adapter?.highlight?.([], null), [adapter]);

  const add = async (body: string, extra: { anchor?: string; quote?: string; parent_id?: string }) => {
    try {
      const r = await officeApi.addComment(itemId, { body, ...extra });
      if (r.mentioned_without_access.length) toast(`Sin acceso al documento (no se les avisó): ${r.mentioned_without_access.join(", ")}. Compártelo con ellos.`);
      else if (r.notified.length) toast(`Se avisó por correo a ${r.notified.join(", ")}`);
      reload();
      return r.comment;
    } catch (e) {
      toast(errText(e));
      throw e;
    }
  };

  return (
    <aside className="ofc-side" aria-label="Comentarios">
      <div className="ofc-side-head">
        <h2>Comentarios</h2>
        <label className="ofc-side-toggle">
          <input type="checkbox" checked={showResolved} onChange={(e) => setShowResolved(e.target.checked)} /> Resueltos
        </label>
        <button type="button" className="icon-btn" aria-label="Cerrar comentarios" title="Cerrar" onClick={onClose}>
          <X size={18} />
        </button>
      </div>
      <div className="ofc-side-body">
        {draft && (
          <div className="ofc-thread on">
            {draft.quote && <blockquote className="ofc-quote">{draft.quote}</blockquote>}
            <Composer
              placeholder="Escribe un comentario…"
              autoFocus
              onCancel={onDraftDone}
              onSubmit={async (t) => {
                const c = await add(t, { anchor: draft.anchor, quote: draft.quote });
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
            <p>{canComment ? "Selecciona texto y pulsa «Comentar» para empezar una conversación." : "No hay comentarios."}</p>
          </div>
        )}
        {shown.map((t) => {
          const gone = adapter?.exists && t.root.anchor ? !adapter.exists(t.root.anchor) : false;
          const isActive = active === t.root.id;
          return (
            <div
              key={t.root.id}
              className={`ofc-thread${isActive ? " on" : ""}${t.root.resolved_at ? " resolved" : ""}`}
              onClick={() => {
                onActive(t.root.id);
                if (t.root.anchor && !gone) adapter?.focus?.(t.root.anchor);
              }}
            >
              <div className="ofc-thread-top">
                {t.root.quote && <blockquote className={`ofc-quote${gone ? " gone" : ""}`}>{t.root.quote}</blockquote>}
                {canComment && (
                  <button
                    type="button"
                    className="icon-btn"
                    aria-label={t.root.resolved_at ? "Volver a abrir" : "Resolver"}
                    title={t.root.resolved_at ? "Volver a abrir" : "Marcar como resuelto"}
                    onClick={(e) => {
                      e.stopPropagation();
                      officeApi.updateComment(itemId, t.root.id, { resolved: !t.root.resolved_at }).then(reload, (er) => toast(errText(er)));
                    }}
                  >
                    {t.root.resolved_at ? <RotateCcw size={16} /> : <Check size={16} />}
                  </button>
                )}
              </div>
              {gone && <div className="ofc-hint">El texto comentado se ha borrado.</div>}
              {[t.root, ...t.replies].map((c) => (
                <CommentBody key={c.id} c={c} itemId={itemId} canEdit={c.author_id === user?.id} canDelete={c.author_id === user?.id || canEditDoc} onChanged={reload} />
              ))}
              {t.root.resolved_at && <div className="ofc-hint">Resuelto por {t.root.resolved_by_name ?? "alguien"} · {relative(t.root.resolved_at)}</div>}
              {isActive && canComment && <Composer placeholder="Responder…" onSubmit={async (b) => void (await add(b, { parent_id: t.root.id }))} />}
            </div>
          );
        })}
      </div>
    </aside>
  );
}
