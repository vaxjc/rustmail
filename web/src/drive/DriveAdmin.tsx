// Administración → Almacenamiento: dónde guarda Drive los archivos (disco o S3 compatible),
// cuota por defecto, versiones, deduplicación y uso por usuario con cuotas propias.
import { useEffect, useState, type ChangeEvent, type FormEvent } from "react";
import { CheckCircle2, HardDrive, Info, Pencil, XCircle } from "lucide-react";
import { useToast } from "../lib/toast";
import { Dialog } from "../lib/ui";
import { ErrorBox, Loading, PageHead, RefreshButton, StatusChip, useApi, usePageTitle } from "../admin/common";
import { driveApi, errText, type S3Input, type StorageSettings, type UsageRow } from "./driveApi";
import { humanSize } from "./fileTypes";
import "./drive.css";

const GB = 1024 ** 3;

/** «10» (GB) ⇄ bytes; vacío = sin límite. */
const toGb = (b: number | null) => (b === null ? "" : String(Math.round((b / GB) * 100) / 100));
const fromGb = (s: string): number | null => {
  const v = parseFloat(s.replace(",", "."));
  return s.trim() === "" || !Number.isFinite(v) ? null : Math.max(0, Math.round(v * GB));
};

export function DriveAdminPage() {
  usePageTitle("Almacenamiento");
  const settings = useApi(() => driveApi.adminStorage(), []);
  const usage = useApi(() => driveApi.adminUsage(), []);
  return (
    <>
      <PageHead
        title="Almacenamiento"
        subtitle="Dónde guarda Drive los archivos y cuánto puede ocupar cada persona."
        actions={
          <RefreshButton
            loading={settings.loading || usage.loading}
            onClick={() => {
              void settings.reload();
              void usage.reload();
            }}
          />
        }
      />
      {settings.error && <ErrorBox error={settings.error} onRetry={() => void settings.reload()} />}
      {!settings.data && !settings.error && <Loading />}
      {settings.data && <StorageCard settings={settings.data.settings} onSaved={(s) => settings.setData({ settings: s })} />}
      {usage.error && <ErrorBox error={usage.error} onRetry={() => void usage.reload()} />}
      {usage.data && <UsageCard data={usage.data} onChanged={() => void usage.reload()} />}
    </>
  );
}

