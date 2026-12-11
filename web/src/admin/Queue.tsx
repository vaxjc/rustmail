import { useEffect, useState } from "react";
import { CheckCircle2, RotateCcw } from "lucide-react";
import { api, type QueueJob } from "../api";
import { relative } from "../lib/format";
import { useToast } from "../lib/toast";
import { EmptyState, ErrorBox, Loading, PageHead, RefreshButton, StatusChip, errMsg, useApi, usePageTitle, type ChipTone } from "./common";
import { intlLocale } from "../lib/i18n";
import { useT, type AdminKey } from "./i18n";

// The contract doesn't fix the values of `status`; the usual ones are translated and the rest shown as is.
const STATUS: Record<string, { tone: ChipTone; text: AdminKey }> = {
  pending: { tone: "info", text: "queue.pending" },
  queued: { tone: "info", text: "queue.queued" },
  running: { tone: "info", text: "queue.running" },
  retry: { tone: "warn", text: "queue.retry" },
  failed: { tone: "warn", text: "queue.failed" },
  dead: { tone: "bad", text: "queue.dead" },
  done: { tone: "ok", text: "queue.done" },
};
const ERR_PREVIEW = 90;

export function QueuePage() {
  const t = useT();
  usePageTitle(t("nav.queue"));
  const statusOf = (s: string) => (STATUS[s] ? { tone: STATUS[s].tone, text: t(STATUS[s].text) } : { tone: "muted" as ChipTone, text: s });
  const toast = useToast();
  const { data, error, loading, reload } = useApi(() => api.adminQueue());
  const [retrying, setRetrying] = useState<Set<string>>(new Set());

  // Refreshes itself every 15 s while the page is open.
  useEffect(() => {
    const timer = window.setInterval(() => void reload(), 15000);
    return () => window.clearInterval(timer);
  }, [reload]);

  const retry = async (j: QueueJob) => {
    const key = String(j.id);
    setRetrying((s) => new Set(s).add(key));
    try {
      await api.adminRetryJob(j.id);
      toast(t("queue.requeued"));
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
        title={t("queue.title")}
        subtitle={t("queue.subtitle")}
        actions={<RefreshButton onClick={() => void reload()} loading={loading} />}
      />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && (
        <>
          <div className="adm-stats adm-stats-2">
            <div className="adm-stat">
              <span className="adm-stat-value">{data.pending}</span>
              <span className="adm-stat-label">{t("queue.statPending")}</span>
            </div>
            <div className={`adm-stat${data.dead > 0 ? " bad" : ""}`}>
              <span className="adm-stat-value">{data.dead}</span>
              <span className="adm-stat-label">{t("queue.statDead")}</span>
            </div>
          </div>
          {data.jobs.length === 0 ? (
            <EmptyState icon={<CheckCircle2 size={28} />} title={t("queue.empty")}>
              {t("queue.emptyHint")}
            </EmptyState>
          ) : (
            <div className="adm-table-wrap">
              <table className="adm-table adm-queue">
                <thead>
                  <tr>
                    <th>{t("queue.col.type")}</th>
                    <th>{t("word.status")}</th>
                    <th className="num">{t("queue.col.attempts")}</th>
                    <th>{t("queue.col.lastError")}</th>
                    <th>{t("queue.col.next")}</th>
                    <th>{t("queue.col.updated")}</th>
                    <th className="adm-th-actions">
                      <span className="adm-sr-only">{t("word.actions")}</span>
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
                        <td data-label={t("word.status")}>
                          <StatusChip tone={st.tone}>{st.text}</StatusChip>
                        </td>
                        <td className="num" data-label={t("queue.col.attempts")}>
                          {j.attempts}
                        </td>
                        <td data-label={t("queue.col.lastError")} className="adm-err-cell">
                          {j.last_error ? <ErrorText text={j.last_error} /> : <span className="muted">—</span>}
                        </td>
                        <td data-label={t("queue.col.next")}>
                          {j.status === "dead" ? <span className="muted">—</span> : <span title={new Date(j.run_at * 1000).toLocaleString(intlLocale())}>{relative(j.run_at)}</span>}
                        </td>
                        <td data-label={t("queue.col.updated")}>
                          <span title={new Date(j.updated_at * 1000).toLocaleString(intlLocale())}>{relative(j.updated_at)}</span>
                        </td>
                        <td className="adm-td-actions">
                          {j.status === "dead" && (
                            <button type="button" className="btn outline small" onClick={() => void retry(j)} disabled={retrying.has(String(j.id))}>
                              <RotateCcw size={16} /> {t("action.retry")}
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
  const t = useT();
  const [open, setOpen] = useState(false);
  const long = text.length > ERR_PREVIEW;
  return (
    <div className="adm-err">
      <span className={open ? "adm-err-full" : undefined}>{open || !long ? text : `${text.slice(0, ERR_PREVIEW).trimEnd()}…`}</span>
      {long && (
        <button type="button" className="adm-link-btn" onClick={() => setOpen((o) => !o)} aria-expanded={open}>
          {open ? t("queue.showLess") : t("queue.showAll")}
        </button>
      )}
    </div>
  );
}
