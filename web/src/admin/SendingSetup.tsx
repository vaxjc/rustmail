// "Set up with one key": Resend, SendGrid, Mailgun, Postmark and Amazon SES register the domain,
// publish its DNS records (through Cloudflare if it's connected) and become the sending server.
import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { useSearchParams } from "react-router-dom";
import { ExternalLink, Link2, Send } from "lucide-react";
import { api, type SendingProviderId, type SendingSetupResult } from "../api";
import { useToast } from "../lib/toast";
import { CodeValue, ErrorBox, Loading, StatusChip, errMsg, useApi } from "./common";
import { StepsList } from "./CloudflarePanel";
import { useT } from "./settings.i18n";

/** Where each service gives its admin key. */
const KEY_PAGES: Record<SendingProviderId, string> = {
  resend: "https://resend.com/api-keys",
  sendgrid: "https://app.sendgrid.com/settings/api_keys",
  mailgun: "https://app.mailgun.com/settings/api_security",
  postmark: "https://account.postmarkapp.com/api_tokens",
  ses: "https://console.aws.amazon.com/iam/home#/users",
};

/** While the DNS spreads, the setup is tried again on its own. */
const RETRY_MS = 20_000;
const MAX_RETRIES = 15;

export function SendingSetup({ domainId, domainName, onChanged }: { domainId: string; domainName: string; onChanged: () => void }) {
  const t = useT();
  const toast = useToast();
  const info = useApi(() => api.sendingSetup(domainId), [domainId]);
  const [params, setParams] = useSearchParams();
  const [provider, setProvider] = useState<SendingProviderId>("resend");
  const [region, setRegion] = useState("");
  const [key, setKey] = useState("");
  const [secret, setSecret] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<SendingSetupResult | null>(null);
  const [retries, setRetries] = useState(0);
  const [open, setOpen] = useState(false);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const p = info.data?.providers.find((x) => x.id === provider);
  const chosenRegion = region || p?.regions[0] || "";

  const run = useCallback(
    async (input: { provider: SendingProviderId; key?: string; secret?: string; region?: string }) => {
      setBusy(true);
      setError(null);
      try {
        const r = await api.sendingSetupRun(domainId, input);
        if (!alive.current) return;
        setResult(r);
        if (r.ok) {
          setKey("");
          setSecret("");
          toast(t("setup.done", { domain: domainName }));
          await info.reload();
        }
        if (!r.pending) onChanged();
      } catch (err) {
        if (alive.current) setError(errMsg(err));
      } finally {
        if (alive.current) setBusy(false);
      }
    },
    // `info`, `toast` and `t` are recreated on every render.
    [domainId, domainName, onChanged],
  );

  // Back from "Connect with Resend": carry on without another click.
  const back = params.get("resend");
  useEffect(() => {
    if (!back) return;
    const r = params.get("region") ?? "";
    setOpen(true);
    setProvider("resend");
    setRegion(r);
    setParams(
      (prev) => {
        prev.delete("resend");
        prev.delete("region");
        return prev;
      },
      { replace: true },
    );
    if (back === "connected") void run({ provider: "resend", region: r || undefined });
    else setError(back === "denied" ? t("connect.denied") : back === "expired" ? t("connect.expired") : t("connect.failed"));
  }, [back]);

  const input = { provider, key: key.trim() || undefined, secret: secret.trim() || undefined, region: chosenRegion || undefined };
  const pending = !!result?.pending;
  useEffect(() => {
    if (!pending || busy || error || retries >= MAX_RETRIES) return;
    const id = window.setTimeout(() => {
      setRetries((n) => n + 1);
      void run(input);
    }, RETRY_MS);
    return () => window.clearTimeout(id);
  }, [pending, busy, error, retries]);

  if (info.error) return <section className="adm-card"><ErrorBox error={info.error} onRetry={() => void info.reload()} /></section>;
  if (!info.data || !p) return <section className="adm-card"><Loading /></section>;
  const d = info.data;
  const active = d.providers.find((x) => x.active);
  const reset = () => {
    setResult(null);
    setError(null);
    setRetries(0);
  };
  const submit = (e: FormEvent) => {
    e.preventDefault();
    reset();
    void run(input);
  };
  const connect = async () => {
    setBusy(true);
    setError(null);
    try {
      const next = `/admin/domains/${encodeURIComponent(domainId)}?region=${encodeURIComponent(chosenRegion)}`;
      window.location.assign((await api.resendStart(next)).url);
    } catch (err) {
      setError(errMsg(err));
      setBusy(false);
    }
  };
  const canSubmit = !busy && key.trim() !== "" && (provider !== "ses" || secret.trim() !== "");

  return (
    <section className="adm-card" aria-labelledby="sending-setup-title">
      <details className="cf-details setup-details" open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
        <summary>
          <h2 id="sending-setup-title" className="cf-title">
            <Send size={20} aria-hidden /> {t("setup.title")}
          </h2>
          {active && <StatusChip tone="ok">{t("setup.active", { name: active.name })}</StatusChip>}
        </summary>
        <p className="muted adm-lead">{t("setup.lead", { domain: domainName })}</p>
        <p className="adm-hint">{d.cloudflare_connected ? t("setup.dnsAuto") : t("setup.dnsManual")}</p>
        <form onSubmit={submit}>
          <div className="adm-grid-2">
            <label className="field">
              <span>{t("setup.service")}</span>
              <select
                value={provider}
                disabled={busy}
                onChange={(e) => {
                  setProvider(e.target.value as SendingProviderId);
                  setRegion("");
                  setKey("");
                  setSecret("");
                  reset();
                }}
              >
                {d.providers.map((x) => (
                  <option key={x.id} value={x.id}>
                    {x.name}
                  </option>
                ))}
              </select>
            </label>
            {p.regions.length > 0 && (
              <label className="field">
                <span>{t("setup.region")}</span>
                <select value={chosenRegion} disabled={busy} onChange={(e) => setRegion(e.target.value)}>
                  {p.regions.map((r) => (
                    <option key={r} value={r}>
                      {r.length === 2 ? r.toUpperCase() : r}
                    </option>
                  ))}
                </select>
              </label>
            )}
          </div>
          {p.connect && (
            <div className="cf-oneclick">
              <div>
                <strong>{t("setup.connectTitle", { name: p.name })}</strong>
                <span className="adm-hint">{t("setup.connectHint", { name: p.name })}</span>
              </div>
              <button type="button" className="btn primary" disabled={busy} onClick={() => void connect()}>
                <Link2 size={16} aria-hidden /> {t("setup.connect", { name: p.name })}
              </button>
            </div>
          )}
          <p className="adm-hint">
            {p.connect ? t("setup.orKey") : t("setup.pasteKey")} {t(`setup.key.${provider}`)}{" "}
            <a href={KEY_PAGES[provider]} target="_blank" rel="noopener noreferrer">
              {t("setup.openKeys", { name: p.name })} <ExternalLink size={13} aria-hidden />
            </a>
          </p>
          <div className={provider === "ses" ? "adm-grid-2" : undefined}>
            <label className="field">
              <span>{provider === "ses" ? t("setup.accessKey") : t("setup.apiKey")}</span>
              <input
                type={provider === "ses" ? "text" : "password"}
                value={key}
                onChange={(e) => setKey(e.target.value)}
                autoComplete="off"
                autoCapitalize="none"
                spellCheck={false}
              />
            </label>
            {provider === "ses" && (
              <label className="field">
                <span>{t("setup.secretKey")}</span>
                <input type="password" value={secret} onChange={(e) => setSecret(e.target.value)} autoComplete="off" spellCheck={false} />
              </label>
            )}
          </div>
          <p className="adm-hint">{provider === "ses" ? t("setup.storageSes") : t("setup.storage")}</p>
          {error && (
            <p className="form-error" role="alert">
              {error}
            </p>
          )}
          <div className="adm-form-actions">
            <button type="submit" className={`btn ${p.connect ? "outline" : "primary"}`} disabled={!canSubmit}>
              {busy ? t("cf.configuring") : t("setup.run")}
            </button>
          </div>
        </form>
        {pending && (
          <div className="adm-banner info" role="status">
            <div>
              <strong>{t("setup.waiting", { name: p.name })}</strong>
              <p>{retries >= MAX_RETRIES ? t("setup.waitingStopped") : t("setup.waitingHint")}</p>
              {result?.dns_link && (
                <a className="btn primary" href={result.dns_link} target="_blank" rel="noopener noreferrer">
                  {t("setup.dnsLink")}
                </a>
              )}
              <button type="button" className="btn text small" disabled={busy} onClick={() => { setRetries(0); void run(input); }}>
                {busy ? t("cf.checking") : t("setup.checkNow")}
              </button>
            </div>
          </div>
        )}
        {result && (result.steps.length > 0 || result.ok) && (
          <StepsList result={{ ...result, error: result.error ?? undefined }} pending={pending} />
        )}
        {pending && result && result.records.some((r) => !r.published) && (
          <>
            <h3>{t("setup.recordsTitle", { domain: domainName })}</h3>
            <div className="adm-table-wrap flush">
              <table className="adm-table adm-dns">
                <thead>
                  <tr>
                    <th>{t("setup.col.type")}</th>
                    <th>{t("setup.col.name")}</th>
                    <th>{t("setup.col.value")}</th>
                  </tr>
                </thead>
                <tbody>
                  {result.records.map((r) => (
                    <tr key={`${r.type} ${r.name} ${r.content}`}>
                      <td data-label={t("setup.col.type")}>
                        {r.type}
                        {r.priority != null && ` ${r.priority}`}
                      </td>
                      <td data-label={t("setup.col.name")}>
                        <CodeValue value={r.name} copyLabel={t("setup.copyName")} />
                      </td>
                      <td data-label={t("setup.col.value")}>
                        <CodeValue value={r.content} copyLabel={t("setup.copyValue")} />
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </>
        )}
      </details>
    </section>
  );
}
