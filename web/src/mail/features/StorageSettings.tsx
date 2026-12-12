// "Storage and import" tab of mail settings: the mailbox's usage and quota, and importing an
// mbox file in the background with its progress.
import { useEffect, useRef, useState } from "react";
import { FileUp } from "lucide-react";
import { useToast } from "../../lib/toast";
import { ErrorBox, Loading, errMsg, useApi } from "../../admin/common";
import { fullDate } from "../../lib/format";
import { getLocale } from "../../lib/i18n";
import { flattenTree, labelTree, mbox } from "../settings/mailboxApi";
import { features, fmtBytes, type MailImport, type QuotaStatus } from "./featuresApi";
import { useT } from "./features.i18n";
import "./features.css";

export function QuotaMeter({ q }: { q: QuotaStatus }) {
  const t = useT();
  const loc = getLocale();
  const pct = q.percent === null ? null : Math.min(100, q.percent);
  return (
    <div className={`mft-meter ${q.level}`}>
      <div className="mft-meter-text">
        {q.quota === null
          ? t("quota.usedNoLimit", { used: fmtBytes(q.used, loc) })
          : t("quota.used", { used: fmtBytes(q.used, loc), quota: fmtBytes(q.quota, loc), percent: Math.round(q.percent ?? 0) })}
      </div>
      {pct !== null && (
        <div
          className="mft-meter-bar"
          role="progressbar"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round(pct)}
          aria-label={t("quota.title")}
        >
          <span style={{ width: `${pct}%` }} />
        </div>
      )}
    </div>
  );
}

export function StorageSettings() {
  const t = useT();
  const quota = useApi(() => features.quota(), []);
  return (
    <div className="mset-section">
      <h2>{t("quota.title")}</h2>
      {quota.error && <ErrorBox error={quota.error} onRetry={() => void quota.reload()} />}
      {quota.loading && !quota.data ? <Loading /> : quota.data && <QuotaMeter q={quota.data} />}
      {quota.data?.level === "full" && (
        <p className="mset-note warn" role="alert">
          {t("quota.fullText")}
        </p>
      )}
      <p className="muted small">{t("quota.hint")}</p>
      <ImportSection onProgress={() => void quota.reload()} />
    </div>
  );
}

const ACTIVE = (i: MailImport) => i.status === "queued" || i.status === "running";

function ImportSection({ onProgress }: { onProgress: () => void }) {
  const t = useT();
  const toast = useToast();
  const loc = getLocale();
  const list = useApi(() => features.imports(), []);
  const labels = useApi(() => mbox.labels(), []);
  const [folder, setFolder] = useState<"inbox" | "archive">("archive");
  const [labelId, setLabelId] = useState("");
  const [uploading, setUploading] = useState(false);
  const fileRef = useRef<HTMLInputElement>(null);
  const imports = list.data?.imports ?? [];
  const active = imports.some(ACTIVE);

  // While an import runs, its progress is refreshed every 2 seconds.
  const { reload } = list;
  const progressRef = useRef(onProgress);
  progressRef.current = onProgress;
  useEffect(() => {
    if (!active) return;
    const h = window.setInterval(() => {
      void reload();
      progressRef.current();
    }, 2000);
    return () => window.clearInterval(h);
  }, [active, reload]);

  const start = async (f: File | undefined) => {
    if (!f) return;
    setUploading(true);
    try {
      await features.startImport(f, folder, labelId || null);
      toast(t("import.started"));
      void list.reload();
    } catch (e) {
      toast(errMsg(e, t("import.failedStart")));
    } finally {
      setUploading(false);
      if (fileRef.current) fileRef.current.value = "";
    }
  };

  const cancel = async (i: MailImport) => {
    try {
      await features.cancelImport(i.id);
      void list.reload();
    } catch (e) {
      toast(errMsg(e));
    }
  };

  return (
    <div className="mset-subsection">
      <h2>{t("import.title")}</h2>
      <p className="muted small">{t("import.lead")}</p>
      <div className="mft-import-form">
        <label className="field">
          <span>{t("import.folder")}</span>
          <select className="mset-select" value={folder} onChange={(e) => setFolder(e.target.value as "inbox" | "archive")}>
            <option value="archive">{t("import.folderArchive")}</option>
            <option value="inbox">{t("import.folderInbox")}</option>
          </select>
        </label>
        <label className="field">
          <span>{t("import.label")}</span>
          <select className="mset-select" value={labelId} onChange={(e) => setLabelId(e.target.value)}>
            <option value="">{t("import.noLabel")}</option>
            {flattenTree(labelTree(labels.data?.labels ?? [])).map((n) => (
              <option key={n.label.id} value={n.label.id}>
                {"  ".repeat(n.depth)}
                {n.leaf}
              </option>
            ))}
          </select>
        </label>
        <button type="button" className="btn primary" disabled={uploading || active} onClick={() => fileRef.current?.click()}>
          <FileUp size={16} /> {uploading ? t("import.uploading") : t("import.choose")}
        </button>
        <input ref={fileRef} type="file" hidden accept=".mbox,.mbx,.txt,application/mbox" onChange={(e) => void start(e.target.files?.[0])} aria-label={t("import.choose")} />
      </div>
      {active && <p className="muted small">{t("import.oneAtATime")}</p>}
      {list.error && <ErrorBox error={list.error} onRetry={() => void list.reload()} />}
      {imports.length > 0 && (
        <ul className="mset-list" aria-label={t("import.listAria")}>
          {imports.map((i) => (
            <li key={i.id} className="mset-list-row mft-import">
              <div className="mft-import-text">
                <div className="mset-ellipsis">
                  <strong>{i.filename}</strong> <span className="muted small">· {fmtBytes(i.total_bytes, loc)} · {fullDate(i.created_at)}</span>
                </div>
                {ACTIVE(i) && (
                  <div className="mft-meter-bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(i.percent)} aria-label={i.filename}>
                    <span style={{ width: `${i.percent}%` }} />
                  </div>
                )}
                <div className="muted small" role={ACTIVE(i) ? "status" : undefined}>
                  {t(`import.status.${i.status}`, { percent: Math.round(i.percent) })}
                  {" · "}
                  {t("import.counts", { imported: i.imported, duplicates: i.duplicates, failed: i.failed })}
                </div>
                {i.error && <div className="form-error small">{i.error}</div>}
              </div>
              {ACTIVE(i) && (
                <button type="button" className="btn text small" onClick={() => void cancel(i)}>
                  {t("action.cancel")}
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
