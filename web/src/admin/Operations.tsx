// Admin → Operations: the organization's suppression list, the latest bounces and complaints
// received, freeing space (storage cleanup) and the monitoring endpoints. See src/api/ops.rs.
import { useMemo, useState } from "react";
import { Ban, Inbox, Search, Trash2 } from "lucide-react";
import { req } from "../api";
import { formatBytes, fullDate, relative } from "../lib/format";
import { useToast } from "../lib/toast";
import { ConfirmDialog, EmptyState, ErrorBox, Loading, PageHead, RefreshButton, StatusChip, errMsg, useApi, usePageTitle } from "./common";
import { useT } from "./ops.i18n";

export type Suppression = {
  id: string;
  address: string;
  reason: "bounce" | "complaint" | string;
  detail: string | null;
  sender: string | null;
  hits: number;
  created_at: number;
  updated_at: number;
};
export type MailReport = {
  id: string;
  kind: "bounce" | "complaint" | string;
  address: string;
  sender: string | null;
  status: string | null;
  diagnostic: string | null;
  hard: boolean;
  verified: boolean;
  received_at: number;
};
type CleanupRun = {
  id: string;
  started_at: number;
  finished_at: number | null;
  blobs_deleted: number;
  bytes_freed: number;
  uploads_deleted: number;
  jobs_deleted: number;
  deliveries_deleted: number;
  sessions_deleted: number;
  error: string | null;
};
type CleanupStatus = {
  config: { enabled: boolean; interval_hours: number; job_retention_days: number; upload_retention_days: number; blob_grace_hours: number };
  runs: CleanupRun[];
  total: { bytes_freed: number; blobs_deleted: number };
};

export const opsApi = {
  suppressions: () => req<{ items: Suppression[]; total: number }>("GET", "/api/admin/suppressions?limit=1000"),
  removeSuppression: (id: string) => req<{ ok: true }>("DELETE", `/api/admin/suppressions/${encodeURIComponent(id)}`),
  reports: () => req<{ items: MailReport[] }>("GET", "/api/admin/mail-reports?limit=50"),
  cleanup: () => req<CleanupStatus>("GET", "/api/admin/storage/cleanup"),
  runCleanup: () => req<{ ok: true }>("POST", "/api/admin/storage/cleanup"),
};

export function OperationsPage() {
  const t = useT();
  usePageTitle(t("ops.title"));
  const sup = useApi(() => opsApi.suppressions());
  const rep = useApi(() => opsApi.reports());
  const clean = useApi(() => opsApi.cleanup());
  const loading = sup.loading || rep.loading || clean.loading;
  const reload = () => {
    void sup.reload();
    void rep.reload();
    void clean.reload();
  };
  return (
    <>
      <PageHead title={t("ops.title")} subtitle={t("ops.subtitle")} actions={<RefreshButton onClick={reload} loading={loading} />} />
      <SuppressionsCard state={sup} />
      <ReportsCard state={rep} />
      <CleanupCard state={clean} />
      <MonitoringCard />
    </>
  );
}

type ApiState<T> = { data: T | null; error: string | null; loading: boolean; reload: () => Promise<void> | void };

