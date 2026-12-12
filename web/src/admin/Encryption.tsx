// Admin → Encryption: status of encryption at rest (where the master key comes from, algorithm,
// % of encrypted blobs, rotations and encrypted backups). Never shows any key.
import { useEffect, useState, type FormEvent } from "react";
import { AlertTriangle, KeyRound, RotateCw, ShieldCheck, ShieldOff } from "lucide-react";
import { req } from "../api";
import { formatBytes, fullDate } from "../lib/format";
import { useToast } from "../lib/toast";
import { ConfirmDialog, ErrorBox, Loading, PageHead, RefreshButton, StatusChip, errMsg, useApi, usePageTitle } from "./common";
import { t as tr, useT } from "./settings.i18n";
import { useT as useOpsT } from "./ops.i18n";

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
type Schedule = { enabled: boolean; interval_hours: number; retention: number; include_blobs: boolean; destination: "s3" | "local" };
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
      backups: {
        schedule: Schedule;
        last: { at: number; ok: boolean; error?: string; detail?: { size: number } } | null;
        s3_configured: boolean;
        /** RUSTMAIL_BACKUP_DIR, if the server has one. */
        local_dir: string | null;
        items: { location: "s3" | "local" | string; key: string; size: number; created_at: number }[];
      };
    };

const encApi = {
  status: () => req<EncryptionStatus>("GET", "/api/admin/encryption"),
  rotateDataKey: () => req<{ ok: true; secrets: number }>("POST", "/api/admin/encryption/rotate-data-key"),
  resumeBlobs: () => req<{ ok: true }>("POST", "/api/admin/encryption/blobs/resume"),
  saveBackups: (s: Schedule) => req<{ schedule: Schedule }>("PUT", "/api/admin/encryption/backups", s),
  runBackup: () => req<{ ok: true }>("POST", "/api/admin/encryption/backups/run"),
};

const SOURCE = {
  env: "enc.source.env",
  file: "enc.source.file",
  generated: "enc.source.generated",
  kms: "enc.source.kms",
} as const;

const when = (t: number | null | undefined) => (t ? fullDate(t) : tr("word.never"));

