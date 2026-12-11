// Admin → Storage: where Drive stores files (disk or S3-compatible),
// default quota, versions, deduplication and per-user usage with custom quotas.
import { useEffect, useState, type ChangeEvent, type FormEvent } from "react";
import { CheckCircle2, HardDrive, Info, Pencil, XCircle } from "lucide-react";
import { useToast } from "../lib/toast";
import { Dialog } from "../lib/ui";
import { ErrorBox, Loading, PageHead, RefreshButton, StatusChip, useApi, usePageTitle } from "../admin/common";
import { driveApi, errText, type S3Input, type StorageSettings, type UsageRow } from "./driveApi";
import { humanSize } from "./fileTypes";
import { useT } from "./i18n";
import "./drive.css";

const GB = 1024 ** 3;

/** "10" (GB) ⇄ bytes; empty = no limit. */
const toGb = (b: number | null) => (b === null ? "" : String(Math.round((b / GB) * 100) / 100));
const fromGb = (s: string): number | null => {
  const v = parseFloat(s.replace(",", "."));
  return s.trim() === "" || !Number.isFinite(v) ? null : Math.max(0, Math.round(v * GB));
};

export function DriveAdminPage() {
  const t = useT();
  usePageTitle(t("admin.title"));
  const settings = useApi(() => driveApi.adminStorage(), []);
  const usage = useApi(() => driveApi.adminUsage(), []);
  return (
    <>
      <PageHead
        title={t("admin.title")}
        subtitle={t("admin.subtitle")}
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
  const t = useT();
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
      toast(t("admin.saved"));
    } catch (x) {
      setErr(errText(x));
    } finally {
      setBusy(null);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="drv-storage">
      <div className="adm-card-head">
        <h2 id="drv-storage">{t("admin.where")}</h2>
        <StatusChip tone="ok">{settings.backend === "s3" ? t("admin.s3") : t("admin.disk")}</StatusChip>
      </div>
      <form onSubmit={save} noValidate>
        <div className="adm-radios drv-adm-backends" role="radiogroup" aria-labelledby="drv-storage">
          <label className={`adm-radio${backend === "local" ? " on" : ""}`}>
            <input type="radio" name="drv-backend" checked={backend === "local"} onChange={() => setBackend("local")} />
            <HardDrive size={24} className="drv-adm-ic" />
            <span>
              <strong>{t("admin.disk")}</strong>
              <span className="muted small">{t("admin.diskHint")}</span>
            </span>
          </label>
          <label className={`adm-radio${backend === "s3" ? " on" : ""}`}>
            <input type="radio" name="drv-backend" checked={backend === "s3"} onChange={() => setBackend("s3")} />
            <span className="drv-adm-s3" aria-hidden="true">
              S3
            </span>
            <span>
              <strong>{t("admin.s3Title")}</strong>
              <span className="muted small">{t("admin.s3Hint")}</span>
            </span>
          </label>
        </div>
        {backend === "s3" && (
          <>
            <div className="adm-banner info">
              <Info size={18} />
              <span>{t.rich("admin.r2Help", { code: (chunk) => <code>{chunk}</code> })}</span>
            </div>
            <div className="adm-grid-2">
              <label className="field">
                <span>{t("admin.endpoint")}</span>
                <input value={s3.endpoint} onChange={set("endpoint")} placeholder="https://s3.eu-west-1.amazonaws.com" autoCapitalize="none" spellCheck={false} inputMode="url" />
              </label>
              <label className="field">
                <span>{t("admin.region")}</span>
                <input value={s3.region} onChange={set("region")} placeholder="auto" autoCapitalize="none" spellCheck={false} />
              </label>
              <label className="field">
                <span>{t("admin.bucket")}</span>
                <input value={s3.bucket} onChange={set("bucket")} autoCapitalize="none" spellCheck={false} />
              </label>
              <label className="field">
                <span>{t("admin.prefix")}</span>
                <input value={s3.prefix} onChange={set("prefix")} placeholder="rustmail/" autoCapitalize="none" spellCheck={false} />
              </label>
              <label className="field">
                <span>{t("admin.accessKey")}</span>
                <input value={s3.access_key} onChange={set("access_key")} autoCapitalize="none" autoComplete="off" spellCheck={false} />
              </label>
              <label className="field">
                <span>{t("admin.secretKey")}</span>
                <input
                  type="password"
                  value={s3.secret_key}
                  onChange={set("secret_key")}
                  autoComplete="new-password"
                  placeholder={settings.s3?.has_secret ? t("admin.secretSaved") : ""}
                />
              </label>
            </div>
            <label className="drv-check">
              <input type="checkbox" checked={s3.path_style} onChange={set("path_style")} />
              <span>
                {t("admin.pathStyle")} <span className="muted small">{t("admin.pathStyleHint")}</span>
              </span>
            </label>
            {test && (
              <div className={`adm-banner ${test.ok ? "drv-ok" : "danger"}`} role="status">
                {test.ok ? <CheckCircle2 size={18} /> : <XCircle size={18} />}
                <span>{test.ok ? t("admin.testOk") : t("admin.testFailed", { error: test.error ?? "" })}</span>
              </div>
            )}
            <p className="adm-hint">{t("admin.oldStore")}</p>
          </>
        )}
        <h3 className="drv-adm-h">{t("admin.limits")}</h3>
        <div className="adm-grid-2">
          <label className="field">
            <span>{t("admin.quota")}</span>
            <input value={quota} onChange={(e) => setQuota(e.target.value)} inputMode="decimal" placeholder={t("admin.noLimit")} />
            <span className="adm-hint">{t("admin.quotaHint")}</span>
          </label>
          <label className="field">
            <span>{t("admin.versions")}</span>
            <input value={versions} onChange={(e) => setVersions(e.target.value)} inputMode="numeric" />
          </label>
        </div>
        <label className="drv-check">
          <input type="checkbox" checked={dedupe} onChange={(e) => setDedupe(e.target.checked)} />
          <span>
            {t("admin.dedupe")} <span className="muted small">{t("admin.dedupeHint")}</span>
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
              {busy === "test" ? t("admin.testing") : t("admin.test")}
            </button>
          )}
          <button type="submit" className="btn primary" disabled={busy !== null}>
            {busy === "save" ? t("action.saving") : t("action.save")}
          </button>
        </div>
      </form>
    </section>
  );
}

