import { useCallback, useEffect, useRef, useState } from "react";
import { Download, ScrollText } from "lucide-react";
import { accountsApi, type AuditEntry, type AuditFilter } from "../lib/accountsApi";
import { useT, type AccountsKey } from "../lib/accounts.i18n";
import { formatDateTime } from "../lib/i18n";
import { useToast } from "../lib/toast";
import "./accounts.css";
import { EmptyState, ErrorBox, Loading, PageHead, RefreshButton, errMsg, usePageTitle } from "./common";

const VIA = new Set(["web", "api_key", "assistant", "cli"]);

/** Midnight (local) of a `<input type="date">` value → Unix seconds. */
const dayStart = (v: string) => (v ? Math.floor(new Date(`${v}T00:00:00`).getTime() / 1000) : undefined);

/** "key: value" of the recorded fields (values only when the server kept them). */
function detailsText(d: Record<string, unknown> | null): string {
  if (!d) return "";
  return Object.entries(d)
    .map(([k, v]) => `${k}: ${typeof v === "string" ? v : JSON.stringify(v)}`)
    .join(" · ");
}

/** Admin → Audit log: who changed what, with filters, pages, CSV export and retention. */
export function AuditLogPage() {
  const t = useT();
  usePageTitle(t("audit.title"));
  const [draft, setDraft] = useState({ actor: "", action: "", target: "", ip: "", from: "", to: "" });
  const [filter, setFilter] = useState<AuditFilter>({});
  const [entries, setEntries] = useState<AuditEntry[] | null>(null);
  const [next, setNext] = useState<number | null>(null);
  const [retention, setRetention] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const seq = useRef(0);

  const load = useCallback(async (f: AuditFilter, before?: number) => {
    const n = ++seq.current;
    setLoading(true);
    try {
      const r = await accountsApi.audit(f, before);
      if (n !== seq.current) return;
      setEntries((cur) => (before && cur ? [...cur, ...r.entries] : r.entries));
      setNext(r.next_before);
      setRetention(r.retention_days);
      setError(null);
    } catch (e) {
      if (n === seq.current) setError(errMsg(e));
    } finally {
      if (n === seq.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load(filter);
  }, [filter, load]);

  const apply = () => {
    const to = dayStart(draft.to);
    setFilter({
      actor: draft.actor.trim() || undefined,
      action: draft.action.trim() || undefined,
      target: draft.target.trim() || undefined,
      ip: draft.ip.trim() || undefined,
      from: dayStart(draft.from),
      // Inclusive: up to the end of that day.
      to: to === undefined ? undefined : to + 86400,
    });
  };
  const clear = () => {
    setDraft({ actor: "", action: "", target: "", ip: "", from: "", to: "" });
    setFilter({});
  };
  const filtered = Object.values(filter).some((v) => v !== undefined);

  return (
    <>
      <PageHead
        title={t("audit.title")}
        subtitle={t("audit.subtitle")}
        actions={
          <>
            <RefreshButton onClick={() => void load(filter)} loading={loading} />
            <a className="btn outline" href={accountsApi.auditExportUrl(filter)} download>
              <Download size={16} /> {t("audit.export")}
            </a>
          </>
        }
      />
      <form
        className="adm-card"
        aria-label={t("audit.filters")}
        onSubmit={(e) => {
          e.preventDefault();
          apply();
        }}
      >
        <div className="adm-inline adm-wrap">
          {(["actor", "action", "target", "ip"] as const).map((k) => (
            <label className="field" key={k}>
              <span>{t(`audit.filter.${k}` as AccountsKey)}</span>
              <input value={draft[k]} onChange={(e) => setDraft({ ...draft, [k]: e.target.value })} autoCapitalize="none" spellCheck={false} />
            </label>
          ))}
          <label className="field">
            <span>{t("audit.filter.from")}</span>
            <input type="date" value={draft.from} onChange={(e) => setDraft({ ...draft, from: e.target.value })} />
          </label>
          <label className="field">
            <span>{t("audit.filter.to")}</span>
            <input type="date" value={draft.to} onChange={(e) => setDraft({ ...draft, to: e.target.value })} />
          </label>
        </div>
        <div className="adm-form-actions">
          {filtered && (
            <button type="button" className="btn text" onClick={clear}>
              {t("audit.clear")}
            </button>
          )}
          <button type="submit" className="btn primary">
            {t("action.apply")}
          </button>
        </div>
      </form>

      {error && <ErrorBox error={error} onRetry={() => void load(filter)} />}
      {!entries && loading && <Loading />}
      {entries &&
        (entries.length === 0 ? (
          <EmptyState icon={<ScrollText size={28} />} title={t("audit.empty")}>
            {!filtered && t("audit.emptyHint")}
          </EmptyState>
        ) : (
          <div className="adm-table-wrap">
            <table className="adm-table adm-audit">
              <thead>
                <tr>
                  <th>{t("audit.col.action")}</th>
                  <th>{t("audit.col.when")}</th>
                  <th>{t("audit.col.who")}</th>
                  <th>{t("audit.col.target")}</th>
                  <th>{t("audit.col.details")}</th>
                </tr>
              </thead>
              <tbody>
                {entries.map((e) => (
                  <tr key={e.id}>
                    <td className="adm-td-main">
                      <span className="adm-mono">{e.action}</span>
                    </td>
                    <td data-label={t("audit.col.when")}>{formatDateTime(e.created_at * 1000, { dateStyle: "short", timeStyle: "medium" })}</td>
                    <td data-label={t("audit.col.who")}>
                      <span className="adm-break">{e.actor_email}</span>
                      <span className="muted small adm-audit-sub">
                        {VIA.has(e.via) ? t(`audit.via.${e.via}` as AccountsKey) : e.via}
                        {e.ip ? ` · ${e.ip}` : ""}
                      </span>
                    </td>
                    <td data-label={t("audit.col.target")}>
                      <span className="adm-break">{e.target ?? "—"}</span>
                    </td>
                    <td data-label={t("audit.col.details")} className="adm-td-block">
                      <span className="adm-mono muted small">{detailsText(e.details) || "—"}</span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ))}
      {next !== null && (
        <div className="adm-form-actions adm-audit-more">
          <button type="button" className="btn outline" onClick={() => void load(filter, next)} disabled={loading}>
            {t("audit.more")}
          </button>
        </div>
      )}
      {retention !== null && <RetentionCard days={retention} onSaved={(d) => (setRetention(d), void load(filter))} />}
    </>
  );
}

function RetentionCard({ days, onSaved }: { days: number; onSaved: (d: number) => void }) {
  const t = useT();
  const toast = useToast();
  const [value, setValue] = useState(String(days));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => setValue(String(days)), [days]);

  const save = async () => {
    const d = Number(value);
    if (!Number.isInteger(d) || d < 7 || d > 3650) return setError(t("audit.retentionInvalid"));
    setBusy(true);
    setError(null);
    try {
      const r = await accountsApi.setAuditRetention(d);
      toast(r.purged > 0 ? `${t("audit.retentionSaved")} ${t("audit.purged", { count: r.purged })}` : t("audit.retentionSaved"));
      onSaved(r.retention_days);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card adm-audit-retention" aria-labelledby="adm-audit-retention">
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
        noValidate
      >
        <label className="field">
          <span id="adm-audit-retention">{t("audit.retention")}</span>
          <input type="number" min={7} max={3650} inputMode="numeric" value={value} onChange={(e) => (setValue(e.target.value), setError(null))} />
          <small className="adm-hint">{t("audit.retentionHint")}</small>
        </label>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="adm-form-actions">
          <button type="submit" className="btn primary" disabled={busy || value === String(days)}>
            {busy ? t("action.saving") : t("action.save")}
          </button>
        </div>
      </form>
    </section>
  );
}
