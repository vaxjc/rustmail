import { useEffect, useMemo, useState, type FormEvent } from "react";
import { AlertTriangle, CheckCircle2, Eye, EyeOff, Info, RefreshCw, Send } from "lucide-react";
import { api, type AdminSettings, type InboundMode, type RelayInput, type RelaySecurity } from "../api";
import { useAuth } from "../lib/auth";
import { isEmail } from "../lib/format";
import { useToast } from "../lib/toast";
import { IconButton } from "../lib/ui";
import { CodeValue, ConfirmDialog, CopyButton, ErrorBox, Loading, PageHead, StatusChip, errMsg, useApi, usePageTitle } from "./common";
import { t as tr, useT } from "./settings.i18n";

type ProviderId = "ses" | "cloudflare" | "resend" | "postmark" | "mailgun" | "brevo" | "sendgrid" | "zeptomail" | "zoho" | "rustmail" | "other";
type Provider = { id: ProviderId; name: string; nameKey?: "email.provider.rustmail" | "email.provider.other"; host?: string; port?: number; security?: RelaySecurity; username?: string };

const PROVIDERS: Provider[] = [
  { id: "ses", name: "Amazon SES", port: 465, security: "tls" },
  { id: "cloudflare", name: "Cloudflare Email Service", host: "smtp.mx.cloudflare.net", port: 465, security: "tls", username: "api_token" },
  { id: "resend", name: "Resend", host: "smtp.resend.com", port: 465, security: "tls", username: "resend" },
  { id: "postmark", name: "Postmark", host: "smtp.postmarkapp.com", port: 587, security: "starttls" },
  { id: "mailgun", name: "Mailgun", host: "smtp.mailgun.org", port: 587, security: "starttls" },
  { id: "brevo", name: "Brevo", host: "smtp-relay.brevo.com", port: 587, security: "starttls" },
  { id: "sendgrid", name: "SendGrid", host: "smtp.sendgrid.net", port: 465, security: "tls", username: "apikey" },
  { id: "zeptomail", name: "Zoho ZeptoMail", host: "smtp.zeptomail.com", port: 587, security: "starttls", username: "emailapikey" },
  { id: "zoho", name: "Zoho Mail", host: "smtp.zoho.com", port: 465, security: "tls" },
  { id: "rustmail", name: "", nameKey: "email.provider.rustmail", port: 587, security: "starttls" },
  { id: "other", name: "", nameKey: "email.provider.other" },
];

const SES_REGIONS = [
  ["us-east-1", "email.region.us-east-1"],
  ["us-east-2", "email.region.us-east-2"],
  ["us-west-1", "email.region.us-west-1"],
  ["us-west-2", "email.region.us-west-2"],
  ["ca-central-1", "email.region.ca-central-1"],
  ["sa-east-1", "email.region.sa-east-1"],
  ["mx-central-1", "email.region.mx-central-1"],
  ["eu-west-1", "email.region.eu-west-1"],
  ["eu-west-2", "email.region.eu-west-2"],
  ["eu-west-3", "email.region.eu-west-3"],
  ["eu-central-1", "email.region.eu-central-1"],
  ["eu-south-1", "email.region.eu-south-1"],
  ["eu-south-2", "email.region.eu-south-2"],
  ["eu-north-1", "email.region.eu-north-1"],
  ["ap-south-1", "email.region.ap-south-1"],
  ["ap-northeast-1", "email.region.ap-northeast-1"],
  ["ap-northeast-2", "email.region.ap-northeast-2"],
  ["ap-southeast-1", "email.region.ap-southeast-1"],
  ["ap-southeast-2", "email.region.ap-southeast-2"],
  ["me-central-1", "email.region.me-central-1"],
  ["af-south-1", "email.region.af-south-1"],
] as const;
const sesHost = (region: string) => `email-smtp.${region}.amazonaws.com`;

function detectProvider(host: string): { provider: ProviderId; region: string } {
  const h = host.trim().toLowerCase();
  const m = h.match(/^email-smtp\.([a-z0-9-]+)\.amazonaws\.com$/);
  if (m) return { provider: "ses", region: m[1] };
  const p = PROVIDERS.find((x) => x.host && x.host === h);
  return { provider: p?.id ?? "other", region: "eu-west-1" };
}

