import { useCallback, useEffect, useRef, useState, type FormEvent, type ReactElement } from "react";
import { SourceLink } from "../lib/about";
import { Navigate, useSearchParams } from "react-router-dom";
import { ChevronDown, KeyRound, LifeBuoy, LogIn, Smartphone } from "lucide-react";
import { ApiError } from "../api";
import { useAuth } from "../lib/auth";
import { secApi, type LoginResult, type MfaMethod } from "../lib/securityApi";
import { conditionalSupported, getPasskey, passkeyError, passkeysSupported } from "../lib/webauthn";
import { Wordmark } from "../lib/ui";
import { rememberLoginPassword } from "../vault/store";
import { LanguageSelect } from "../lib/LanguageSelect";
import { useT } from "./i18n";
import { accountsApi, SSO_ERRORS, type SsoError, type SsoInfo } from "../lib/accountsApi";
import { useT as useAccountsT } from "../lib/accounts.i18n";
import "./login.css";

const LAST_EMAIL = "rustmail.last-email";

type Step = "email" | "password" | "mfa" | "forgot";


const METHOD_ICON: Record<MfaMethod, ReactElement> = {
  totp: <Smartphone size={20} aria-hidden="true" />,
  passkey: <KeyRound size={20} aria-hidden="true" />,
  recovery: <LifeBuoy size={20} aria-hidden="true" />,
};

/** Sign-in: first the email, then the password and, if the account has 2-step
 *  verification, a third step. The first step doesn't query the server: that way it doesn't reveal which accounts
 *  exist. You can also sign in with a passkey (button or email autofill). */
