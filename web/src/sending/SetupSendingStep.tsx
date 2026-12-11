// "Sending mail" step of the setup wizard (already with the admin's session).
import { useState } from "react";
import { SendMethodChooser, type MethodId } from "./SendMethod";
import "./sending.css";
import { useT } from "./i18n";

export function SetupSendingStep({ adminEmail, onDone }: { adminEmail: string; onDone: () => void }) {
  const t = useT();
  const [saved, setSaved] = useState<MethodId | null>(null);
  return (
    <div className="snd-step">
      <h1>{t("setup.title")}</h1>
      <p className="muted adm-setup-lead">
        {t("setup.lead")}
      </p>
      <SendMethodChooser adminEmail={adminEmail} onSaved={setSaved} autoCheck />
      <div className="adm-setup-actions">
        <button type="button" className="btn outline adm-tall" onClick={onDone}>
          {saved ? t("action.continue") : t("setup.notNow")}
        </button>
      </div>
    </div>
  );
}
