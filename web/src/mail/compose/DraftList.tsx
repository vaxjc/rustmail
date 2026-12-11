import { useCallback, useEffect, useState } from "react";
import { NavLink } from "react-router-dom";
import { Clock, FileEdit, Paperclip, Pencil, RotateCw, Trash2, X } from "lucide-react";
import { ApiError, composeApi, type ServerDraft } from "../../api";
import { listDate } from "../../lib/format";
import { useRealtime } from "../../lib/realtime";
import { useToast } from "../../lib/toast";
import { Dialog, IconButton, Spinner } from "../../lib/ui";
import { useCompose } from "../Compose";
import { scheduleLabel } from "./html";

export type ComposeView = "drafts" | "scheduled";
export const COMPOSE_VIEWS: ComposeView[] = ["drafts", "scheduled"];

function recipients(d: ServerDraft): string {
  const all = [...d.to, ...d.cc, ...d.bcc];
  if (!all.length) return "(sin destinatarios)";
  return all.length > 2 ? `${all.slice(0, 2).join(", ")} y ${all.length - 2} más` : all.join(", ");
}

/** Contadores para la barra lateral; se actualizan con cada cambio de correo. */
export function useDraftCounts() {
  const [c, setC] = useState({ drafts: 0, scheduled: 0 });
  const load = useCallback(() => {
    composeApi.draftCounts().then(setC).catch(() => {});
  }, []);
  useEffect(load, [load]);
  useRealtime("mail_changed", load);
  return c;
}

/** Entradas «Borradores» y «Programados» de la barra lateral. */
export function ComposeNavItems({ active }: { active: string | null }) {
  const c = useDraftCounts();
  const items = [
    { id: "drafts", name: "Borradores", icon: <FileEdit size={18} />, count: c.drafts },
    { id: "scheduled", name: "Programados", icon: <Clock size={18} />, count: c.scheduled },
  ];
  return (
    <>
      {items.map((it) => (
        <li key={it.id}>
          <NavLink to={`/mail/${it.id}`} className={() => `nav-item${active === it.id ? " active" : ""}`}>
            {it.icon}
            <span className="label-text">{it.name}</span>
            {it.count > 0 && <span className="nav-count cmp-nav-count">{it.count}</span>}
          </NavLink>
        </li>
      ))}
    </>
  );
}

