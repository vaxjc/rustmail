// Admin → Aliases and lists: settings for random aliases ("Hide my email").
import { useEffect, useState } from "react";
import { EyeOff } from "lucide-react";
import { useToast } from "../../lib/toast";
import { Spinner } from "../../lib/ui";
import { loadAliasSettings, secApi, type AdminAliasSettings } from "./secApi";
import { useT } from "./protected.i18n";
import "./protected.css";

export function AdminHiddenAliases() {
  const toast = useToast();
  const t = useT();
  const [data, setData] = useState<AdminAliasSettings | null>(null);
  const [enabled, setEnabled] = useState(true);
  const [max, setMax] = useState("20");
  const [domain, setDomain] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    secApi
      .adminAliases()
      .then((d) => {
        setData(d);
        setEnabled(d.settings.enabled);
        setMax(String(d.settings.max_per_user));
        setDomain(d.settings.domain ?? "");
      })
      .catch((e) => setErr(e instanceof Error ? e.message : t("admin.loadFailed")));
  }, [t]);

  const save = async () => {
    setBusy(true);
    setErr(null);
    try {
      const d = await secApi.adminSaveAliases({ enabled, max_per_user: Number(max), domain: domain || null });
      setData(d);
      void loadAliasSettings(true);
      toast(t("admin.saved"));
    } catch (e) {
      setErr(e instanceof Error ? e.message : t("admin.saveFailed"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card prot-admin">
      <div className="adm-card-head">
        <h2 className="adm-inline-icon">
          <EyeOff size={18} aria-hidden="true" /> {t("admin.title")}
        </h2>
        {data && <span className="muted small">{t("admin.total", { count: data.total })}</span>}
      </div>
      <p className="adm-hint">{t("admin.hint")}</p>
      {!data && !err ? (
        <Spinner />
      ) : (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void save();
          }}
        >
          <label className="prot-switch prot-admin-row">
            <input type="checkbox" checked={enabled} onChange={(e) => setEnabled(e.target.checked)} /> {t("admin.allow")}
          </label>
          <div className="adm-inline adm-wrap">
            <label className="field">
              <span>{t("admin.max")}</span>
              <input type="number" min={0} max={1000} value={max} onChange={(e) => setMax(e.target.value)} />
            </label>
            <label className="field">
              <span>{t("admin.domain")}</span>
              <select value={domain} onChange={(e) => setDomain(e.target.value)}>
                <option value="">{t("admin.userDomain")}</option>
                {(data?.domains ?? []).map((d) => (
                  <option key={d} value={d}>
                    {d}
                  </option>
                ))}
              </select>
            </label>
            <button type="submit" className="btn primary" disabled={busy || !data}>
              {busy ? t("action.saving") : t("action.save")}
            </button>
          </div>
          {err && (
            <p className="form-error" role="alert">
              {err}
            </p>
          )}
        </form>
      )}
    </section>
  );
}
