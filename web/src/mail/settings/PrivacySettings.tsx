// Configuración → Privacidad: imágenes remotas, confirmación de enlaces y remitentes de confianza.
import { useEffect, useState } from "react";
import { Trash2 } from "lucide-react";
import { useToast } from "../../lib/toast";
import { IconButton, Spinner } from "../../lib/ui";
import { privacyApi, type PrivacyPrefs, type RemoteImagesMode } from "../privacy/privacyApi";
import { Radios, SettingRow } from "./controls";
import "../privacy/privacy.css";

export function PrivacySettings() {
  const toast = useToast();
  const [prefs, setPrefs] = useState<PrivacyPrefs | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState("");
  const [address, setAddress] = useState("");

  useEffect(() => {
    privacyApi
      .prefs(true)
      .then(setPrefs)
      .catch((e) => setError(e instanceof Error ? e.message : "No se pudo cargar la configuración"));
  }, []);

  const run = async (f: () => Promise<PrivacyPrefs>, done = "Cambios guardados") => {
    setStatus("Guardando…");
    try {
      setPrefs(await f());
      setStatus(done);
    } catch (e) {
      setStatus("");
      toast(e instanceof Error ? e.message : "No se pudo guardar");
    }
  };

  if (error) return <p className="form-error">{error}</p>;
  if (!prefs) return <Spinner />;

  const add = (e: React.FormEvent) => {
    e.preventDefault();
    const a = address.trim();
    if (!a.includes("@")) return toast("Escribe una dirección de correo completa");
    void run(() => privacyApi.allowSender(a), "Remitente añadido").then(() => setAddress(""));
  };

  return (
    <div className="mset-section">
      <SettingRow
        title="Cargar imágenes remotas"
        hint="Las imágenes de los correos están en servidores del remitente. Al pedirlas, el remitente puede saber cuándo abres el mensaje y desde dónde. Los rastreadores conocidos se quitan siempre."
        id="pv-s-images"
      >
        <Radios<RemoteImagesMode>
          name="remote_images"
          value={prefs.remote_images}
          options={[
            { value: "proxy", label: "Siempre, a través del proxy de RustMail (recomendado)", hint: "RustMail descarga la imagen por ti: el remitente no ve tu IP ni tu navegador." },
            { value: "ask", label: "Preguntar", hint: "Las imágenes quedan bloqueadas hasta que pulses «Mostrar imágenes»." },
            { value: "never", label: "Nunca", hint: "Solo se muestran las de los remitentes de tu lista." },
          ]}
          onChange={(v) => void run(() => privacyApi.savePrefs({ remote_images: v }))}
        />
      </SettingRow>
      <SettingRow
        title="Enlaces externos"
        hint="Siempre se quitan los parámetros de seguimiento (utm_…, fbclid…) y se avisa si un enlace parece engañoso."
        id="pv-s-links"
      >
        <Radios
          name="confirm_links"
          value={prefs.confirm_links ? "on" : "off"}
          options={[
            { value: "off", label: "Confirmar solo los sospechosos" },
            { value: "on", label: "Confirmar siempre", hint: "Muestra «Vas a abrir: <dominio>» antes de abrir cualquier enlace de un correo." },
          ]}
          onChange={(v) => void run(() => privacyApi.savePrefs({ confirm_links: v === "on" }))}
        />
      </SettingRow>
      <SettingRow
        title="Mostrar siempre las imágenes de estos remitentes"
        hint="También puedes añadirlos desde el aviso de imágenes bloqueadas de un mensaje. Siempre se cargan a través del proxy."
        id="pv-s-senders"
      >
        <div>
          {prefs.allowed_senders.length === 0 ? (
            <p className="muted small">Ningún remitente en la lista.</p>
          ) : (
            <ul className="pv-senders">
              {prefs.allowed_senders.map((a) => (
                <li key={a}>
                  <span title={a}>{a}</span>
                  <IconButton label={`Quitar ${a}`} onClick={() => void run(() => privacyApi.removeSender(a), "Remitente quitado")}>
                    <Trash2 size={16} />
                  </IconButton>
                </li>
              ))}
            </ul>
          )}
          <form className="pv-add-sender" onSubmit={add}>
            <input type="email" value={address} onChange={(e) => setAddress(e.target.value)} placeholder="remitente@ejemplo.com" aria-label="Dirección del remitente" />
            <button type="submit" className="btn outline small">
              Añadir
            </button>
          </form>
        </div>
      </SettingRow>
      <p className="mset-status muted small" role="status" aria-live="polite">
        {status}
      </p>
    </div>
  );
}