/** Carpeta «Borradores» o «Programados». */
export function DraftList({ view }: { view: ComposeView }) {
  const toast = useToast();
  const compose = useCompose();
  const [drafts, setDrafts] = useState<ServerDraft[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [preview, setPreview] = useState<ServerDraft | null>(null);
  const scheduled = view === "scheduled";

  const load = useCallback(() => {
    composeApi
      .drafts({ status: scheduled ? "scheduled" : "draft", limit: 200 })
      .then((r) => {
        setDrafts(r.drafts);
        setError(null);
      })
      .catch((e) => setError(e instanceof Error ? e.message : "No se pudo cargar"));
  }, [scheduled]);

  useEffect(() => {
    setDrafts(null);
    load();
  }, [load]);
  useRealtime("mail_changed", load);

  const discard = async (d: ServerDraft) => {
    setDrafts((x) => x?.filter((y) => y.id !== d.id) ?? null);
    try {
      await composeApi.deleteDraft(d.id);
      toast("Borrador descartado.");
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo descartar");
      load();
    }
  };

  const cancel = async (d: ServerDraft, edit: boolean) => {
    setPreview(null);
    try {
      await composeApi.cancelDraft(d.id);
      setDrafts((x) => x?.filter((y) => y.id !== d.id) ?? null);
      if (edit) await compose.openDraft(d.id);
      toast("Envío cancelado. El mensaje está en Borradores.");
    } catch (e) {
      toast(e instanceof ApiError && e.status === 409 ? "Demasiado tarde: el mensaje ya se ha enviado." : e instanceof Error ? e.message : "No se pudo cancelar");
      load();
    }
  };

  const title = scheduled ? "Programados" : "Borradores";
  return (
    <div className="thread-list-wrap cmp-list-wrap">
      <div className="toolbar" role="toolbar" aria-label={`Acciones de ${title}`}>
        <IconButton label="Actualizar" onClick={load}>
          <RotateCw size={18} />
        </IconButton>
        <span className="toolbar-right muted small">{drafts ? `${drafts.length} ${drafts.length === 1 ? "mensaje" : "mensajes"}` : ""}</span>
      </div>
      <h1 className="list-title">{title}</h1>
      {error ? (
        <div className="empty error">{error}</div>
      ) : !drafts ? (
        <div className="empty">
          <Spinner />
        </div>
      ) : drafts.length === 0 ? (
        <div className="empty">
          {scheduled ? "No tienes envíos programados. Usa «Programar envío» junto al botón Enviar." : "No tienes borradores. Lo que escribas se guarda aquí solo."}
        </div>
      ) : (
        <ul className="cmp-list" aria-label={title}>
          {drafts.map((d) => (
            <li key={d.id} className="cmp-row">
              <button
                type="button"
                className="cmp-row-main"
                onClick={() => (scheduled ? setPreview(d) : void compose.openDraft(d.id))}
                aria-label={`${scheduled ? "Ver envío programado" : "Abrir borrador"}: ${d.subject || "(sin asunto)"}`}
              >
                <span className="cmp-row-to">
                  {scheduled ? (
                    <span className="cmp-row-tag sched">
                      <Clock size={12} /> {scheduleLabel(d.send_at ?? 0)}
                    </span>
                  ) : (
                    <span className="cmp-row-tag">Borrador</span>
                  )}
                  <span className="cmp-ellipsis">{recipients(d)}</span>
                </span>
                <span className="cmp-row-text">
                  <span className="cmp-row-subject">{d.subject || "(sin asunto)"}</span>
                  {d.snippet && <span className="cmp-row-snippet"> — {d.snippet}</span>}
                  {d.last_error && <span className="cmp-row-error"> · {d.last_error}</span>}
                </span>
                {d.attachments.length > 0 && <Paperclip size={15} className="cmp-row-clip" aria-label="Con adjuntos" />}
                <span className="cmp-row-date">{listDate(d.updated_at)}</span>
              </button>
              <span className="cmp-row-actions">
                {scheduled ? (
                  <IconButton label="Cancelar envío" onClick={() => void cancel(d, false)}>
                    <X size={18} />
                  </IconButton>
                ) : (
                  <IconButton label="Descartar borrador" onClick={() => void discard(d)}>
                    <Trash2 size={18} />
                  </IconButton>
                )}
              </span>
            </li>
          ))}
        </ul>
      )}
      {preview && (
        <Dialog
          title={preview.subject || "(sin asunto)"}
          onClose={() => setPreview(null)}
          width={560}
          footer={
            <>
              <button type="button" className="btn text" onClick={() => void cancel(preview, false)}>
                Cancelar envío
              </button>
              <button type="button" className="btn primary" onClick={() => void cancel(preview, true)}>
                <Pencil size={16} /> Editar
              </button>
            </>
          }
        >
          <dl className="cmp-preview">
            <dt>Se enviará</dt>
            <dd>{scheduleLabel(preview.send_at ?? 0)}</dd>
            {preview.from && (
              <>
                <dt>De</dt>
                <dd>{preview.from}</dd>
              </>
            )}
            <dt>Para</dt>
            <dd>{[...preview.to, ...preview.cc].join(", ") || "—"}</dd>
            {preview.bcc.length > 0 && (
              <>
                <dt>Cco</dt>
                <dd>{preview.bcc.join(", ")}</dd>
              </>
            )}
            {preview.attachments.length > 0 && (
              <>
                <dt>Adjuntos</dt>
                <dd>{preview.attachments.map((a) => a.filename).join(", ")}</dd>
              </>
            )}
          </dl>
          <pre className="text-body cmp-preview-body">{preview.text}</pre>
          <p className="muted small">Para cambiarlo, edítalo: el envío se cancela y el mensaje vuelve a Borradores.</p>
        </Dialog>
      )}
    </div>
  );
}
