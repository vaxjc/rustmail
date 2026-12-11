import { useCallback, useEffect, useRef, useState, type FormEvent, type ReactElement } from "react";
import { SourceLink } from "../lib/about";
import { Navigate, useSearchParams } from "react-router-dom";
import { ChevronDown, KeyRound, LifeBuoy, Smartphone } from "lucide-react";
import { ApiError } from "../api";
import { useAuth } from "../lib/auth";
import { secApi, type LoginResult, type MfaMethod } from "../lib/securityApi";
import { conditionalSupported, getPasskey, passkeyError, passkeysSupported } from "../lib/webauthn";
import { Wordmark } from "../lib/ui";
import { rememberLoginPassword } from "../vault/store";
import "./login.css";

const LAST_EMAIL = "rustmail.last-email";

type Step = "email" | "password" | "mfa";

const METHOD_LABEL: Record<MfaMethod, { title: string; hint: string }> = {
  totp: { title: "Código de la app de autenticación", hint: "Abre la app de autenticación de tu móvil" },
  passkey: { title: "Llave de acceso", hint: "Huella, cara, PIN del dispositivo o llave de seguridad" },
  recovery: { title: "Código de recuperación", hint: "Uno de los 10 códigos que guardaste al activarla" },
};

const METHOD_ICON: Record<MfaMethod, ReactElement> = {
  totp: <Smartphone size={20} aria-hidden="true" />,
  passkey: <KeyRound size={20} aria-hidden="true" />,
  recovery: <LifeBuoy size={20} aria-hidden="true" />,
};

/** Inicio de sesión: primero el correo, luego la contraseña y, si la cuenta tiene verificación en
 *  dos pasos, un tercer paso. El primer paso no consulta al servidor: así no revela qué cuentas
 *  existen. También se puede entrar con una llave de acceso (botón o autocompletado del correo). */
