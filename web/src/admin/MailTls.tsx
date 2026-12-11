// Admin → Encryption: MX certificate (files or Let's Encrypt), STARTTLS, DANE and TLS-RPT reports.
// On each domain's page: MTA-STS (off / testing / enforce) and its DNS records.
import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { AlertTriangle, Cloud, KeyRound, Lock, LockOpen, RefreshCw, ShieldCheck } from "lucide-react";
import { fullDate, isEmail, listDate } from "../lib/format";
import { useToast } from "../lib/toast";
import { ConfirmDialog, CopyButton, ErrorBox, Loading, PageHead, StatusChip, errMsg, useApi, usePageTitle, type ChipTone } from "./common";
import {
  mailTlsApi,
  type AcmeChallenge,
  type DomainMailTls,
  type MailTlsOverview,
  type MtaStsMode,
  type TlsReports,
  type TlsStep,
} from "./mailTlsApi";
import "./mailTls.css";
import { t as tr, useT } from "./settings.i18n";

const CHALLENGES = [
  { id: "auto", name: "tls.challenge.auto", text: "tls.challenge.auto.text" },
  { id: "http-01", name: "tls.challenge.http", text: "tls.challenge.http.text" },
  { id: "dns-01", name: "tls.challenge.dns", text: "tls.challenge.dns.text" },
] as const satisfies readonly { id: AcmeChallenge; name: string; text: string }[];

function CertTone(o: MailTlsOverview): { tone: ChipTone; text: string } {
  if (!o.cert) return { tone: "bad", text: tr("tls.cert.none") };
  if (o.cert.days_left < 0) return { tone: "bad", text: tr("tls.cert.expired") };
  if (o.cert.trusted_problem) return { tone: "warn", text: tr("tls.cert.opportunistic") };
  if (o.cert.days_left <= 14) return { tone: "warn", text: tr("tls.cert.expiresIn", { count: o.cert.days_left }) };
  return { tone: "ok", text: tr("tls.cert.valid") };
}

export function MailTlsPage() {
  const t = useT();
  usePageTitle(t("tls.pageTitle"));
  const { data, setData, error, loading, reload } = useApi(() => mailTlsApi.overview());
  const reports = useApi(() => mailTlsApi.reports());

  // While a request is in progress, the status refreshes every few seconds.
  const running = data?.acme.status.running ?? false;
  useEffect(() => {
    if (!running) return;
    const id = window.setInterval(() => {
      mailTlsApi.overview().then(setData).catch(() => undefined);
    }, 3000);
    return () => window.clearInterval(id);
  }, [running, setData]);

  return (
    <>
      <PageHead
        title={t("tls.title")}
        subtitle={t("tls.subtitle")}
      />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && (
        <>
          <CertificateCard data={data} />
          <AcmeCard data={data} onData={setData} />
          <DaneCard data={data} onData={setData} />
        </>
      )}
      <ReportsCard reports={reports.data} error={reports.error} loading={reports.loading} onReload={() => void reports.reload()} />
    </>
  );
}

