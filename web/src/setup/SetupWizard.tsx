import { useEffect, useState, type FormEvent } from "react";
import { Link, Navigate } from "react-router-dom";
import { ArrowLeft, CheckCircle2, Globe, Inbox, Send } from "lucide-react";
import { api, type SetupStatus } from "../api";
import { useAuth } from "../lib/auth";
import { Wordmark } from "../lib/ui";
import { errMsg, isDomain } from "../admin/common";
import { SetupSendingStep } from "../sending/SetupSendingStep";
import { LanguageSelect } from "../lib/LanguageSelect";
import { useT } from "./i18n";

type Step = 1 | 2 | 3 | 4;
const STEP_NAMES = ["step.domain", "step.admin", "step.sending", "step.done"] as const;

/** Setup wizard: only shown while no user exists. */
export function SetupWizard({ status, onInstalled }: { status: SetupStatus; onInstalled: () => void }) {
  const t = useT();
  const { user, setUser } = useAuth();
  const [step, setStep] = useState<Step>(1);
  const [domain, setDomain] = useState("");
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [emailTouched, setEmailTouched] = useState(false);
  const [password, setPassword] = useState("");
  const [password2, setPassword2] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [domainId, setDomainId] = useState<string | null>(null);

  const title = t("title");
  useEffect(() => {
    document.title = `${title} · RustMail`;
  }, [title]);

  // Already installed (and we didn't just install it here): leave the wizard.
  if (!status.needed && step < 3) return <Navigate to={user ? "/mail/inbox" : "/login"} replace />;

  const cleanDomain = domain.trim().toLowerCase().replace(/\.$/, "");
  const domainOk = isDomain(cleanDomain);
  const emailClean = email.trim().toLowerCase();
  const emailOk = emailClean.endsWith(`@${cleanDomain}`) && /^[^\s@]+@[^\s@]+$/.test(emailClean);

  const goStep2 = (e: FormEvent) => {
    e.preventDefault();
    if (!domainOk) {
      setError(t("domain.invalid"));
      return;
    }
    setError(null);
    // Suggests admin@<domain> unless the user already typed another address on that domain.
    if (!emailTouched || !emailClean.endsWith(`@${cleanDomain}`)) {
      setEmail(`admin@${cleanDomain}`);
      setEmailTouched(false);
    }
    setStep(2);
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return setError(t("admin.nameRequired"));
    if (!emailOk) return setError(t("admin.emailDomain", { domain: cleanDomain }));
    if (password.length < 8) return setError(t("admin.passwordShort"));
    if (password !== password2) return setError(t("admin.passwordMismatch"));
    setBusy(true);
    setError(null);
    try {
      const r = await api.setup({ domain: cleanDomain, name: name.trim(), email: emailClean, password });
      setStep(3);
      setUser(r.user);
      onInstalled();
      try {
        const d = await api.adminDomains();
        setDomainId(d.domains.find((x) => x.name === cleanDomain)?.id ?? d.domains[0]?.id ?? null);
      } catch {
        /* the link will go to the domain list */
      }
    } catch (err) {
      setError(errMsg(err, t("admin.failed")));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="login-page adm-setup-page">
      <div className="login-card adm-setup-card">
        <div className="adm-setup-top">
          <Wordmark size={36} />
          <LanguageSelect className="lang-select" />
          <ol className="adm-steps" aria-label={t("steps")}>
            {STEP_NAMES.map((n, i) => (
              <li key={n} className={i + 1 === step ? "on" : i + 1 < step ? "done" : undefined} aria-current={i + 1 === step ? "step" : undefined}>
                <span className="adm-step-num">{i + 1 < step ? "✓" : i + 1}</span>
                <span className="adm-step-name">{t(n)}</span>
              </li>
            ))}
          </ol>
        </div>

        {step === 1 && (
          <form onSubmit={goStep2} noValidate>
            <h1>{t("domain.welcome")}</h1>
            <p className="muted adm-setup-lead">{t("domain.lead")}</p>
            <label className="field">
              <span>{t("domain.label")}</span>
              <input
                value={domain}
                onChange={(e) => setDomain(e.target.value)}
                placeholder={t("domain.placeholder")}
                autoCapitalize="none"
                autoComplete="off"
                spellCheck={false}
                inputMode="url"
                autoFocus
                aria-invalid={!!domain && !domainOk}
                aria-describedby="setup-domain-hint"
              />
            </label>
            <p className="adm-hint" id="setup-domain-hint">
              {t.rich("domain.hint", {
                example: `${t("domain.exampleUser")}@${cleanDomain || t("domain.placeholder")}`,
                code: (c) => <span className="adm-mono">{c}</span>,
              })}
              {status.hostname && (
                <>
                  {" "}
                  {t.rich("domain.hintHost", { host: status.hostname, code: (c) => <strong className="adm-mono">{c}</strong> })}
                </>
              )}
            </p>
            {error && (
              <p className="form-error" role="alert">
                {error}
              </p>
            )}
            <button className="btn primary wide adm-tall" disabled={!domain.trim()}>
              {t("action.continue")}
            </button>
          </form>
        )}

        {step === 2 && (
          <form onSubmit={submit} noValidate>
            <h1>{t("admin.title")}</h1>
            <p className="muted adm-setup-lead">{t("admin.lead")}</p>
            <label className="field">
              <span>{t("word.name")}</span>
              <input value={name} onChange={(e) => setName(e.target.value)} autoComplete="name" autoFocus required />
            </label>
            <label className="field">
              <span>{t("admin.email")}</span>
              <input
                type="email"
                value={email}
                onChange={(e) => {
                  setEmail(e.target.value);
                  setEmailTouched(true);
                }}
                autoComplete="username"
                autoCapitalize="none"
                spellCheck={false}
                required
                aria-invalid={!!email && !emailOk}
              />
              {email && !emailOk && <span className="adm-hint danger">{t("admin.mustEnd", { domain: cleanDomain })}</span>}
            </label>
            <label className="field">
              <span>{t("admin.password")}</span>
              <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" minLength={8} required />
            </label>
            <label className="field">
              <span>{t("admin.repeat")}</span>
              <input
                type="password"
                value={password2}
                onChange={(e) => setPassword2(e.target.value)}
                autoComplete="new-password"
                required
                aria-invalid={!!password2 && password2 !== password}
              />
              {password2 && password2 !== password && <span className="adm-hint danger">{t("admin.noMatch")}</span>}
            </label>
            {error && (
              <p className="form-error" role="alert">
                {error}
              </p>
            )}
            <div className="adm-setup-actions">
              <button
                type="button"
                className="btn outline adm-tall"
                onClick={() => {
                  setError(null);
                  setStep(1);
                }}
                disabled={busy}
              >
                <ArrowLeft size={16} /> {t("action.back")}
              </button>
              <button className="btn primary adm-tall grow" disabled={busy}>
                {busy ? t("admin.installing") : t("admin.submit")}
              </button>
            </div>
          </form>
        )}

        {step === 3 && <SetupSendingStep adminEmail={emailClean} onDone={() => setStep(4)} />}

        {step === 4 && (
          <div>
            <div className="adm-setup-done">
              <CheckCircle2 size={40} />
              <h1>{t("done.title")}</h1>
            </div>
            <p className="muted adm-setup-lead">{t.rich("done.lead", { domain: cleanDomain, b: (c) => <strong>{c}</strong> })}</p>
            <ol className="adm-next-steps">
              <li>
                <Link to={domainId ? `/admin/domains/${domainId}` : "/admin/domains"}>
                  <span className="adm-next-icon">
                    <Globe size={20} />
                  </span>
                  <span>
                    <strong>{t("done.dns")}</strong>
                    <span className="muted">{t("done.dnsHelp", { domain: cleanDomain })}</span>
                  </span>
                </Link>
              </li>
              <li>
                <Link to="/admin/sending">
                  <span className="adm-next-icon">
                    <Send size={20} />
                  </span>
                  <span>
                    <strong>{t("done.sending")}</strong>
                    <span className="muted">{t("done.sendingHelp")}</span>
                  </span>
                </Link>
              </li>
              <li>
                <Link to="/mail/inbox">
                  <span className="adm-next-icon">
                    <Inbox size={20} />
                  </span>
                  <span>
                    <strong>{t("done.mail")}</strong>
                    <span className="muted">{t("done.mailHelp")}</span>
                  </span>
                </Link>
              </li>
            </ol>
          </div>
        )}
      </div>
    </div>
  );
}
