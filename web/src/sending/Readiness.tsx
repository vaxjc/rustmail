// «¿Puede este servidor enviar correo?»: comprobaciones con explicación y arreglo, y registros DNS para copiar.
import { useEffect, useState } from "react";
import { RefreshCw, ShieldCheck } from "lucide-react";
import { CodeValue, errMsg, StatusChip, type ChipTone } from "../admin/common";
import { sendingApi, type Level, type Readiness } from "./sendingApi";
import "./sending.css";

const TONE: Record<Level, ChipTone> = { ok: "ok", warn: "warn", fail: "bad", unknown: "muted" };
const LABEL: Record<Level, string> = { ok: "Bien", warn: "Revisar", fail: "Falta", unknown: "Sin comprobar" };

export function LevelChip({ level }: { level: Level }) {
  return <StatusChip tone={TONE[level]}>{LABEL[level]}</StatusChip>;
}

export function ReadinessPanel({ auto = false }: { auto?: boolean }) {
  const [report, setReport] = useState<Readiness | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      setReport(await sendingApi.readiness());
    } catch (e) {
      setError(errMsg(e, "No se pudieron hacer las comprobaciones"));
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
        <h2 id="snd-ready-h">¿Puede este servidor enviar correo?</h2>
        {report && (report.ready ? <StatusChip tone="ok">Listo</StatusChip> : <StatusChip tone="bad">Hay cosas que arreglar</StatusChip>)}
      </div>
      <p className="muted adm-lead">
        Comprueba el puerto 25 de salida, el DNS inverso (PTR), las listas negras y los registros SPF, DKIM y DMARC de tus dominios. Tarda
        unos segundos.
      </p>
      <div className="adm-form-actions snd-left">
        <button type="button" className="btn outline" onClick={() => void run()} disabled={busy}>
          {busy ? <RefreshCw size={16} className="snd-spin" /> : <ShieldCheck size={16} />} {busy ? "Comprobando…" : report ? "Volver a comprobar" : "Comprobar"}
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
            {report.checks.map((c) => (
              <li key={c.id} className={`snd-check ${c.status}`}>
                <div className="snd-check-head">
                  <strong>{c.title}</strong>
                  <LevelChip level={c.status} />
                </div>
                <p>{c.detail}</p>
                {c.fix && <p className="snd-fix">{c.fix}</p>}
              </li>
            ))}
          </ul>
          {report.records.length > 0 && (
            <>
              <h3 className="snd-sub">Registros DNS</h3>
              <p className="adm-hint">Créalos en el proveedor de tu dominio tal cual. El PTR no va en tu DNS: se pide al proveedor del servidor.</p>
              <ul className="snd-records">
                {report.records.map((r, i) => (
                  <li key={`${r.kind}-${r.host}-${i}`}>
                    <div className="snd-rec-head">
                      <span className="snd-kind">{r.kind}</span>
                      <span className="adm-mono snd-host">{r.host}</span>
                      <LevelChip level={r.status} />
                    </div>
                    <CodeValue value={r.value} copyLabel={`Copiar valor ${r.kind} de ${r.host}`} />
                    <p className="adm-hint">{r.note}</p>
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
