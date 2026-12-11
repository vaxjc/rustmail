// Administración → Cifrado: estado del cifrado en reposo (de dónde sale la clave maestra, algoritmo,
// % de blobs cifrados, rotaciones y copias de seguridad cifradas). Nunca muestra ninguna clave.
import { useEffect, useState, type FormEvent } from "react";
import { AlertTriangle, KeyRound, RotateCw, ShieldCheck, ShieldOff } from "lucide-react";
import { req } from "../api";
import { formatBytes, fullDate } from "../lib/format";
import { useToast } from "../lib/toast";
import { ConfirmDialog, ErrorBox, Loading, PageHead, RefreshButton, StatusChip, errMsg, useApi, usePageTitle } from "./common";

type BlobJob = {
  state: "pending" | "running" | "done";
  reason: "migration" | "rotation";
  phase: string;
  total: number;
  processed: number;
  encrypted: number;
  rewrapped: number;
  current: number;
  missing: number;
  errors: number;
  last_error: string | null;
  started_at: number | null;
  finished_at: number | null;
  percent: number;
};
type Schedule = { enabled: boolean; interval_hours: number; retention: number; include_blobs: boolean };
type EncryptionStatus =
  | { enabled: false }
  | {
      enabled: true;
      master_key: { source: "env" | "file" | "generated" | "kms"; description: string; fingerprint: string; generated_path: string | null };
      algorithm: string;
      blob_format: string;
      data_key: { id: string; created_at: number } | null;
      retired_data_keys: number;
      created_at: number | null;
      last_kek_rotation: number | null;
      last_dek_rotation: number | null;
      blobs: BlobJob;
      secrets: { plaintext: number };
      database: { sqlcipher_available: boolean; encrypted: boolean };
      backups: {
        schedule: Schedule;
        last: { at: number; ok: boolean; error?: string; detail?: { size: number } } | null;
        s3_configured: boolean;
        items: { key: string; size: number; created_at: number }[];
      };
    };

const encApi = {
  status: () => req<EncryptionStatus>("GET", "/api/admin/encryption"),
  rotateDataKey: () => req<{ ok: true; secrets: number }>("POST", "/api/admin/encryption/rotate-data-key"),
  resumeBlobs: () => req<{ ok: true }>("POST", "/api/admin/encryption/blobs/resume"),
  saveBackups: (s: Schedule) => req<{ schedule: Schedule }>("PUT", "/api/admin/encryption/backups", s),
  runBackup: () => req<{ ok: true }>("POST", "/api/admin/encryption/backups/run"),
};

const SOURCE: Record<string, string> = {
  env: "Variable de entorno",
  file: "Archivo de clave",
  generated: "Archivo generado en la instalación",
  kms: "Servicio de gestión de claves (KMS)",
};

const when = (t: number | null | undefined) => (t ? fullDate(t) : "Nunca");

export function EncryptionPage() {
  usePageTitle("Cifrado en reposo");
  const { data, error, loading, reload } = useApi(() => encApi.status());
  const running = data?.enabled && data.blobs.state !== "done";

  // Mientras se cifran o reenvuelven blobs, se refresca sola.
  useEffect(() => {
    if (!running) return;
    const t = window.setInterval(() => void reload(), 5000);
    return () => window.clearInterval(t);
  }, [running, reload]);

  return (
    <>
      <PageHead
        title="Cifrado en reposo"
        subtitle="Cifrado en reposo del correo, los archivos, los documentos y los secretos guardados en el servidor."
        actions={<RefreshButton onClick={() => void reload()} loading={loading} />}
      />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && !data.enabled && (
        <div className="adm-banner warn">
          <ShieldOff size={18} />
          <span>El cifrado en reposo no está activo en este proceso. Arranca el servidor con una clave maestra (ver la documentación de seguridad).</span>
        </div>
      )}
      {data && data.enabled && (
        <>
          {data.master_key.generated_path && (
            <div className="adm-banner danger" role="alert">
              <AlertTriangle size={18} />
              <span>
                La clave maestra se generó al instalar en <code>{data.master_key.generated_path}</code>. Cópiala ahora a un lugar seguro fuera de este servidor: <strong>si se pierde, no se pueden
                recuperar los datos</strong>.
              </span>
            </div>
          )}
          <StatusCard s={data} onChanged={() => void reload()} />
          <BlobsCard job={data.blobs} onChanged={() => void reload()} />
          <BackupsCard b={data.backups} onChanged={() => void reload()} />
        </>
      )}
    </>
  );
}

type Enabled = Extract<EncryptionStatus, { enabled: true }>;