export function Login() {
  const t = useT();
  const ta = useAccountsT();
  const { user, security, login, accept } = useAuth();
  const [params] = useSearchParams();
  const [step, setStep] = useState<Step>("email");
  const [email, setEmail] = useState(() => localStorage.getItem(LAST_EMAIL) ?? "");
  const [password, setPassword] = useState("");
  const [show, setShow] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Second step.
  const [methods, setMethods] = useState<MfaMethod[]>([]);
  const [method, setMethod] = useState<MfaMethod>("totp");
  const [choosing, setChoosing] = useState(false);
  const [code, setCode] = useState("");
  const [remember, setRemember] = useState(false);
  // Single sign-on (if the admin turned it on) and "Forgot your password?".
  const [sso, setSso] = useState<SsoInfo | null>(null);
  const [forgotSent, setForgotSent] = useState<string | null>(null);
  const emailRef = useRef<HTMLInputElement>(null);
  const passRef = useRef<HTMLInputElement>(null);
  const codeRef = useRef<HTMLInputElement>(null);
  const conditional = useRef<AbortController | null>(null);
  const canPasskey = passkeysSupported();
  const next = params.get("next") || "/mail/inbox";
  // Internal paths only: avoids open redirects.
  const safeNext = next.startsWith("/") && !next.startsWith("//") ? next : "/mail/inbox";

  useEffect(() => {
    let alive = true;
    accountsApi
      .ssoInfo()
      .then((s) => alive && setSso(s))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);

  // Back from the provider: an error (`?sso_error=`) or the second step (`?sso=mfa`).
  const ssoError = params.get("sso_error");
  const ssoMfa = params.get("sso") === "mfa";
  useEffect(() => {
    if (ssoError) setError(ta(`sso.error.${SSO_ERRORS.includes(ssoError as SsoError) ? ssoError : "failed"}` as `sso.error.${SsoError}`));
  }, [ssoError, ta]);
  useEffect(() => {
    if (!ssoMfa) return;
    let alive = true;
    accountsApi
      .pendingSignIn()
      .then((p) => {
        if (!alive) return;
        setEmail(p.email);
        setMethods(p.methods);
        setMethod(p.methods[0] ?? "recovery");
        setChoosing(false);
        setStep("mfa");
      })
      .catch(() => alive && setError(ta("sso.error.state")));
    return () => {
      alive = false;
    };
  }, [ssoMfa, ta]);

  useEffect(() => {
    if (step === "email" || step === "forgot") emailRef.current?.focus();
    else if (step === "password") passRef.current?.focus();
    else if (!choosing && method !== "passkey") codeRef.current?.focus();
  }, [step, method, choosing]);

  const finished = useCallback(
    (r: LoginResult) => {
      if ("user" in r) localStorage.setItem(LAST_EMAIL, r.user.email);
      accept(r);
    },
    [accept],
  );

  // Passkey autofill in the email field (where the browser supports it).
  useEffect(() => {
    if (step !== "email" || user) return;
    let cancelled = false;
    const ctrl = new AbortController();
    void (async () => {
      if (!(await conditionalSupported()) || cancelled) return;
      try {
        const start = await secApi.passkeyLoginStart();
        if (cancelled) return;
        conditional.current = ctrl;
        const cred = await getPasskey(start.options, { conditional: true, signal: ctrl.signal });
        setBusy(true);
        setError(null);
        finished(await secApi.passkeyLoginFinish(start.token, cred));
      } catch (e) {
        if (!ctrl.signal.aborted && !cancelled) {
          const msg = e instanceof ApiError ? e.message : passkeyError(e);
          if (msg && e instanceof ApiError) setError(msg);
        }
      } finally {
        if (!cancelled) setBusy(false);
      }
    })();
    return () => {
      cancelled = true;
      ctrl.abort();
      if (conditional.current === ctrl) conditional.current = null;
    };
  }, [step, user, finished]);

  if (user) {
    if (security?.enrolment.required) return <Navigate to={`/security/enrol?next=${encodeURIComponent(safeNext)}`} replace />;
    return <Navigate to={safeNext} replace />;
  }

  const toPassword = (e: FormEvent) => {
    e.preventDefault();
    const v = email.trim();
    if (!v) {
      setError(t("login.emailRequired"));
      return;
    }
    if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(v)) {
      setError(t("login.emailInvalid"));
      return;
    }
    setEmail(v);
    setError(null);
    setStep("password");
  };

  /** "Sign in with <provider>": to the provider and back (`/api/auth/oidc/callback`). */
  const ssoLogin = async () => {
    conditional.current?.abort();
    setBusy(true);
    setError(null);
    try {
      const { url } = await accountsApi.ssoStart(safeNext);
      window.location.assign(url);
    } catch (e) {
      setError(e instanceof Error ? e.message : ta("sso.error.failed"));
      setBusy(false);
    }
  };

  const toForgot = () => {
    setForgotSent(null);
    setError(null);
    setPassword("");
    setStep("forgot");
  };

  const sendForgot = async (e: FormEvent) => {
    e.preventDefault();
    const v = email.trim();
    if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(v)) {
      setError(v ? t("login.emailInvalid") : t("login.emailRequired"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await accountsApi.forgotPassword(v);
      setForgotSent(v);
    } catch (err) {
      setError(err instanceof Error ? err.message : t("login.failed"));
    } finally {
      setBusy(false);
    }
  };

  /** "Sign in with a passkey" button: browser dialog. */
  const passkeyLogin = async () => {
    conditional.current?.abort();
    setBusy(true);
    setError(null);
    try {
      const start = await secApi.passkeyLoginStart();
      const cred = await getPasskey(start.options);
      finished(await secApi.passkeyLoginFinish(start.token, cred));
    } catch (e) {
      setError(e instanceof ApiError ? e.message : passkeyError(e));
    } finally {
      setBusy(false);
    }
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!password) {
      setError(t("login.passwordRequired"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      // Vault: the password unlocks the key in this browser right after signing in (in memory only).
      rememberLoginPassword(password);
      const r = await login(email.trim(), password);
      if ("mfa_required" in r) {
        localStorage.setItem(LAST_EMAIL, email.trim());
        setMethods(r.methods);
        setMethod(r.methods[0] ?? "recovery");
        setChoosing(false);
        setCode("");
        setStep("mfa");
      } else {
        localStorage.setItem(LAST_EMAIL, email.trim());
      }
      setPassword("");
    } catch (err) {
      setError(err instanceof Error ? err.message : t("login.failed"));
      setPassword("");
      passRef.current?.focus();
    } finally {
      setBusy(false);
    }
  };

  /** The pending sign-in expired (5 min or too many attempts): back to the password. */
  const handleMfaError = (err: unknown) => {
    if (err instanceof ApiError && err.status === 401 && /caducad|expired/i.test(err.message)) {
      setStep("password");
      setError(err.message);
      return;
    }
    setError(err instanceof ApiError ? err.message : (passkeyError(err) ?? null));
  };

  const verifyCode = async (e: FormEvent) => {
    e.preventDefault();
    const v = code.trim();
    if (!v) {
      setError(method === "totp" ? t("login.codeRequired") : t("login.recoveryRequired"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      finished(method === "totp" ? await secApi.mfaTotp(v, remember) : await secApi.mfaRecovery(v, remember));
    } catch (err) {
      handleMfaError(err);
      setCode("");
      codeRef.current?.focus();
    } finally {
      setBusy(false);
    }
  };

  const verifyPasskey = async () => {
    setBusy(true);
    setError(null);
    try {
      const start = await secApi.mfaPasskeyStart();
      const cred = await getPasskey(start.options);
      finished(await secApi.mfaPasskeyFinish(cred, remember));
    } catch (err) {
      handleMfaError(err);
    } finally {
      setBusy(false);
    }
  };

  const changeAccount = () => {
    setStep("email");
    setPassword("");
    setCode("");
    setError(null);
  };

  const pick = (m: MfaMethod) => {
    setMethod(m);
    setChoosing(false);
    setCode("");
    setError(null);
  };

  const initial = (email.trim()[0] || "?").toUpperCase();
  const errorBox = error && (
    <p className="lg-error" id="lg-error" role="alert">
      {error}
    </p>
  );

  return (
    <div className="lg-page">
      <main className={`lg-card${busy ? " busy" : ""}`}>
        <div className="lg-progress" aria-hidden="true" />
        <div className="lg-head">
          <Wordmark size={36} />
          {step === "forgot" && (
            <>
              <h1>{ta("forgot.title")}</h1>
              <p>{ta("forgot.lead")}</p>
            </>
          )}
          {step === "email" && (
            <>
              <h1>{t("login.title")}</h1>
              <p>{t("login.subtitle")}</p>
            </>
          )}
          {(step === "password" || step === "mfa") && (
            <>
              <h1>{step === "mfa" ? t("login.twoStep") : t("login.welcome")}</h1>
              <button type="button" className="lg-account" onClick={changeAccount} aria-label={t("login.switchAccount", { email })}>
                <span className="lg-avatar" aria-hidden="true">
                  {initial}
                </span>
                <span className="lg-account-email">{email}</span>
                <ChevronDown size={16} aria-hidden="true" />
              </button>
              {step === "mfa" && <p className="lg-sub">{t("login.confirmItsYou")}</p>}
            </>
          )}
        </div>

        {step === "email" && (
          <form className="lg-form" onSubmit={toPassword} noValidate key="email">
            <div className={`lg-field${error ? " invalid" : ""}`}>
              <input
                ref={emailRef}
                id="lg-email"
                type="email"
                inputMode="email"
                autoComplete="username webauthn"
                placeholder=" "
                value={email}
                onChange={(e) => {
                  setEmail(e.target.value);
                  setError(null);
                }}
                aria-invalid={!!error}
                aria-describedby={error ? "lg-error" : undefined}
              />
              <label htmlFor="lg-email">{t("login.email")}</label>
            </div>
            {errorBox}
            {canPasskey && (
              <button type="button" className="lg-passkey" onClick={() => void passkeyLogin()} disabled={busy}>
                <KeyRound size={18} aria-hidden="true" />
                {t("login.withPasskey")}
              </button>
            )}
            {sso?.enabled && (
              <button type="button" className="lg-passkey" onClick={() => void ssoLogin()} disabled={busy}>
                <LogIn size={18} aria-hidden="true" />
                {ta("sso.button", { provider: sso.provider_name })}
              </button>
            )}
            <p className="lg-hint">
              <button type="button" className="lg-link" onClick={toForgot}>
                {ta("forgot.link")}
              </button>
            </p>
            <div className="lg-actions">
              <span />
              <button type="submit" className="btn primary lg-next">
                {t("action.next")}
              </button>
            </div>
          </form>
        )}

        {step === "password" && (
          <form className="lg-form" onSubmit={submit} noValidate key="password">
            {/* So the password manager associates the password with the account. */}
            <input type="email" autoComplete="username" value={email} readOnly hidden />
            <div className={`lg-field${error ? " invalid" : ""}`}>
              <input
                ref={passRef}
                id="lg-password"
                type={show ? "text" : "password"}
                autoComplete="current-password"
                placeholder=" "
                value={password}
                onChange={(e) => {
                  setPassword(e.target.value);
                  setError(null);
                }}
                aria-invalid={!!error}
                aria-describedby={error ? "lg-error" : undefined}
                disabled={busy}
              />
              <label htmlFor="lg-password">{t("login.password")}</label>
            </div>
            {errorBox}
            <label className="lg-show">
              <input type="checkbox" checked={show} onChange={(e) => setShow(e.target.checked)} />
              {t("login.showPassword")}
            </label>
            <p className="lg-hint">
              <button type="button" className="lg-link" onClick={toForgot}>
                {ta("forgot.link")}
              </button>
            </p>
            <div className="lg-actions">
              <button type="button" className="btn text" onClick={changeAccount}>
                {t("login.useAnother")}
              </button>
              <button type="submit" className="btn primary lg-next" disabled={busy}>
                {busy ? t("login.signingIn") : t("action.next")}
              </button>
            </div>
          </form>
        )}

        {step === "forgot" && (
          <form className="lg-form" onSubmit={sendForgot} noValidate key="forgot">
            {forgotSent ? (
              <p className="lg-lead" role="status">
                {ta("forgot.sent", { email: forgotSent })}
              </p>
            ) : (
              <>
                <div className={`lg-field${error ? " invalid" : ""}`}>
                  <input
                    ref={emailRef}
                    id="lg-forgot-email"
                    type="email"
                    inputMode="email"
                    autoComplete="username"
                    placeholder=" "
                    value={email}
                    onChange={(e) => {
                      setEmail(e.target.value);
                      setError(null);
                    }}
                    aria-invalid={!!error}
                    aria-describedby={error ? "lg-error" : undefined}
                    disabled={busy}
                  />
                  <label htmlFor="lg-forgot-email">{t("login.email")}</label>
                </div>
                {errorBox}
              </>
            )}
            <p className="lg-hint">{ta("forgot.noRecovery")}</p>
            <div className="lg-actions">
              <button type="button" className="btn text" onClick={changeAccount}>
                {ta("forgot.backToSignIn")}
              </button>
              {!forgotSent && (
                <button type="submit" className="btn primary lg-next" disabled={busy}>
                  {busy ? ta("forgot.sending") : ta("forgot.send")}
                </button>
              )}
            </div>
          </form>
        )}

        {step === "mfa" && choosing && (
          <div className="lg-form" key="choose">
            <p className="lg-lead">{t("login.chooseMethod")}</p>
            <ul className="lg-methods">
              {methods.map((m) => (
                <li key={m}>
                  <button type="button" className={`lg-method${m === method ? " on" : ""}`} onClick={() => pick(m)}>
                    {METHOD_ICON[m]}
                    <span>
                      <strong>{t(`method.${m}.title`)}</strong>
                      <span>{t(`method.${m}.hint`)}</span>
                    </span>
                  </button>
                </li>
              ))}
            </ul>
            <div className="lg-actions">
              <button type="button" className="btn text" onClick={changeAccount}>
                {t("login.useAnother")}
              </button>
              <button type="button" className="btn text" onClick={() => setChoosing(false)}>
                {t("action.back")}
              </button>
            </div>
          </div>
        )}

        {step === "mfa" && !choosing && (
          <form className="lg-form" onSubmit={method === "passkey" ? (e) => (e.preventDefault(), void verifyPasskey()) : verifyCode} noValidate key={`mfa-${method}`}>
            <p className="lg-method-title">
              {METHOD_ICON[method]}
              <span>{t(`method.${method}.title`)}</span>
            </p>
            {method === "totp" && <p className="lg-lead">{t("login.totpLead")}</p>}
            {method === "recovery" && <p className="lg-lead">{t("login.recoveryLead")}</p>}
            {method === "passkey" && <p className="lg-lead">{t("login.passkeyLead")}</p>}
            {method !== "passkey" && (
              <div className={`lg-field${error ? " invalid" : ""}`}>
                <input
                  ref={codeRef}
                  id="lg-code"
                  type="text"
                  inputMode={method === "totp" ? "numeric" : "text"}
                  autoComplete="one-time-code"
                  autoCapitalize="none"
                  spellCheck={false}
                  maxLength={method === "totp" ? 7 : 16}
                  placeholder=" "
                  value={code}
                  onChange={(e) => {
                    setCode(e.target.value);
                    setError(null);
                  }}
                  aria-invalid={!!error}
                  aria-describedby={error ? "lg-error" : undefined}
                  disabled={busy}
                />
                <label htmlFor="lg-code">{method === "totp" ? t("login.enterCode") : t("login.recoveryCode")}</label>
              </div>
            )}
            {errorBox}
            {method === "passkey" && !canPasskey && <p className="lg-hint">{t("login.noPasskeys")}</p>}
            <label className="lg-show">
              <input type="checkbox" checked={remember} onChange={(e) => setRemember(e.target.checked)} />
              {t("login.remember")}
            </label>
            <div className="lg-actions">
              {methods.length > 1 ? (
                <button type="button" className="btn text" onClick={() => (setChoosing(true), setError(null))}>
                  {t("login.tryAnother")}
                </button>
              ) : (
                <button type="button" className="btn text" onClick={changeAccount}>
                  {t("login.useAnother")}
                </button>
              )}
              <button type="submit" className="btn primary lg-next" disabled={busy || (method === "passkey" && !canPasskey)}>
                {busy ? t("login.verifying") : method === "passkey" ? t("login.usePasskey") : t("login.verify")}
              </button>
            </div>
          </form>
        )}
      </main>
      <footer className="lg-footer">
        <LanguageSelect className="lang-select" />
        <span className="lg-footer-links">
          <a href="/developers">{t("app.developers")}</a>
          <SourceLink />
          <span>{t("login.freeSoftware")}</span>
        </span>
      </footer>
    </div>
  );
}
