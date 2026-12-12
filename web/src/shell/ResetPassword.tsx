import { useEffect, useRef, useState, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { accountsApi } from "../lib/accountsApi";
import { useT } from "../lib/accounts.i18n";
import { LanguageSelect } from "../lib/LanguageSelect";
import { Wordmark } from "../lib/ui";
import "./login.css";

const LAST_EMAIL = "rustmail.last-email";

/** The link of a password recovery email: `/reset-password#<token>`. The token travels in the
 *  fragment, so it never reaches server logs or a `Referer`; it's removed from the address bar
 *  as soon as it's read. */
export function ResetPassword() {
  const t = useT();
  const [token] = useState(() => window.location.hash.replace(/^#/, "").trim());
  useEffect(() => {
    if (window.location.hash) window.history.replaceState(null, "", window.location.pathname);
  }, []);
  const [state, setState] = useState<"checking" | "invalid" | "form" | "done">(token ? "checking" : "invalid");
  const [password, setPassword] = useState("");
  const [repeat, setRepeat] = useState("");
  const [show, setShow] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const passRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    document.title = `${t("reset.title")} · RustMail`;
  }, [t]);

  useEffect(() => {
    if (!token) return;
    let alive = true;
    accountsApi
      .checkResetToken(token)
      .then((r) => alive && setState(r.valid ? "form" : "invalid"))
      .catch(() => alive && setState("invalid"));
    return () => {
      alive = false;
    };
  }, [token]);

  useEffect(() => {
    if (state === "form") passRef.current?.focus();
  }, [state]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (password.length < 8) return setError(t("reset.tooShort"));
    if (password !== repeat) return setError(t("reset.mismatch"));
    setBusy(true);
    setError(null);
    try {
      const r = await accountsApi.resetPassword(token, password);
      try {
        localStorage.setItem(LAST_EMAIL, r.email);
      } catch {
        /* storage blocked */
      }
      setState("done");
    } catch (err) {
      setError(err instanceof Error ? err.message : t("reset.invalid"));
    } finally {
      setBusy(false);
      setPassword("");
      setRepeat("");
    }
  };

  return (
    <div className="lg-page">
      <main className={`lg-card${busy || state === "checking" ? " busy" : ""}`}>
        <div className="lg-progress" aria-hidden="true" />
        <div className="lg-head">
          <Wordmark size={36} />
          <h1>{t("reset.title")}</h1>
        </div>
        {state === "checking" && (
          <p className="lg-lead" role="status">
            {t("reset.checking")}
          </p>
        )}
        {state === "invalid" && (
          <div className="lg-form">
            <p className="lg-error" role="alert">
              {t("reset.invalid")}
            </p>
            <div className="lg-actions">
              <span />
              <Link to="/login" className="btn primary lg-next">
                {t("reset.newLink")}
              </Link>
            </div>
          </div>
        )}
        {state === "done" && (
          <div className="lg-form">
            <p className="lg-lead" role="status">
              {t("reset.done")}
            </p>
            <div className="lg-actions">
              <span />
              <Link to="/login" className="btn primary lg-next">
                {t("action.signIn")}
              </Link>
            </div>
          </div>
        )}
        {state === "form" && (
          <form className="lg-form" onSubmit={submit} noValidate>
            <div className={`lg-field${error ? " invalid" : ""}`}>
              <input
                ref={passRef}
                id="rp-new"
                type={show ? "text" : "password"}
                autoComplete="new-password"
                placeholder=" "
                value={password}
                onChange={(e) => {
                  setPassword(e.target.value);
                  setError(null);
                }}
                aria-invalid={!!error}
                aria-describedby={error ? "rp-error" : "rp-hint"}
                disabled={busy}
              />
              <label htmlFor="rp-new">{t("reset.new")}</label>
            </div>
            <div className={`lg-field${error ? " invalid" : ""}`}>
              <input
                id="rp-repeat"
                type={show ? "text" : "password"}
                autoComplete="new-password"
                placeholder=" "
                value={repeat}
                onChange={(e) => {
                  setRepeat(e.target.value);
                  setError(null);
                }}
                aria-invalid={!!error}
                disabled={busy}
              />
              <label htmlFor="rp-repeat">{t("reset.repeat")}</label>
            </div>
            {error && (
              <p className="lg-error" id="rp-error" role="alert">
                {error}
              </p>
            )}
            <p className="lg-hint" id="rp-hint">
              {t("reset.hint")}
            </p>
            <label className="lg-show">
              <input type="checkbox" checked={show} onChange={(e) => setShow(e.target.checked)} />
              {t("action.show")}
            </label>
            <div className="lg-actions">
              <Link to="/login" className="btn text">
                {t("action.cancel")}
              </Link>
              <button type="submit" className="btn primary lg-next" disabled={busy}>
                {busy ? t("reset.saving") : t("reset.save")}
              </button>
            </div>
          </form>
        )}
      </main>
      <footer className="lg-footer">
        <LanguageSelect className="lang-select" />
      </footer>
    </div>
  );
}