function StatusCard({ s, onChanged }: { s: Enabled; onChanged: () => void }) {
  const toast = useToast();
  const [confirm, setConfirm] = useState(false);
  return (
    <section className="adm-card" aria-labelledby="enc-status">
      <div className="adm-card-head">
        <h2 id="enc-status">Claves y algoritmo</h2>
        <StatusChip tone={s.secrets.plaintext === 0 ? "ok" : "warn"}>
          <ShieldCheck size={14} /> {s.secrets.plaintext === 0 ? "Activo" : "Cifrando secretos…"}
        </StatusChip>
      </div>
      <dl className="adm-dl">
        <dt>Clave maestra</dt>
        <dd>
          {SOURCE[s.master_key.source] ?? s.master_key.source} · <span className="muted">{s.master_key.description}</span>
          <br />
          <span className="muted small">Huella {s.master_key.fingerprint} (sirve para reconocerla; no permite obtenerla)</span>
        </dd>
        <dt>Algoritmo</dt>
        <dd>
          {s.algorithm}
          <br />
          <span className="muted small">Blobs: {s.blob_format}</span>
        </dd>
        <dt>Clave de datos activa</dt>
        <dd>
          {s.data_key ? `${s.data_key.id}… desde ${when(s.data_key.created_at)}` : "—"}
          {s.retired_data_keys > 0 && <span className="muted"> · {s.retired_data_keys} anteriores (solo para leer)</span>}
        </dd>
        <dt>Última rotación</dt>
        <dd>
          Clave maestra: {when(s.last_kek_rotation)} · Clave de datos: {when(s.last_dek_rotation)}
        </dd>
        <dt>Secretos</dt>
        <dd>{s.secrets.plaintext === 0 ? "Todos cifrados (relays de envío, claves de IA, S3/R2, Cloudflare, segundo paso…)" : `${s.secrets.plaintext} aún en claro: se cifran en segundo plano`}</dd>
        <dt>Base de datos</dt>
        <dd>
          {s.database.encrypted
            ? "Cifrada entera (SQLCipher)"
            : s.database.sqlcipher_available
              ? "Sin cifrar entera: conviértela con «rustmail-cli db encrypt» con el servidor parado"
              : "Sin cifrar entera (este binario no lleva SQLCipher). Los secretos y los blobs sí van cifrados."}
        </dd>
      </dl>
      <p className="adm-hint">
        La clave maestra se rota desde el servidor con <code>rustmail-cli keys rotate --new-key-file …</code> (con el servicio parado). Aquí se puede crear una clave de datos nueva: lo nuevo se cifra con
        ella y las claves de lo anterior se reenvuelven en segundo plano.
      </p>
      <div className="adm-form-actions">
        <button className="btn outline" onClick={() => setConfirm(true)}>
          <KeyRound size={16} /> Rotar la clave de datos
        </button>
      </div>
      {confirm && (
        <ConfirmDialog
          title="¿Rotar la clave de datos?"
          confirmLabel="Rotar"
          onClose={() => setConfirm(false)}
          onConfirm={async () => {
            await encApi.rotateDataKey();
            toast("Clave de datos nueva activa. Reenvolviendo las claves de los archivos en segundo plano.");
            setConfirm(false);
            onChanged();
          }}
        >
          Lo que se guarde a partir de ahora usará una clave nueva. Los secretos se vuelven a cifrar al momento y las claves de cada archivo y correo se reenvuelven en segundo plano (no se
          vuelve a cifrar el contenido). No hay que reiniciar nada.
        </ConfirmDialog>
      )}
    </section>
  );
}

function BlobsCard({ job, onChanged }: { job: BlobJob; onChanged: () => void }) {
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const rotation = job.reason === "rotation";
  const title = rotation ? "Reenvoltura tras rotar la clave de datos" : "Correo, adjuntos y archivos";
  const state =
    job.state === "done" ? (job.errors > 0 ? "Terminado con errores" : rotation ? "Al día" : "Todo cifrado") : job.state === "running" ? "En curso" : "Pendiente";
  const tone = job.state === "done" ? (job.errors > 0 ? "warn" : "ok") : "info";
  return (
    <section className="adm-card" aria-labelledby="enc-blobs">
      <div className="adm-card-head">
        <h2 id="enc-blobs">{title}</h2>
        <StatusChip tone={tone}>{state}</StatusChip>
      </div>
      <div
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={job.percent}
        aria-label={rotation ? "Claves reenvueltas" : "Blobs cifrados"}
        style={{ height: 10, borderRadius: 6, background: "var(--border, #e5e7eb)", overflow: "hidden", margin: "4px 0 10px" }}
      >
        <div style={{ width: `${job.percent}%`, height: "100%", background: "var(--brand)", transition: "width .3s" }} />
      </div>
      <p>
        <strong>{job.percent}%</strong> {rotation ? "con la clave de datos actual" : "de los blobs cifrados"} · {job.processed} de {job.total} revisados
        {job.encrypted > 0 && ` · ${job.encrypted} cifrados ahora`}
        {job.rewrapped > 0 && ` · ${job.rewrapped} reenvueltos`}
        {job.errors > 0 && ` · ${job.errors} con error`}
      </p>
      {job.last_error && job.errors > 0 && <p className="form-error">Último error: {job.last_error}</p>}
      <p className="adm-hint">
        Todo lo nuevo se guarda cifrado desde el primer momento (en disco y en S3/R2). Lo guardado antes de activar el cifrado se cifra en su sitio en segundo plano; si el servidor se para,
        sigue donde lo dejó. Mientras tanto se leen los dos formatos.
        {job.finished_at && ` Última pasada terminada: ${when(job.finished_at)}.`}
      </p>
      {(job.state === "done" || job.errors > 0) && (
        <div className="adm-form-actions">
          <button
            className="btn text"
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              try {
                await encApi.resumeBlobs();
                toast("Revisando de nuevo los blobs…");
                onChanged();
              } catch (e) {
                toast(errMsg(e));
              } finally {
                setBusy(false);
              }
            }}
          >
            <RotateCw size={16} /> Volver a revisar
          </button>
        </div>
      )}
    </section>
  );
}