function StorageCard({ settings, onSaved }: { settings: StorageSettings; onSaved: (s: StorageSettings) => void }) {
  const toast = useToast();
  const [backend, setBackend] = useState(settings.backend);
  const [s3, setS3] = useState<S3Input>(() => ({
    endpoint: settings.s3?.endpoint ?? "",
    region: settings.s3?.region ?? "auto",
    bucket: settings.s3?.bucket ?? "",
    access_key: settings.s3?.access_key ?? "",
    secret_key: "",
    prefix: settings.s3?.prefix ?? "",
    path_style: settings.s3?.path_style ?? true,
  }));
  const [quota, setQuota] = useState(toGb(settings.default_quota_bytes));
  const [versions, setVersions] = useState(String(settings.max_versions));
  const [dedupe, setDedupe] = useState(settings.dedupe);
  const [busy, setBusy] = useState<null | "save" | "test">(null);
  const [test, setTest] = useState<{ ok: boolean; error?: string } | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => setTest(null), [s3, backend]);

  const set = (k: keyof S3Input) => (e: ChangeEvent<HTMLInputElement>) => setS3({ ...s3, [k]: k === "path_style" ? e.target.checked : e.target.value });

  const runTest = async () => {
    setBusy("test");
    setErr(null);
    try {
      setTest(await driveApi.adminTestStorage(s3));
    } catch (e) {
      setErr(errText(e));
    } finally {
      setBusy(null);
    }
  };
  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy("save");
    setErr(null);
    try {
      const r = await driveApi.adminSaveStorage({
        backend,
        s3: backend === "s3" || settings.s3 ? { ...s3, secret_key: s3.secret_key || undefined } : undefined,
        default_quota_bytes: fromGb(quota),
        max_versions: Math.max(1, Math.min(100, parseInt(versions, 10) || 10)),
        dedupe,
      });
      onSaved(r.settings);
      setS3((x) => ({ ...x, secret_key: "" }));
      toast("Ajustes de almacenamiento guardados");
    } catch (x) {
      setErr(errText(x));
    } finally {
      setBusy(null);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="drv-storage">
      <div className="adm-card-head">
        <h2 id="drv-storage">Dónde se guardan los archivos</h2>
        <StatusChip tone="ok">{settings.backend === "s3" ? "S3 compatible" : "Disco del servidor"}</StatusChip>
      </div>
      <form onSubmit={save} noValidate>
        <div className="adm-radios drv-adm-backends" role="radiogroup" aria-labelledby="drv-storage">
          <label className={`adm-radio${backend === "local" ? " on" : ""}`}>
            <input type="radio" name="drv-backend" checked={backend === "local"} onChange={() => setBackend("local")} />
            <HardDrive size={24} className="drv-adm-ic" />
            <span>
              <strong>Disco del servidor</strong>
              <span className="muted small">Lo más sencillo en un VPS: los archivos van junto al correo, en el directorio de datos.</span>
            </span>
          </label>
          <label className={`adm-radio${backend === "s3" ? " on" : ""}`}>
            <input type="radio" name="drv-backend" checked={backend === "s3"} onChange={() => setBackend("s3")} />
            <span className="drv-adm-s3" aria-hidden="true">
              S3
            </span>
            <span>
              <strong>Almacenamiento S3 compatible</strong>
              <span className="muted small">Cloudflare R2, Amazon S3, MinIO u otro proveedor compatible.</span>
            </span>
          </label>
        </div>
        {backend === "s3" && (
          <>
            <div className="adm-banner info">
              <Info size={18} />
              <span>
                Con Cloudflare R2: el endpoint es <code>https://&lt;id-de-cuenta&gt;.r2.cloudflarestorage.com</code> y la región <code>auto</code>. Crea un token
                de API de R2 con permiso de lectura y escritura sobre el bucket.
              </span>
            </div>
            <div className="adm-grid-2">
              <label className="field">
                <span>Endpoint</span>
                <input value={s3.endpoint} onChange={set("endpoint")} placeholder="https://s3.eu-west-1.amazonaws.com" autoCapitalize="none" spellCheck={false} inputMode="url" />
              </label>
              <label className="field">
                <span>Región</span>
                <input value={s3.region} onChange={set("region")} placeholder="auto" autoCapitalize="none" spellCheck={false} />
              </label>
              <label className="field">
                <span>Bucket</span>
                <input value={s3.bucket} onChange={set("bucket")} autoCapitalize="none" spellCheck={false} />
              </label>
              <label className="field">
                <span>Prefijo (opcional)</span>
                <input value={s3.prefix} onChange={set("prefix")} placeholder="rustmail/" autoCapitalize="none" spellCheck={false} />
              </label>
              <label className="field">
                <span>ID de clave de acceso</span>
                <input value={s3.access_key} onChange={set("access_key")} autoCapitalize="none" autoComplete="off" spellCheck={false} />
              </label>
              <label className="field">
                <span>Clave secreta</span>
                <input
                  type="password"
                  value={s3.secret_key}
                  onChange={set("secret_key")}
                  autoComplete="new-password"
                  placeholder={settings.s3?.has_secret ? "Guardada (escribe otra para cambiarla)" : ""}
                />
              </label>
            </div>
            <label className="drv-check">
              <input type="checkbox" checked={s3.path_style} onChange={set("path_style")} />
              <span>
                Direcciones con el bucket en la ruta <span className="muted small">(necesario en MinIO y R2; en AWS también funciona)</span>
              </span>
            </label>
            {test && (
              <div className={`adm-banner ${test.ok ? "drv-ok" : "danger"}`} role="status">
                {test.ok ? <CheckCircle2 size={18} /> : <XCircle size={18} />}
                <span>{test.ok ? "Conexión correcta: se pudo escribir, leer y borrar un objeto de prueba." : `No funciona: ${test.error}`}</span>
              </div>
            )}
            <p className="adm-hint">Los archivos que ya estén en otro almacén se siguen sirviendo desde allí; solo lo nuevo va al almacén elegido.</p>
          </>
        )}
        <h3 className="drv-adm-h">Límites</h3>
        <div className="adm-grid-2">
          <label className="field">
            <span>Cuota por persona (GB)</span>
            <input value={quota} onChange={(e) => setQuota(e.target.value)} inputMode="decimal" placeholder="Sin límite" />
            <span className="adm-hint">Vacío = sin límite. Cuenta todas las versiones y la papelera.</span>
          </label>
          <label className="field">
            <span>Versiones que se guardan de cada archivo</span>
            <input value={versions} onChange={(e) => setVersions(e.target.value)} inputMode="numeric" />
          </label>
        </div>
        <label className="drv-check">
          <input type="checkbox" checked={dedupe} onChange={(e) => setDedupe(e.target.checked)} />
          <span>
            Guardar una sola vez los archivos idénticos <span className="muted small">(ahorra espacio; la cuota de cada persona no cambia)</span>
          </span>
        </label>
        {err && (
          <p className="form-error" role="alert">
            {err}
          </p>
        )}
        <div className="adm-form-actions">
          {backend === "s3" && (
            <button type="button" className="btn outline" disabled={busy !== null} onClick={() => void runTest()}>
              {busy === "test" ? "Probando…" : "Probar conexión"}
            </button>
          )}
          <button type="submit" className="btn primary" disabled={busy !== null}>
            {busy === "save" ? "Guardando…" : "Guardar"}
          </button>
        </div>
      </form>
    </section>
  );
}