function CertificateCard({ data }: { data: MailTlsOverview }) {
  const t = useT();
  const tone = CertTone(data);
  const c = data.cert;
  return (
    <section className="adm-card" aria-labelledby="mtls-cert">
      <div className="adm-card-head">
        <h2 id="mtls-cert">{t("tls.cert.title")}</h2>
        <StatusChip tone={tone.tone}>{tone.text}</StatusChip>
      </div>
      <div className={`mtls-starttls ${data.starttls ? "on" : "off"}`}>
        {data.starttls ? <Lock size={18} aria-hidden /> : <LockOpen size={18} aria-hidden />}
        <p>
          {data.starttls ? (
            t.rich("tls.starttls.on", { b: (c) => <strong>{c}</strong> })
          ) : (
            t.rich("tls.starttls.off", { b: (c) => <strong>{c}</strong>, code: (c) => <code>{c}</code> })
          )}
        </p>
      </div>
      <dl className="adm-dl">
        <dt>{t("tls.hostname")}</dt>
        <dd className="adm-mono">{data.hostname}</dd>
        <dt>{t("email.info.smtp")}</dt>
        <dd className="adm-mono">
          {data.smtp_addr}
          {data.implicit_tls_addr && <span className="muted"> · {t("tls.implicitTls", { addr: data.implicit_tls_addr })}</span>}
        </dd>
        {c && (
          <>
            <dt>{t("tls.covers")}</dt>
            <dd className="adm-mono">{c.names.join(", ")}</dd>
            <dt>{t("tls.issuer")}</dt>
            <dd>
              {c.issuer || "—"}
              {c.self_signed && <span className="muted"> {t("tls.selfSigned")}</span>}
              {c.staging && <span className="muted"> {t("tls.stagingEnv")}</span>}
            </dd>
            <dt>{t("tls.validUntil")}</dt>
            <dd>
              {fullDate(c.not_after)} · {c.days_left >= 0 ? t("tls.daysLeft", { count: c.days_left }) : t("tls.expiredLower")}
            </dd>
            <dt>{t("tls.source")}</dt>
            <dd>{c.source === "acme" ? t("tls.source.acme") : t("tls.source.files")}</dd>
          </>
        )}
        {data.files && (
          <>
            <dt>{t("tls.files")}</dt>
            <dd className="adm-mono">
              {data.files.cert} · {data.files.key}
              <span className="muted"> {t("tls.files.reload", { secs: data.files.reload_secs })}</span>
            </dd>
          </>
        )}
      </dl>
      {data.files?.error && (
        <div className="adm-banner warn mtls-banner">
          <AlertTriangle size={18} aria-hidden />
          <p>{t("tls.files.error", { error: data.files.error })}</p>
        </div>
      )}
      {c?.trusted_problem && (
        <p className="adm-hint">
          {t("tls.cert.untrusted", { problem: c.trusted_problem })}
        </p>
      )}
    </section>
  );
}

