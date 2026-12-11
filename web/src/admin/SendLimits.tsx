import { useEffect, useState } from "react";
import { Send } from "lucide-react";
import { secApi, type SendLimits } from "../lib/securityApi";
import { useToast } from "../lib/toast";
import { StatusChip, errMsg } from "./common";

type Form = { max: string; interval: string; daily: string };

const toForm = (l: SendLimits): Form => ({ max: String(l.max_recipients), interval: String(l.min_interval_secs), daily: String(l.daily_recipients) });

/**
 * Límites de envío de la organización: destinatarios por mensaje, tiempo entre envíos y cupo diario.
 * Se aplican a la web, la API, el MCP y la CLI (ver src/send_limits.rs).
 */
export function SendLimitsCard() {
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
      .catch((e) => setError(errMsg(e, "No se pudieron cargar los límites de envío")));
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
      return setError(`Los destinatarios por mensaje deben estar entre 1 y ${caps.max_recipients}.`);
    if (!Number.isInteger(l.min_interval_secs) || l.min_interval_secs < 0 || l.min_interval_secs > caps.min_interval_secs)
      return setError(`El tiempo entre envíos debe estar entre 0 y ${caps.min_interval_secs} segundos.`);
    if (!Number.isInteger(l.daily_recipients) || l.daily_recipients < 0 || l.daily_recipients > caps.daily_recipients)
      return setError(`El cupo diario debe estar entre 0 y ${caps.daily_recipients}.`);
    setBusy(true);
    setError(null);
    try {
      const r = await secApi.adminSetSendLimits(l);
      setSaved(r.limits);
      setForm(toForm(r.limits));
      toast("Límites de envío guardados.");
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
          <Send size={18} className="sec-inline-icon" aria-hidden="true" /> Límites de envío
        </h2>
        <StatusChip tone="muted">
          {saved.max_recipients} por mensaje · {saved.daily_recipients ? `${saved.daily_recipients} al día` : "sin cupo diario"}
        </StatusChip>
      </div>
      <p className="adm-hint">
        Frenan el envío masivo si una cuenta cae en malas manos o un script se descontrola. Valen para la web, la API, el MCP y la CLI; los
        envíos programados que superen el límite vuelven a Borradores con el motivo.
      </p>
      <div className="sec-limits-grid">
        <label className="field">
          <span>Destinatarios por mensaje (Para + Cc + Cco)</span>
          <input type="number" min={1} max={caps.max_recipients} inputMode="numeric" value={form.max} onChange={(e) => setForm({ ...form, max: e.target.value })} />
        </label>
        <label className="field">
          <span>Segundos mínimos entre envíos (0 = sin límite)</span>
          <input type="number" min={0} max={caps.min_interval_secs} inputMode="numeric" value={form.interval} onChange={(e) => setForm({ ...form, interval: e.target.value })} />
        </label>
        <label className="field">
          <span>Destinatarios por usuario en 24 horas (0 = sin límite)</span>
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
          {busy ? "Guardando…" : "Guardar"}
        </button>
      </div>
    </section>
  );
}
