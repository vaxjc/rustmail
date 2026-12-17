// "Can this server send mail?": one line with how many things need attention; the explanations, fixes
// and DNS records to copy open in a dialog.
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { RefreshCw, ShieldCheck } from "lucide-react";
import { Dialog } from "../lib/ui";
import { CodeValue, errMsg, StatusChip, type ChipTone } from "../admin/common";
import { sendingApi, type Check, type Level, type Readiness } from "./sendingApi";
import "./sending.css";
import { useT } from "./i18n";
import { useT as useCheckT } from "./checks.i18n";
import { checkText, recordNote } from "./checkText";
import { DEFAULT_SOURCE_URL } from "../lib/about";

const GUIDE = `${DEFAULT_SOURCE_URL}/blob/main/docs/deliverability.md`;

const TONE: Record<Level, ChipTone> = { ok: "ok", warn: "warn", fail: "bad", unknown: "muted" };
const LABEL = { ok: "level.ok", warn: "level.warn", fail: "level.fail", unknown: "level.unknown" } as const satisfies Record<Level, string>;

export function LevelChip({ level }: { level: Level }) {
  const t = useT();
  return <StatusChip tone={TONE[level]}>{t(LABEL[level])}</StatusChip>;
}

/** What needs fixing, what is only worth a look, what couldn't be checked and what is fine. */
export function groupChecks(checks: Check[]) {
  const by = (l: Level) => checks.filter((c) => c.status === l);
  return { fix: by("fail"), review: by("warn"), unknown: by("unknown"), fine: by("ok") };
}

/** The result in one line: "3 things to fix · 1 to review". */
export function ReadinessSummary({ report }: { report: Readiness }) {
  const ct = useCheckT();
  const g = groupChecks(report.checks);
  if (!g.fix.length && !g.review.length && !g.unknown.length) return <StatusChip tone="ok">{ct("sum.ok")}</StatusChip>;
  return (
    <>
      {g.fix.length > 0 && <StatusChip tone="bad">{ct("sum.fix", { count: g.fix.length })}</StatusChip>}
      {g.review.length > 0 && <StatusChip tone="warn">{ct("sum.review", { count: g.review.length })}</StatusChip>}
      {g.unknown.length > 0 && <StatusChip tone="muted">{`${ct("sum.unknown")}: ${g.unknown.length}`}</StatusChip>}
    </>
  );
}

function CheckList({ checks }: { checks: Check[] }) {
  const ct = useCheckT();
  return (
    <ul className="snd-checks">
      {checks.map((c) => {
        const x = checkText(c, ct);
        return (
          <li key={c.id} className={`snd-check ${c.status}`}>
            <div className="snd-check-head">
              <strong>{x.title}</strong>
              <LevelChip level={c.status} />
            </div>
            <p>{x.detail}</p>
            {x.fix && (
              <p className="snd-fix">
                <strong>{ct("fix.label")}</strong> {x.fix}
              </p>
            )}
            {x.provider && <p className="snd-fix">{x.provider}</p>}
          </li>
        );
      })}
    </ul>
  );
}

/** Folded section; its content exists only while open, so the dialog doesn't focus something hidden. */
function Fold({ title, children }: { title: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <details className="snd-fold" open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>{title}</summary>
      {open && children}
    </details>
  );
}

export function ReadinessDetails({ report }: { report: Readiness }) {
  const t = useT();
  const ct = useCheckT();
  const g = groupChecks(report.checks);
  const pending = [...g.fix, ...g.review, ...g.unknown];
  return (
    <>
      <div className="snd-sum">
        <ReadinessSummary report={report} />
      </div>
      {pending.length > 0 && <CheckList checks={pending} />}
      {report.records.length > 0 && (
        <Fold title={t("ready.dnsTitle")}>
          <p className="adm-hint">{t("ready.dnsHint")}</p>
          <ul className="snd-records">
            {report.records.map((r, i) => (
              <li key={`${r.kind}-${r.host}-${i}`}>
                <div className="snd-rec-head">
                  <span className="snd-kind">{r.kind}</span>
                  <span className="adm-mono snd-host">{r.host}</span>
                  <LevelChip level={r.status} />
                </div>
                <CodeValue value={r.value} copyLabel={t("ready.copyValue", { kind: r.kind, host: r.host })} />
                <p className="adm-hint">{recordNote(r, ct)}</p>
              </li>
            ))}
          </ul>
        </Fold>
      )}
      {g.fine.length > 0 && (
        <Fold title={ct("sum.fine", { count: g.fine.length })}>
          <CheckList checks={g.fine} />
        </Fold>
      )}
      <p className="adm-hint snd-guide">
        <a href={GUIDE} target="_blank" rel="noreferrer">
          {ct("guide")}
        </a>
      </p>
    </>
  );
}

/**
 * `auto` checks when it appears and only shows the count; `openOnProblems` also opens the dialog if
 * something needs fixing (right after turning direct delivery on).
 */
export function ReadinessPanel({ auto = false, openOnProblems = false }: { auto?: boolean; openOnProblems?: boolean }) {
  const t = useT();
  const ct = useCheckT();
  const [report, setReport] = useState<Readiness | null>(null);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const close = useCallback(() => setOpen(false), []);

  const run = async (show: "always" | "problems" | "never") => {
    setBusy(true);
    setError(null);
    try {
      const r = await sendingApi.readiness();
      setReport(r);
      if (show === "always" || (show === "problems" && !r.ready)) setOpen(true);
    } catch (e) {
      setError(errMsg(e, t("ready.failed")));
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => {
    if (auto) void run(openOnProblems ? "problems" : "never");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [auto]);

  const icon = busy ? <RefreshCw size={16} className="snd-spin" /> : <ShieldCheck size={16} />;
  return (
    <section className="adm-card snd-ready" aria-labelledby="snd-ready-h">
      <div className="snd-ready-row">
        <h2 id="snd-ready-h">{t("ready.title")}</h2>
        <div className="snd-sum" role="status">
          {report ? <ReadinessSummary report={report} /> : !busy && !error && <span className="muted">{ct("sum.none")}</span>}
        </div>
        <button type="button" className="btn outline" onClick={() => (report ? setOpen(true) : void run("always"))} disabled={busy}>
          {(busy || !report) && icon} {busy ? t("ready.checking") : report ? ct("sum.open") : t("ready.check")}
        </button>
      </div>
      {error && !open && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      {open && report && (
        <Dialog
          title={t("ready.title")}
          onClose={close}
          width={640}
          footer={
            <>
              <button type="button" className="btn outline" onClick={() => void run("never")} disabled={busy}>
                {icon} {busy ? t("ready.checking") : t("ready.recheck")}
              </button>
              <button type="button" className="btn primary" onClick={close}>
                {t("action.close")}
              </button>
            </>
          }
        >
          {error && (
            <p className="form-error" role="alert">
              {error}
            </p>
          )}
          <ReadinessDetails report={report} />
        </Dialog>
      )}
    </section>
  );
}
