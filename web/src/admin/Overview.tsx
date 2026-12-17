import { Link } from "react-router-dom";
import { AlertTriangle, AtSign, ChevronRight, Globe, Inbox, Mail, Users } from "lucide-react";
import { api } from "../api";
import { ErrorBox, Loading, PageHead, RefreshButton, StatusChip, useApi, usePageTitle } from "./common";
import { intlLocale } from "../lib/i18n";
import { useT } from "./i18n";
import { UpdateBanner, UpdateCard, UpdateDialog, useUpdates } from "./Updates";
import type { JSX } from "react";

const nf = { format: (n: number) => n.toLocaleString(intlLocale()) };

export function Overview() {
  const t = useT();
  usePageTitle(t("app.admin"));
  const { data, error, loading, reload } = useApi(() => api.adminOverview());
  const updates = useUpdates();

  return (
    <>
      <PageHead
        title={t("nav.overview")}
        subtitle={t("overview.subtitle")}
        actions={<RefreshButton onClick={() => void reload()} loading={loading} />}
      />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && (
        <>
          {updates.status && <UpdateBanner status={updates.status} open={() => updates.setDialog(true)} />}
          <UpdateDialog {...updates} />
          {!data.relay_configured && (
            <div className="adm-banner warn" role="status">
              <AlertTriangle size={18} />
              <span className="grow">{t.rich("overview.noRelay", { b: (c) => <strong>{c}</strong> })}</span>
              <Link to="/admin/email" className="btn outline small">
                {t("overview.setUpSending")}
              </Link>
            </div>
          )}

          <div className="adm-stats">
            <StatCard to="/admin/users" icon={<Users size={20} />} label={t("nav.users")} value={data.counts.users} />
            <StatCard to="/admin/domains" icon={<Globe size={20} />} label={t("nav.domains")} value={data.counts.domains} />
            <StatCard to="/admin/aliases" icon={<AtSign size={20} />} label={t("nav.aliases")} value={data.counts.aliases} />
            <StatCard icon={<Mail size={20} />} label={t("overview.messages")} value={data.counts.messages} />
          </div>

          <div className="adm-cols">
            <section className="adm-card" aria-labelledby="ov-queue">
              <div className="adm-card-head">
                <h2 id="ov-queue">{t("overview.queue")}</h2>
                <Link to="/admin/queue" className="btn text small">
                  {t("overview.viewQueue")} <ChevronRight size={16} />
                </Link>
              </div>
              <div className="adm-queue-mini">
                <div>
                  <span className="adm-big-num">{nf.format(data.queue.pending)}</span>
                  <span className="muted">{t("overview.pending")}</span>
                </div>
                <Link to="/admin/queue" className={`adm-dead${data.queue.dead > 0 ? " on" : ""}`}>
                  <span className="adm-big-num">{nf.format(data.queue.dead)}</span>
                  <span>{data.queue.dead > 0 ? t("overview.failedCheck") : t("overview.failed")}</span>
                </Link>
              </div>
            </section>

            <section className="adm-card" aria-labelledby="ov-mail">
              <div className="adm-card-head">
                <h2 id="ov-mail">{t("overview.mail")}</h2>
                <Link to="/admin/email" className="btn text small">
                  {t("overview.configure")} <ChevronRight size={16} />
                </Link>
              </div>
              <dl className="adm-dl">
                <dt>{t("overview.sending")}</dt>
                <dd>{data.relay_configured ? <StatusChip tone="ok">{t("overview.configured")}</StatusChip> : <StatusChip tone="warn">{t("overview.notConfigured")}</StatusChip>}</dd>
                <dt>{t("overview.receiving")}</dt>
                <dd>
                  <span className="adm-inline-icon">
                    <Inbox size={16} />
                    {data.inbound_mode === "cloudflare" ? "Cloudflare Email Routing (HTTP)" : t("overview.inboundSmtp")}
                  </span>
                </dd>
              </dl>
            </section>
          </div>

          <section className="adm-card" aria-labelledby="ov-server">
            <h2 id="ov-server">{t("overview.server")}</h2>
            <dl className="adm-dl">
              <dt>{t("overview.hostname")}</dt>
              <dd className="adm-mono">{data.hostname}</dd>
              <dt>{t("overview.baseUrl")}</dt>
              <dd className="adm-mono">{data.base_url}</dd>
              <dt>{t("overview.smtpIn")}</dt>
              <dd className="adm-mono">{data.smtp_addr}</dd>
              <dt>{t("overview.version")}</dt>
              <dd className="adm-mono">{data.version}</dd>
            </dl>
          </section>
          <UpdateCard {...updates} />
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