export function EncryptionPage() {
  const t = useT();
  usePageTitle(t("enc.title"));
  const { data, error, loading, reload } = useApi(() => encApi.status());
  const running = data?.enabled && data.blobs.state !== "done";

  // While blobs are being encrypted or rewrapped, it refreshes itself.
  useEffect(() => {
    if (!running) return;
    const id = window.setInterval(() => void reload(), 5000);
    return () => window.clearInterval(id);
  }, [running, reload]);

  return (
    <>
      <PageHead
        title={t("enc.title")}
        subtitle={t("enc.subtitle")}
        actions={<RefreshButton onClick={() => void reload()} loading={loading} />}
      />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && !data.enabled && (
        <div className="adm-banner warn">
          <ShieldOff size={18} />
          <span>{t("enc.notActive")}</span>
        </div>
      )}
      {data && data.enabled && (
        <>
          {data.master_key.generated_path && (
            <div className="adm-banner danger" role="alert">
              <AlertTriangle size={18} />
              <span>
                {t.rich("enc.generatedKey", { path: <code>{data.master_key.generated_path}</code>, b: (c) => <strong>{c}</strong> })}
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
  const t = useT();
  const toast = useToast();
  const [confirm, setConfirm] = useState(false);
  return (
    <section className="adm-card" aria-labelledby="enc-status">
      <div className="adm-card-head">
        <h2 id="enc-status">{t("enc.keys")}</h2>
        <StatusChip tone={s.secrets.plaintext === 0 ? "ok" : "warn"}>
          <ShieldCheck size={14} /> {s.secrets.plaintext === 0 ? t("enc.active") : t("enc.encryptingSecrets")}
        </StatusChip>
      </div>
      <dl className="adm-dl">
        <dt>{t("enc.masterKey")}</dt>
        <dd>
          {s.master_key.source in SOURCE ? t(SOURCE[s.master_key.source]) : s.master_key.source} · <span className="muted">{s.master_key.description}</span>
          <br />
          <span className="muted small">{t("enc.fingerprint", { fingerprint: s.master_key.fingerprint })}</span>
        </dd>
        <dt>{t("enc.algorithm")}</dt>
        <dd>
          {s.algorithm}
          <br />
          <span className="muted small">{t("enc.blobFormat", { format: s.blob_format })}</span>
        </dd>
        <dt>{t("enc.dataKey")}</dt>
        <dd>
          {s.data_key ? t("enc.dataKey.since", { id: s.data_key.id, date: when(s.data_key.created_at) }) : "—"}
          {s.retired_data_keys > 0 && <span className="muted"> · {t("enc.retiredKeys", { count: s.retired_data_keys })}</span>}
        </dd>
        <dt>{t("enc.lastRotation")}</dt>
        <dd>
          {t("enc.lastRotation.value", { kek: when(s.last_kek_rotation), dek: when(s.last_dek_rotation) })}
        </dd>
        <dt>{t("enc.secrets")}</dt>
        <dd>{s.secrets.plaintext === 0 ? t("enc.secrets.all") : t("enc.secrets.plain", { count: s.secrets.plaintext })}</dd>
        <dt>{t("enc.database")}</dt>
        <dd>{t("enc.database.postgres")}</dd>
      </dl>
      <p className="adm-hint">{t.rich("enc.rotate.hint", { code: (c) => <code>{c}</code> })}</p>
      <div className="adm-form-actions">
        <button className="btn outline" onClick={() => setConfirm(true)}>
          <KeyRound size={16} /> {t("enc.rotate")}
        </button>
      </div>
      {confirm && (
        <ConfirmDialog
          title={t("enc.rotate.confirmTitle")}
          confirmLabel={t("enc.rotate.confirm")}
          onClose={() => setConfirm(false)}
          onConfirm={async () => {
            await encApi.rotateDataKey();
            toast(t("enc.rotate.done"));
            setConfirm(false);
            onChanged();
          }}
        >
          {t("enc.rotate.body")}
        </ConfirmDialog>
      )}
    </section>
  );
}

function BlobsCard({ job, onChanged }: { job: BlobJob; onChanged: () => void }) {
  const t = useT();
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const rotation = job.reason === "rotation";
  const title = rotation ? t("enc.blobs.rotationTitle") : t("enc.blobs.title");
  const state =
    job.state === "done"
      ? job.errors > 0
        ? t("enc.blobs.doneErrors")
        : rotation
          ? t("enc.blobs.upToDate")
          : t("enc.blobs.allEncrypted")
      : job.state === "running"
        ? t("enc.blobs.running")
        : t("enc.blobs.pending");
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
        aria-label={rotation ? t("enc.blobs.rewrappedLabel") : t("enc.blobs.encryptedLabel")}
        style={{ height: 10, borderRadius: 6, background: "var(--border, #e5e7eb)", overflow: "hidden", margin: "4px 0 10px" }}
      >
        <div style={{ width: `${job.percent}%`, height: "100%", background: "var(--brand)", transition: "width .3s" }} />
      </div>
      <p>
        <strong>{job.percent}%</strong> {rotation ? t("enc.blobs.withCurrentKey") : t("enc.blobs.ofEncrypted")} · {t("enc.blobs.reviewed", { processed: job.processed, total: job.total })}
        {job.encrypted > 0 && ` · ${t("enc.blobs.encryptedNow", { count: job.encrypted })}`}
        {job.rewrapped > 0 && ` · ${t("enc.blobs.rewrapped", { count: job.rewrapped })}`}
        {job.errors > 0 && ` · ${t("enc.blobs.errors", { count: job.errors })}`}
      </p>
      {job.last_error && job.errors > 0 && <p className="form-error">{t("enc.blobs.lastError", { error: job.last_error })}</p>}
      <p className="adm-hint">
        {t("enc.blobs.hint")}
        {job.finished_at && ` ${t("enc.blobs.lastPass", { date: when(job.finished_at) })}`}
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
                toast(t("enc.blobs.recheckStarted"));
                onChanged();
              } catch (e) {
                toast(errMsg(e));
              } finally {
                setBusy(false);
              }
            }}
          >
            <RotateCw size={16} /> {t("enc.blobs.recheck")}
          </button>
        </div>
      )}
    </section>
  );
}

