import { Link } from "react-router-dom";
import { AlertTriangle, AtSign, ChevronRight, Globe, Inbox, Mail, Users } from "lucide-react";
import { api } from "../api";
import { ErrorBox, Loading, PageHead, RefreshButton, StatusChip, useApi, usePageTitle } from "./common";

const nf = new Intl.NumberFormat("es");

export function Overview() {
  usePageTitle("Administración");
  const { data, error, loading, reload } = useApi(() => api.adminOverview());

  return (
    <>
      <PageHead
        title="Resumen"
        subtitle="Estado general del servidor."
        actions={<RefreshButton onClick={() => void reload()} loading={loading} />}
      />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && (
        <>
          {!data.relay_configured && (
            <div className="adm-banner warn" role="status">
              <AlertTriangle size={18} />
              <span className="grow">
                <strong>Sin servidor de envío: solo funciona el correo interno.</strong> Los mensajes a direcciones de fuera se quedarán en la
                cola hasta que configures uno.
              </span>
              <Link to="/admin/email" className="btn outline small">
                Configurar envío
              </Link>
            </div>
          )}

          <div className="adm-stats">
            <StatCard to="/admin/users" icon={<Users size={20} />} label="Usuarios" value={data.counts.users} />
            <StatCard to="/admin/domains" icon={<Globe size={20} />} label="Dominios" value={data.counts.domains} />
            <StatCard to="/admin/aliases" icon={<AtSign size={20} />} label="Alias y listas" value={data.counts.aliases} />
            <StatCard icon={<Mail size={20} />} label="Mensajes guardados" value={data.counts.messages} />
          </div>

          <div className="adm-cols">
            <section className="adm-card" aria-labelledby="ov-queue">
              <div className="adm-card-head">
                <h2 id="ov-queue">Cola de envío</h2>
                <Link to="/admin/queue" className="btn text small">
                  Ver cola <ChevronRight size={16} />
                </Link>
              </div>
              <div className="adm-queue-mini">
                <div>
                  <span className="adm-big-num">{nf.format(data.queue.pending)}</span>
                  <span className="muted">pendientes</span>
                </div>
                <Link to="/admin/queue" className={`adm-dead${data.queue.dead > 0 ? " on" : ""}`}>
                  <span className="adm-big-num">{nf.format(data.queue.dead)}</span>
                  <span>{data.queue.dead > 0 ? "fallidos: revisa la cola" : "fallidos"}</span>
                </Link>
              </div>
            </section>

            <section className="adm-card" aria-labelledby="ov-mail">
              <div className="adm-card-head">
                <h2 id="ov-mail">Correo</h2>
                <Link to="/admin/email" className="btn text small">
                  Configurar <ChevronRight size={16} />
                </Link>
              </div>
              <dl className="adm-dl">
                <dt>Envío</dt>
                <dd>{data.relay_configured ? <StatusChip tone="ok">Configurado</StatusChip> : <StatusChip tone="warn">Sin configurar</StatusChip>}</dd>
                <dt>Recepción</dt>
                <dd>
                  <span className="adm-inline-icon">
                    <Inbox size={16} />
                    {data.inbound_mode === "cloudflare" ? "Cloudflare Email Routing (HTTP)" : "SMTP directo (puerto 25)"}
                  </span>
                </dd>
              </dl>
            </section>
          </div>

          <section className="adm-card" aria-labelledby="ov-server">
            <h2 id="ov-server">Servidor</h2>
            <dl className="adm-dl">
              <dt>Nombre del servidor</dt>
              <dd className="adm-mono">{data.hostname}</dd>
              <dt>URL pública</dt>
              <dd className="adm-mono">{data.base_url}</dd>
              <dt>SMTP de entrada</dt>
              <dd className="adm-mono">{data.smtp_addr}</dd>
              <dt>Versión</dt>
              <dd className="adm-mono">{data.version}</dd>
            </dl>
          </section>
        </>
      )}
    </>
  );
}

function StatCard({ icon, label, value, to }: { icon: JSX.Element; label: string; value: number; to?: string }) {
  const inner = (
    <>
      <span className="adm-stat-icon">{icon}</span>
      <span className="adm-stat-value">{nf.format(value)}</span>
      <span className="adm-stat-label">{label}</span>
    </>
  );
  return to ? (
    <Link to={to} className="adm-stat link">
      {inner}
    </Link>
  ) : (
    <div className="adm-stat">{inner}</div>
  );
}
