import { useState } from "react";
import { Navigate, useNavigate, useSearchParams } from "react-router-dom";
import { KeyRound, Smartphone } from "lucide-react";
import { useAuth } from "../lib/auth";
import { shortDate } from "../lib/securityApi";
import { passkeysSupported } from "../lib/webauthn";
import { Wordmark, Spinner } from "../lib/ui";
import { AddPasskeyDialog, RecoveryCodesDialog, TotpDialog } from "../account/SecuritySection";
import { useT } from "./i18n";
import "./login.css";
import "../account/security.css";

/** The organization requires 2-step verification and this account doesn't have it yet. With a grace
 *  period it can be postponed; once it's over, it's the only thing that can be done (besides signing out). */
export function EnrolRequired() {
  const t = useT();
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
          <h1>{t("enrol.title")}</h1>
          <p>{t("enrol.lead")}</p>
          {enrolment && !enrolment.blocked && enrolment.deadline && (
            <p className="lg-sub">{t("enrol.deadline", { date: shortDate(enrolment.deadline) })}</p>
          )}
          {enrolment?.blocked && <p className="lg-sub">{t("enrol.blocked")}</p>}
        </div>
        <div className="lg-form">
          <p className="lg-lead">{t("enrol.choose")}</p>
          <div className="sec-enrol-options">
            <button type="button" className="sec-enrol-option" onClick={() => setDialog("passkey")} disabled={!passkeysSupported()}>
              <span className="sec-icon" aria-hidden="true">
                <KeyRound size={20} />
              </span>
              <span>
                <strong>{t("enrol.passkey")}</strong>
                <span>{passkeysSupported() ? t("enrol.passkeyHelp") : t("enrol.noPasskeys")}</span>
              </span>
            </button>
            <button type="button" className="sec-enrol-option" onClick={() => setDialog("totp")}>
              <span className="sec-icon" aria-hidden="true">
                <Smartphone size={20} />
              </span>
              <span>
                <strong>{t("enrol.app")}</strong>
                <span>{t("enrol.appHelp")}</span>
              </span>
            </button>
          </div>
          <div className="lg-actions">
            <button type="button" className="btn text" onClick={() => void logout()}>
              {t("action.signOut")}
            </button>
            {enrolment && !enrolment.blocked && (
              <button type="button" className="btn text" onClick={() => navigate(safeNext, { replace: true })}>
                {t("enrol.notNow")}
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
