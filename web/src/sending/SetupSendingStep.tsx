// Paso «Envío de correo» del asistente de instalación (ya con la sesión del administrador).
import { useState } from "react";
import { SendMethodChooser, type MethodId } from "./SendMethod";
import "./sending.css";

export function SetupSendingStep({ adminEmail, onDone }: { adminEmail: string; onDone: () => void }) {
  const [saved, setSaved] = useState<MethodId | null>(null);
  return (
    <div className="snd-step">
      <h1>Envío de correo</h1>
      <p className="muted adm-setup-lead">
        ¿Cómo saldrán tus mensajes hacia Internet? Puedes cambiarlo cuando quieras en Administración → Modo de envío.
      </p>
      <SendMethodChooser adminEmail={adminEmail} onSaved={setSaved} autoCheck />
      <div className="adm-setup-actions">
        <button type="button" className="btn outline adm-tall" onClick={onDone}>
          {saved ? "Continuar" : "Ahora no"}
        </button>
      </div>
    </div>
  );
}
