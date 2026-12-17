// "How will mail be sent to the Internet?": used by the setup wizard ("Sending mail" step)
// and Admin → Sending mode. Saves the relay in /api/admin/settings and the mode in /api/admin/sending.
import { useEffect, useState, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { CheckCircle2, Info, Send } from "lucide-react";
import { api, type AdminSettings, type RelayInput, type RelaySecurity } from "../api";
import { errMsg, Loading, ErrorBox } from "../admin/common";
import { sendingApi, type SendMode } from "./sendingApi";
import { ReadinessPanel } from "./Readiness";
import "./sending.css";
import { t, useT } from "./i18n";

export type MethodId = "ses" | "cloudflare" | "zeptomail" | "rustmail" | "smtp" | "direct";

type Method = { id: MethodId; name: string; badge?: string; pro: string; con: string };

/** Texts translated when read (getters), so they follow the active language. */
const defineMethod = (id: MethodId, name: string | null, badge = false): Method => ({
  id,
  get name() {
    return name ?? t(`method.${id}.name` as "method.rustmail.name");
  },
  get badge() {
    return badge ? t("method.recommended") : undefined;
  },
  get pro() {
    return t(`method.${id}.pro` as "method.ses.pro");
  },
  get con() {
    return t(`method.${id}.con` as "method.ses.con");
  },
});

export const METHODS: Method[] = [
  defineMethod("ses", "Amazon SES", true),
  defineMethod("cloudflare", "Cloudflare Email Service"),
  defineMethod("zeptomail", "ZeptoMail"),
  defineMethod("rustmail", null),
  defineMethod("smtp", null),
  defineMethod("direct", null),
];

const SES_REGIONS = [
  "us-east-1",
  "us-east-2",
  "us-west-2",
  "ca-central-1",
  "sa-east-1",
  "mx-central-1",
  "eu-west-1",
  "eu-west-2",
  "eu-west-3",
  "eu-central-1",
  "eu-south-1",
  "eu-south-2",
  "eu-north-1",
  "ap-south-1",
  "ap-northeast-1",
  "ap-southeast-1",
  "ap-southeast-2",
];

function detect(mode: SendMode, relay: AdminSettings["relay"]): { method: MethodId; region: string } {
  if (mode === "direct") return { method: "direct", region: "eu-west-1" };
  const h = (relay?.host ?? "").toLowerCase();
  const m = h.match(/^email-smtp\.([a-z0-9-]+)\.amazonaws\.com$/);
  if (m) return { method: "ses", region: m[1] };
  if (h === "smtp.mx.cloudflare.net") return { method: "cloudflare", region: "eu-west-1" };
  if (h.startsWith("smtp.zeptomail.")) return { method: "zeptomail", region: "eu-west-1" };
  if (h) return { method: "smtp", region: "eu-west-1" };
  return { method: "ses", region: "eu-west-1" };
}

/** Choice of sending method with its credentials, "Save" and "Test". */
export function SendMethodChooser({
  adminEmail,
  onSaved,
  autoCheck = false,
}: {
  adminEmail: string;
  onSaved?: (m: MethodId) => void;
  /** Check as soon as the page opens with direct delivery on (the wizard); in Admin, when turning it on or with the button. */
  autoCheck?: boolean;
}) {
  const t = useT();
  const [settings, setSettings] = useState<AdminSettings | null>(null);
  const [mode, setMode] = useState<SendMode>("relay");
  const [loadError, setLoadError] = useState<string | null>(null);
  const [method, setMethod] = useState<MethodId>("ses");
  const [saved, setSaved] = useState<MethodId | null>(null);

  const [region, setRegion] = useState("eu-west-1");
  const [host, setHost] = useState("");
  const [port, setPort] = useState("587");
  const [security, setSecurity] = useState<RelaySecurity>("starttls");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [turnedOn, setTurnedOn] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [testTo, setTestTo] = useState(adminEmail);
  const [testMsg, setTestMsg] = useState<{ ok: boolean; text: string } | null>(null);

  const load = async () => {
    try {
      const [s, st] = await Promise.all([api.adminSettings(), sendingApi.state()]);
      setSettings(s);
      setMode(st.mode);
      const d = detect(st.mode, s.relay);
      setMethod(d.method);
      setRegion(d.region);
      setSaved(st.mode === "direct" || s.relay ? d.method : null);
      if (s.relay && d.method !== "ses" && d.method !== "cloudflare" && d.method !== "zeptomail") {
        setHost(s.relay.host);
        setPort(String(s.relay.port));
        setSecurity(s.relay.security);
        setUsername(s.relay.username);
      } else if (s.relay) {
        setUsername(s.relay.username);
      }
      setLoadError(null);
    } catch (e) {
      setLoadError(errMsg(e, t("chooser.loadFailed")));
    }
  };
  useEffect(() => {
    void load();
  }, []);

  if (loadError) return <ErrorBox error={loadError} onRetry={() => void load()} />;
  if (!settings) return <Loading />;

  const hasStoredPassword = !!settings.relay?.has_password && saved === method;

  // "Connect with Cloudflare": there's no password to ask for.
  const cfConnected = method === "cloudflare" && saved === "cloudflare" && settings.relay?.username === "cloudflare_oauth";

  const relayInput = (): RelayInput | string => {
    switch (method) {
      case "ses":
        if (!username.trim()) return t("chooser.needSesUser");
        return { host: `email-smtp.${region}.amazonaws.com`, port: 465, security: "tls", username: username.trim() };
      case "cloudflare":
        return { host: "smtp.mx.cloudflare.net", port: 465, security: "tls", username: cfConnected && !password ? "cloudflare_oauth" : "api_token" };
      case "zeptomail":
        return { host: "smtp.zeptomail.com", port: 587, security: "starttls", username: "emailapikey" };
      default: {
        const p = Number(port);
        if (!host.trim()) return t("chooser.needHost");
        if (!Number.isInteger(p) || p < 1 || p > 65535) return t("chooser.badPort");
        if (method === "rustmail" && !username.trim()) return t("chooser.needRelayUser");
        return { host: host.trim().toLowerCase(), port: p, security, username: username.trim() };
      }
    }
  };

  const save = async (e?: FormEvent) => {
    e?.preventDefault();
    setError(null);
    setTestMsg(null);
    setBusy(true);
    try {
      if (method === "direct") {
        const st = await sendingApi.update({ mode: "direct" });
        setMode(st.mode);
        setTurnedOn(true);
      } else {
        const r = relayInput();
        if (typeof r === "string") throw new Error(r);
        if (password) r.password = password;
        else if (!hasStoredPassword && !cfConnected) throw new Error(method === "cloudflare" || method === "zeptomail" ? t("chooser.needToken") : t("chooser.needPassword"));
        const s = await api.adminUpdateSettings({ relay: r });
        setSettings(s);
        const st = await sendingApi.update({ mode: "relay" });
        setMode(st.mode);
        setPassword("");
      }
      setSaved(method);
      onSaved?.(method);
      return true;
    } catch (err) {
      setError(errMsg(err, t("chooser.saveFailed")));
      return false;
    } finally {
      setBusy(false);
    }
  };

  const test = async () => {
    setTestMsg(null);
    if (saved !== method && !(await save())) return;
    setBusy(true);
    try {
      if (method === "direct") {
        await sendingApi.test(testTo.trim());
        setTestMsg({ ok: true, text: t("chooser.testQueued", { to: testTo.trim() }) });
      } else {
        await api.adminRelayTest(testTo.trim());
        setTestMsg({ ok: true, text: t("chooser.testSent", { to: testTo.trim() }) });
      }
    } catch (err) {
      setTestMsg({ ok: false, text: errMsg(err, t("chooser.testFailed")) });
    } finally {
      setBusy(false);
    }
  };

  const tokenLabel = method === "cloudflare" ? t("chooser.cloudflareToken") : method === "zeptomail" ? t("chooser.zeptoToken") : t("word.password");

  return (
    <div className="snd-chooser">
      <fieldset className="snd-methods">
        <legend className="snd-sr">{t("method.legend")}</legend>
        {METHODS.map((m) => (
          <label key={m.id} className={`snd-method${method === m.id ? " on" : ""}`}>
            <input
              type="radio"
              name="snd-method"
              value={m.id}
              checked={method === m.id}
              onChange={() => {
                setMethod(m.id);
                setError(null);
                setTestMsg(null);
                if (m.id === "rustmail") {
                  setPort("587");
                  setSecurity("starttls");
                }
              }}
            />
            <span className="snd-method-body">
              <span className="snd-method-name">
                {m.name}
                {m.badge && <span className="adm-chip info">{m.badge}</span>}
                {saved === m.id && <span className="adm-chip ok">{t("method.inUse")}</span>}
              </span>
              <span className="snd-pro">{m.pro}</span>
              <span className="snd-con">{m.con}</span>
            </span>
          </label>
        ))}
      </fieldset>

      {!autoCheck && method !== "direct" && method !== "rustmail" && (
        <p className="adm-hint">{t.rich("chooser.autoTip", { link: (c) => <Link to="/admin/domains">{c}</Link> })}</p>
      )}
      <form className="snd-creds" onSubmit={(e) => void save(e)} noValidate>
        {method === "ses" && (
          <>
            <div className="adm-banner info adm-help">
              <Info size={18} />
              <span>{t.rich("chooser.sesHelp", { b: (c) => <strong>{c}</strong> })}</span>
            </div>
            <div className="adm-grid-2 snd-grid">
              <label className="field">
                <span>{t("chooser.region")}</span>
                <select value={region} onChange={(e) => setRegion(e.target.value)}>
                  {SES_REGIONS.includes(region) ? null : <option value={region}>{region}</option>}
                  {SES_REGIONS.map((r) => (
                    <option key={r} value={r}>
                      {r}
                    </option>
                  ))}
                </select>
              </label>
              <label className="field">
                <span>{t("chooser.smtpUser")}</span>
                <input value={username} onChange={(e) => setUsername(e.target.value)} autoCapitalize="none" autoComplete="off" spellCheck={false} placeholder="AKIA…" />
              </label>
            </div>
          </>
        )}
        {method === "cloudflare" && (
          <p className="adm-hint">{t("chooser.cloudflareHelp")}</p>
        )}
        {method === "zeptomail" && <p className="adm-hint">{t("chooser.zeptoHelp")}</p>}
        {(method === "rustmail" || method === "smtp") && (
          <>
            {method === "rustmail" && (
              <p className="adm-hint">{t("chooser.rustmailHelp")}</p>
            )}
            <div className="adm-grid-host snd-grid">
              <label className="field">
                <span>{t("chooser.host")}</span>
                <input
                  value={host}
                  onChange={(e) => setHost(e.target.value)}
                  autoCapitalize="none"
                  autoComplete="off"
                  spellCheck={false}
                  placeholder={method === "rustmail" ? t("chooser.hostPlaceholderRustmail") : t("chooser.hostPlaceholderSmtp")}
                />
              </label>
              <label className="field">
                <span>{t("chooser.port")}</span>
                <input
                  value={port}
                  onChange={(e) => {
                    const v = e.target.value.replace(/\D/g, "");
                    setPort(v);
                    if (v === "465") setSecurity("tls");
                    if (v === "587") setSecurity("starttls");
                  }}
                  inputMode="numeric"
                  maxLength={5}
                />
              </label>
            </div>
            {method === "smtp" && (
              <label className="field">
                <span>{t("chooser.security")}</span>
                <select value={security} onChange={(e) => setSecurity(e.target.value as RelaySecurity)}>
                  <option value="tls">{t("chooser.securityTls")}</option>
                  <option value="starttls">{t("chooser.securityStarttls")}</option>
                  <option value="none">{t("chooser.securityNone")}</option>
                </select>
              </label>
            )}
            <label className="field">
              <span>{t("chooser.username")}</span>
              <input value={username} onChange={(e) => setUsername(e.target.value)} autoCapitalize="none" autoComplete="off" spellCheck={false} />
            </label>
          </>
        )}
        {method !== "direct" && (
          <label className="field">
            <span>{tokenLabel}</span>
            <input
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              autoComplete="new-password"
              placeholder={hasStoredPassword || cfConnected ? t("chooser.unchanged") : ""}
            />
          </label>
        )}
        {method === "direct" && (
          <div className="adm-banner warn">
            <Info size={18} />
            <span>{t("chooser.directWarning")}</span>
          </div>
        )}
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="snd-actions">
          <label className="field snd-test-to">
            <span>{t("chooser.testTo")}</span>
            <input type="email" value={testTo} onChange={(e) => setTestTo(e.target.value)} autoCapitalize="none" spellCheck={false} />
          </label>
          <button type="button" className="btn outline" disabled={busy || !testTo.includes("@")} onClick={() => void test()}>
            <Send size={16} /> {t("chooser.test")}
          </button>
          <button className="btn primary" disabled={busy}>
            {busy ? t("action.saving") : saved === method ? t("action.saveChanges") : t("chooser.useMethod")}
          </button>
        </div>
        {testMsg && (
          <p className={testMsg.ok ? "snd-test ok" : "form-error"} role={testMsg.ok ? "status" : "alert"}>
            {testMsg.ok && <CheckCircle2 size={16} />} {testMsg.text}
          </p>
        )}
      </form>

      {method === "direct" && <ReadinessPanel key={mode} auto={(autoCheck || turnedOn) && saved === "direct"} />}
    </div>
  );
}
