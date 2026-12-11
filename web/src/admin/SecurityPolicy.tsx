import { useEffect, useState } from "react";
import { ShieldCheck } from "lucide-react";
import { secApi, type SecurityPolicy, type UserMfa } from "../lib/securityApi";
import { useToast } from "../lib/toast";
import { StatusChip, errMsg } from "./common";
import "../account/security.css";

/** Estado de la verificación en dos pasos de cada usuario y la política de la organización. */
export function useSecurityAdmin() {
  const [policy, setPolicy] = useState<SecurityPolicy | null>(null);
  const [byUser, setByUser] = useState<Record<string, UserMfa>>({});
  const [error, setError] = useState<string | null>(null);
  const reload = async () => {
    try {
      const r = await secApi.adminOverview();
      setPolicy(r.policy);
      setByUser(Object.fromEntries(r.users.map((u) => [u.id, u])));
      setError(null);
    } catch (e) {
      setError(errMsg(e, "No se pudo cargar la seguridad de los usuarios"));
    }
  };
  useEffect(() => {
    void reload();
  }, []);
  return { policy, setPolicy, byUser, error, reload };
}

export function MfaChip({ mfa }: { mfa: UserMfa | undefined }) {
  if (!mfa) return <span className="muted">—</span>;
  if (!mfa.mfa_enabled) return <StatusChip tone="muted">Sin verificación</StatusChip>;
  const parts = [mfa.totp ? "app" : null, mfa.passkeys ? `${mfa.passkeys} llave${mfa.passkeys === 1 ? "" : "s"}` : null].filter(Boolean).join(" + ");
  return (
    <span title={`Códigos de recuperación disponibles: ${mfa.recovery_remaining}`}>
      <StatusChip tone="ok">Activada · {parts}</StatusChip>
    </span>
  );
}

/** «Exigir verificación en dos pasos» con periodo de gracia. */
export function SecurityPolicyCard({ policy, onSaved, pending }: { policy: SecurityPolicy | null; onSaved: (p: SecurityPolicy) => void; pending: number }) {
  const toast = useToast();
  const [require, setRequire] = useState(false);
  const [grace, setGrace] = useState("7");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (!policy) return;
    setRequire(policy.require_mfa);
    setGrace(String(policy.grace_days));
  }, [policy]);
  if (!policy) return null;
  const dirty = require !== policy.require_mfa || Number(grace) !== policy.grace_days;

  const save = async () => {
    const g = Number(grace);
    if (!Number.isInteger(g) || g < 0 || g > 90) return setError("El periodo de gracia debe estar entre 0 y 90 días.");
    setBusy(true);
    setError(null);
    try {
      const r = await secApi.adminSetPolicy(require, g);
      onSaved(r.policy);
      toast(require ? "Ahora la verificación en dos pasos es obligatoria." : "La verificación en dos pasos ya no es obligatoria.");
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="adm-mfa-policy">
      <div className="adm-card-head">
        <h2 id="adm-mfa-policy">
          <ShieldCheck size={18} className="sec-inline-icon" aria-hidden="true" /> Verificación en dos pasos
        </h2>
        {policy.require_mfa ? <StatusChip tone="ok">Obligatoria</StatusChip> : <StatusChip tone="muted">Opcional</StatusChip>}
      </div>
      <label className="adm-check">
        <input type="checkbox" checked={require} onChange={(e) => setRequire(e.target.checked)} />
        <span>
          Exigir verificación en dos pasos <span className="muted">— quien no la tenga deberá activarla al iniciar sesión</span>
        </span>
      </label>
      {require && (
        <label className="field sec-grace">
          <span>Periodo de gracia (días)</span>
          <input type="number" min={0} max={90} value={grace} onChange={(e) => setGrace(e.target.value)} inputMode="numeric" />
        </label>
      )}
      <p className="adm-hint">
        {require
          ? `Durante el periodo de gracia se les recuerda al entrar; después solo podrán activarla o cerrar sesión. ${pending === 0 ? "Todos los usuarios la tienen activada." : pending === 1 ? "1 usuario aún no la tiene." : `${pending} usuarios aún no la tienen.`}`
          : "Cada usuario decide si la activa en Configuración de la cuenta. Las claves de API, la CLI y el MCP no se ven afectados."}
      </p>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <div className="adm-form-actions">
        <button type="button" className="btn primary" disabled={busy || !dirty} onClick={() => void save()}>
          {busy ? "Guardando…" : "Guardar"}
        </button>
      </div>
    </section>
  );
}