export function EmailSettingsPage() {
  const t = useT();
  usePageTitle(t("email.title"));
  const { data, setData, error, loading, reload } = useApi(() => api.adminSettings());

  return (
    <>
      <PageHead title={t("email.title")} subtitle={t("email.subtitle")} />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && (
        <>
          <RelaySection settings={data} onSettings={setData} />
          <InboundSection settings={data} onSettings={setData} />
          <MeetSection settings={data} onSettings={setData} />
          <section className="adm-card" aria-labelledby="es-info">
            <h2 id="es-info">{t("email.info")}</h2>
            <p className="adm-hint">{t("email.info.hint")}</p>
            <dl className="adm-dl">
              <dt>{t("email.info.hostname")}</dt>
              <dd className="adm-mono">{data.hostname}</dd>
              <dt>{t("email.info.baseUrl")}</dt>
              <dd className="adm-mono">{data.base_url}</dd>
              <dt>{t("email.info.smtp")}</dt>
              <dd className="adm-mono">{data.smtp_addr}</dd>
              <dt>{t("email.info.maxSize")}</dt>
              <dd>{data.max_message_mb} MB</dd>
            </dl>
          </section>
        </>
      )}
    </>
  );
}

type SectionProps = { settings: AdminSettings; onSettings: (s: AdminSettings) => void };

