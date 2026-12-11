import { useEffect, useState } from "react";
import { CheckCircle2, RotateCcw } from "lucide-react";
import { api, type QueueJob } from "../api";
import { relative } from "../lib/format";
import { useToast } from "../lib/toast";
import { EmptyState, ErrorBox, Loading, PageHead, RefreshButton, StatusChip, errMsg, useApi, usePageTitle, type ChipTone } from "./common";

// El contrato no fija los valores de `status`; se traducen los habituales y el resto se muestra tal cual.
const STATUS: Record<string, { tone: ChipTone; text: string }> = {
  pending: { tone: "info", text: "Pendiente" },
  queued: { tone: "info", text: "En cola" },
  running: { tone: "info", text: "En curso" },
  retry: { tone: "warn", text: "Reintentando" },
  failed: { tone: "warn", text: "Con errores" },
  dead: { tone: "bad", text: "Fallido" },
  done: { tone: "ok", text: "Hecho" },
};
const statusOf = (s: string) => STATUS[s] ?? { tone: "muted" as ChipTone, text: s };
const ERR_PREVIEW = 90;

export function QueuePage() {
  usePageTitle("Cola");
  const toast = useToast();
  const { data, error, loading, reload } = useApi(() => api.adminQueue());
  const [retrying, setRetrying] = useState<Set<string>>(new Set());

  // Se refresca sola cada 15 s mientras la página está abierta.
  useEffect(() => {
    const t = window.setInterval(() => void reload(), 15000);
    return () => window.clearInterval(t);
  }, [reload]);

  const retry = async (j: QueueJob) => {
    const key = String(j.id);
    setRetrying((s) => new Set(s).add(key));
    try {
      await api.adminRetryJob(j.id);
      toast("Trabajo puesto de nuevo en la cola.");
      await reload();
    } catch (err) {
      toast(errMsg(err));
    } finally {
      setRetrying((s) => {
        const n = new Set(s);
        n.delete(key);
        return n;
      });
    }
  };

  return (
    <>
      <PageHead
        title="Cola de trabajos"
        subtitle="Envíos y tareas en segundo plano que aún no han terminado (los 100 más recientes)."
        actions={<RefreshButton onClick={() => void reload()} loading={loading} />}
      />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && (
        <>
          <div className="adm-stats adm-stats-2">
            <div className="adm-stat">
              <span className="adm-stat-value">{data.pending}</span>
              <span className="adm-stat-label">Pendientes</span>
            </div>
            <div className={`adm-stat${data.dead > 0 ? " bad" : ""}`}>
              <span className="adm-stat-value">{data.dead}</span>
              <span className="adm-stat-label">Fallidos (no se reintentan solos)</span>
            </div>
          </div>
          {data.jobs.length === 0 ? (
            <EmptyState icon={<CheckCircle2 size={28} />} title="La cola está vacía">
              No hay envíos ni tareas pendientes.
            </EmptyState>
          ) : (
            <div className="adm-table-wrap">
              <table className="adm-table adm-queue">
                <thead>
                  <tr>
                    <th>Tipo</th>
                    <th>Estado</th>
                    <th className="num">Intentos</th>
                    <th>Último error</th>
                    <th>Próximo intento</th>
                    <th>Actualizado</th>
                    <th className="adm-th-actions">
                      <span className="adm-sr-only">Acciones</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {data.jobs.map((j) => {
                    const st = statusOf(j.status);
                    return (
                      <tr key={String(j.id)}>
                        <td className="adm-td-main">
                          <span className="adm-mono">{j.kind}</span>
                        </td>
                        <td data-label="Estado">
                          <StatusChip tone={st.tone}>{st.text}</StatusChip>
                        </td>
                        <td className="num" data-label="Intentos">
                          {j.attempts}
                        </td>
                        <td data-label="Último error" className="adm-err-cell">
                          {j.last_error ? <ErrorText text={j.last_error} /> : <span className="muted">—</span>}
                        </td>
                        <td data-label="Próximo intento">
                          {j.status === "dead" ? <span className="muted">—</span> : <span title={new Date(j.run_at * 1000).toLocaleString("es")}>{relative(j.run_at)}</span>}
                        </td>
                        <td data-label="Actualizado">
                          <span title={new Date(j.updated_at * 1000).toLocaleString("es")}>{relative(j.updated_at)}</span>
                        </td>
                        <td className="adm-td-actions">
                          {j.status === "dead" && (
                            <button type="button" className="btn outline small" onClick={() => void retry(j)} disabled={retrying.has(String(j.id))}>
                              <RotateCcw size={16} /> Reintentar
                            </button>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </>
      )}
    </>
  );
}

function ErrorText({ text }: { text: string }) {
  const [open, setOpen] = useState(false);
  const long = text.length > ERR_PREVIEW;
  return (
    <div className="adm-err">
      <span className={open ? "adm-err-full" : undefined}>{open || !long ? text : `${text.slice(0, ERR_PREVIEW).trimEnd()}…`}</span>
      {long && (
        <button type="button" className="adm-link-btn" onClick={() => setOpen((o) => !o)} aria-expanded={open}>
          {open ? "Ver menos" : "Ver todo"}
        </button>
      )}
    </div>
  );
}