function BackupsCard({ b, onChanged }: { b: Enabled["backups"]; onChanged: () => void }) {
  const toast = useToast();
  const [s, setS] = useState<Schedule>(b.schedule);
  const [busy, setBusy] = useState<null | "save" | "run">(null);
  const [err, setErr] = useState<string | null>(null);
  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy("save");
    setErr(null);
    try {
      const r = await encApi.saveBackups(s);
      setS(r.schedule);
      toast("Copias programadas guardadas");
      onChanged();
    } catch (x) {
      setErr(errMsg(x));
    } finally {
      setBusy(null);
    }
  };
  const run = async () => {
    setBusy("run");
    setErr(null);
    try {
      await encApi.runBackup();
      toast("Copia en marcha: aparecerá en la lista al terminar.");
      window.setTimeout(onChanged, 4000);
    } catch (x) {
      setErr(errMsg(x));
    } finally {
      setBusy(null);
    }
  };
  return (
    <section className="adm-card" aria-labelledby="enc-backups">
      <div className="adm-card-head">
        <h2 id="enc-backups">Copias de seguridad cifradas</h2>
        <StatusChip tone={b.schedule.enabled ? "ok" : "muted"}>{b.schedule.enabled ? "Programadas" : "Sin programar"}</StatusChip>
      </div>
      <p className="adm-hint">
        Cada copia lleva una instantánea de la base de datos y los blobs (ya cifrados), y va cifrada entera con una clave envuelta por la clave maestra. Se suben al almacenamiento S3/R2 de
        Administración → Almacenamiento (prefijo <code>backups/</code>). También se pueden hacer a mano con <code>rustmail-cli backup create</code>. Para restaurarlas hace falta la clave maestra.
      </p>
      {!b.s3_configured && (
        <div className="adm-banner info">
          <AlertTriangle size={18} />
          <span>Configura un almacenamiento S3/R2 en Administración → Almacenamiento para programar copias.</span>
        </div>
      )}
      <form onSubmit={save} noValidate>
        <label className="adm-check">
          <input type="checkbox" checked={s.enabled} disabled={!b.s3_configured} onChange={(e) => setS({ ...s, enabled: e.target.checked })} />
          <span className="adm-check-text">
            <strong>Hacer copias automáticamente</strong>
          </span>
        </label>
        <div className="adm-grid-2">
          <label className="field">
            <span>Cada (horas)</span>
            <input type="number" min={1} max={168} value={s.interval_hours} onChange={(e) => setS({ ...s, interval_hours: parseInt(e.target.value, 10) || 24 })} />
          </label>
          <label className="field">
            <span>Copias que se conservan</span>
            <input type="number" min={1} max={365} value={s.retention} onChange={(e) => setS({ ...s, retention: parseInt(e.target.value, 10) || 7 })} />
          </label>
        </div>
        <label className="adm-check small">
          <input type="checkbox" checked={s.include_blobs} onChange={(e) => setS({ ...s, include_blobs: e.target.checked })} />
          <span>Incluir el correo y los archivos del disco (si no, solo la base de datos)</span>
        </label>
        {err && <p className="form-error">{err}</p>}
        <div className="adm-form-actions">
          <button type="button" className="btn text" disabled={!b.s3_configured || busy !== null} onClick={() => void run()}>
            Hacer copia ahora
          </button>
          <button type="submit" className="btn primary" disabled={busy !== null}>
            Guardar
          </button>
        </div>
      </form>
      {b.last && (
        <p className={b.last.ok ? "muted small" : "form-error"}>
          Última copia: {when(b.last.at)} — {b.last.ok ? `bien${b.last.detail?.size ? ` (${formatBytes(b.last.detail.size)})` : ""}` : `error: ${b.last.error}`}
        </p>
      )}
      {b.items.length > 0 && (
        <div className="adm-table-wrap">
          <table className="adm-table">
            <thead>
              <tr>
                <th>Fecha</th>
                <th>Tamaño</th>
                <th>Objeto</th>
              </tr>
            </thead>
            <tbody>
              {b.items.map((i) => (
                <tr key={i.key}>
                  <td>{when(i.created_at)}</td>
                  <td>{formatBytes(i.size)}</td>
                  <td>
                    <code>{i.key}</code>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}
