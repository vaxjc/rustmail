// Admin → Overview: new version notice and its settings. RustMail only tells; updating is done on the server.
import { useState } from "react";
import { ArrowUpCircle, RefreshCw } from "lucide-react";
import { api, type UpdateStatus } from "../api";
import { DEFAULT_SOURCE_URL } from "../lib/about";
import { formatDate, formatDateTime } from "../lib/i18n";
import { errMsg, useApi } from "./common";
import { useT } from "./updates.i18n";

const HOW_TO = `${DEFAULT_SOURCE_URL}/blob/main/docs/backups-and-upgrades.md#upgrading`;

export type Updates = { status: UpdateStatus | null; busy: boolean; error: string | null; check: () => void; setEnabled: (on: boolean) => void };

export function useUpdates(): Updates {
  const t = useT();
  const { data } = useApi(() => api.adminUpdates());
  const [changed, setChanged] = useState<UpdateStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const run = async (fn: () => Promise<UpdateStatus>) => {
    setBusy(true);
    setError(null);
    try {
      setChanged(await fn());
    } catch (e) {
      setError(errMsg(e, t("updates.saveFailed")));
    } finally {
      setBusy(false);
    }
  };
  return {
    status: changed ?? data,
    busy,
    error,
    check: () => void run(api.adminCheckUpdates),
    setEnabled: (on) => void run(() => api.adminSetUpdates(on)),
  };
}

export function UpdateBanner({ status }: { status: UpdateStatus }) {
  const t = useT();
  if (!status.available || !status.latest) return null;
  return (
    <div className="adm-banner warn" role="status">
      <ArrowUpCircle size={18} />
      <span className="grow">
        <strong>{t("updates.available", { version: status.latest.version })}</strong> {t("updates.using", { current: status.current })} {t("updates.backup")}
      </span>
      <a href={status.latest.url} target="_blank" rel="noopener noreferrer" className="btn text small">
        {t("updates.notes")}
      </a>
      <a href={HOW_TO} target="_blank" rel="noopener noreferrer" className="btn outline small">
        {t("updates.howTo")}
      </a>
    </div>
  );
}

function summary(s: UpdateStatus, t: ReturnType<typeof useT>): string {
  if (s.error) return t("updates.failed", { error: s.error });
  if (!s.latest) return t("updates.never");
  if (!s.available) return t("updates.upToDate");
  const date = s.latest.published_at ? formatDate(new Date(s.latest.published_at)) : "—";
  return t("updates.latest", { version: s.latest.version, date });
}

export function UpdateCard({ status: s, busy, error, check, setEnabled }: Updates) {
  const t = useT();
  if (!s) return null;
  return (
    <section className="adm-card" aria-labelledby="ov-updates">
      <div className="adm-card-head">
        <h2 id="ov-updates">{t("updates.title")}</h2>
        {s.enabled && (
          <button type="button" className="btn outline small" onClick={check} disabled={busy}>
            <RefreshCw size={16} /> {busy ? t("updates.checking") : t("updates.checkNow")}
          </button>
        )}
      </div>
      {s.enabled && (
        <p>
          {summary(s, t)} {s.checked_at !== null && <span className="muted">{t("updates.checked", { date: formatDateTime(new Date(s.checked_at * 1000)) })}</span>}
        </p>
      )}
      <label className="adm-check">
        <input type="checkbox" checked={s.enabled} disabled={busy || s.locked} onChange={(e) => setEnabled(e.target.checked)} />
        <span>{t("updates.toggle")}</span>
      </label>
      <p className="adm-hint">{s.locked ? t("updates.locked", { variable: "RUSTMAIL_UPDATE_CHECK" }) : t("updates.hint")}</p>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}
