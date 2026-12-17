import { useEffect, useState, type FormEvent } from "react";
import { Link, useParams } from "react-router-dom";
import { ArrowLeft, Globe, Plus, RefreshCw, Trash2 } from "lucide-react";
import { api, type DnsRecord, type Domain } from "../api";
import { listDate } from "../lib/format";
import { useToast } from "../lib/toast";
import { Dialog, IconButton } from "../lib/ui";
import {
  ConfirmDialog, CopyButton, EmptyState, ErrorBox, Loading, PageHead, StatusChip, errMsg, isDomain, useApi, usePageTitle,
  type ChipTone,
} from "./common";
import { CloudflarePanel } from "./CloudflarePanel";
import { SendingSetup } from "./SendingSetup";
import { DomainWkd } from "../vault/AdminVault";
import { DomainMailTlsPanel } from "./MailTls";
import { useT, type AdminKey } from "./i18n";

export function DomainsPage() {
  const t = useT();
  usePageTitle(t("nav.domains"));
  const toast = useToast();
  const { data, setData, error, loading, reload } = useApi(() => api.adminDomains().then((r) => r.domains));
  const [adding, setAdding] = useState(false);
  const [deleting, setDeleting] = useState<Domain | null>(null);

  return (
    <>
      <PageHead
        title={t("nav.domains")}
        subtitle={t("domains.subtitle")}
        actions={
          <button type="button" className="btn primary" onClick={() => setAdding(true)}>
            <Plus size={18} /> {t("domains.add")}
          </button>
        }
      />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && data.length === 0 && (
        <EmptyState icon={<Globe size={28} />} title={t("domains.empty")}>
          {t("domains.emptyHint")}
        </EmptyState>
      )}
      {data && data.length > 0 && (
        <div className="adm-table-wrap">
          <table className="adm-table">
            <thead>
              <tr>
                <th>{t("domains.col.domain")}</th>
                <th className="num">{t("nav.users")}</th>
                <th className="num">{t("domains.col.aliases")}</th>
                <th>{t("domains.col.catchAll")}</th>
                <th>{t("domains.col.added")}</th>
                <th className="adm-th-actions">
                  <span className="adm-sr-only">{t("word.actions")}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {data.map((d) => (
                <tr key={d.id}>
                  <td className="adm-td-main">
                    <Link to={`/admin/domains/${d.id}`} className="adm-strong-link">
                      {d.name}
                    </Link>
                  </td>
                  <td className="num" data-label={t("nav.users")}>
                    {d.users}
                  </td>
                  <td className="num" data-label={t("domains.col.aliases")}>
                    {d.aliases}
                  </td>
                  <td data-label={t("domains.col.catchAllShort")} className="adm-td-wrap">{d.catch_all ? <span className="adm-mono adm-break">{d.catch_all}</span> : <span className="muted">—</span>}</td>
                  <td data-label={t("domains.col.added")}>{listDate(d.created_at)}</td>
                  <td className="adm-td-actions">
                    <Link to={`/admin/domains/${d.id}`} className="btn outline small">
                      {t("domains.dnsSettings")}
                    </Link>
                    <IconButton label={t("domains.deleteNamed", { name: d.name })} onClick={() => setDeleting(d)} className="danger">
                      <Trash2 size={18} />
                    </IconButton>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {adding && (
        <AddDomainDialog
          onClose={() => setAdding(false)}
          onCreated={(d) => {
            setData((list) => [...(list ?? []), d].sort((a, b) => a.name.localeCompare(b.name)));
            toast(t("domains.added", { name: d.name }));
          }}
        />
      )}
      {deleting && (
        <ConfirmDialog
          title={t("domains.deleteTitle")}
          confirmLabel={t("action.delete")}
          danger
          onClose={() => setDeleting(null)}
          onConfirm={async () => {
            await api.adminDeleteDomain(deleting.id);
            setData((list) => (list ?? []).filter((x) => x.id !== deleting.id));
            toast(t("domains.deleted", { name: deleting.name }));
          }}
        >
          <p>{t.rich("domains.deleteBody", { name: deleting.name, b: (c) => <strong>{c}</strong> })}</p>
          {(deleting.users > 0 || deleting.aliases > 0) && (
            <p className="adm-hint danger">
              {t("domains.deleteBlocked", { users: deleting.users, aliases: deleting.aliases })}
            </p>
          )}
        </ConfirmDialog>
      )}
    </>
  );
}

function AddDomainDialog({ onClose, onCreated }: { onClose: () => void; onCreated: (d: Domain) => void }) {
  const t = useT();
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const clean = name.trim().toLowerCase().replace(/\.$/, "");
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!isDomain(clean)) return setError(t("domains.errInvalid"));
    setBusy(true);
    setError(null);
    try {
      const r = await api.adminCreateDomain(clean);
      onCreated(r.domain);
      onClose();
    } catch (err) {
      setError(errMsg(err));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={t("domains.add")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="submit" form="adm-add-domain" className="btn primary" disabled={busy || !clean}>
            {busy ? t("domains.adding") : t("action.add")}
          </button>
        </>
      }
    >
      <form id="adm-add-domain" onSubmit={submit} noValidate>
        <label className="field">
          <span>{t("domains.col.domain")}</span>
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder={t("domains.placeholder")} autoCapitalize="none" autoComplete="off" spellCheck={false} />
        </label>
        <p className="adm-hint">{t("domains.addHint")}</p>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
      </form>
    </Dialog>
  );
}

// Values that aren't keys (SPF, DKIM…) are shown as is; keys are translated when rendering.
const PURPOSE: Record<DnsRecord["purpose"], AdminKey | string> = {
  receive: "purpose.receive",
  spf: "SPF",
  dmarc: "DMARC",
  dkim: "DKIM",
  host: "purpose.host",
  "mta-sts": "MTA-STS",
  "mta-sts-host": "purpose.mtaStsHost",
  tlsrpt: "TLS-RPT",
  dane: "DANE",
};
const STATUS: Record<DnsRecord["status"], { tone: ChipTone; text: AdminKey }> = {
  ok: { tone: "ok", text: "dnsStatus.ok" },
  missing: { tone: "bad", text: "dnsStatus.missing" },
  mismatch: { tone: "warn", text: "dnsStatus.mismatch" },
  manual: { tone: "muted", text: "dnsStatus.manual" },
  optional: { tone: "info", text: "dnsStatus.optional" },
};

export function DomainDetail() {
  const t = useT();
  const { id = "" } = useParams<{ id: string }>();
  const toast = useToast();
  const domains = useApi(() => api.adminDomains().then((r) => r.domains), []);
  const users = useApi(() => api.adminUsers().then((r) => r.users), []);
  const dns = useApi(() => api.adminDomainDns(id), [id]);
  const domain = domains.data?.find((d) => d.id === id) ?? null;
  usePageTitle(domain ? domain.name : t("domain.fallbackTitle"));

  const [catchAll, setCatchAll] = useState<string>("");
  const [saving, setSaving] = useState(false);
  useEffect(() => setCatchAll(domain?.catch_all ?? ""), [domain?.catch_all]);

  const domainUsers = domain ? (users.data ?? []).filter((u) => u.email.toLowerCase().endsWith(`@${domain.name.toLowerCase()}`)) : [];

  const saveCatchAll = async () => {
    if (!domain) return;
    setSaving(true);
    try {
      const r = await api.adminUpdateDomain(domain.id, catchAll || null);
      domains.setData((list) => (list ?? []).map((d) => (d.id === r.domain.id ? r.domain : d)));
      toast(r.domain.catch_all ? t("domain.catchAllOn", { email: r.domain.catch_all }) : t("domain.catchAllOff"));
    } catch (err) {
      toast(errMsg(err));
    } finally {
      setSaving(false);
    }
  };

  if (domains.error) return <ErrorBox error={domains.error} onRetry={() => void domains.reload()} />;
  if (!domains.data) return <Loading />;
  if (!domain)
    return (
      <EmptyState icon={<Globe size={28} />} title={t("domain.notFound")}>
        <Link to="/admin/domains">{t("domain.backToList")}</Link>
      </EmptyState>
    );

  const records = dns.data?.records ?? [];
  const pendingCount = records.filter((r) => r.status === "missing" || r.status === "mismatch").length;

  return (
    <>
      <Link to="/admin/domains" className="adm-back">
        <ArrowLeft size={16} /> {t("nav.domains")}
      </Link>
      <PageHead
        title={domain.name}
        subtitle={t("domain.subtitle", { users: domain.users, aliases: domain.aliases, date: listDate(domain.created_at) })}
      />

      <CloudflarePanel domainId={domain.id} domainName={domain.name} onChanged={() => void dns.reload()} />
      <SendingSetup domainId={domain.id} domainName={domain.name} onChanged={() => void dns.reload()} />

      <section className="adm-card" aria-labelledby="dns-title">
        <div className="adm-card-head">
          <h2 id="dns-title">{t("domain.dnsTitle")}</h2>
          <button type="button" className="btn outline" onClick={() => void dns.reload()} disabled={dns.loading}>
            <RefreshCw size={16} className={dns.loading ? "adm-spin" : undefined} /> {t("domain.recheck")}
          </button>
        </div>
        <p className="muted adm-lead">{t("domain.dnsLead")}</p>
        {dns.data && (
          <p className="adm-hint">
            {t.rich("domain.mode", { mode: dns.data.mode === "cloudflare" ? "Cloudflare Email Routing" : t("domain.modeSmtp"), b: (c) => <strong>{c}</strong> })}{" "}
            {pendingCount === 0 ? t("domain.allOk") : t("domain.pending", { count: pendingCount })} {t("domain.propagation")}
          </p>
        )}
        {dns.error && <ErrorBox error={dns.error} onRetry={() => void dns.reload()} />}
        {!dns.data && dns.loading && <Loading text={t("domain.checking")} />}
        {dns.data && records.length === 0 && <p className="muted">{t("domain.noRecords")}</p>}
        {records.length > 0 && (
          <div className="adm-table-wrap flush">
            <table className="adm-table adm-dns">
              <thead>
                <tr>
                  <th>{t("word.status")}</th>
                  <th>{t("domain.col.type")}</th>
                  <th>{t("domain.col.host")}</th>
                  <th>{t("domain.col.value")}</th>
                </tr>
              </thead>
              <tbody>
                {records.map((r, i) => (
                  <tr key={`${r.kind}-${r.host}-${i}`}>
                    <td className="adm-td-main adm-dns-status">
                      <StatusChip tone={STATUS[r.status].tone}>{t(STATUS[r.status].text)}</StatusChip>
                      <span className="adm-purpose">{PURPOSE[r.purpose].includes(".") ? t(PURPOSE[r.purpose] as AdminKey) : PURPOSE[r.purpose]}</span>
                    </td>
                    <td data-label={t("domain.col.type")}>
                      <span className="adm-kind">{r.kind}</span>
                      {r.priority !== undefined && <span className="muted small">{t("domain.priority", { n: r.priority })}</span>}
                    </td>
                    <td data-label={t("domain.col.hostShort")}>
                      <div className="adm-code">
                        <code>{r.host}</code>
                        <CopyButton text={r.host} label={t("domain.copyName", { host: r.host })} />
                      </div>
                    </td>
                    <td data-label={t("domain.col.value")} className="adm-dns-value">
                      <div className="adm-code">
                        <code>{r.value}</code>
                        <CopyButton text={r.value} label={t("domain.copyValue")} />
                      </div>
                      {r.status !== "ok" && r.found.length > 0 && (
                        <div className="adm-found">
                          {t("domain.publishedNow")}{" "}
                          {r.found.map((f, j) => (
                            <code key={j}>{f}</code>
                          ))}
                        </div>
                      )}
                      {r.note && <div className="adm-note">{r.note}</div>}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      <DomainMailTlsPanel domainId={domain.id} onChanged={() => void dns.reload()} />

      {/* Publishing the domain's OpenPGP keys (WKD) (see vault/). */}
      <DomainWkd domain={domain.name} />

      <section className="adm-card" aria-labelledby="catchall-title">
        <h2 id="catchall-title">{t("domain.catchAllTitle")}</h2>
        <p className="muted adm-lead">{t.rich("domain.catchAllLead", { name: domain.name, b: (c) => <strong>{c}</strong> })}</p>
        {users.error && <ErrorBox error={users.error} onRetry={() => void users.reload()} />}
        <div className="adm-inline adm-wrap">
          <label className="field grow adm-no-mb">
            <span>{t("domain.deliverTo")}</span>
            <select value={catchAll} onChange={(e) => setCatchAll(e.target.value)} disabled={!users.data}>
              <option value="">{t("domain.nobody")}</option>
              {domainUsers.map((u) => (
                <option key={u.id} value={u.email}>
                  {u.name ? `${u.name} <${u.email}>` : u.email}
                </option>
              ))}
              {catchAll && !domainUsers.some((u) => u.email === catchAll) && <option value={catchAll}>{catchAll}</option>}
            </select>
          </label>
          <button type="button" className="btn primary adm-align-end" onClick={() => void saveCatchAll()} disabled={saving || catchAll === (domain.catch_all ?? "")}>
            {saving ? t("action.saving") : t("action.save")}
          </button>
        </div>
        {users.data && domainUsers.length === 0 && (
          <p className="adm-hint">
            {t.rich("domain.noUsers", { a: (c) => <Link to="/admin/users">{c}</Link> })}
          </p>
        )}
      </section>
    </>
  );
}
