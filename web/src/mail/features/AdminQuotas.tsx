// Admin → Users: mail storage. The page shows the default limit for everyone and the total; each
// user's own limit is changed from the row's ⋮ menu, in a dialog.
import { useState } from "react";
import { HardDrive } from "lucide-react";
import { Dialog } from "../../lib/ui";
import { useToast } from "../../lib/toast";
import { ErrorBox, Loading, errMsg, useApi } from "../../admin/common";
import { getLocale } from "../../lib/i18n";
import { bytesToGb, features, fmtBytes, gbToBytes, type AdminQuotas } from "./featuresApi";
import { QuotaMeter } from "./StorageSettings";
import { useT } from "./features.i18n";
import "./features.css";

/** Card with the organisation's default limit and the total stored. */
export function MailQuotaDefaultCard({ version }: { version?: number }) {
  const t = useT();
  const toast = useToast();
  const loc = getLocale();
  const { data, setData, error, loading, reload } = useApi(() => features.adminQuotas(), [version]);
  const [def, setDef] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const saveDefault = async (e: React.FormEvent) => {
    e.preventDefault();
    if (def === null) return;
    setBusy(true);
    try {
      setData(await features.setDefaultQuota(gbToBytes(def)));
      setDef(null);
      toast(t("admin.defaultSaved"));
    } catch (e2) {
      toast(errMsg(e2));
    } finally {
      setBusy(false);
    }
  };

  const custom = data?.users.filter((u) => u.custom_quota).length ?? 0;
  const full = data?.users.filter((u) => u.level === "full").length ?? 0;
  return (
    <section className="adm-card" aria-labelledby="mft-admin-title">
      <div className="adm-card-head">
        <h2 id="mft-admin-title">
          <HardDrive size={18} className="sec-inline-icon" aria-hidden="true" /> {t("admin.title")}
        </h2>
      </div>
      <p className="adm-hint">{t("admin.lead")}</p>
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {loading && !data ? (
        <Loading />
      ) : (
        data && (
          <form className="mft-admin-default" onSubmit={(e) => void saveDefault(e)}>
            <label className="field">
              <span>{t("admin.default")}</span>
              <span className="mft-gb">
                <input
                  type="number"
                  min="0"
                  step="0.5"
                  inputMode="decimal"
                  value={def ?? bytesToGb(data.default_quota_bytes)}
                  placeholder={t("admin.noLimit")}
                  onChange={(e) => setDef(e.target.value)}
                />
                GB
              </span>
            </label>
            <div className="mft-admin-facts muted small">
              <span>{t("admin.total", { total: fmtBytes(data.total, loc) })}</span>
              <span>{t("admin.customCount", { count: custom })}</span>
              {full > 0 && <span className="mft-level-full">{t("admin.fullCount", { count: full })}</span>}
            </div>
            <div className="adm-form-actions">
              <button type="submit" className="btn primary" disabled={busy || def === null}>
                {busy ? t("action.saving") : t("action.save")}
              </button>
            </div>
          </form>
        )
      )}
      <p className="adm-hint mft-admin-tip">{t("admin.perUserTip")}</p>
    </section>
  );
}

/** "Mail storage…" from a user's ⋮ menu: usage, bar and own limit. */
export function UserQuotaDialog({ userId, email, onClose, onSaved }: { userId: string; email: string; onClose: () => void; onSaved?: () => void }) {
  const t = useT();
  const toast = useToast();
  const { data, error, loading } = useApi(() => features.adminQuotas(), []);
  const user = data?.users.find((u) => u.id === userId) ?? null;
  return (
    <Dialog title={t("admin.userTitle", { email })} onClose={onClose} width={440}>
      {error && <ErrorBox error={error} />}
      {loading && !data ? (
        <Loading />
      ) : user && data ? (
        <UserQuotaForm
          key={user.id}
          data={data}
          userId={userId}
          onClose={onClose}
          onSaved={() => {
            toast(t("admin.userSaved", { email }));
            onSaved?.();
            onClose();
          }}
        />
      ) : null}
    </Dialog>
  );
}

function UserQuotaForm({ data, userId, onClose, onSaved }: { data: AdminQuotas; userId: string; onClose: () => void; onSaved: () => void }) {
  const t = useT();
  const loc = getLocale();
  const user = data.users.find((u) => u.id === userId)!;
  const initial: "default" | "own" | "none" = !user.custom_quota ? "default" : user.quota === null ? "none" : "own";
  const [mode, setMode] = useState(initial);
  const [gb, setGb] = useState(user.custom_quota ? bytesToGb(user.quota) : "");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const save = async (e?: React.FormEvent) => {
    e?.preventDefault();
    const bytes = gbToBytes(gb);
    if (mode === "own" && bytes === null) return setErr(t("admin.needGb"));
    setBusy(true);
    setErr(null);
    try {
      await features.setUserQuota(userId, mode === "default" ? { default: true } : { quota_bytes: mode === "none" ? null : bytes });
      onSaved();
    } catch (e2) {
      setErr(errMsg(e2));
      setBusy(false);
    }
  };
  const def = data.default_quota_bytes;
  return (
    <form onSubmit={(e) => void save(e)}>
      <QuotaMeter q={user} />
      <p className="muted small mft-dialog-gap">{t("admin.messages", { count: user.messages })}</p>
      <fieldset className="mft-radios">
        <legend className="mft-sr">{t("admin.limitLegend")}</legend>
        <label className="adm-check">
          <input type="radio" name="mft-q" checked={mode === "default"} onChange={() => setMode("default")} />
          <span className="adm-check-text">
            <span>{t("admin.useDefault")}</span>
            <span className="muted small">{def ? fmtBytes(def, loc) : t("admin.noLimit")}</span>
          </span>
        </label>
        <label className="adm-check">
          <input type="radio" name="mft-q" checked={mode === "own"} onChange={() => setMode("own")} />
          <span>{t("admin.ownQuota")}</span>
        </label>
        {mode === "own" && (
          <span className="mft-gb mft-indent">
            <input type="number" min="0.1" step="0.5" inputMode="decimal" value={gb} aria-label={t("admin.ownQuota")} autoFocus onChange={(e) => setGb(e.target.value)} />
            GB
          </span>
        )}
        <label className="adm-check">
          <input type="radio" name="mft-q" checked={mode === "none"} onChange={() => setMode("none")} />
          <span>{t("admin.noLimit")}</span>
        </label>
      </fieldset>
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
      <div className="dialog-foot mft-dialog-foot">
        <button type="button" className="btn text" onClick={onClose}>
          {t("action.cancel")}
        </button>
        <button type="submit" className="btn primary" disabled={busy}>
          {busy ? t("action.saving") : t("action.save")}
        </button>
      </div>
    </form>
  );
}
