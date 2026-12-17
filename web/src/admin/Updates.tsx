// Admin → Overview: new version notice, "Update now" and its settings. The server
// downloads the new version and restarts with it: no Docker, no set-up.
import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowUpCircle, CheckCircle2, Circle, RefreshCw, XCircle } from "lucide-react";
import { api, type UpdateRun, type UpdateStatus } from "../api";
import { Dialog } from "../lib/ui";
import { DEFAULT_SOURCE_URL } from "../lib/about";
import { formatDate, formatDateTime } from "../lib/i18n";
import { errMsg, useApi } from "./common";
import { useT } from "./updates.i18n";

const HOW_TO = `${DEFAULT_SOURCE_URL}/blob/main/docs/backups-and-upgrades.md#upgrading`;

const POLL_MS = 3000;

export type Updates = {
  status: UpdateStatus | null;
  busy: boolean;
  error: string | null;
  check: () => void;
  setEnabled: (on: boolean) => void;
  install: () => void;
  setAuto: (on: boolean) => void;
  dialog: boolean;
  setDialog: (open: boolean) => void;
};

const running = (r: UpdateRun | null | undefined) => r?.stage === "backup" || r?.stage === "downloading" || r?.stage === "restarting";

export function useUpdates(): Updates {
  const t = useT();
  const { data } = useApi(() => api.adminUpdates());
  const [changed, setChanged] = useState<UpdateStatus | null>(null);
  const [dialog, setDialog] = useState(false);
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
  const status = changed ?? data;
  const active = running(status?.run);
  const wasActive = useRef(false);
  useEffect(() => {
    // The new version brings a new web app too: reload to run it.
    if (wasActive.current && status?.run?.stage === "done") location.reload();
    wasActive.current = active;
  }, [active, status?.run?.stage]);
  useEffect(() => {
    if (!active) return;
    // The server stops answering while it restarts: errors are expected, it just asks again.
    const timer = setInterval(() => void api.adminUpdates().then(setChanged, () => {}), POLL_MS);
    return () => clearInterval(timer);
  }, [active]);
  return {
    status,
    busy,
    error,
    check: () => void run(api.adminCheckUpdates),
    setEnabled: (on) => void run(() => api.adminSetUpdates(on)),
    install: () => void run(api.adminInstallUpdate),
    setAuto: (on) => void run(() => api.adminSetAutoUpdate(on)),
    dialog,
    setDialog,
  };
}

export function UpdateBanner({ status, open }: { status: UpdateStatus; open: () => void }) {
  const t = useT();
  if (!status.available || !status.latest) return null;
  return (
    <div className="adm-banner warn" role="status">
      <ArrowUpCircle size={18} />
      <span className="grow">
        <strong>{t("updates.available", { version: status.latest.version })}</strong> {t("updates.using", { current: status.current })} {!status.can_install && t("updates.backup")}
      </span>
      <a href={status.latest.url} target="_blank" rel="noopener noreferrer" className="btn text small">
        {t("updates.notes")}
      </a>
      {status.can_install ? (
        <button type="button" className="btn primary small" onClick={open}>
          {running(status.run) ? t("updates.running") : t("updates.now")}
        </button>
      ) : (
        <a href={HOW_TO} target="_blank" rel="noopener noreferrer" className="btn outline small">
          {t("updates.howTo")}
        </a>
      )}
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

function Step({ state, children }: { state: "done" | "now" | "todo" | "failed"; children: string }) {
  const icon = {
    done: <CheckCircle2 size={18} className="upd-ok" />,
    now: <RefreshCw size={18} className="upd-spin" />,
    todo: <Circle size={18} className="muted" />,
    failed: <XCircle size={18} className="upd-bad" />,
  }[state];
  return (
    <li className={state === "todo" ? "muted" : undefined} aria-current={state === "now" ? "step" : undefined}>
      {icon} {children}
    </li>
  );
}

const STEPS = ["backup", "downloading", "restarting"] as const;
const FAILED_AT = { backup: 0, interrupted: 0, download: 1, start: 2 } as const;

export function RunProgress({ run }: { run: UpdateRun }) {
  const t = useT();
  const { stage, reason } = run;
  const labels = [t("updates.stepBackup"), t("updates.stepDownload"), t("updates.stepInstall")];
  const at = stage === "done" ? STEPS.length : stage === "failed" ? Math.max(FAILED_AT[reason ?? "backup"], run.backup ? 1 : 0) : STEPS.indexOf(stage);
  return (
    <>
      <ol className="upd-steps" role="status">
        {labels.map((label, i) => (
          <Step key={label} state={i < at ? "done" : i > at ? "todo" : stage === "failed" ? "failed" : "now"}>
            {label}
          </Step>
        ))}
        {stage === "done" && <Step state="done">{t("updates.stepDone", { version: run.to })}</Step>}
      </ol>
      {stage === "failed" && reason && (
        <p className="form-error" role="alert">
          {t(`updates.r.${reason}`)} {run.detail && <span className="upd-detail">({run.detail})</span>}
        </p>
      )}
      {running(run) && <p className="adm-hint">{t("updates.keepOpen")}</p>}
      {run.backup && <p className="adm-hint">{t("updates.backupAt", { file: run.backup })}</p>}
    </>
  );
}

export function UpdateDialog({ status: s, busy, error, install, dialog, setDialog }: Updates) {
  const t = useT();
  const close = useCallback(() => setDialog(false), [setDialog]);
  if (!dialog || !s?.latest) return null;
  // A run from an earlier version says nothing about this one.
  const run = s.run?.to === s.latest.version || running(s.run) ? s.run : null;
  const version = run?.to ?? s.latest.version;
  return (
    <Dialog
      title={t("updates.installTitle", { version })}
      onClose={close}
      footer={
        <>
          <button type="button" className="btn text" onClick={close}>
            {t("action.close")}
          </button>
          {run?.stage === "done" ? (
            <button type="button" className="btn primary" onClick={() => location.reload()}>
              {t("updates.reload")}
            </button>
          ) : (
            !running(run) && (
              <button type="button" className="btn primary" onClick={install} disabled={busy}>
                {busy ? t("updates.starting") : run ? t("updates.retry") : t("updates.start")}
              </button>
            )
          )}
        </>
      }
    >
      {run ? (
        <RunProgress run={run} />
      ) : (
        <>
          <p>{t("updates.installLead")}</p>
          <p className="muted">{t("updates.installDown")}</p>
        </>
      )}
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
    </Dialog>
  );
}

export function UpdateCard({ status: s, busy, error, check, setEnabled, setAuto, dialog }: Updates) {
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
      {s.enabled && s.can_install && (
        <>
          <label className="adm-check">
            <input type="checkbox" checked={s.auto} disabled={busy} onChange={(e) => setAuto(e.target.checked)} />
            <span>{t("updates.auto")}</span>
          </label>
          <p className="adm-hint">{t("updates.autoHint")}</p>
        </>
      )}
      {error && !dialog && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}
