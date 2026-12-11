// Administración → Privacidad: retención de IPs (registros mínimos) y contacto de security.txt.
import { useEffect, useState } from "react";
import { AlertTriangle, Eraser, Info } from "lucide-react";
import { useToast } from "../lib/toast";
import { privacyApi, type AdminPrivacy } from "../mail/privacy/privacyApi";
import { ErrorBox, Loading, PageHead, StatusChip, errMsg, useApi, usePageTitle } from "./common";
import "../mail/privacy/privacy.css";

const DAYS_LABEL: Record<number, { label: string; help: string }> = {
  0: { label: "No registrar IPs", help: "No se guarda ninguna IP: ni de los inicios de sesión ni de los servidores que entregan correo. Se borran también las ya guardadas." },
  7: { label: "7 días", help: "Suficiente para revisar un acceso sospechoso reciente." },
  30: { label: "30 días (recomendado)", help: "Equilibrio entre privacidad y poder investigar incidentes." },
  90: { label: "90 días", help: "Para organizaciones que necesitan más historial de auditoría." },
};

export function PrivacyAdminPage() {
  usePageTitle("Privacidad");
  const { data, setData, error, loading, reload } = useApi(() => privacyApi.adminGet(), []);
  return (
    <>
      <PageHead title="Privacidad" subtitle="Qué datos de conexión guarda RustMail y durante cuánto tiempo." />
      {error && <ErrorBox error={error} onRetry={reload} />}
      {loading && !data && <Loading />}
      {data && (
        <>
          {data.proxy_private_allowed && (
            <div className="adm-banner danger" role="alert">
              <AlertTriangle size={18} />
              <span>
                El proxy de imágenes tiene activada una excepción para direcciones privadas (<code>RUSTMAIL_PROXY_ALLOW_PRIVATE</code> o el ajuste
                <code> privacy_proxy_allow</code>). Es solo para pruebas: desactívala en producción.
              </span>
            </div>
          )}
          <RetentionCard data={data} onSaved={setData} />
          <ContactCard data={data} onSaved={setData} />
          <section className="adm-card" aria-labelledby="pv-adm-what">
            <h2 id="pv-adm-what">Qué se registra</h2>
            <ul className="adm-hint">
              <li>IP y navegador de cada sesión abierta (para la lista de sesiones de cada usuario).</li>
              <li>IP y navegador de los eventos de seguridad: inicios de sesión, cambios de la verificación en dos pasos, llaves de acceso.</li>
              <li>IP del servidor que entrega cada correo recibido (para comprobar SPF).</li>
              <li>Contadores de intentos fallidos por IP: solo durante 15 minutos.</li>
              <li>Las imágenes de los correos se piden a través del proxy de RustMail: los remitentes no ven la IP de los usuarios.</li>
            </ul>
            <p className="adm-hint">
              {data.hsts ? (
                <StatusChip tone="ok">HSTS activo</StatusChip>
              ) : (
                <StatusChip tone="muted">Sin HSTS (RustMail no se sirve por HTTPS)</StatusChip>
              )}
            </p>
          </section>
        </>
      )}
    </>
  );
}

function RetentionCard({ data, onSaved }: { data: AdminPrivacy; onSaved: (d: AdminPrivacy) => void }) {
  const toast = useToast();
  const [days, setDays] = useState(data.ip_retention_days);
  const [busy, setBusy] = useState(false);
  useEffect(() => setDays(data.ip_retention_days), [data.ip_retention_days]);

  const save = async () => {
    setBusy(true);
    try {
      onSaved(await privacyApi.adminPut({ ip_retention_days: days }));
      toast(days === 0 ? "RustMail ya no registra direcciones IP." : `Las IP se guardarán ${days} días.`);
    } catch (e) {
      toast(errMsg(e));
    } finally {
      setBusy(false);
    }
  };
  const cleanNow = async () => {
    setBusy(true);
    try {
      const r = await privacyApi.adminCleanup();
      const n = r.cleaned.messages + r.cleaned.sessions + r.cleaned.security_events + r.cleaned.jobs;
      toast(n ? `Se borraron ${n} direcciones IP antiguas.` : "No había IP antiguas que borrar.");
    } catch (e) {
      toast(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="pv-adm-ret">
      <div className="adm-card-head">
        <h2 id="pv-adm-ret">Retención de IPs</h2>
        {data.ip_retention_days === 0 ? <StatusChip tone="ok">No se registran</StatusChip> : <StatusChip tone="info">{data.ip_retention_days} días</StatusChip>}
      </div>
      <p className="adm-hint">Pasado el plazo, una tarea horaria borra las IP de sesiones, eventos de seguridad y correos recibidos.</p>
      <div className="adm-radios" role="radiogroup" aria-labelledby="pv-adm-ret">
        {data.allowed_days.map((d) => (
          <label key={d} className={`adm-radio${days === d ? " on" : ""}`}>
            <input type="radio" name="ip-retention" value={d} checked={days === d} onChange={() => setDays(d)} />
            <span>
              <strong>{DAYS_LABEL[d]?.label ?? `${d} días`}</strong>
              <span className="muted small">{DAYS_LABEL[d]?.help}</span>
            </span>
          </label>
        ))}
      </div>
      <div className="adm-form-actions">
        <button type="button" className="btn outline" disabled={busy} onClick={() => void cleanNow()}>
          <Eraser size={16} /> Borrar ahora las antiguas
        </button>
        <button type="button" className="btn primary" disabled={busy || days === data.ip_retention_days} onClick={() => void save()}>
          {busy ? "Guardando…" : "Guardar"}
        </button>
      </div>
    </section>
  );
}

function ContactCard({ data, onSaved }: { data: AdminPrivacy; onSaved: (d: AdminPrivacy) => void }) {
  const toast = useToast();
  const [value, setValue] = useState(data.security_contact ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const save = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onSaved(await privacyApi.adminPut({ security_contact: value.trim() }));
      toast("Contacto de seguridad guardado.");
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="adm-card" aria-labelledby="pv-adm-txt">
      <h2 id="pv-adm-txt">Contacto para avisos de seguridad</h2>
      <p className="adm-hint">
        <Info size={14} className="pv-inline-icon" aria-hidden="true" /> Se publica en <a href="/.well-known/security.txt" target="_blank" rel="noopener noreferrer">/.well-known/security.txt</a> para que quien encuentre un fallo sepa a quién avisar.
      </p>
      <form onSubmit={save} noValidate>
        <label className="field">
          <span>Correo o URL https://</span>
          <input value={value} onChange={(e) => setValue(e.target.value)} placeholder={data.security_contact_default} />
        </label>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="adm-form-actions">
          <button type="submit" className="btn primary" disabled={busy || value.trim() === (data.security_contact ?? "")}>
            Guardar
          </button>
        </div>
      </form>
    </section>
  );
}