function RelaySection({ settings, onSettings }: SectionProps) {
  const t = useT();
  const toast = useToast();
  const { user } = useAuth();
  const relay = settings.relay;
  // Stable key: saving other sections must not reset this form.
  const relayKey = JSON.stringify(relay);
  const initial = useMemo(() => {
    const d = detectProvider(relay?.host ?? "");
    return {
      provider: d.provider,
      region: d.region,
      host: relay?.host ?? "",
      port: relay ? String(relay.port) : "",
      security: relay?.security ?? ("tls" as RelaySecurity),
      username: relay?.username ?? "",
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [relayKey]);

  const [provider, setProvider] = useState<ProviderId>(initial.provider);
  const [region, setRegion] = useState(initial.region);
  const [host, setHost] = useState(initial.host);
  const [port, setPort] = useState(initial.port);
  const [security, setSecurity] = useState<RelaySecurity>(initial.security);
  const [username, setUsername] = useState(initial.username);
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [removing, setRemoving] = useState(false);

  // On save (or removal), start again from what the server returns.
  useEffect(() => {
    setProvider(initial.provider);
    setRegion(initial.region);
    setHost(initial.host);
    setPort(initial.port);
    setSecurity(initial.security);
    setUsername(initial.username);
    setPassword("");
  }, [initial]);

  const applyTemplate = (id: ProviderId, reg = region) => {
    setProvider(id);
    const p = PROVIDERS.find((x) => x.id === id)!;
    if (id === "ses") setHost(sesHost(reg));
    else if (p.host) setHost(p.host);
    if (p.port) setPort(String(p.port));
    if (p.security) setSecurity(p.security);
    // Only change the username if it was empty or belonged to another template.
    const templateUsers = PROVIDERS.map((x) => x.username).filter(Boolean);
    if (p.username && (!username || templateUsers.includes(username))) setUsername(p.username);
    else if (!p.username && templateUsers.includes(username)) setUsername("");
  };

  const dirty =
    host !== initial.host || port !== initial.port || security !== initial.security || username !== initial.username || password !== "";

  const save = async (e: FormEvent) => {
    e.preventDefault();
    const portN = Number(port);
    if (!host.trim()) return setError(t("email.relay.hostRequired"));
    if (!Number.isInteger(portN) || portN < 1 || portN > 65535) return setError(t("email.relay.portInvalid"));
    setBusy(true);
    setError(null);
    const body: RelayInput = { host: host.trim(), port: portN, username: username.trim(), security };
    if (password) body.password = password;
    try {
      const s = await api.adminUpdateSettings({ relay: body });
      onSettings(s);
      toast(t("email.relay.saved"));
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="es-relay">
      <div className="adm-card-head">
        <h2 id="es-relay">{t("email.relay.title")}</h2>
        {relay ? <StatusChip tone="ok">{t("email.configured")}</StatusChip> : <StatusChip tone="warn">{t("email.notConfigured")}</StatusChip>}
      </div>
      <p className="muted adm-lead">{t("email.relay.lead")}</p>
      {settings.relay_source === "env" && (
        <div className="adm-banner info">
          <Info size={18} />
          <span>{t.rich("email.relay.fromEnv", { code: (c) => <code>{c}</code> })}</span>
        </div>
      )}

      <form onSubmit={save} noValidate>
        <div className="adm-grid-2">
          <label className="field">
            <span>{t("email.relay.provider")}</span>
            <select value={provider} onChange={(e) => applyTemplate(e.target.value as ProviderId)}>
              {PROVIDERS.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.nameKey ? t(p.nameKey) : p.name}
                </option>
              ))}
            </select>
          </label>
          {provider === "ses" && (
            <label className="field">
              <span>{t("email.relay.sesRegion")}</span>
              <select
                value={region}
                onChange={(e) => {
                  setRegion(e.target.value);
                  setHost(sesHost(e.target.value));
                }}
              >
                {SES_REGIONS.some(([r]) => r === region) ? null : <option value={region}>{region}</option>}
                {SES_REGIONS.map(([r, n]) => (
                  <option key={r} value={r}>
                    {t(n)} — {r}
                  </option>
                ))}
              </select>
            </label>
          )}
        </div>

        {provider === "ses" && (
          <div className="adm-banner info adm-help">
            <Info size={18} />
            <ul>
              <li>{t.rich("email.ses.credentials", { b: (c) => <strong>{c}</strong> })}</li>
              <li>{t("email.ses.verify")}</li>
              <li>{t("email.ses.sandbox")}</li>
            </ul>
          </div>
        )}
        {provider === "cloudflare" && (
          <p className="adm-hint">{t("email.help.cloudflare")}</p>
        )}
        {provider === "resend" && <p className="adm-hint">{t("email.help.resend")}</p>}
        {provider === "zeptomail" && (
          <p className="adm-hint">{t("email.help.zeptomail")}</p>
        )}
        {provider === "zoho" && (
          <div className="adm-banner warn">{t("email.help.zoho")}</div>
        )}
        {provider === "rustmail" && (
          <p className="adm-hint">{t("email.help.rustmail")}</p>
        )}
        {provider === "sendgrid" && <p className="adm-hint">{t("email.help.sendgrid")}</p>}

        <div className="adm-grid-host">
          <label className="field">
            <span>{t("email.relay.host")}</span>
            <input value={host} onChange={(e) => setHost(e.target.value)} autoCapitalize="none" autoComplete="off" spellCheck={false} placeholder={t("email.relay.hostPlaceholder")} />
          </label>
          <label className="field">
            <span>{t("email.relay.port")}</span>
            <input value={port} onChange={(e) => setPort(e.target.value.replace(/\D/g, ""))} inputMode="numeric" placeholder="587" maxLength={5} />
          </label>
        </div>
        <label className="field">
          <span>{t("email.relay.security")}</span>
          <select value={security} onChange={(e) => setSecurity(e.target.value as RelaySecurity)}>
            <option value="tls">{t("email.relay.security.tls")}</option>
            <option value="starttls">{t("email.relay.security.starttls")}</option>
            <option value="none">{t("email.relay.security.none")}</option>
          </select>
        </label>
        <div className="adm-grid-2">
          <label className="field">
            <span>{t("email.relay.username")}</span>
            <input value={username} onChange={(e) => setUsername(e.target.value)} autoCapitalize="none" autoComplete="off" spellCheck={false} />
          </label>
          <label className="field">
            <span>{t("word.password")}</span>
            <input
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              autoComplete="new-password"
              placeholder={relay?.has_password ? t("email.relay.passwordUnchanged") : ""}
            />
          </label>
        </div>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="adm-form-actions">
          {relay && settings.relay_source === "settings" && (
            <button type="button" className="btn text danger" onClick={() => setRemoving(true)} disabled={busy}>
              {t("action.remove")}
            </button>
          )}
          <button className="btn primary" disabled={busy || !dirty}>
            {busy ? t("action.saving") : t("action.save")}
          </button>
        </div>
      </form>

      <RelayTest configured={!!relay} dirty={dirty} defaultTo={user?.email ?? ""} />

      {removing && (
        <ConfirmDialog
          title={t("email.relay.removeTitle")}
          confirmLabel={t("action.remove")}
          danger
          onClose={() => setRemoving(false)}
          onConfirm={async () => {
            const s = await api.adminUpdateSettings({ relay: null });
            onSettings(s);
            toast(s.relay ? t("email.relay.removedEnv") : t("email.relay.removed"));
          }}
        >
          <p>{t("email.relay.removeBody")}</p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function RelayTest({ configured, dirty, defaultTo }: { configured: boolean; dirty: boolean; defaultTo: string }) {
  const t = useT();
  const toast = useToast();
  const [to, setTo] = useState(defaultTo);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ ok: true } | { ok: false; error: string } | null>(null);

  const run = async (e: FormEvent) => {
    e.preventDefault();
    if (!isEmail(to)) return setResult({ ok: false, error: t("email.test.invalidEmail") });
    setBusy(true);
    setResult(null);
    try {
      await api.adminRelayTest(to.trim());
      setResult({ ok: true });
      toast(t("email.test.sent", { email: to.trim() }));
    } catch (err) {
      setResult({ ok: false, error: errMsg(err, t("email.test.failedFallback")) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className="adm-subsection" onSubmit={run} noValidate>
      <h3>{t("email.test.title")}</h3>
      <p className="adm-hint">
        {t("email.test.hint")}
        {dirty && <strong> {t("email.test.unsaved")}</strong>}
      </p>
      <div className="adm-inline adm-wrap">
        <label className="field grow adm-no-mb">
          <span>{t("email.test.to")}</span>
          <input type="email" value={to} onChange={(e) => setTo(e.target.value)} autoCapitalize="none" spellCheck={false} />
        </label>
        <button className="btn outline adm-align-end" disabled={busy || !configured || !to.trim()}>
          <Send size={16} /> {busy ? t("email.test.sending") : t("email.test.send")}
        </button>
      </div>
      {!configured && <p className="adm-hint">{t("email.test.saveFirst")}</p>}
      {result?.ok && (
        <p className="adm-result ok" role="status">
          <CheckCircle2 size={18} /> {t("email.test.accepted")}
        </p>
      )}
      {result && !result.ok && (
        <div className="adm-result bad" role="alert">
          <span className="adm-inline-icon">
            <AlertTriangle size={18} /> {t("email.test.failed")}
          </span>
          <pre className="adm-pre">{result.error}</pre>
        </div>
      )}
    </form>
  );
}

function InboundSection({ settings, onSettings }: SectionProps) {
  const t = useT();
  const toast = useToast();
  const [mode, setMode] = useState<InboundMode>(settings.inbound_mode);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [showSecret, setShowSecret] = useState(false);
  const [rotating, setRotating] = useState(false);
  useEffect(() => setMode(settings.inbound_mode), [settings.inbound_mode]);

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      const s = await api.adminUpdateSettings({ inbound_mode: mode });
      onSettings(s);
      toast(t("email.inbound.saved"));
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };

  const secret = settings.inbound_secret;
  const masked = secret ? "•".repeat(Math.min(32, Math.max(12, secret.length))) : t("email.inbound.notGenerated");

  return (
    <section className="adm-card" aria-labelledby="es-inbound">
      <h2 id="es-inbound">{t("email.inbound.title")}</h2>
      <p className="muted adm-lead">{t("email.inbound.lead")}</p>
      <div className="adm-radios" role="radiogroup" aria-labelledby="es-inbound">
        <label className={`adm-radio${mode === "smtp" ? " on" : ""}`}>
          <input type="radio" name="inbound" value="smtp" checked={mode === "smtp"} onChange={() => setMode("smtp")} />
          <span>
            <strong>{t("email.inbound.smtp")}</strong>
            <span className="muted">
              {t.rich("email.inbound.smtp.help", { addr: settings.smtp_addr, host: <span className="adm-mono">{settings.hostname}</span> })}
            </span>
          </span>
        </label>
        <label className={`adm-radio${mode === "cloudflare" ? " on" : ""}`}>
          <input type="radio" name="inbound" value="cloudflare" checked={mode === "cloudflare"} onChange={() => setMode("cloudflare")} />
          <span>
            <strong>Cloudflare Email Routing</strong>
            <span className="muted">{t("email.inbound.cloudflare.help")}</span>
          </span>
        </label>
      </div>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <div className="adm-form-actions">
        <button type="button" className="btn primary" onClick={() => void save()} disabled={busy || mode === settings.inbound_mode}>
          {busy ? t("action.saving") : t("action.save")}
        </button>
      </div>

      {mode === "cloudflare" && (
        <div className="adm-subsection">
          <h3>{t("email.inbound.worker")}</h3>
          <p className="adm-hint">{t.rich("email.inbound.worker.hint", { code: (c) => <code>{c}</code> })}</p>
          <div className="field">
            <span>{t("email.inbound.url")}</span>
            <CodeValue value={settings.inbound_url} copyLabel={t("email.inbound.url.copy")} />
          </div>
          <div className="field">
            <span>{t("email.inbound.secret")}</span>
            <div className="adm-code">
              <code>{showSecret ? secret || t("email.inbound.notGenerated") : masked}</code>
              <IconButton label={showSecret ? t("email.inbound.secret.hide") : t("email.inbound.secret.show")} onClick={() => setShowSecret((v) => !v)}>
                {showSecret ? <EyeOff size={18} /> : <Eye size={18} />}
              </IconButton>
              {secret && <CopyButton text={secret} label={t("email.inbound.secret.copy")} />}
            </div>
          </div>
          <button type="button" className="btn outline" onClick={() => setRotating(true)}>
            <RefreshCw size={16} /> {t("email.inbound.rotate")}
          </button>
        </div>
      )}

      {rotating && (
        <ConfirmDialog
          title={t("email.inbound.rotate")}
          confirmLabel={t("email.inbound.rotate.confirm")}
          danger
          onClose={() => setRotating(false)}
          onConfirm={async () => {
            const r = await api.adminRotateInboundSecret();
            onSettings({ ...settings, inbound_secret: r.inbound_secret });
            setShowSecret(true);
            toast(t("email.inbound.rotate.done"));
          }}
        >
          <p>{t.rich("email.inbound.rotate.body", { b: (c) => <strong>{c}</strong> })}</p>
        </ConfirmDialog>
      )}
    </section>
  );
}


function validateIce(text: string): { value: object[] } | { error: string } {
  let v: unknown;
  try {
    v = JSON.parse(text);
  } catch (e) {
    return { error: tr("email.ice.badJson", { error: errMsg(e, tr("email.ice.badJsonHint")) }) };
  }
  if (!Array.isArray(v)) return { error: tr("email.ice.notList") };
  for (let i = 0; i < v.length; i++) {
    const s: unknown = v[i];
    if (!s || typeof s !== "object" || Array.isArray(s)) return { error: tr("email.ice.notObject", { n: i + 1 }) };
    const urls = (s as { urls?: unknown }).urls;
    const okUrls =
      (typeof urls === "string" && urls.trim() !== "") ||
      (Array.isArray(urls) && urls.length > 0 && urls.every((u) => typeof u === "string" && u.trim() !== ""));
    if (!okUrls) return { error: tr("email.ice.noUrls", { n: i + 1 }) };
  }
  return { value: v as object[] };
}

function MeetSection({ settings, onSettings }: SectionProps) {
  const t = useT();
  const toast = useToast();
  const iceKey = JSON.stringify(settings.ice_servers ?? []);
  const original = useMemo(() => JSON.stringify(JSON.parse(iceKey), null, 2), [iceKey]);
  const [text, setText] = useState(original);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => setText(original), [original]);
  const check = validateIce(text);
  const invalid = "error" in check ? check.error : null;

  const save = async () => {
    if ("error" in check) return;
    setBusy(true);
    setError(null);
    try {
      const s = await api.adminUpdateSettings({ ice_servers: check.value });
      onSettings(s);
      toast(t("email.meet.saved"));
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="es-meet">
      <h2 id="es-meet">{t("app.meet")}</h2>
      <p className="muted adm-lead">{t("email.meet.lead")}</p>
      <label className="field">
        <span>{t("email.meet.ice")}</span>
        <textarea
          className="adm-json"
          value={text}
          onChange={(e) => setText(e.target.value)}
          rows={8}
          spellCheck={false}
          autoCapitalize="none"
          aria-invalid={!!invalid}
          aria-describedby="es-ice-help"
        />
      </label>
      <p className="adm-hint" id="es-ice-help">
        {invalid ? <span className="danger">{invalid}</span> : t("email.meet.valid")} {t("email.meet.example")}
      </p>
      <pre className="adm-pre muted">{t("email.meet.iceExample")}</pre>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <div className="adm-form-actions">
        {text !== original && (
          <button type="button" className="btn text" onClick={() => setText(original)}>
            {t("email.meet.discard")}
          </button>
        )}
        <button type="button" className="btn primary" onClick={() => void save()} disabled={busy || !!invalid || text === original}>
          {busy ? t("action.saving") : t("action.save")}
        </button>
      </div>
    </section>
  );
}