export function Login() {
  const { user, security, login, accept } = useAuth();
  const [params] = useSearchParams();
  const [step, setStep] = useState<Step>("email");
  const [email, setEmail] = useState(() => localStorage.getItem(LAST_EMAIL) ?? "");
  const [password, setPassword] = useState("");
  const [show, setShow] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Segundo paso.
  const [methods, setMethods] = useState<MfaMethod[]>([]);
  const [method, setMethod] = useState<MfaMethod>("totp");
  const [choosing, setChoosing] = useState(false);
  const [code, setCode] = useState("");
  const [remember, setRemember] = useState(false);
  const emailRef = useRef<HTMLInputElement>(null);
  const passRef = useRef<HTMLInputElement>(null);
  const codeRef = useRef<HTMLInputElement>(null);
  const conditional = useRef<AbortController | null>(null);
  const canPasskey = passkeysSupported();
  const next = params.get("next") || "/mail/inbox";
  // Solo rutas internas: evita redirecciones abiertas.
  const safeNext = next.startsWith("/") && !next.startsWith("//") ? next : "/mail/inbox";

  useEffect(() => {
    if (step === "email") emailRef.current?.focus();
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

  // Autocompletado de llaves de acceso en el campo de correo (donde el navegador lo admita).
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
      setError("Escribe tu correo electrónico");
      return;
    }
    if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(v)) {
      setError("Escribe un correo electrónico válido");
      return;
    }
    setEmail(v);
    setError(null);
    setStep("password");
  };

  /** Botón «Iniciar sesión con una llave de acceso»: diálogo del navegador. */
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
      setError("Escribe tu contraseña");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      // Bóveda: la contraseña desbloquea la clave en este navegador justo después de entrar (solo en memoria).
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
      setError(err instanceof Error ? err.message : "No se pudo iniciar sesión");
      setPassword("");
      passRef.current?.focus();
    } finally {
      setBusy(false);
    }
  };

  /** El inicio de sesión pendiente caducó (5 min o demasiados intentos): vuelta a la contraseña. */
  const handleMfaError = (err: unknown) => {
    if (err instanceof ApiError && err.status === 401 && /caducado/.test(err.message)) {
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
      setError(method === "totp" ? "Escribe el código de 6 cifras" : "Escribe un código de recuperación");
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
          {step === "email" && (
            <>
              <h1>Inicia sesión</h1>
              <p>Usa tu cuenta de RustMail</p>
            </>
          )}
          {step !== "email" && (
            <>
              <h1>{step === "mfa" ? "Verificación en dos pasos" : "Te damos la bienvenida"}</h1>
              <button type="button" className="lg-account" onClick={changeAccount} aria-label={`${email} · Cambiar de cuenta`}>
                <span className="lg-avatar" aria-hidden="true">
                  {initial}
                </span>
                <span className="lg-account-email">{email}</span>
                <ChevronDown size={16} aria-hidden="true" />
              </button>
              {step === "mfa" && <p className="lg-sub">Para proteger tu cuenta, confirma que eres tú.</p>}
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
              <label htmlFor="lg-email">Correo electrónico</label>
            </div>
            {errorBox}
            {canPasskey && (
              <button type="button" className="lg-passkey" onClick={() => void passkeyLogin()} disabled={busy}>
                <KeyRound size={18} aria-hidden="true" />
                Iniciar sesión con una llave de acceso
              </button>
            )}
            <p className="lg-hint">¿No puedes entrar? Pide a la persona que administra RustMail en tu organización que restablezca tu contraseña.</p>
            <div className="lg-actions">
              <span />
              <button type="submit" className="btn primary lg-next">
                Siguiente
              </button>
            </div>
          </form>
        )}

        {step === "password" && (
          <form className="lg-form" onSubmit={submit} noValidate key="password">
            {/* Para que el gestor de contraseñas asocie la contraseña con la cuenta. */}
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
              <label htmlFor="lg-password">Introduce tu contraseña</label>
            </div>
            {errorBox}
            <label className="lg-show">
              <input type="checkbox" checked={show} onChange={(e) => setShow(e.target.checked)} />
              Mostrar contraseña
            </label>
            <div className="lg-actions">
              <button type="button" className="btn text" onClick={changeAccount}>
                Usar otra cuenta
              </button>
              <button type="submit" className="btn primary lg-next" disabled={busy}>
                {busy ? "Entrando…" : "Siguiente"}
              </button>
            </div>
          </form>
        )}

        {step === "mfa" && choosing && (
          <div className="lg-form" key="choose">
            <p className="lg-lead">Elige cómo quieres verificar que eres tú:</p>
            <ul className="lg-methods">
              {methods.map((m) => (
                <li key={m}>
                  <button type="button" className={`lg-method${m === method ? " on" : ""}`} onClick={() => pick(m)}>
                    {METHOD_ICON[m]}
                    <span>
                      <strong>{METHOD_LABEL[m].title}</strong>
                      <span>{METHOD_LABEL[m].hint}</span>
                    </span>
                  </button>
                </li>
              ))}
            </ul>
            <div className="lg-actions">
              <button type="button" className="btn text" onClick={changeAccount}>
                Usar otra cuenta
              </button>
              <button type="button" className="btn text" onClick={() => setChoosing(false)}>
                Volver
              </button>
            </div>
          </div>
        )}

        {step === "mfa" && !choosing && (
          <form className="lg-form" onSubmit={method === "passkey" ? (e) => (e.preventDefault(), void verifyPasskey()) : verifyCode} noValidate key={`mfa-${method}`}>
            <p className="lg-method-title">
              {METHOD_ICON[method]}
              <span>{METHOD_LABEL[method].title}</span>
            </p>
            {method === "totp" && <p className="lg-lead">Abre la app de autenticación de tu móvil y escribe el código de 6 cifras que aparece para RustMail.</p>}
            {method === "recovery" && <p className="lg-lead">Escribe uno de tus códigos de recuperación. Cada código solo se puede usar una vez.</p>}
            {method === "passkey" && <p className="lg-lead">Usa la huella, la cara, el PIN de tu dispositivo o tu llave de seguridad.</p>}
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
                <label htmlFor="lg-code">{method === "totp" ? "Introduce el código" : "Código de recuperación"}</label>
              </div>
            )}
            {errorBox}
            {method === "passkey" && !canPasskey && <p className="lg-hint">Este navegador no admite llaves de acceso. Elige otro método.</p>}
            <label className="lg-show">
              <input type="checkbox" checked={remember} onChange={(e) => setRemember(e.target.checked)} />
              No volver a preguntar en este dispositivo durante 30 días
            </label>
            <div className="lg-actions">
              {methods.length > 1 ? (
                <button type="button" className="btn text" onClick={() => (setChoosing(true), setError(null))}>
                  Probar otro método
                </button>
              ) : (
                <button type="button" className="btn text" onClick={changeAccount}>
                  Usar otra cuenta
                </button>
              )}
              <button type="submit" className="btn primary lg-next" disabled={busy || (method === "passkey" && !canPasskey)}>
                {busy ? "Verificando…" : method === "passkey" ? "Usar llave de acceso" : "Verificar"}
              </button>
            </div>
          </form>
        )}
      </main>
      <footer className="lg-footer">
        <span>Español</span>
        <span className="lg-footer-links">
          <a href="/developers">Desarrolladores</a>
          <SourceLink />
          <span>RustMail · software libre (AGPL-3.0)</span>
        </span>
      </footer>
    </div>
  );
}
