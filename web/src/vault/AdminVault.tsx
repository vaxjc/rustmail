// Admin → Vault and PGP: policy, who uses it (no keys) and how to help recover access.
import { useState } from "react";
import { AlertTriangle, Lock } from "lucide-react";
import { CopyButton, EmptyState, ErrorBox, Loading, PageHead, StatusChip, errMsg, useApi, usePageTitle } from "../admin/common";
import { useToast } from "../lib/toast";
import { groupFingerprint } from "./crypto";
import { vaultApi, type Policy } from "./api";
import "./vault.css";
import { formatDate } from "../lib/i18n";
import { useT } from "./i18n";

const day = (unix: number | null) => (unix ? formatDate(unix * 1000, { day: "numeric", month: "short", year: "numeric" }) : "—");

export function VaultAdminPage() {
  const tr = useT();
  usePageTitle(tr("admin.title"));
  const toast = useToast();
  const { data, error, loading, reload } = useApi(() => vaultApi.admin());
  const [busy, setBusy] = useState(false);
  if (error) return <ErrorBox error={error} onRetry={() => void reload()} />;
  if (!data || loading) return <Loading />;
  const save = async (p: Policy) => {
    setBusy(true);
    try {
      await vaultApi.adminPolicy(p);
      await reload();
      toast(tr("admin.policySaved"));
    } catch (e) {
      toast(errMsg(e));
    } finally {
      setBusy(false);
    }
  };
  const withKey = data.users.filter((u) => u.has_key);
  return (
    <div className="adm-page">
      <div className="adm-inner">
        <PageHead title={tr("admin.title")} subtitle={tr("admin.subtitle")} />
        <section className="adm-card">
          <h2>{tr("admin.policy")}</h2>
          <label className="vlt-check-row">
            <input type="checkbox" checked={data.policy.allow_pgp} disabled={busy} onChange={(e) => void save({ ...data.policy, allow_pgp: e.target.checked })} />
            <span>
              {tr("admin.allowPgp")}
              <small className="muted">{tr("admin.allowPgpHint")}</small>
            </span>
          </label>
          <label className="vlt-check-row">
            <input type="checkbox" checked={data.policy.allow_vault} disabled={busy} onChange={(e) => void save({ ...data.policy, allow_vault: e.target.checked })} />
            <span>
              {tr("admin.allowVault")}
              <small className="muted">{tr("admin.allowVaultHint")}</small>
            </span>
          </label>
          <p className="adm-hint">{tr("admin.disableHint")}</p>
        </section>

        <section className="adm-card">
          <h2>{tr("admin.whoUses")}</h2>
          {withKey.length === 0 ? (
            <EmptyState icon={<Lock size={28} />} title={tr("admin.nobody")} />
          ) : (
            <div className="adm-table-wrap">
              <table className="adm-table">
                <thead>
                  <tr>
                    <th>{tr("admin.col.person")}</th>
                    <th>{tr("admin.col.vault")}</th>
                    <th>{tr("admin.col.fingerprint")}</th>
                    <th>{tr("admin.col.expires")}</th>
                    <th>{tr("word.status")}</th>
                  </tr>
                </thead>
                <tbody>
                  {withKey.map((u) => (
                    <tr key={u.id}>
                      <td>
                        {u.name}
                        <div className="muted small">{u.email}</div>
                      </td>
                      <td>{u.vault_enabled ? <StatusChip tone="ok">{tr("admin.since", { date: day(u.vault_since) })}</StatusChip> : <StatusChip tone="muted">{tr("word.no")}</StatusChip>}</td>
                      <td>
                        <code className="vlt-fpr small">{u.fingerprint ? groupFingerprint(u.fingerprint).slice(-24) : ""}</code>
                      </td>
                      <td>{day(u.expires_at)}</td>
                      <td>
                        {u.password_stale && <StatusChip tone="warn">{tr("admin.needsPhrase")}</StatusChip>} {!u.has_recovery && <StatusChip tone="warn">{tr("admin.noPhrase")}</StatusChip>}{" "}
                        {u.publish_wkd && <StatusChip tone="info">WKD</StatusChip>}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          <p className="adm-hint">{tr("admin.statusOnly")}</p>
        </section>

        <section className="adm-card">
          <h2>{tr("admin.lostAccess")}</h2>
          <ul className="vlt-list">
            <li>
              <AlertTriangle size={14} /> {tr.rich("admin.lost1", { b: (chunk) => <strong>{chunk}</strong> })}
            </li>
            <li>{tr("admin.lost2")}</li>
            <li>{tr("admin.lost3")}</li>
          </ul>
        </section>

        <WkdDnsCard records={data.dns} />
      </div>
    </div>
  );
}

export function WkdDnsCard({ records }: { records: { domain: string; records: { type: string; name: string; value: string; note: string }[]; check_url: string }[] }) {
  const tr = useT();
  if (!records.length) return null;
  return (
    <section className="adm-card">
      <h2>{tr("wkd.title")}</h2>
      <p className="muted adm-lead">
        {tr.rich("wkd.lead", { code: (chunk) => <code>{chunk}</code> })}
      </p>
      <div className="adm-table-wrap">
        <table className="adm-table">
          <thead>
            <tr>
              <th>{tr("wkd.col.type")}</th>
              <th>{tr("wkd.col.name")}</th>
              <th>{tr("wkd.col.value")}</th>
            </tr>
          </thead>
          <tbody>
            {records.flatMap((d) =>
              d.records.map((r) => (
                <tr key={d.domain + r.name}>
                  <td>{r.type}</td>
                  <td>
                    <code>{r.name}</code> <CopyButton text={r.name} />
                  </td>
                  <td>
                    <code>{r.value}</code> <CopyButton text={r.value} />
                    <div className="adm-note">{r.note}</div>
                  </td>
                </tr>
              )),
            )}
          </tbody>
        </table>
      </div>
    </section>
  );
}

/** A domain's WKD record (in Admin → Domains). */
export function DomainWkd({ domain }: { domain: string }) {
  const { data } = useApi(() => vaultApi.admin());
  const d = data?.dns.filter((x) => x.domain === domain) ?? [];
  if (!data?.policy.allow_pgp || !d.length) return null;
  return <WkdDnsCard records={d} />;
}

/** Warning when resetting the password of someone with a key or Vault. */
export function VaultResetWarning({ userId }: { userId: string }) {
  const tr = useT();
  const { data } = useApi(() => vaultApi.admin());
  const u = data?.users.find((x) => x.id === userId);
  if (!u?.has_key) return null;
  return (
    <p className="vlt-warn" role="note">
      <AlertTriangle size={16} />
      {u.vault_enabled
        ? tr("reset.vaultUser")
        : tr("reset.keyUser")}
    </p>
  );
}
