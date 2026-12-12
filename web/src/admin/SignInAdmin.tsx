import { useEffect, useState } from "react";
import { CheckCircle2, LogIn, Unlock } from "lucide-react";
import { accountsApi, type FailureEntry, type SsoConfig, type SsoInput } from "../lib/accountsApi";
import { useT } from "../lib/accounts.i18n";
import { ChipsInput } from "../lib/ChipsInput";
import { relative } from "../lib/format";
import { formatTime, intlLocale } from "../lib/i18n";
import { useToast } from "../lib/toast";
import "../account/security.css";
import "./accounts.css";
import { CodeValue, EmptyState, ErrorBox, Loading, PageHead, RefreshButton, StatusChip, errMsg, usePageTitle, useApi } from "./common";

/** Admin → Sign-in: single sign-on with OpenID Connect and the attempt limits. */
export function SignInAdminPage() {
  const t = useT();
  usePageTitle(t("signin.title"));
  return (
    <>
      <PageHead title={t("signin.title")} subtitle={t("signin.subtitle")} />
      <SsoCard />
      <FailuresCard />
    </>
  );
}

const toInput = (c: SsoConfig): SsoInput => ({
  enabled: c.enabled,
  provider_name: c.provider_name,
  issuer: c.issuer,
  client_id: c.client_id,
  client_secret: "",
  allowed_domains: c.allowed_domains,
  auto_create: c.auto_create,
});

