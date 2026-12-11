// Admin → Privacy: IP retention (minimal logs) and security.txt contact.
import { useEffect, useState } from "react";
import { AlertTriangle, Eraser, Info } from "lucide-react";
import { useToast } from "../lib/toast";
import { privacyApi, type AdminPrivacy } from "../mail/privacy/privacyApi";
import { ErrorBox, Loading, PageHead, StatusChip, errMsg, useApi, usePageTitle } from "./common";
import "../mail/privacy/privacy.css";
import { useT, type AdminKey } from "./i18n";

const DAYS_LABEL: Record<number, { label: AdminKey; help: AdminKey }> = {
  0: { label: "privacy.days0", help: "privacy.days0Help" },
  7: { label: "privacy.days7", help: "privacy.days7Help" },
  30: { label: "privacy.days30", help: "privacy.days30Help" },
  90: { label: "privacy.days90", help: "privacy.days90Help" },
};

export function PrivacyAdminPage() {
  const t = useT();
  usePageTitle(t("nav.privacy"));
  const { data, setData, error, loading, reload } = useApi(() => privacyApi.adminGet(), []);
  return (
    <>
      <PageHead title={t("nav.privacy")} subtitle={t("privacy.subtitle")} />
      {error && <ErrorBox error={error} onRetry={reload} />}
      {loading && !data && <Loading />}
      {data && (
        <>
          {data.proxy_private_allowed && (
            <div className="adm-banner danger" role="alert">
              <AlertTriangle size={18} />
              <span>{t.rich("privacy.proxyWarning", { code1: (c) => <code>{c}</code>, code2: (c) => <code>{c}</code> })}</span>
            </div>
          )}
          <RetentionCard data={data} onSaved={setData} />
          <ContactCard data={data} onSaved={setData} />
          <section className="adm-card" aria-labelledby="pv-adm-what">
            <h2 id="pv-adm-what">{t("privacy.whatTitle")}</h2>
            <ul className="adm-hint">
              <li>{t("privacy.what1")}</li>
              <li>{t("privacy.what2")}</li>
              <li>{t("privacy.what3")}</li>
              <li>{t("privacy.what4")}</li>
              <li>{t("privacy.what5")}</li>
            </ul>
            <p className="adm-hint">
              {data.hsts ? (
                <StatusChip tone="ok">{t("privacy.hstsOn")}</StatusChip>
              ) : (
                <StatusChip tone="muted">{t("privacy.hstsOff")}</StatusChip>
              )}
            </p>
          </section>
        </>
      )}
    </>
  );
}

function RetentionCard({ data, onSaved }: { data: AdminPrivacy; onSaved: (d: AdminPrivacy) => void }) {
  const t = useT();
  const toast = useToast();
  const [days, setDays] = useState(data.ip_retention_days);
  const [busy, setBusy] = useState(false);
  useEffect(() => setDays(data.ip_retention_days), [data.ip_retention_days]);

  const save = async () => {
    setBusy(true);
    try {
      onSaved(await privacyApi.adminPut({ ip_retention_days: days }));
      toast(days === 0 ? t("privacy.noIps") : t("privacy.keepDays", { days }));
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
      toast(n ? t("privacy.cleaned", { n }) : t("privacy.nothingToClean"));
    } catch (e) {
      toast(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="pv-adm-ret">
      <div className="adm-card-head">
        <h2 id="pv-adm-ret">{t("privacy.retentionTitle")}</h2>
        {data.ip_retention_days === 0 ? <StatusChip tone="ok">{t("privacy.notLogged")}</StatusChip> : <StatusChip tone="info">{t("privacy.daysN", { count: data.ip_retention_days })}</StatusChip>}
      </div>
      <p className="adm-hint">{t("privacy.retentionHint")}</p>
      <div className="adm-radios" role="radiogroup" aria-labelledby="pv-adm-ret">
        {data.allowed_days.map((d) => (
          <label key={d} className={`adm-radio${days === d ? " on" : ""}`}>
            <input type="radio" name="ip-retention" value={d} checked={days === d} onChange={() => setDays(d)} />
            <span>
              <strong>{DAYS_LABEL[d] ? t(DAYS_LABEL[d].label) : t("privacy.daysN", { count: d })}</strong>
              <span className="muted small">{DAYS_LABEL[d] ? t(DAYS_LABEL[d].help) : null}</span>
            </span>
          </label>
        ))}
      </div>
      <div className="adm-form-actions">
        <button type="button" className="btn outline" disabled={busy} onClick={() => void cleanNow()}>
          <Eraser size={16} /> {t("privacy.cleanNow")}
        </button>
        <button type="button" className="btn primary" disabled={busy || days === data.ip_retention_days} onClick={() => void save()}>
          {busy ? t("action.saving") : t("action.save")}
        </button>
      </div>
    </section>
  );
}

function ContactCard({ data, onSaved }: { data: AdminPrivacy; onSaved: (d: AdminPrivacy) => void }) {
  const t = useT();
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
      toast(t("privacy.contactSaved"));
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="adm-card" aria-labelledby="pv-adm-txt">
      <h2 id="pv-adm-txt">{t("privacy.contactTitle")}</h2>
      <p className="adm-hint">
        <Info size={14} className="pv-inline-icon" aria-hidden="true" />{" "}
        {t.rich("privacy.contactHint", {
          a: (c) => (
            <a href="/.well-known/security.txt" target="_blank" rel="noopener noreferrer">
              {c}
            </a>
          ),
        })}
      </p>
      <form onSubmit={save} noValidate>
        <label className="field">
          <span>{t("privacy.contactField")}</span>
          <input value={value} onChange={(e) => setValue(e.target.value)} placeholder={data.security_contact_default} />
        </label>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="adm-form-actions">
          <button type="submit" className="btn primary" disabled={busy || value.trim() === (data.security_contact ?? "")}>
            {t("action.save")}
          </button>
        </div>
      </form>
    </section>
  );
}
