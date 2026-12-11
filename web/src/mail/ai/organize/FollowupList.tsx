// Vista «Seguimiento»: correo enviado que espera respuesta y no la ha recibido.
import { useCallback, useEffect, useRef, useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { Check, Reply, Search } from "lucide-react";
import { Avatar } from "../../../lib/ui";
import { useToast } from "../../../lib/toast";
import { useRealtime } from "../../../lib/realtime";
import { fullDate } from "../../../lib/format";
import { useCompose } from "../../Compose";
import { organize, type Followup } from "./organizeApi";
import { followupsChanged } from "./hooks";
import { PageHead, RowMenu, SkeletonRows } from "./AiUi";

/** Ruta antigua (/mail/seguimiento): se redirige a /mail/ia/seguimiento. */
export const FOLLOWUP_VIEW = "seguimiento";

/** Tiempo para «Deshacer» antes de descartar de verdad (no hay forma de recuperar uno descartado). */
const UNDO_MS = 5000;

export function FollowupList({ available, reason }: { available: boolean; reason?: string }) {
  const navigate = useNavigate();
  const toast = useToast();
  const { open: openCompose } = useCompose();
  const [items, setItems] = useState<Followup[] | null>(null);
  const [days, setDays] = useState(3);
  const [scanning, setScanning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Descartes pendientes de confirmar (se pueden deshacer durante unos segundos).
  const pending = useRef(new Map<string, number>());

  const load = useCallback(() => {
    organize
      .followups()
      .then((r) => {
        setItems(r.followups.filter((f) => !pending.current.has(f.message_id)));
        setDays(r.days);
        setError(null);
      })
      .catch((e) => setError(e instanceof Error ? e.message : "No se pudo cargar"));
  }, []);
  useEffect(load, [load]);
  useRealtime("mail_changed", load);

  // Al salir de la vista, los descartes pendientes se confirman.
  useEffect(() => {
    const map = pending.current;
    return () => {
      map.forEach((timer, id) => {
        window.clearTimeout(timer);
        void organize.dismissFollowup(id).then(followupsChanged, () => {});
      });
      map.clear();
    };
  }, []);

  const scan = async () => {
    setScanning(true);
    try {
      const r = await organize.scanFollowups();
      setItems(r.followups);
      followupsChanged();
      toast(
        !r.checked
          ? "No hay correos enviados nuevos que revisar"
          : r.found
            ? `Revisados ${r.checked} correos enviados: ${r.found === 1 ? "1 nuevo seguimiento" : `${r.found} nuevos seguimientos`}`
            : `Revisados ${r.checked} correos enviados: nada nuevo`,
      );
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo revisar");
    } finally {
      setScanning(false);
    }
  };

  const dismiss = (f: Followup) => {
    setItems((l) => l?.filter((x) => x.message_id !== f.message_id) ?? null);
    const commit = () => {
      pending.current.delete(f.message_id);
      organize
        .dismissFollowup(f.message_id)
        .then(followupsChanged)
        .catch(() => {
          toast("No se pudo descartar");
          load();
        });
    };
    pending.current.set(f.message_id, window.setTimeout(commit, UNDO_MS));
    toast(
      "Seguimiento descartado",
      {
        label: "Deshacer",
        run: () => {
          const t = pending.current.get(f.message_id);
          if (t === undefined) return;
          window.clearTimeout(t);
          pending.current.delete(f.message_id);
          setItems((l) => (l ? [...l, f].sort((a, b) => a.sent_at - b.sent_at) : [f]));
        },
      },
      { duration: UNDO_MS },
    );
  };

  const reply = (f: Followup) =>
    openCompose(
      {
        to: f.to,
        subject: f.subject ? (/^re:/i.test(f.subject) ? f.subject : `Re: ${f.subject}`) : "",
        replyToMessageId: f.message_id,
      },
      "reply",
    );

  const open = (f: Followup) => navigate(`/mail/sent/${encodeURIComponent(f.thread_id)}`);

  return (
    <div className="aio-page">
      <div className="aio-scroll">
        <PageHead
          title="Seguimiento"
          subtitle={
            <>
              Correos que enviaste hace {days === 1 ? "1 día" : `${days} días`} o más, que nadie ha contestado y que, según la IA, esperaban respuesta.{" "}
              <Link to="/mail/settings/ia">Cambiar los días</Link>
            </>
          }
          actions={
            <button type="button" className="btn outline small" disabled={!available || scanning} onClick={() => void scan()}>
              <Search size={15} className={scanning ? "aio-pulse" : undefined} aria-hidden="true" /> {scanning ? "Buscando…" : "Buscar ahora"}
            </button>
          }
        />
        {!available && reason && <div className="aio-callout warn">{reason}</div>}
        {error ? (
          <div className="aio-callout warn" role="alert">
            {error}{" "}
            <button type="button" className="btn text small" onClick={load}>
              Reintentar
            </button>
          </div>
        ) : items === null ? (
          <div className="aio-panel">
            <SkeletonRows n={3} />
          </div>
        ) : items.length === 0 ? (
          <div className="aio-empty">
            <span className="aio-empty-icon" aria-hidden="true">
              <Check size={26} />
            </span>
            <strong>Nada pendiente de respuesta</strong>
            <span className="muted">Cuando un correo que enviaste se quede sin contestar, aparecerá aquí.</span>
          </div>
        ) : (
          <ul className="aio-panel aio-rows" aria-label="Seguimientos">
            {items.map((f) => {
              const who = f.to[0] || "?";
              const actions = [
                { label: "Responder", icon: <Reply size={16} />, run: () => reply(f) },
                { label: "Descartar", icon: <Check size={16} />, run: () => dismiss(f) },
              ];
              return (
                <li key={f.message_id} className="aio-row" onClick={() => open(f)}>
                  <Avatar name={who} size={36} />
                  <div className="aio-row-main">
                    <span className="aio-row-top">
                      <span className="aio-row-name">Para {f.to.join(", ")}</span>
                    </span>
                    <Link to={`/mail/sent/${encodeURIComponent(f.thread_id)}`} className="aio-row-title" onClick={(e) => e.stopPropagation()}>
                      {f.subject || "(sin asunto)"}
                    </Link>
                    {f.reason && <span className="aio-row-sub">{f.reason}</span>}
                    <span className="aio-wait" title={`Enviado el ${fullDate(f.sent_at)}`}>
                      Sin respuesta desde hace {f.days === 1 ? "1 día" : `${f.days} días`}
                    </span>
                  </div>
                  <div className="aio-row-actions" onClick={(e) => e.stopPropagation()}>
                    <button type="button" className="btn text small" onClick={() => reply(f)}>
                      <Reply size={15} aria-hidden="true" /> Responder
                    </button>
                    <button type="button" className="btn text small aio-quiet" onClick={() => dismiss(f)}>
                      <Check size={15} aria-hidden="true" /> Descartar
                    </button>
                  </div>
                  <RowMenu label={`Acciones para «${f.subject || "sin asunto"}»`} actions={actions} />
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </div>
  );
}
