// Admin → Users: mail storage per user, the default quota and each user's own quota.
import { useState } from "react";
import { Pencil } from "lucide-react";
import { Dialog, IconButton } from "../../lib/ui";
import { useToast } from "../../lib/toast";
import { ErrorBox, Loading, errMsg, useApi } from "../../admin/common";
import { getLocale } from "../../lib/i18n";
import { bytesToGb, features, fmtBytes, gbToBytes, type AdminQuotaUser } from "./featuresApi";
import { useT } from "./features.i18n";
import "./features.css";

export function AdminQuotasPanel() {
  const t = useT();
  const toast = useToast();
  const loc = getLocale();
  const { data, setData, error, loading, reload } = useApi(() => features.adminQuotas(), []);
  const [def, setDef] = useState<string | null>(null);
  const [editing, setEditing] = useState<AdminQuotaUser | null>(null);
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

  return (
    <section className="adm-card mft-admin" aria-labelledby="mft-admin-title">
      <h2 id="mft-admin-title">{t("admin.title")}</h2>
      <p className="muted small">{t("admin.lead")}</p>
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {loading && !data ? (
        <Loading />
      ) : (
        data && (
          <>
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
              <button type="submit" className="btn outline" disabled={busy || def === null}>
                {t("action.save")}
              </button>
            </form>
            <p className="muted small">{t("admin.total", { total: fmtBytes(data.total, loc) })}</p>
            <ul className="mset-list" aria-label={t("admin.title")}>
              {data.users.map((u) => (
                <li key={u.id} className="mset-list-row">
                  <div className="mft-contact-text">
                    <div className="mset-ellipsis">
                      <strong>{u.name || u.email}</strong> <span className="muted small">{u.email}</span>
                    </div>
                    <div className={`muted small mft-level-${u.level}`}>
                      {u.quota === null
                        ? t("quota.usedNoLimit", { used: fmtBytes(u.used, loc) })
                        : t("quota.used", { used: fmtBytes(u.used, loc), quota: fmtBytes(u.quota, loc), percent: Math.round(u.percent ?? 0) })}
                      {" · "}
                      {u.custom_quota ? t("admin.own") : t("admin.usesDefault")}
                    </div>
                  </div>
                  <IconButton label={t("admin.editAria", { email: u.email })} onClick={() => setEditing(u)}>
                    <Pencil size={18} />
                  </IconButton>
                </li>
              ))}
            </ul>
          </>
        )
      )}
      {editing && (
        <UserQuotaDialog
          user={editing}
          onClose={() => setEditing(null)}
          onSaved={(d) => {
            setData(d);
            setEditing(null);
            toast(t("admin.userSaved", { email: editing.email }));
          }}
        />
      )}
    </section>
  );
}

function UserQuotaDialog({
  user,
  onClose,
  onSaved,
}: {
  user: AdminQuotaUser;
  onClose: () => void;
  onSaved: (d: Awaited<ReturnType<typeof features.adminQuotas>>) => void;
}) {
  const t = useT();
  const [mode, setMode] = useState<"default" | "own">(user.custom_quota ? "own" : "default");
  const [gb, setGb] = useState(user.custom_quota ? bytesToGb(user.quota) : "");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const save = async () => {
    setBusy(true);
    setErr(null);
    try {
      onSaved(await features.setUserQuota(user.id, mode === "default" ? { default: true } : { quota_bytes: gbToBytes(gb) }));
    } catch (e) {
      setErr(errMsg(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={t("admin.userTitle", { email: user.email })}
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy} onClick={() => void save()}>
            {t("action.save")}
          </button>
        </>
      }
    >
      <div className="mset-form">
        <label className="mset-check">
          <input type="radio" name="mft-q" checked={mode === "default"} onChange={() => setMode("default")} />
          <span>{t("admin.useDefault")}</span>
        </label>
        <label className="mset-check">
          <input type="radio" name="mft-q" checked={mode === "own"} onChange={() => setMode("own")} />
          <span>{t("admin.ownQuota")}</span>
        </label>
        <span className="mft-gb mset-indent">
          <input
            type="number"
            min="0"
            step="0.5"
            inputMode="decimal"
            value={gb}
            disabled={mode !== "own"}
            placeholder={t("admin.noLimit")}
            aria-label={t("admin.ownQuota")}
            onChange={(e) => setGb(e.target.value)}
          />
          GB
        </span>
        <p className="muted small">{t("admin.emptyNoLimit")}</p>
      </div>
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
    </Dialog>
  );
}
