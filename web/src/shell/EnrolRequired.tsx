import { useState } from "react";
import { Navigate, useNavigate, useSearchParams } from "react-router-dom";
import { KeyRound, Smartphone } from "lucide-react";
import { useAuth } from "../lib/auth";
import { shortDate } from "../lib/securityApi";
import { passkeysSupported } from "../lib/webauthn";
import { Wordmark, Spinner } from "../lib/ui";
import { AddPasskeyDialog, RecoveryCodesDialog, TotpDialog } from "../account/SecuritySection";
import "./login.css";
import "../account/security.css";

/** La organización exige la verificación en dos pasos y esta cuenta aún no la tiene. Con periodo
 *  de gracia se puede dejar para luego; agotado, es lo único que se puede hacer (además de salir). */
export function EnrolRequired() {
  const { user, loading, security, refresh, logout } = useAuth();
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const [dialog, setDialog] = useState<"totp" | "passkey" | null>(null);
  const [codes, setCodes] = useState<string[] | null>(null);
  const next = params.get("next") || "/mail/inbox";
  const safeNext = next.startsWith("/") && !next.startsWith("//") && !next.startsWith("/security/") ? next : "/mail/inbox";

  if (loading)
    return (
      <div className="center-screen">
        <Spinner />
      </div>
    );
  if (!user) return <Navigate to="/login" replace />;
  if (!security?.enrolment.required && !codes) return <Navigate to={safeNext} replace />;

  const enrolment = security?.enrolment;
  const done = async (c: string[] | null) => {
    setDialog(null);
    await refresh();
    if (c && c.length) setCodes(c);
    else navigate(safeNext, { replace: true });
  };

  return (
    <div className="lg-page">
      <main className="lg-card">
        <div className="lg-head">
          <Wordmark size={36} />
          <h1>Protege tu cuenta</h1>
          <p>Tu organización exige la verificación en dos pasos en RustMail.</p>
          {enrolment && !enrolment.blocked && enrolment.deadline && (
            <p className="lg-sub">Puedes activarla más tarde, pero antes del {shortDate(enrolment.deadline)}.</p>
          )}
          {enrolment?.blocked && <p className="lg-sub">Actívala ahora para seguir usando tu correo, el calendario y las reuniones.</p>}
        </div>
        <div className="lg-form">
          <p className="lg-lead">Elige cómo quieres confirmar que eres tú cuando inicies sesión:</p>
          <div className="sec-enrol-options">
            <button type="button" className="sec-enrol-option" onClick={() => setDialog("passkey")} disabled={!passkeysSupported()}>
              <span className="sec-icon" aria-hidden="true">
                <KeyRound size={20} />
              </span>
              <span>
                <strong>Llave de acceso</strong>
                <span>{passkeysSupported() ? "Con la huella, la cara o el PIN de este dispositivo. Lo más cómodo y seguro." : "Este navegador no admite llaves de acceso."}</span>
              </span>
            </button>
            <button type="button" className="sec-enrol-option" onClick={() => setDialog("totp")}>
              <span className="sec-icon" aria-hidden="true">
                <Smartphone size={20} />
              </span>
              <span>
                <strong>App de autenticación</strong>
                <span>Códigos de 6 cifras en el móvil.</span>
              </span>
            </button>
          </div>
          <div className="lg-actions">
            <button type="button" className="btn text" onClick={() => void logout()}>
              Cerrar sesión
            </button>
            {enrolment && !enrolment.blocked && (
              <button type="button" className="btn text" onClick={() => navigate(safeNext, { replace: true })}>
                Ahora no
              </button>
            )}
          </div>
        </div>
      </main>
      {dialog === "totp" && <TotpDialog onClose={() => setDialog(null)} onDone={(c) => void done(c)} />}
      {dialog === "passkey" && <AddPasskeyDialog onClose={() => setDialog(null)} onDone={(c) => void done(c)} />}
      {codes && (
        <RecoveryCodesDialog
          codes={codes}
          onClose={() => {
            setCodes(null);
            navigate(safeNext, { replace: true });
          }}
        />
      )}
    </div>
  );
}
