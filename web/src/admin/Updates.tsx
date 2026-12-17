// Admin → Overview: new version notice, "Update now" and its settings. RustMail only asks for the update: the
// server's update service or the panel that runs the container installs it.
import { useCallback, useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { ArrowUpCircle, CheckCircle2, Circle, RefreshCw, XCircle } from "lucide-react";
import { api, type UpdateRun, type UpdateStatus } from "../api";
import { Dialog } from "../lib/ui";
import { DEFAULT_SOURCE_URL } from "../lib/about";
import { formatDate, formatDateTime } from "../lib/i18n";
import { errMsg, useApi } from "./common";
import { useT } from "./updates.i18n";

const HOW_TO = `${DEFAULT_SOURCE_URL}/blob/main/docs/backups-and-upgrades.md#upgrading`;

const IMAGE = "ghcr.io/vaxjc/rustmail:latest";
const POLL_MS = 3000;

export type UpdateDialog = "install" | "setup" | null;
export type Updates = {
  status: UpdateStatus | null;
  busy: boolean;
  error: string | null;
  check: () => void;
  setEnabled: (on: boolean) => void;
  install: () => void;
  setWebhook: (url: string | null) => Promise<boolean>;
  dialog: UpdateDialog;
  open: (d: UpdateDialog) => void;
};

const running = (r: UpdateRun | null | undefined) => r?.stage === "backup" || r?.stage === "installing";

export function useUpdates(): Updates {
  const t = useT();
  const { data } = useApi(() => api.adminUpdates());
  const [changed, setChanged] = useState<UpdateStatus | null>(null);
  const [dialog, setDialog] = useState<UpdateDialog>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const run = async (fn: () => Promise<UpdateStatus>) => {
    setBusy(true);
    setError(null);
    try {
      setChanged(await fn());
      return true;
    } catch (e) {
      setError(errMsg(e, t("updates.saveFailed")));
      return false;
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
  const open = useCallback((d: UpdateDialog) => {
    setError(null);
    setDialog(d);
  }, []);
  return {
    status,
    busy,
    error,
    check: () => void run(api.adminCheckUpdates),
    setEnabled: (on) => void run(() => api.adminSetUpdates(on)),
    install: () => void run(api.adminInstallUpdate),
    setWebhook: (url) => run(() => api.adminSetUpdateWebhook(url)),
    dialog,
    open,
  };
}

export function UpdateBanner({ status, open }: { status: UpdateStatus; open: (d: UpdateDialog) => void }) {
  const t = useT();
  if (!status.available || !status.latest) return null;
  return (
    <div className="adm-banner warn" role="status">
      <ArrowUpCircle size={18} />
      <span className="grow">
        <strong>{t("updates.available", { version: status.latest.version })}</strong> {t("updates.using", { current: status.current })} {!status.method && t("updates.backup")}
      </span>
      <a href={status.latest.url} target="_blank" rel="noopener noreferrer" className="btn text small">
        {t("updates.notes")}
      </a>
      {status.method ? (
        <button type="button" className="btn primary small" onClick={() => open("install")}>
          {running(status.run) ? t("updates.stepInstall") : t("updates.now")}
        </button>
      ) : (
        <>
          <a href={HOW_TO} target="_blank" rel="noopener noreferrer" className="btn text small">
            {t("updates.howTo")}
          </a>
          <button type="button" className="btn outline small" onClick={() => open("setup")}>
            {t("updates.setUp")}
          </button>
        </>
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

export function RunProgress({ run }: { run: UpdateRun }) {
  const t = useT();
  const { stage, reason } = run;
  const backedUp = run.backup !== null;
  return (
    <>
      <ol className="upd-steps" role="status">
        <Step state={backedUp ? "done" : stage === "failed" ? "failed" : "now"}>{t("updates.stepBackup")}</Step>
        <Step state={stage === "done" ? "done" : !backedUp ? "todo" : stage === "failed" ? "failed" : "now"}>{t("updates.stepInstall")}</Step>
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

function InstallDialog({ status: s, busy, error, install, open }: Updates) {
  const t = useT();
  const close = useCallback(() => open(null), [open]);
  if (!s?.latest) return null;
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

function SetupDialog({ status: s, busy, error, setWebhook, open }: Updates) {
  const t = useT();
  const [url, setUrl] = useState("");
  const close = useCallback(() => open(null), [open]);
  const b = (c: ReactNode) => <strong>{c}</strong>;
  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (await setWebhook(url.trim())) close();
  };
  return (
    <Dialog
      title={t("updates.setupTitle")}
      onClose={close}
      width={560}
      footer={
        <>
          {s?.method === "webhook" && (
            <button type="button" className="btn text danger" disabled={busy} onClick={() => void setWebhook(null).then((ok) => ok && close())}>
              {t("updates.remove")}
            </button>
          )}
          <button type="submit" form="upd-webhook" className="btn primary" disabled={busy || !url.trim()}>
            {t("updates.save")}
          </button>
        </>
      }
    >
      <p>{t("updates.setupLead")}</p>
      <ul className="upd-ways">
        <li>{t.rich("updates.setupInstaller", { b })}</li>
        <li>
          {t.rich("updates.setupPanel", { b })} {t.rich("updates.setupImage", { image: <code>{IMAGE}</code> })}
        </li>
      </ul>
      <form id="upd-webhook" onSubmit={(e) => void save(e)}>
        <label className="field">
          <span>{t("updates.webhook")}</span>
          <input type="password" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://…" autoComplete="off" spellCheck={false} />
        </label>
        <p className="adm-hint">{t("updates.webhookHint")}</p>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
      </form>
    </Dialog>
  );
}

export function UpdateDialogs(u: Updates) {
  if (u.dialog === "install") return <InstallDialog {...u} />;
  if (u.dialog === "setup") return <SetupDialog {...u} />;
  return null;
}

export function UpdateCard({ status: s, busy, error, check, setEnabled, dialog, open }: Updates) {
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
      {s.enabled && (
        <p className="upd-way">
          {t("updates.oneClick")} {s.method === "host" ? t("updates.viaHost") : s.method === "webhook" ? t("updates.viaWebhook") : t("updates.notSet")}
          {s.method !== "host" && (
            <button type="button" className="btn text small" onClick={() => open("setup")}>
              {s.method ? t("updates.change") : t("updates.setUp")}
            </button>
          )}
        </p>
      )}
      {error && !dialog && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}