function BackupsCard({ b, onChanged }: { b: Enabled["backups"]; onChanged: () => void }) {
  const t = useT();
  const to = useOpsT();
  const toast = useToast();
  const [s, setS] = useState<Schedule>({ ...b.schedule, destination: b.schedule.destination ?? "s3" });
  // The chosen destination is usable: the S3/R2 bucket exists or the server has RUSTMAIL_BACKUP_DIR.
  const ready = s.destination === "local" ? b.local_dir !== null : b.s3_configured;
  const [busy, setBusy] = useState<null | "save" | "run">(null);
  const [err, setErr] = useState<string | null>(null);
  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy("save");
    setErr(null);
    try {
      const r = await encApi.saveBackups(s);
      setS(r.schedule);
      toast(t("enc.backups.saved"));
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
      toast(t("enc.backups.started"));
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
        <h2 id="enc-backups">{t("enc.backups.title")}</h2>
        <StatusChip tone={b.schedule.enabled ? "ok" : "muted"}>{b.schedule.enabled ? t("enc.backups.scheduled") : t("enc.backups.notScheduled")}</StatusChip>
      </div>
      <p className="adm-hint">{t.rich("enc.backups.hint", { code: (c) => <code>{c}</code> })}</p>
      <form onSubmit={save} noValidate>
        <label className="field">
          <span>{to("bak.destination")}</span>
          <select value={s.destination} onChange={(e) => setS({ ...s, destination: e.target.value === "local" ? "local" : "s3" })}>
            <option value="s3">{to("bak.dest.s3")}</option>
            <option value="local">{to("bak.dest.local")}</option>
          </select>
        </label>
        {s.destination === "s3" && !b.s3_configured && (
          <div className="adm-banner info">
            <AlertTriangle size={18} />
            <span>{t("enc.backups.needS3")}</span>
          </div>
        )}
        {s.destination === "local" &&
          (b.local_dir ? (
            <p className="adm-hint">{to.rich("bak.localDir", { dir: b.local_dir, code: (c) => <code className="adm-break">{c}</code> })}</p>
          ) : (
            <div className="adm-banner info">
              <AlertTriangle size={18} />
              <span>{to.rich("bak.needLocal", { code: (c) => <code>{c}</code> })}</span>
            </div>
          ))}
        <label className="adm-check">
          <input type="checkbox" checked={s.enabled} disabled={!ready} onChange={(e) => setS({ ...s, enabled: e.target.checked })} />
          <span className="adm-check-text">
            <strong>{t("enc.backups.auto")}</strong>
          </span>
        </label>
        <div className="adm-grid-2">
          <label className="field">
            <span>{t("enc.backups.interval")}</span>
            <input type="number" min={1} max={168} value={s.interval_hours} onChange={(e) => setS({ ...s, interval_hours: parseInt(e.target.value, 10) || 24 })} />
          </label>
          <label className="field">
            <span>{t("enc.backups.retention")}</span>
            <input type="number" min={1} max={365} value={s.retention} onChange={(e) => setS({ ...s, retention: parseInt(e.target.value, 10) || 7 })} />
          </label>
        </div>
        <label className="adm-check small">
          <input type="checkbox" checked={s.include_blobs} onChange={(e) => setS({ ...s, include_blobs: e.target.checked })} />
          <span>{t("enc.backups.includeBlobs")}</span>
        </label>
        {err && <p className="form-error">{err}</p>}
        <div className="adm-form-actions">
          <button type="button" className="btn text" disabled={!ready || s.destination !== b.schedule.destination || busy !== null} onClick={() => void run()}>
            {t("enc.backups.runNow")}
          </button>
          <button type="submit" className="btn primary" disabled={busy !== null}>
            {t("action.save")}
          </button>
        </div>
      </form>
      {b.last && (
        <p className={b.last.ok ? "muted small" : "form-error"}>
          {b.last.ok
            ? b.last.detail?.size
              ? t("enc.backups.lastOkSize", { date: when(b.last.at), size: formatBytes(b.last.detail.size) })
              : t("enc.backups.lastOk", { date: when(b.last.at) })
            : t("enc.backups.lastError", { date: when(b.last.at), error: b.last.error ?? "" })}
        </p>
      )}
      {b.items.length > 0 && (
        <div className="adm-table-wrap">
          <table className="adm-table">
            <thead>
              <tr>
                <th>{t("enc.backups.date")}</th>
                <th>{t("enc.backups.size")}</th>
                <th>{t("enc.backups.object")}</th>
              </tr>
            </thead>
            <tbody>
              {b.items.map((i) => (
                <tr key={`${i.location}:${i.key}`}>
                  <td>{when(i.created_at)}</td>
                  <td>{formatBytes(i.size)}</td>
                  <td>
                    <span className="muted small">{i.location === "local" ? to("bak.location.local") : to("bak.location.s3")}</span> <code className="adm-break">{i.key}</code>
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
