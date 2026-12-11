// Administración → Alias y listas: ajustes de los alias aleatorios («Ocultar mi correo»).
import { useEffect, useState } from "react";
import { EyeOff } from "lucide-react";
import { useToast } from "../../lib/toast";
import { Spinner } from "../../lib/ui";
import { loadAliasSettings, secApi, type AdminAliasSettings } from "./secApi";
import "./protected.css";

export function AdminHiddenAliases() {
  const toast = useToast();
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
      .catch((e) => setErr(e instanceof Error ? e.message : "No se pudieron cargar los ajustes"));
  }, []);

  const save = async () => {
    setBusy(true);
    setErr(null);
    try {
      const d = await secApi.adminSaveAliases({ enabled, max_per_user: Number(max), domain: domain || null });
      setData(d);
      void loadAliasSettings(true);
      toast("Ajustes de alias aleatorios guardados.");
    } catch (e) {
      setErr(e instanceof Error ? e.message : "No se pudo guardar");
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card prot-admin">
      <div className="adm-card-head">
        <h2 className="adm-inline-icon">
          <EyeOff size={18} aria-hidden="true" /> Alias aleatorios («Ocultar mi correo»)
        </h2>
        {data && <span className="muted small">{data.total} creados en total</span>}
      </div>
      <p className="adm-hint">Cada usuario puede crear direcciones aleatorias (p. ej., nube.parque.42@dominio) que entregan en su buzón y que puede desactivar.</p>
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
            <input type="checkbox" checked={enabled} onChange={(e) => setEnabled(e.target.checked)} /> Permitir que los usuarios creen alias aleatorios
          </label>
          <div className="adm-inline adm-wrap">
            <label className="field">
              <span>Máximo por usuario</span>
              <input type="number" min={0} max={1000} value={max} onChange={(e) => setMax(e.target.value)} />
            </label>
            <label className="field">
              <span>Dominio de los alias</span>
              <select value={domain} onChange={(e) => setDomain(e.target.value)}>
                <option value="">El del usuario</option>
                {(data?.domains ?? []).map((d) => (
                  <option key={d} value={d}>
                    {d}
                  </option>
                ))}
              </select>
            </label>
            <button type="submit" className="btn primary" disabled={busy || !data}>
              {busy ? "Guardando…" : "Guardar"}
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
