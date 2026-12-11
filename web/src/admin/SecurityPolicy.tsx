import { useEffect, useState } from "react";
import { ShieldCheck } from "lucide-react";
import { secApi, type SecurityPolicy, type UserMfa } from "../lib/securityApi";
import { useToast } from "../lib/toast";
import { StatusChip, errMsg } from "./common";
import "../account/security.css";
import { t as tr, useT } from "./i18n";

/** 2-step verification status of each user and the organization's policy. */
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
      setError(errMsg(e, tr("mfa.loadFailed")));
    }
  };
  useEffect(() => {
    void reload();
  }, []);
  return { policy, setPolicy, byUser, error, reload };
}

export function MfaChip({ mfa }: { mfa: UserMfa | undefined }) {
  const t = useT();
  if (!mfa) return <span className="muted">—</span>;
  if (!mfa.mfa_enabled) return <StatusChip tone="muted">{t("mfa.none")}</StatusChip>;
  const parts = [mfa.totp ? t("mfa.app") : null, mfa.passkeys ? t("mfa.keys", { count: mfa.passkeys }) : null].filter(Boolean).join(" + ");
  return (
    <span title={t("mfa.recoveryLeft", { n: mfa.recovery_remaining })}>
      <StatusChip tone="ok">{t("mfa.on", { parts })}</StatusChip>
    </span>
  );
}

/** "Require 2-step verification" with a grace period. */
export function SecurityPolicyCard({ policy, onSaved, pending }: { policy: SecurityPolicy | null; onSaved: (p: SecurityPolicy) => void; pending: number }) {
  const t = useT();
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
    if (!Number.isInteger(g) || g < 0 || g > 90) return setError(t("mfa.errGrace"));
    setBusy(true);
    setError(null);
    try {
      const r = await secApi.adminSetPolicy(require, g);
      onSaved(r.policy);
      toast(require ? t("mfa.nowRequired") : t("mfa.noLongerRequired"));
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
          <ShieldCheck size={18} className="sec-inline-icon" aria-hidden="true" /> {t("mfa.title")}
        </h2>
        {policy.require_mfa ? <StatusChip tone="ok">{t("mfa.required")}</StatusChip> : <StatusChip tone="muted">{t("mfa.optional")}</StatusChip>}
      </div>
      <label className="adm-check">
        <input type="checkbox" checked={require} onChange={(e) => setRequire(e.target.checked)} />
        <span>{t.rich("mfa.requireCheck", { muted: (c) => <span className="muted">{c}</span> })}</span>
      </label>
      {require && (
        <label className="field sec-grace">
          <span>{t("mfa.grace")}</span>
          <input type="number" min={0} max={90} value={grace} onChange={(e) => setGrace(e.target.value)} inputMode="numeric" />
        </label>
      )}
      <p className="adm-hint">
        {require
          ? `${t("mfa.graceHint")} ${pending === 0 ? t("mfa.allHaveIt") : t("mfa.pending", { count: pending })}`
          : t("mfa.optionalHint")}
      </p>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <div className="adm-form-actions">
        <button type="button" className="btn primary" disabled={busy || !dirty} onClick={() => void save()}>
          {busy ? t("action.saving") : t("action.save")}
        </button>
      </div>
    </section>
  );
}