function SsoCard() {
  const t = useT();
  const toast = useToast();
  const { data, error, loading, reload, setData } = useApi(() => accountsApi.adminSso());
  const [form, setForm] = useState<SsoInput | null>(null);
  const [busy, setBusy] = useState<"save" | "test" | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [testResult, setTestResult] = useState<{ ok: boolean; text: string } | null>(null);
  useEffect(() => {
    if (data) setForm(toInput(data.config));
  }, [data]);

  if (!data || !form) {
    return (
      <section className="adm-card" aria-labelledby="adm-sso">
        <h2 id="adm-sso">{t("ssoAdmin.title")}</h2>
        {loading && <Loading />}
        {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      </section>
    );
  }
  const cfg = data.config;
  const set = <K extends keyof SsoInput>(k: K, v: SsoInput[K]) => {
    setForm({ ...form, [k]: v });
    setFormError(null);
    setTestResult(null);
  };
  const dirty = JSON.stringify(form) !== JSON.stringify(toInput(cfg));

  const save = async () => {
    setBusy("save");
    setFormError(null);
    try {
      const r = await accountsApi.adminSaveSso(form);
      setData({ ...data, config: r.config });
      toast(t("ssoAdmin.saved"));
    } catch (e) {
      setFormError(errMsg(e));
    } finally {
      setBusy(null);
    }
  };

  const test = async () => {
    setBusy("test");
    setTestResult(null);
    try {
      const r = await accountsApi.adminTestSso(form);
      setTestResult(
        r.ok ? { ok: true, text: t("ssoAdmin.testOk", { issuer: r.provider?.issuer ?? form.issuer }) } : { ok: false, text: t("ssoAdmin.testFailed", { error: r.error ?? "" }) },
      );
    } catch (e) {
      setTestResult({ ok: false, text: errMsg(e) });
    } finally {
      setBusy(null);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="adm-sso">
      <div className="adm-card-head">
        <h2 id="adm-sso">
          <LogIn size={18} className="sec-inline-icon" aria-hidden="true" /> {t("ssoAdmin.title")}
        </h2>
        {cfg.enabled ? <StatusChip tone="ok">{t("state.on")}</StatusChip> : <StatusChip tone="muted">{t("state.off")}</StatusChip>}
      </div>
      <p className="muted adm-lead">
        {t("ssoAdmin.lead")} {data.linked_accounts > 0 && t("ssoAdmin.linked", { count: data.linked_accounts })}
      </p>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
        noValidate
      >
        <label className="adm-check">
          <input type="checkbox" checked={form.enabled} onChange={(e) => set("enabled", e.target.checked)} />
          <span>{t("ssoAdmin.enabled")}</span>
        </label>
        <div className="adm-inline adm-wrap">
          <label className="field">
            <span>{t("ssoAdmin.providerName")}</span>
            <input value={form.provider_name} maxLength={40} onChange={(e) => set("provider_name", e.target.value)} />
            <small className="adm-hint">{t("ssoAdmin.providerNameHint")}</small>
          </label>
          <label className="field">
            <span>{t("ssoAdmin.issuer")}</span>
            <input
              value={form.issuer}
              onChange={(e) => set("issuer", e.target.value)}
              placeholder="https://"
              inputMode="url"
              autoCapitalize="none"
              spellCheck={false}
            />
            <small className="adm-hint">{t("ssoAdmin.issuerHint")}</small>
          </label>
        </div>
        <div className="adm-inline adm-wrap">
          <label className="field">
            <span>{t("ssoAdmin.clientId")}</span>
            <input value={form.client_id} onChange={(e) => set("client_id", e.target.value)} autoCapitalize="none" spellCheck={false} className="adm-mono-input" />
          </label>
          <label className="field">
            <span>{t("ssoAdmin.clientSecret")}</span>
            <input
              type="password"
              value={form.client_secret}
              onChange={(e) => set("client_secret", e.target.value)}
              autoComplete="off"
              placeholder={cfg.has_secret ? "••••••••" : ""}
            />
            {cfg.has_secret && <small className="adm-hint">{t("ssoAdmin.secretSaved")}</small>}
          </label>
        </div>
        <div className="field">
          <span>{t("ssoAdmin.redirectUri")}</span>
          <CodeValue value={cfg.redirect_uri} copyLabel={t("action.copy")} />
        </div>
        <div className="field adm-chips">
          <span>{t("ssoAdmin.domains")}</span>
          <ChipsInput
            label={t("ssoAdmin.domains")}
            value={form.allowed_domains}
            onChange={(v) => set("allowed_domains", v)}
            placeholder={t("ssoAdmin.domainsPlaceholder")}
            validate={isDomain}
          />
          <small className="adm-hint">{t("ssoAdmin.domainsHint")}</small>
        </div>
        <label className="adm-check">
          <input type="checkbox" checked={form.auto_create} onChange={(e) => set("auto_create", e.target.checked)} />
          <span>{t("ssoAdmin.autoCreate")}</span>
        </label>
        {formError && (
          <p className="form-error" role="alert">
            {formError}
          </p>
        )}
        {testResult && (
          <p className={testResult.ok ? "adm-hint" : "form-error"} role="status">
            {testResult.text}
          </p>
        )}
        <div className="adm-form-actions">
          <button type="button" className="btn outline" onClick={() => void test()} disabled={busy !== null || !form.issuer.trim()}>
            {busy === "test" ? t("ssoAdmin.testing") : t("ssoAdmin.test")}
          </button>
          <button type="submit" className="btn primary" disabled={busy !== null || !dirty}>
            {busy === "save" ? t("action.saving") : t("action.save")}
          </button>
        </div>
      </form>
    </section>
  );
}

const timeOf = (unix: number) => {
  const d = new Date(unix * 1000);
  return new Date().toDateString() === d.toDateString() ? formatTime(d) : d.toLocaleString(intlLocale(), { dateStyle: "short", timeStyle: "short" });
};

function FailuresCard() {
  const t = useT();
  const toast = useToast();
  const { data, error, loading, reload } = useApi(() => accountsApi.adminFailures());
  const [busy, setBusy] = useState<string | null>(null);
  const minutes = data ? Math.round(data.window_secs / 60) : 15;

  const unblock = async (e: FailureEntry) => {
    const key = `${e.kind}:${e.value}`;
    setBusy(key);
    try {
      await accountsApi.adminUnblock(e.kind, e.value);
      toast(t("limits.unblocked", { value: e.value }));
      await reload();
    } catch (err) {
      toast(errMsg(err));
    } finally {
      setBusy(null);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="adm-limits">
      <div className="adm-card-head">
        <h2 id="adm-limits">{t("limits.title")}</h2>
        <RefreshButton onClick={() => void reload()} loading={loading} />
      </div>
      {data && (
        <p className="muted adm-lead">{t("limits.lead", { account: data.max_account_failures, ip: data.max_ip_failures, minutes })}</p>
      )}
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data &&
        (data.entries.length === 0 ? (
          <EmptyState icon={<CheckCircle2 size={28} />} title={t("limits.empty", { minutes })} />
        ) : (
          <div className="adm-table-wrap">
            <table className="adm-table">
              <thead>
                <tr>
                  <th>{t("limits.col.who")}</th>
                  <th className="num">{t("limits.col.failures")}</th>
                  <th>{t("word.status")}</th>
                  <th>{t("limits.col.last")}</th>
                  <th className="adm-th-actions">
                    <span className="adm-sr-only">{t("word.actions")}</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {data.entries.map((e) => (
                  <tr key={`${e.kind}:${e.value}`}>
                    <td className="adm-td-main">
                      <span className="muted small">{e.kind === "ip" ? t("limits.kind.ip") : t("limits.kind.account")}</span>{" "}
                      <span className="adm-mono">{e.value}</span>
                    </td>
                    <td className="num" data-label={t("limits.col.failures")}>
                      {e.failures} / {e.limit}
                    </td>
                    <td data-label={t("word.status")}>
                      {e.blocked && e.blocked_until ? (
                        <StatusChip tone="bad">{t("limits.blockedUntil", { time: timeOf(e.blocked_until) })}</StatusChip>
                      ) : (
                        <StatusChip tone="muted">{t("limits.notBlocked")}</StatusChip>
                      )}
                    </td>
                    <td data-label={t("limits.col.last")}>
                      <span title={new Date(e.last_at * 1000).toLocaleString(intlLocale())}>{relative(e.last_at)}</span>
                    </td>
                    <td className="adm-td-actions">
                      <button
                        type="button"
                        className="btn outline small"
                        onClick={() => void unblock(e)}
                        disabled={busy !== null}
                        aria-label={t("limits.unblockOf", { value: e.value })}
                      >
                        <Unlock size={16} /> {t("limits.unblock")}
                      </button>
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

/** A domain name such as company.com (the allowed-domains chips). */
function isDomain(v: string): boolean {
  return /^(?=.{1,253}$)([a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}$/i.test(v);
}