function UsageCard({ data, onChanged }: { data: { users: UsageRow[]; total: number; stored: number; default_quota_bytes: number | null }; onChanged: () => void }) {
  const [edit, setEdit] = useState<UsageRow | null>(null);
  return (
    <section className="adm-card" aria-labelledby="drv-usage">
      <div className="adm-card-head">
        <h2 id="drv-usage">Uso por persona</h2>
      </div>
      <p className="adm-hint">
        En total {humanSize(data.total)} en Drive
        {data.stored !== data.total ? ` (${humanSize(data.stored)} ocupados en el almacén tras compartir contenido idéntico)` : ""}.
      </p>
      <div className="adm-table-wrap">
        <table className="adm-table drv-adm-table">
          <thead>
            <tr>
              <th>Persona</th>
              <th>Archivos</th>
              <th>Usado</th>
              <th>Cuota</th>
              <th aria-label="Acciones" />
            </tr>
          </thead>
          <tbody>
            {data.users.map((u) => {
              const pct = u.quota ? Math.min(100, (u.used / u.quota) * 100) : 0;
              return (
                <tr key={u.id}>
                  <td>
                    <strong>{u.name || u.email}</strong>
                    <div className="muted small">{u.email}</div>
                  </td>
                  <td>{u.files}</td>
                  <td>
                    {humanSize(u.used)}
                    {u.quota !== null && (
                      <div className={`drv-storage-bar small${pct > 90 ? " full" : pct > 75 ? " warn" : ""}`}>
                        <span style={{ width: `${pct}%` }} />
                      </div>
                    )}
                  </td>
                  <td>
                    {u.quota === null ? "Sin límite" : humanSize(u.quota)}
                    {u.custom_quota && <div className="muted small">Propia</div>}
                  </td>
                  <td>
                    <button type="button" className="btn text small" onClick={() => setEdit(u)} aria-label={`Cambiar la cuota de ${u.email}`}>
                      <Pencil size={14} /> Cuota
                    </button>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      {edit && <QuotaDialog row={edit} defaultQuota={data.default_quota_bytes} onClose={() => setEdit(null)} onSaved={() => (setEdit(null), onChanged())} />}
    </section>
  );
}

function QuotaDialog({ row, defaultQuota, onClose, onSaved }: { row: UsageRow; defaultQuota: number | null; onClose: () => void; onSaved: () => void }) {
  const toast = useToast();
  const [mode, setMode] = useState<"default" | "custom">(row.custom_quota ? "custom" : "default");
  const [gb, setGb] = useState(row.custom_quota ? toGb(row.quota) : "");
  const [busy, setBusy] = useState(false);
  const save = async () => {
    setBusy(true);
    try {
      await driveApi.adminSetQuota(row.id, mode === "custom" ? fromGb(gb) : null, mode === "default");
      toast("Cuota guardada");
      onSaved();
    } catch (e) {
      toast(errText(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={`Cuota de ${row.name || row.email}`}
      onClose={onClose}
      width={440}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" disabled={busy} onClick={() => void save()}>
            Guardar
          </button>
        </>
      }
    >
      <div className="drv-quota-opts">
        <label className="drv-check">
          <input type="radio" name="q" checked={mode === "default"} onChange={() => setMode("default")} />
          <span>La de la organización ({defaultQuota === null ? "sin límite" : humanSize(defaultQuota)})</span>
        </label>
        <label className="drv-check">
          <input type="radio" name="q" checked={mode === "custom"} onChange={() => setMode("custom")} />
          <span>Una propia</span>
        </label>
        {mode === "custom" && (
          <label className="field">
            <span>GB (vacío = sin límite)</span>
            <input value={gb} onChange={(e) => setGb(e.target.value)} inputMode="decimal" autoFocus />
          </label>
        )}
        <p className="muted small">Ahora usa {humanSize(row.used)}. Si la cuota es menor, no se borra nada: solo no podrá subir más.</p>
      </div>
    </Dialog>
  );
}
