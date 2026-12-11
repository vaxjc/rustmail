import { useEffect, useState, type FormEvent } from "react";
import { Link, Navigate } from "react-router-dom";
import { ArrowLeft, CheckCircle2, Globe, Inbox, Send } from "lucide-react";
import { api, type SetupStatus } from "../api";
import { useAuth } from "../lib/auth";
import { Wordmark } from "../lib/ui";
import { errMsg, isDomain } from "../admin/common";
import { SetupSendingStep } from "../sending/SetupSendingStep";

type Step = 1 | 2 | 3 | 4;
const STEP_NAMES = ["Dominio", "Administrador", "Envío de correo", "Listo"];

/** Asistente de instalación: solo se muestra mientras no exista ningún usuario. */
export function SetupWizard({ status, onInstalled }: { status: SetupStatus; onInstalled: () => void }) {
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

  useEffect(() => {
    document.title = "Instalación · RustMail";
  }, []);

  // Ya instalado (y no lo acabamos de instalar aquí): fuera del asistente.
  if (!status.needed && step < 3) return <Navigate to={user ? "/mail/inbox" : "/login"} replace />;

  const cleanDomain = domain.trim().toLowerCase().replace(/\.$/, "");
  const domainOk = isDomain(cleanDomain);
  const emailClean = email.trim().toLowerCase();
  const emailOk = emailClean.endsWith(`@${cleanDomain}`) && /^[^\s@]+@[^\s@]+$/.test(emailClean);

  const goStep2 = (e: FormEvent) => {
    e.preventDefault();
    if (!domainOk) {
      setError("Escribe un dominio válido, por ejemplo empresa.com (sin http:// ni @).");
      return;
    }
    setError(null);
    // Propone admin@<dominio> salvo que el usuario ya haya escrito otro correo de ese dominio.
    if (!emailTouched || !emailClean.endsWith(`@${cleanDomain}`)) {
      setEmail(`admin@${cleanDomain}`);
      setEmailTouched(false);
    }
    setStep(2);
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return setError("Escribe tu nombre.");
    if (!emailOk) return setError(`El correo debe terminar en @${cleanDomain}.`);
    if (password.length < 8) return setError("La contraseña debe tener al menos 8 caracteres.");
    if (password !== password2) return setError("Las contraseñas no coinciden.");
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
        /* el enlace irá a la lista de dominios */
      }
    } catch (err) {
      setError(errMsg(err, "No se pudo completar la instalación"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="login-page adm-setup-page">
      <div className="login-card adm-setup-card">
        <div className="adm-setup-top">
          <Wordmark size={36} />
          <ol className="adm-steps" aria-label="Pasos de la instalación">
            {STEP_NAMES.map((n, i) => (
              <li key={n} className={i + 1 === step ? "on" : i + 1 < step ? "done" : undefined} aria-current={i + 1 === step ? "step" : undefined}>
                <span className="adm-step-num">{i + 1 < step ? "✓" : i + 1}</span>
                <span className="adm-step-name">{n}</span>
              </li>
            ))}
          </ol>
        </div>

        {step === 1 && (
          <form onSubmit={goStep2} noValidate>
            <h1>Te damos la bienvenida a RustMail</h1>
            <p className="muted adm-setup-lead">
              Correo, calendario y reuniones en tu propio servidor. En dos minutos creas tu dominio y la cuenta de administración.
            </p>
            <label className="field">
              <span>Tu dominio de correo</span>
              <input
                value={domain}
                onChange={(e) => setDomain(e.target.value)}
                placeholder="empresa.com"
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
              Es la parte que va después de la @ en las direcciones: <span className="adm-mono">ana@{cleanDomain || "empresa.com"}</span>.
              {status.hostname && (
                <>
                  {" "}
                  Este servidor se identifica como <strong className="adm-mono">{status.hostname}</strong>; los registros DNS que te
                  indicaremos apuntarán ahí.
                </>
              )}
            </p>
            {error && (
              <p className="form-error" role="alert">
                {error}
              </p>
            )}
            <button className="btn primary wide adm-tall" disabled={!domain.trim()}>
              Continuar
            </button>
          </form>
        )}

        {step === 2 && (
          <form onSubmit={submit} noValidate>
            <h1>Cuenta de administración</h1>
            <p className="muted adm-setup-lead">Con esta cuenta gestionarás dominios, usuarios y la configuración del correo.</p>
            <label className="field">
              <span>Nombre</span>
              <input value={name} onChange={(e) => setName(e.target.value)} autoComplete="name" autoFocus required />
            </label>
            <label className="field">
              <span>Correo electrónico</span>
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
              {email && !emailOk && <span className="adm-hint danger">Debe terminar en @{cleanDomain}</span>}
            </label>
            <label className="field">
              <span>Contraseña (mínimo 8 caracteres)</span>
              <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" minLength={8} required />
            </label>
            <label className="field">
              <span>Repite la contraseña</span>
              <input
                type="password"
                value={password2}
                onChange={(e) => setPassword2(e.target.value)}
                autoComplete="new-password"
                required
                aria-invalid={!!password2 && password2 !== password}
              />
              {password2 && password2 !== password && <span className="adm-hint danger">No coincide</span>}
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
                <ArrowLeft size={16} /> Atrás
              </button>
              <button className="btn primary adm-tall grow" disabled={busy}>
                {busy ? "Instalando…" : "Crear cuenta e instalar"}
              </button>
            </div>
          </form>
        )}

        {step === 3 && <SetupSendingStep adminEmail={emailClean} onDone={() => setStep(4)} />}

        {step === 4 && (
          <div>
            <div className="adm-setup-done">
              <CheckCircle2 size={40} />
              <h1>Todo listo</h1>
            </div>
            <p className="muted adm-setup-lead">
              RustMail ya funciona para el correo interno entre cuentas de <strong>{cleanDomain}</strong>. Para enviar y recibir correo de
              Internet te quedan estos pasos:
            </p>
            <ol className="adm-next-steps">
              <li>
                <Link to={domainId ? `/admin/domains/${domainId}` : "/admin/domains"}>
                  <span className="adm-next-icon">
                    <Globe size={20} />
                  </span>
                  <span>
                    <strong>Configurar el DNS</strong>
                    <span className="muted">Registros MX, SPF, DKIM y DMARC de {cleanDomain}.</span>
                  </span>
                </Link>
              </li>
              <li>
                <Link to="/admin/sending">
                  <span className="adm-next-icon">
                    <Send size={20} />
                  </span>
                  <span>
                    <strong>Configurar el envío</strong>
                    <span className="muted">Revisa el método de envío, los límites y las comprobaciones.</span>
                  </span>
                </Link>
              </li>
              <li>
                <Link to="/mail/inbox">
                  <span className="adm-next-icon">
                    <Inbox size={20} />
                  </span>
                  <span>
                    <strong>Ir al correo</strong>
                    <span className="muted">Puedes hacer lo anterior más tarde desde Administración.</span>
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