function UsageCard({ data, onChanged }: { data: { users: UsageRow[]; total: number; stored: number; default_quota_bytes: number | null }; onChanged: () => void }) {
  const t = useT();
  const [edit, setEdit] = useState<UsageRow | null>(null);
  return (
    <section className="adm-card" aria-labelledby="drv-usage">
      <div className="adm-card-head">
        <h2 id="drv-usage">{t("admin.usage")}</h2>
      </div>
      <p className="adm-hint">
        {data.stored !== data.total ? t("admin.totalDeduped", { total: humanSize(data.total), stored: humanSize(data.stored) }) : t("admin.total", { total: humanSize(data.total) })}
      </p>
      <div className="adm-table-wrap">
        <table className="adm-table drv-adm-table">
          <thead>
            <tr>
              <th>{t("admin.person")}</th>
              <th>{t("admin.files")}</th>
              <th>{t("admin.used")}</th>
              <th>{t("admin.quotaCol")}</th>
              <th aria-label={t("word.actions")} />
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
                    {u.quota === null ? t("admin.noLimit") : humanSize(u.quota)}
                    {u.custom_quota && <div className="muted small">{t("admin.custom")}</div>}
                  </td>
                  <td>
                    <button type="button" className="btn text small" onClick={() => setEdit(u)} aria-label={t("admin.changeQuota", { email: u.email })}>
                      <Pencil size={14} /> {t("admin.quotaButton")}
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
  const t = useT();
  const toast = useToast();
  const [mode, setMode] = useState<"default" | "custom">(row.custom_quota ? "custom" : "default");
  const [gb, setGb] = useState(row.custom_quota ? toGb(row.quota) : "");
  const [busy, setBusy] = useState(false);
  const save = async () => {
    setBusy(true);
    try {
      await driveApi.adminSetQuota(row.id, mode === "custom" ? fromGb(gb) : null, mode === "default");
      toast(t("admin.quotaSaved"));
      onSaved();
    } catch (e) {
      toast(errText(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={t("admin.quotaOf", { name: row.name || row.email })}
      onClose={onClose}
      width={440}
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
      <div className="drv-quota-opts">
        <label className="drv-check">
          <input type="radio" name="q" checked={mode === "default"} onChange={() => setMode("default")} />
          <span>{t("admin.orgQuota", { quota: defaultQuota === null ? t("admin.noLimitLower") : humanSize(defaultQuota) })}</span>
        </label>
        <label className="drv-check">
          <input type="radio" name="q" checked={mode === "custom"} onChange={() => setMode("custom")} />
          <span>{t("admin.customQuota")}</span>
        </label>
        {mode === "custom" && (
          <label className="field">
            <span>{t("admin.gb")}</span>
            <input value={gb} onChange={(e) => setGb(e.target.value)} inputMode="decimal" autoFocus />
          </label>
        )}
        <p className="muted small">{t("admin.nowUses", { used: humanSize(row.used) })}</p>
      </div>
    </Dialog>
  );
}