function SuppressionsCard({ state }: { state: ApiState<{ items: Suppression[]; total: number }> }) {
  const t = useT();
  const toast = useToast();
  const [q, setQ] = useState("");
  const [removing, setRemoving] = useState<Suppression | null>(null);
  const items = state.data?.items ?? [];
  const list = useMemo(() => {
    const s = q.trim().toLowerCase();
    return s ? items.filter((i) => i.address.toLowerCase().includes(s)) : items;
  }, [items, q]);
  return (
    <section className="adm-card" aria-labelledby="ops-sup">
      <div className="adm-card-head">
        <h2 id="ops-sup">{t("sup.title")}</h2>
        {state.data && <StatusChip tone={state.data.total > 0 ? "warn" : "ok"}>{t("sup.count", { count: state.data.total })}</StatusChip>}
      </div>
      <p className="adm-hint">{t("sup.hint")}</p>
      {state.error && <ErrorBox error={state.error} onRetry={() => void state.reload()} />}
      {!state.data && state.loading && <Loading />}
      {state.data &&
        (items.length === 0 ? (
          <EmptyState icon={<Ban size={28} />} title={t("sup.empty")}>
            {t("sup.emptyHint")}
          </EmptyState>
        ) : (
          <>
            <div className="adm-toolbar">
              <label className="adm-search">
                <Search size={18} aria-hidden="true" />
                <input type="search" placeholder={t("sup.searchPlaceholder")} value={q} onChange={(e) => setQ(e.target.value)} aria-label={t("sup.searchLabel")} />
              </label>
            </div>
            {list.length === 0 ? (
              <EmptyState icon={<Search size={28} />} title={t("sup.noMatch")} />
            ) : (
              <div className="adm-table-wrap">
                <table className="adm-table">
                  <thead>
                    <tr>
                      <th>{t("sup.col.address")}</th>
                      <th>{t("sup.col.reason")}</th>
                      <th>{t("sup.col.detail")}</th>
                      <th>{t("sup.col.updated")}</th>
                      <th className="adm-th-actions" />
                    </tr>
                  </thead>
                  <tbody>
                    {list.map((s) => (
                      <tr key={s.id}>
                        <td className="adm-td-main">
                          <span className="adm-mono">{s.address}</span>
                        </td>
                        <td data-label={t("sup.col.reason")}>
                          <StatusChip tone={s.reason === "complaint" ? "bad" : "warn"}>
                            {s.reason === "complaint" ? t("sup.reason.complaint") : t("sup.reason.bounce")}
                          </StatusChip>
                        </td>
                        <td data-label={t("sup.col.detail")} className="adm-err-cell">
                          {s.detail ? <span className="small">{s.detail}</span> : <span className="muted">—</span>}
                        </td>
                        <td data-label={t("sup.col.updated")}>
                          <span title={fullDate(s.updated_at)}>{relative(s.updated_at)}</span>
                        </td>
                        <td className="adm-td-actions">
                          <button type="button" className="btn outline small" onClick={() => setRemoving(s)}>
                            <Trash2 size={16} /> {t("sup.remove")}
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </>
        ))}
      {removing && (
        <ConfirmDialog
          title={t("sup.removeTitle", { address: removing.address })}
          confirmLabel={t("sup.remove")}
          onClose={() => setRemoving(null)}
          onConfirm={async () => {
            await opsApi.removeSuppression(removing.id);
            toast(t("sup.removed"));
            setRemoving(null);
            await state.reload();
          }}
        >
          <p>{t("sup.removeText")}</p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function ReportsCard({ state }: { state: ApiState<{ items: MailReport[] }> }) {
  const t = useT();
  return (
    <section className="adm-card" aria-labelledby="ops-rep">
      <div className="adm-card-head">
        <h2 id="ops-rep">{t("rep.title")}</h2>
      </div>
      <p className="adm-hint">{t("rep.hint")}</p>
      {state.error && <ErrorBox error={state.error} onRetry={() => void state.reload()} />}
      {!state.data && state.loading && <Loading />}
      {state.data &&
        (state.data.items.length === 0 ? (
          <EmptyState icon={<Inbox size={28} />} title={t("rep.empty")} />
        ) : (
          <div className="adm-table-wrap">
            <table className="adm-table">
              <thead>
                <tr>
                  <th>{t("sup.col.address")}</th>
                  <th>{t("rep.col.kind")}</th>
                  <th>{t("sup.col.detail")}</th>
                  <th>{t("rep.col.sender")}</th>
                  <th>{t("rep.col.when")}</th>
                </tr>
              </thead>
              <tbody>
                {state.data.items.map((r) => (
                  <tr key={r.id}>
                    <td className="adm-td-main">
                      <span className="adm-mono">{r.address}</span>
                    </td>
                    <td data-label={t("rep.col.kind")}>
                      <StatusChip tone={r.kind === "complaint" ? "bad" : r.hard ? "warn" : "muted"}>
                        {r.kind === "complaint" ? t("sup.reason.complaint") : t("sup.reason.bounce")}
                      </StatusChip>{" "}
                      <span className="muted small">
                        {r.hard ? t("rep.hard") : t("rep.soft")} · {r.verified ? t("rep.verified") : t("rep.unverified")}
                      </span>
                    </td>
                    <td data-label={t("sup.col.detail")} className="adm-err-cell">
                      <span className="small">{[r.status, r.diagnostic].filter(Boolean).join(" ") || "—"}</span>
                    </td>
                    <td data-label={t("rep.col.sender")}>{r.sender ? <span className="adm-mono small">{r.sender}</span> : <span className="muted">—</span>}</td>
                    <td data-label={t("rep.col.when")}>
                      <span title={fullDate(r.received_at)}>{relative(r.received_at)}</span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ))}
    </section>
  );
}

function CleanupCard({ state }: { state: ApiState<CleanupStatus> }) {
  const t = useT();
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const run = async () => {
    setBusy(true);
    try {
      await opsApi.runCleanup();
      toast(t("clean.started"));
      window.setTimeout(() => void state.reload(), 4000);
    } catch (e) {
      toast(errMsg(e));
    } finally {
      setBusy(false);
    }
  };
  const d = state.data;
  return (
    <section className="adm-card" aria-labelledby="ops-clean">
      <div className="adm-card-head">
        <h2 id="ops-clean">{t("clean.title")}</h2>
        <button type="button" className="btn outline small" onClick={() => void run()} disabled={busy}>
          {t("clean.runNow")}
        </button>
      </div>
      {state.error && <ErrorBox error={state.error} onRetry={() => void state.reload()} />}
      {!d && state.loading && <Loading />}
      {d && (
        <>
          <p className="adm-hint">
            {t("clean.hint", {
              hours: d.config.interval_hours,
              grace: d.config.blob_grace_hours,
              uploads: d.config.upload_retention_days,
              jobs: d.config.job_retention_days,
            })}
          </p>
          {!d.config.enabled && (
            <div className="adm-banner info">
              <span>{t("clean.disabled")}</span>
            </div>
          )}
          <p className="muted small">
            {d.runs.length === 0 ? t("clean.none") : t("clean.total", { size: formatBytes(d.total.bytes_freed), count: d.total.blobs_deleted })}
          </p>
          {d.runs.length > 0 && (
            <div className="adm-table-wrap">
              <table className="adm-table">
                <thead>
                  <tr>
                    <th>{t("clean.col.when")}</th>
                    <th className="num">{t("clean.col.freed")}</th>
                    <th className="num">{t("clean.col.files")}</th>
                    <th className="num">{t("clean.col.uploads")}</th>
                    <th className="num">{t("clean.col.jobs")}</th>
                    <th className="num">{t("clean.col.sessions")}</th>
                  </tr>
                </thead>
                <tbody>
                  {d.runs.map((r) => (
                    <tr key={r.id}>
                      <td className="adm-td-main">
                        <span title={fullDate(r.started_at)}>{relative(r.started_at)}</span>
                        {r.finished_at === null && <span className="muted small"> · {t("clean.running")}</span>}
                        {r.error && <p className="form-error small">{r.error}</p>}
                      </td>
                      <td className="num" data-label={t("clean.col.freed")}>
                        {formatBytes(r.bytes_freed)}
                      </td>
                      <td className="num" data-label={t("clean.col.files")}>
                        {r.blobs_deleted}
                      </td>
                      <td className="num" data-label={t("clean.col.uploads")}>
                        {r.uploads_deleted}
                      </td>
                      <td className="num" data-label={t("clean.col.jobs")}>
                        {r.jobs_deleted + r.deliveries_deleted}
                      </td>
                      <td className="num" data-label={t("clean.col.sessions")}>
                        {r.sessions_deleted}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </>
      )}
    </section>
  );
}

function MonitoringCard() {
  const t = useT();
  const origin = window.location.origin;
  const rows: [string, string][] = [
    ["/healthz", t("mon.healthz")],
    ["/readyz", t("mon.readyz")],
    ["/metrics", t("mon.metrics")],
  ];
  return (
    <section className="adm-card" aria-labelledby="ops-mon">
      <div className="adm-card-head">
        <h2 id="ops-mon">{t("mon.title")}</h2>
      </div>
      <p className="adm-hint">{t.rich("mon.hint", { code: (c) => <code>{c}</code> })}</p>
      <ul>
        {rows.map(([path, label]) => (
          <li key={path}>
            <code className="adm-break">{origin + path}</code> <span className="muted small">— {label}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}