function AcmeCard({ data, onData }: { data: MailTlsOverview; onData: (d: MailTlsOverview) => void }) {
  const t = useT();
  const toast = useToast();
  const a = data.acme;
  const [enabled, setEnabled] = useState(a.settings.enabled);
  const [email, setEmail] = useState(a.settings.email);
  const [staging, setStaging] = useState(a.settings.staging);
  const [challenge, setChallenge] = useState<AcmeChallenge>(a.settings.challenge);
  const [busy, setBusy] = useState<"save" | "renew" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const key = JSON.stringify(a.settings);
  useEffect(() => {
    setEnabled(a.settings.enabled);
    setEmail(a.settings.email);
    setStaging(a.settings.staging);
    setChallenge(a.settings.challenge);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  const dirty =
    enabled !== a.settings.enabled || email.trim() !== a.settings.email || staging !== a.settings.staging || challenge !== a.settings.challenge;
  const emailOk = email.trim() === "" || isEmail(email.trim());

  const save = async () => {
    setBusy("save");
    setError(null);
    try {
      onData(await mailTlsApi.saveAcme({ enabled, email: email.trim(), staging, challenge }));
      toast(enabled ? t("tls.acme.enabled") : t("tls.acme.saved"));
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(null);
    }
  };
  const renew = async () => {
    setBusy("renew");
    setError(null);
    try {
      onData(await mailTlsApi.renew());
      toast(t("tls.acme.requested"));
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(null);
    }
  };

  if (!a.available) {
    return (
      <section className="adm-card" aria-labelledby="mtls-acme">
        <h2 id="mtls-acme">{t("tls.acme.title")}</h2>
        <p className="muted adm-lead">{t.rich("tls.acme.unavailable", { code: (c) => <code>{c}</code> })}</p>
      </section>
    );
  }

  const st = a.status;
  return (
    <section className="adm-card" aria-labelledby="mtls-acme">
      <div className="adm-card-head">
        <h2 id="mtls-acme">{t("tls.acme.title")}</h2>
        {a.settings.enabled && (
          <StatusChip tone={st.running ? "info" : st.last_error ? "bad" : data.cert?.source === "acme" ? "ok" : "warn"}>
            {st.running ? t("tls.acme.requesting") : st.last_error ? t("tls.error") : data.cert?.source === "acme" ? t("enc.active") : t("cf.pending")}
          </StatusChip>
        )}
      </div>
      <p className="muted adm-lead">
        {t.rich("tls.acme.lead", { host: <span className="adm-mono">{data.hostname}</span>, days: a.renew_before_days })}
      </p>
      {a.name_problem && (
        <div className="adm-banner warn mtls-banner">
          <AlertTriangle size={18} aria-hidden />
          <p>{t("tls.acme.nameProblem", { problem: a.name_problem })}</p>
        </div>
      )}
      <label className="adm-check">
        <input type="checkbox" checked={enabled} onChange={(e) => setEnabled(e.target.checked)} />
        <span className="adm-check-text">
          <strong>{t("tls.acme.auto")}</strong>
          <span className="muted">{t("tls.acme.terms")}</span>
        </span>
      </label>
      <label className="field">
        <span>{t("tls.acme.email")}</span>
        <input
          type="email"
          value={email}
          onChange={(e) => setEmail(e.target.value)}
          placeholder={t("tls.acme.email.placeholder")}
          autoCapitalize="none"
          spellCheck={false}
        />
        {!emailOk && <small className="form-error">{t("tls.acme.email.invalid")}</small>}
      </label>
      <fieldset className="mtls-fieldset">
        <legend>{t("tls.acme.challenge")}</legend>
        <div className="adm-radios" role="radiogroup">
          {CHALLENGES.map((c) => (
            <label key={c.id} className={`adm-radio${challenge === c.id ? " on" : ""}`}>
              <input type="radio" name="mtls-challenge" checked={challenge === c.id} onChange={() => setChallenge(c.id)} />
              <span>
                <strong>
                  {t(c.name)}
                  {c.id === "dns-01" && !data.cloudflare_connected && <span className="muted"> · {t("tls.acme.cfNotConnected")}</span>}
                </strong>
                <span className="muted">{t(c.text, { url: `http://${data.hostname}/.well-known/acme-challenge/` })}</span>
              </span>
            </label>
          ))}
        </div>
      </fieldset>
      <label className="adm-check small">
        <input type="checkbox" checked={staging} onChange={(e) => setStaging(e.target.checked)} />
        {t("tls.acme.staging")}
      </label>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <div className="adm-form-actions">
        <button type="button" className="btn primary" disabled={busy !== null || !dirty || !emailOk} onClick={() => void save()}>
          {busy === "save" ? t("action.saving") : t("action.save")}
        </button>
        {a.settings.enabled && (
          <button type="button" className="btn outline" disabled={busy !== null || st.running || dirty} onClick={() => void renew()}>
            <RefreshCw size={16} className={st.running ? "adm-spin" : undefined} /> {st.running ? t("tls.acme.requesting") : t("tls.acme.renew")}
          </button>
        )}
      </div>
      {a.settings.enabled && (
        <dl className="adm-dl mtls-status">
          <dt>{t("tls.acme.directory")}</dt>
          <dd className="adm-mono">{a.directory}</dd>
          <dt>{t("tls.acme.lastAttempt")}</dt>
          <dd>
            {st.last_attempt_at ? fullDate(st.last_attempt_at) : t("tls.acme.noneYet")}
            {st.last_method && <span className="muted"> · {st.last_method === "dns-01" ? t("tls.acme.viaDns") : t("tls.acme.viaHttp")}</span>}
          </dd>
          <dt>{t("tls.acme.lastSuccess")}</dt>
          <dd>{st.last_success_at ? fullDate(st.last_success_at) : "—"}</dd>
          {st.next_check_at && !st.running && (
            <>
              <dt>{t("tls.acme.nextCheck")}</dt>
              <dd>{listDate(st.next_check_at)}</dd>
            </>
          )}
        </dl>
      )}
      {a.settings.enabled && st.last_error && (
        <div className="adm-banner warn mtls-banner" role="status">
          <AlertTriangle size={18} aria-hidden />
          <div>
            <p>
              <strong>{st.failures > 1 ? t("tls.acme.lastErrorN", { count: st.failures }) : t("tls.acme.lastError")}</strong>
            </p>
            <p className="mtls-error">{st.last_error}</p>
            <p className="muted">{t("tls.acme.retry")}</p>
          </div>
        </div>
      )}
    </section>
  );
}

function DaneCard({ data, onData }: { data: MailTlsOverview; onData: (d: MailTlsOverview) => void }) {
  const t = useT();
  const toast = useToast();
  const [rotating, setRotating] = useState(false);
  const d = data.dane;
  const ownMx = data.inbound_mode === "smtp";
  return (
    <section className="adm-card" aria-labelledby="mtls-dane">
      <div className="adm-card-head">
        <h2 id="mtls-dane">{t("tls.dane.title")}</h2>
        <StatusChip tone="muted">{t("word.optional")}</StatusChip>
      </div>
      <p className="muted adm-lead">{t.rich("tls.dane.lead", { b: (c) => <strong>{c}</strong> })}</p>
      {!ownMx && <p className="adm-hint">{t("tls.dane.cloudflare")}</p>}
      {ownMx && !d.current && <p className="adm-hint">{t("tls.dane.noCert")}</p>}
      {ownMx && d.current && (
        <div className="mtls-records">
          <TlsaRow label={t("tls.dane.current")} name={d.name} value={d.current} />
          {d.next && <TlsaRow label={t("tls.dane.next")} name={d.name} value={d.next} />}
        </div>
      )}
      <p className="adm-hint">{t("tls.dane.rotateHint")}</p>
      {ownMx && data.cert?.source === "acme" && data.acme.settings.enabled && (
        <div className="adm-form-actions">
          <button type="button" className="btn outline" onClick={() => setRotating(true)} disabled={data.acme.rotation_pending || data.acme.status.running}>
            <KeyRound size={16} /> {data.acme.rotation_pending ? t("tls.dane.rotationPending") : t("tls.dane.rotate")}
          </button>
        </div>
      )}
      {rotating && (
        <ConfirmDialog
          title={t("tls.dane.rotateTitle")}
          confirmLabel={t("tls.dane.rotateNow")}
          danger
          onClose={() => setRotating(false)}
          onConfirm={async () => {
            onData(await mailTlsApi.rotateKey());
            toast(t("tls.dane.rotateDone"));
          }}
        >
          <p>{t("tls.dane.rotateBody")}</p>
          <p className="adm-hint danger">
            {t("tls.dane.rotateWarning")}
          </p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function TlsaRow({ label, name, value }: { label: string; name: string; value: string }) {
  const t = useT();
  return (
    <div className="mtls-record">
      <span className="mtls-record-label">{label}</span>
      <div className="mtls-record-body">
        <span className="adm-kind">TLSA</span>
        <div className="adm-code">
          <code>{name}</code>
          <CopyButton text={name} label={t("tls.copyName", { name })} />
        </div>
        <div className="adm-code">
          <code className="mtls-break">{value}</code>
          <CopyButton text={value} label={t("tls.copyTlsa")} />
        </div>
      </div>
    </div>
  );
}

function ReportsCard({ reports, error, loading, onReload }: { reports: TlsReports | null; error: string | null; loading: boolean; onReload: () => void }) {
  const t = useT();
  return (
    <section className="adm-card" aria-labelledby="mtls-rpt">
      <div className="adm-card-head">
        <h2 id="mtls-rpt">{t("tls.reports.title")}</h2>
        <button type="button" className="btn outline" onClick={onReload} disabled={loading}>
          <RefreshCw size={16} className={loading ? "adm-spin" : undefined} /> {t("action.refresh")}
        </button>
      </div>
      <p className="muted adm-lead">
        {t.rich("tls.reports.lead", { address: <span className="adm-mono">{t("tls.reports.address")}</span>, code: (c) => <code>{c}</code> })}
      </p>
      {error && <ErrorBox error={error} onRetry={onReload} />}
      {!reports && loading && <Loading />}
      {reports && reports.orgs.length === 0 && (
        <p className="muted">{t.rich("tls.reports.none", { link: (c) => <Link to="/admin/domains">{c}</Link> })}</p>
      )}
      {reports && reports.orgs.length > 0 && (
        <div className="adm-table-wrap flush">
          <table className="adm-table">
            <thead>
              <tr>
                <th>{t("tls.reports.sender")}</th>
                <th className="num">{t("tls.reports.reports")}</th>
                <th className="num">{t("tls.reports.success")}</th>
                <th className="num">{t("tls.reports.failure")}</th>
                <th>{t("tls.reports.commonFailures")}</th>
                <th>{t("tls.reports.last")}</th>
              </tr>
            </thead>
            <tbody>
              {reports.orgs.map((o) => (
                <tr key={o.org}>
                  <td className="adm-td-main">{o.org}</td>
                  <td className="num" data-label={t("tls.reports.reports")}>
                    {o.reports}
                  </td>
                  <td className="num" data-label={t("tls.reports.success")}>
                    {o.success}
                  </td>
                  <td className="num" data-label={t("tls.reports.failure")}>
                    {o.failure > 0 ? <StatusChip tone="bad">{o.failure}</StatusChip> : 0}
                  </td>
                  <td data-label={t("tls.reports.failures")} className="adm-td-wrap">
                    {o.failure_types.length === 0 ? (
                      <span className="muted">—</span>
                    ) : (
                      o.failure_types.slice(0, 3).map(([ft, n]) => (
                        <span key={ft} className="mtls-fail">
                          <code>{ft}</code> ×{n}
                        </span>
                      ))
                    )}
                  </td>
                  <td data-label={t("tls.reports.last")}>{listDate(o.last_end)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}

// ---------- Domain page: MTA-STS ----------

const MODES = [
  { id: "off", name: "tls.mode.off", text: "tls.mode.off.text" },
  { id: "testing", name: "tls.mode.testing", text: "tls.mode.testing.text" },
  { id: "enforce", name: "tls.mode.enforce", text: "tls.mode.enforce.text" },
] as const satisfies readonly { id: MtaStsMode; name: string; text: string }[];
const modeName = (id: MtaStsMode) => MODES.find((m) => m.id === id)?.name;

const MAX_AGES = [
  [86400, "tls.maxAge.day"],
  [604800, "tls.maxAge.week"],
  [2592000, "tls.maxAge.30days"],
  [31557600, "tls.maxAge.year"],
] as const;

export function DomainMailTlsPanel({ domainId, onChanged }: { domainId: string; onChanged?: () => void }) {
  const t = useT();
  const toast = useToast();
  const { data, setData, error, loading, reload } = useApi(() => mailTlsApi.domain(domainId), [domainId]);
  const [mode, setMode] = useState<MtaStsMode>("off");
  const [maxAge, setMaxAge] = useState(86400);
  const [busy, setBusy] = useState<"save" | "cf" | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [steps, setSteps] = useState<TlsStep[] | null>(null);
  useEffect(() => {
    if (!data) return;
    setMode(data.mode);
    setMaxAge(data.max_age);
  }, [data]);

  if (error) return <ErrorBox error={error} onRetry={() => void reload()} />;
  if (!data) return loading ? <Loading /> : null;

  const pickMode = (m: MtaStsMode) => {
    setMode(m);
    // When the mode changes, suggest its usual max_age.
    if (m !== data.mode) setMaxAge(m === "enforce" ? 604800 : 86400);
  };
  const dirty = mode !== data.mode || (mode !== "off" && maxAge !== data.max_age);
  const save = async () => {
    setBusy("save");
    setFormError(null);
    try {
      const r: DomainMailTls = await mailTlsApi.setDomain(domainId, mode, maxAge);
      setData(r);
      onChanged?.();
      const name = modeName(mode);
      toast(mode === "off" ? t("tls.mode.offToast") : t("tls.mode.toast", { mode: name ? t(name) : mode }));
    } catch (err) {
      setFormError(errMsg(err));
    } finally {
      setBusy(null);
    }
  };
  const publish = async () => {
    setBusy("cf");
    setSteps(null);
    try {
      const r = await mailTlsApi.publishCloudflare(domainId);
      setSteps(r.steps);
      toast(r.ok ? t("tls.cf.published") : r.error ?? t("tls.cf.failed"));
      onChanged?.();
    } catch (err) {
      toast(errMsg(err));
    } finally {
      setBusy(null);
    }
  };
  const ages: [number, string][] = MAX_AGES.map(([v, k]) => [v, t(k)]);
  if (!ages.some(([v]) => v === maxAge)) ages.push([maxAge, `${maxAge} s`]);
  const served = data.served;

  return (
    <section className="adm-card" aria-labelledby="mtls-domain">
      <div className="adm-card-head">
        <h2 id="mtls-domain">
          <ShieldCheck size={20} aria-hidden className="mtls-h-icon" /> {t("tls.domain.title")}
        </h2>
        <StatusChip tone={data.mode === "enforce" ? "ok" : data.mode === "testing" ? "info" : "muted"}>
          {(() => {
            const n = modeName(data.mode);
            return n ? t(n) : data.mode;
          })()}
        </StatusChip>
      </div>
      <p className="muted adm-lead">{t.rich("tls.domain.lead", { link: (c) => <Link to="/admin/tls">{c}</Link> })}</p>
      <div className="adm-radios" role="radiogroup" aria-labelledby="mtls-domain">
        {MODES.map((m) => {
          const blocked = m.id === "enforce" && data.enforce_problem !== null && data.mode !== "enforce";
          return (
            <label key={m.id} className={`adm-radio${mode === m.id ? " on" : ""}${blocked ? " mtls-disabled" : ""}`}>
              <input type="radio" name={`mtls-mode-${domainId}`} checked={mode === m.id} disabled={blocked} onChange={() => pickMode(m.id)} />
              <span>
                <strong>{t(m.name)}</strong>
                <span className="muted">{t(m.text)}</span>
                {blocked && <span className="mtls-blocked">{data.enforce_problem}</span>}
              </span>
            </label>
          );
        })}
      </div>
      {mode !== "off" && (
        <label className="field mtls-maxage">
          <span>{t("tls.maxAge")}</span>
          <select value={maxAge} onChange={(e) => setMaxAge(Number(e.target.value))}>
            {ages.map(([v, label]) => (
              <option key={v} value={v}>
                {label}
              </option>
            ))}
          </select>
        </label>
      )}
      {formError && (
        <p className="form-error" role="alert">
          {formError}
        </p>
      )}
      <div className="adm-form-actions">
        <button type="button" className="btn primary" disabled={busy !== null || !dirty} onClick={() => void save()}>
          {busy === "save" ? t("action.saving") : t("action.save")}
        </button>
      </div>

      {served?.retire_until && (
        <div className="adm-banner warn mtls-banner">
          <AlertTriangle size={18} aria-hidden />
          <p>{t.rich("tls.retiring", { date: fullDate(served.retire_until), code: (c) => <code>{c}</code> })}</p>
        </div>
      )}

      {(served || data.mode !== "off") && (
        <div className="adm-subsection">
          <h3>{t("tls.dns.title")}</h3>
          <p className="adm-hint">
            {t.rich("tls.dns.hint", {
              domain: data.domain,
              code: (c) => <code>{c}</code>,
              url: (
                <a href={data.policy_url} target="_blank" rel="noreferrer" className="adm-mono mtls-break">
                  {data.policy_url}
                </a>
              ),
            })}
          </p>
          <div className="mtls-records">
            {data.records.map((r) => (
              <div key={`${r.kind}-${r.host}`} className="mtls-record">
                <div className="mtls-record-body">
                  <span className="adm-kind">{r.kind}</span>
                  <div className="adm-code">
                    <code>{r.host}</code>
                    <CopyButton text={r.host} label={t("tls.copyName", { name: r.host })} />
                  </div>
                  <div className="adm-code">
                    <code className="mtls-break">{r.value}</code>
                    <CopyButton text={r.value} label={t("tls.copyValue")} />
                  </div>
                </div>
              </div>
            ))}
          </div>
          {served && (
            <details className="mtls-policy">
              <summary>{t("tls.viewPolicy")}</summary>
              <pre>{served.text}</pre>
            </details>
          )}
          <p className="adm-hint">
            {t.rich("tls.tlsrptAddress", { address: <span className="adm-mono">{data.tlsrpt_address}</span> })}
          </p>
          {data.cloudflare_connected && (
            <div className="adm-form-actions">
              <button type="button" className="btn outline" disabled={busy !== null} onClick={() => void publish()}>
                <Cloud size={16} /> {busy === "cf" ? t("tls.cf.publishing") : t("tls.cf.publish")}
              </button>
            </div>
          )}
          {steps && (
            <ul className="mtls-steps">
              {steps.map((s, i) => (
                <li key={i} className={`mtls-step ${s.status}`}>
                  <StatusChip tone={s.status === "ok" ? "ok" : s.status === "skip" ? "muted" : s.status === "warn" ? "warn" : "bad"}>
                    {s.status === "ok" ? t("action.done") : s.status === "skip" ? t("tls.step.skip") : s.status === "warn" ? t("tls.step.warn") : t("tls.error")}
                  </StatusChip>
                  <span>{s.detail}</span>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </section>
  );
}
