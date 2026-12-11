import { useEffect, useState } from "react";
import { Send } from "lucide-react";
import { secApi, type SendLimits } from "../lib/securityApi";
import { useToast } from "../lib/toast";
import { StatusChip, errMsg } from "./common";
import { useT } from "./i18n";

type Form = { max: string; interval: string; daily: string };

const toForm = (l: SendLimits): Form => ({ max: String(l.max_recipients), interval: String(l.min_interval_secs), daily: String(l.daily_recipients) });

/**
 * Organization sending limits: recipients per message, time between sends and daily quota.
 * They apply to the web, the API, the MCP and the CLI (see src/send_limits.rs).
 */
export function SendLimitsCard() {
  const t = useT();
  const toast = useToast();
  const [saved, setSaved] = useState<SendLimits | null>(null);
  const [caps, setCaps] = useState<SendLimits | null>(null);
  const [form, setForm] = useState<Form>({ max: "", interval: "", daily: "" });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    secApi
      .adminSendLimits()
      .then((r) => {
        setSaved(r.limits);
        setCaps(r.caps);
        setForm(toForm(r.limits));
      })
      .catch((e) => setError(errMsg(e, t("limits.loadFailed"))));
  }, []);

  if (!saved || !caps) {
    return error ? (
      <p className="form-error" role="alert">
        {error}
      </p>
    ) : null;
  }
  const dirty = form.max !== String(saved.max_recipients) || form.interval !== String(saved.min_interval_secs) || form.daily !== String(saved.daily_recipients);

  const save = async () => {
    const l: SendLimits = { max_recipients: Number(form.max), min_interval_secs: Number(form.interval), daily_recipients: Number(form.daily) };
    if (!Number.isInteger(l.max_recipients) || l.max_recipients < 1 || l.max_recipients > caps.max_recipients)
      return setError(t("limits.errMax", { max: caps.max_recipients }));
    if (!Number.isInteger(l.min_interval_secs) || l.min_interval_secs < 0 || l.min_interval_secs > caps.min_interval_secs)
      return setError(t("limits.errInterval", { max: caps.min_interval_secs }));
    if (!Number.isInteger(l.daily_recipients) || l.daily_recipients < 0 || l.daily_recipients > caps.daily_recipients)
      return setError(t("limits.errDaily", { max: caps.daily_recipients }));
    setBusy(true);
    setError(null);
    try {
      const r = await secApi.adminSetSendLimits(l);
      setSaved(r.limits);
      setForm(toForm(r.limits));
      toast(t("limits.saved"));
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="adm-send-limits">
      <div className="adm-card-head">
        <h2 id="adm-send-limits">
          <Send size={18} className="sec-inline-icon" aria-hidden="true" /> {t("limits.title")}
        </h2>
        <StatusChip tone="muted">
          {t("limits.summary", { max: saved.max_recipients, daily: saved.daily_recipients ? t("limits.perDay", { n: saved.daily_recipients }) : t("limits.noDaily") })}
        </StatusChip>
      </div>
      <p className="adm-hint">{t("limits.hint")}</p>
      <div className="sec-limits-grid">
        <label className="field">
          <span>{t("limits.max")}</span>
          <input type="number" min={1} max={caps.max_recipients} inputMode="numeric" value={form.max} onChange={(e) => setForm({ ...form, max: e.target.value })} />
        </label>
        <label className="field">
          <span>{t("limits.interval")}</span>
          <input type="number" min={0} max={caps.min_interval_secs} inputMode="numeric" value={form.interval} onChange={(e) => setForm({ ...form, interval: e.target.value })} />
        </label>
        <label className="field">
          <span>{t("limits.daily")}</span>
          <input type="number" min={0} max={caps.daily_recipients} inputMode="numeric" value={form.daily} onChange={(e) => setForm({ ...form, daily: e.target.value })} />
        </label>
      </div>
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
