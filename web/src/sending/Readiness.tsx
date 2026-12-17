// "Can this server send mail?": checks with explanation and fix, and DNS records to copy.
import { useEffect, useState } from "react";
import { RefreshCw, ShieldCheck } from "lucide-react";
import { CodeValue, errMsg, StatusChip, type ChipTone } from "../admin/common";
import { sendingApi, type Level, type Readiness } from "./sendingApi";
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

export function ReadinessPanel({ auto = false }: { auto?: boolean }) {
  const t = useT();
  const ct = useCheckT();
  const [report, setReport] = useState<Readiness | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      setReport(await sendingApi.readiness());
    } catch (e) {
      setError(errMsg(e, t("ready.failed")));
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => {
    if (auto) void run();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [auto]);

  return (
    <section className="adm-card snd-ready" aria-labelledby="snd-ready-h">
      <div className="adm-card-head">
        <h2 id="snd-ready-h">{t("ready.title")}</h2>
        {report && (report.ready ? <StatusChip tone="ok">{t("ready.ready")}</StatusChip> : <StatusChip tone="bad">{t("ready.notReady")}</StatusChip>)}
      </div>
      <p className="muted adm-lead">
        {t("ready.lead")}
      </p>
      <div className="adm-form-actions snd-left">
        <button type="button" className="btn outline" onClick={() => void run()} disabled={busy}>
          {busy ? <RefreshCw size={16} className="snd-spin" /> : <ShieldCheck size={16} />} {busy ? t("ready.checking") : report ? t("ready.recheck") : t("ready.check")}
        </button>
      </div>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      {report && (
        <>
          <ul className="snd-checks">
            {report.checks.map((c) => {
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
          <p className="adm-hint">
            <a href={GUIDE} target="_blank" rel="noreferrer">
              {ct("guide")}
            </a>
          </p>
          {report.records.length > 0 && (
            <>
              <h3 className="snd-sub">{t("ready.dnsTitle")}</h3>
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
            </>
          )}
        </>
      )}
    </section>
  );
}
