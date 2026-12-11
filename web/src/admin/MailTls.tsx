// Administración → Cifrado: certificado del MX (archivos o Let's Encrypt), STARTTLS, DANE e informes TLS-RPT.
// En la ficha de cada dominio: MTA-STS (apagado / probando / exigir) y sus registros DNS.
import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { AlertTriangle, Cloud, KeyRound, Lock, LockOpen, RefreshCw, ShieldCheck } from "lucide-react";
import { fullDate, isEmail, listDate } from "../lib/format";
import { useToast } from "../lib/toast";
import { ConfirmDialog, CopyButton, ErrorBox, Loading, PageHead, StatusChip, errMsg, useApi, usePageTitle, type ChipTone } from "./common";
import {
  mailTlsApi,
  type AcmeChallenge,
  type DomainMailTls,
  type MailTlsOverview,
  type MtaStsMode,
  type TlsReports,
  type TlsStep,
} from "./mailTlsApi";
import "./mailTls.css";

const CHALLENGES: { id: AcmeChallenge; name: string; text: string }[] = [
  {
    id: "auto",
    name: "Automático",
    text: "Por DNS si Cloudflare está conectado y gestiona la zona del servidor; si no, por HTTP.",
  },
  {
    id: "http-01",
    name: "HTTP (puerto 80)",
    text: "Let's Encrypt visita http://<servidor>/.well-known/acme-challenge/. El nombre del servidor debe llegar a RustMail por el puerto 80.",
  },
  {
    id: "dns-01",
    name: "DNS por Cloudflare",
    text: "RustMail publica un registro TXT temporal en Cloudflare. No necesita el puerto 80.",
  },
];

function CertTone(o: MailTlsOverview): { tone: ChipTone; text: string } {
  if (!o.cert) return { tone: "bad", text: "Sin certificado" };
  if (o.cert.days_left < 0) return { tone: "bad", text: "Caducado" };
  if (o.cert.trusted_problem) return { tone: "warn", text: "Solo cifrado oportunista" };
  if (o.cert.days_left <= 14) return { tone: "warn", text: `Caduca en ${o.cert.days_left} días` };
  return { tone: "ok", text: "Válido" };
}

export function MailTlsPage() {
  usePageTitle("Cifrado");
  const { data, setData, error, loading, reload } = useApi(() => mailTlsApi.overview());
  const reports = useApi(() => mailTlsApi.reports());

  // Mientras hay una solicitud en curso, se refresca el estado cada pocos segundos.
  const running = data?.acme.status.running ?? false;
  useEffect(() => {
    if (!running) return;
    const t = window.setInterval(() => {
      mailTlsApi.overview().then(setData).catch(() => undefined);
    }, 3000);
    return () => window.clearInterval(t);
  }, [running, setData]);

  return (
    <>
      <PageHead
        title="Cifrado del correo entrante"
        subtitle="Certificado del servidor de correo, STARTTLS, MTA-STS, DANE e informes de los remitentes."
      />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && (
        <>
          <CertificateCard data={data} />
          <AcmeCard data={data} onData={setData} />
          <DaneCard data={data} onData={setData} />
        </>
      )}
      <ReportsCard reports={reports.data} error={reports.error} loading={reports.loading} onReload={() => void reports.reload()} />
    </>
  );
}

function CertificateCard({ data }: { data: MailTlsOverview }) {
  const tone = CertTone(data);
  const c = data.cert;
  return (
    <section className="adm-card" aria-labelledby="mtls-cert">
      <div className="adm-card-head">
        <h2 id="mtls-cert">Certificado del servidor de correo</h2>
        <StatusChip tone={tone.tone}>{tone.text}</StatusChip>
      </div>
      <div className={`mtls-starttls ${data.starttls ? "on" : "off"}`}>
        {data.starttls ? <Lock size={18} aria-hidden /> : <LockOpen size={18} aria-hidden />}
        <p>
          {data.starttls ? (
            <>
              <strong>STARTTLS activo.</strong> Los servidores que te envían correo pueden cifrar la conexión. El correo en claro se sigue
              aceptando, como en cualquier MX.
            </>
          ) : (
            <>
              <strong>Sin STARTTLS.</strong> El correo llega sin cifrar hasta tu servidor. Configura un certificado abajo (Let&apos;s Encrypt) o
              con <code>RUSTMAIL_TLS_CERT</code> y <code>RUSTMAIL_TLS_KEY</code>.
            </>
          )}
        </p>
      </div>
      <dl className="adm-dl">
        <dt>Nombre del servidor (MX)</dt>
        <dd className="adm-mono">{data.hostname}</dd>
        <dt>SMTP de entrada</dt>
        <dd className="adm-mono">
          {data.smtp_addr}
          {data.implicit_tls_addr && <span className="muted"> · TLS implícito en {data.implicit_tls_addr}</span>}
        </dd>
        {c && (
          <>
            <dt>Cubre</dt>
            <dd className="adm-mono">{c.names.join(", ")}</dd>
            <dt>Emisor</dt>
            <dd>
              {c.issuer || "—"}
              {c.self_signed && <span className="muted"> (autofirmado)</span>}
              {c.staging && <span className="muted"> (entorno de pruebas)</span>}
            </dd>
            <dt>Válido hasta</dt>
            <dd>
              {fullDate(c.not_after)} · {c.days_left >= 0 ? `quedan ${c.days_left} días` : "caducado"}
            </dd>
            <dt>Origen</dt>
            <dd>{c.source === "acme" ? "Let's Encrypt (automático)" : "Archivos PEM configurados"}</dd>
          </>
        )}
        {data.files && (
          <>
            <dt>Archivos</dt>
            <dd className="adm-mono">
              {data.files.cert} · {data.files.key}
              <span className="muted"> (se releen cada {data.files.reload_secs} s si cambian)</span>
            </dd>
          </>
        )}
      </dl>
      {data.files?.error && (
        <div className="adm-banner warn mtls-banner">
          <AlertTriangle size={18} aria-hidden />
          <p>No se pudieron cargar los archivos; se sigue usando el certificado anterior: {data.files.error}</p>
        </div>
      )}
      {c?.trusted_problem && (
        <p className="adm-hint">
          Con este certificado el cifrado funciona, pero los remitentes que exigen MTA-STS o DANE no lo aceptarían: {c.trusted_problem}.
        </p>
      )}
    </section>
  );
}

function AcmeCard({ data, onData }: { data: MailTlsOverview; onData: (d: MailTlsOverview) => void }) {
  const toast = useToast();
  const a = data.acme;
  const [enabled, setEnabled] = useState(a.settings.enabled);
  const [email, setEmail] = useState(a.settings.email);
  const [staging, setStaging] = useState(a.settings.staging);
  const [challenge, setChallenge] = useState<AcmeChallenge>(a.settings.challenge);
  const [busy, setBusy] = useState<"save" | "renew" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const key = JSON.stringify(a.settings);
  useEffect(() => {
    setEnabled(a.settings.enabled);
    setEmail(a.settings.email);
    setStaging(a.settings.staging);
    setChallenge(a.settings.challenge);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  const dirty =
    enabled !== a.settings.enabled || email.trim() !== a.settings.email || staging !== a.settings.staging || challenge !== a.settings.challenge;
  const emailOk = email.trim() === "" || isEmail(email.trim());

  const save = async () => {
    setBusy("save");
    setError(null);
    try {
      onData(await mailTlsApi.saveAcme({ enabled, email: email.trim(), staging, challenge }));
      toast(enabled ? "Certificado automático activado. RustMail lo pedirá en unos segundos." : "Ajustes guardados.");
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(null);
    }
  };
  const renew = async () => {
    setBusy("renew");
    setError(null);
    try {
      onData(await mailTlsApi.renew());
      toast("Solicitud enviada a Let's Encrypt.");
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(null);
    }
  };

  if (!a.available) {
    return (
      <section className="adm-card" aria-labelledby="mtls-acme">
        <h2 id="mtls-acme">Certificado automático (Let&apos;s Encrypt)</h2>
        <p className="muted adm-lead">
          Este servidor usa un certificado configurado por archivos (<code>RUSTMAIL_TLS_CERT</code>), así que la renovación automática está
          desactivada. Quita esas variables para que RustMail gestione el certificado.
        </p>
      </section>
    );
  }

  const st = a.status;
  return (
    <section className="adm-card" aria-labelledby="mtls-acme">
      <div className="adm-card-head">
        <h2 id="mtls-acme">Certificado automático (Let&apos;s Encrypt)</h2>
        {a.settings.enabled && (
          <StatusChip tone={st.running ? "info" : st.last_error ? "bad" : data.cert?.source === "acme" ? "ok" : "warn"}>
            {st.running ? "Solicitando…" : st.last_error ? "Error" : data.cert?.source === "acme" ? "Activo" : "Pendiente"}
          </StatusChip>
        )}
      </div>
      <p className="muted adm-lead">
        RustMail pide gratis un certificado para <span className="adm-mono">{data.hostname}</span> y lo renueva solo {a.renew_before_days} días
        antes de que caduque, sin reiniciar nada.
      </p>
      {a.name_problem && (
        <div className="adm-banner warn mtls-banner">
          <AlertTriangle size={18} aria-hidden />
          <p>No se puede pedir un certificado público: {a.name_problem}.</p>
        </div>
      )}
      <label className="adm-check">
        <input type="checkbox" checked={enabled} onChange={(e) => setEnabled(e.target.checked)} />
        <span className="adm-check-text">
          <strong>Pedir y renovar el certificado automáticamente</strong>
          <span className="muted">Al activarlo aceptas las condiciones de uso de Let&apos;s Encrypt.</span>
        </span>
      </label>
      <label className="field">
        <span>Correo de contacto (opcional)</span>
        <input
          type="email"
          value={email}
          onChange={(e) => setEmail(e.target.value)}
          placeholder="admin@tuempresa.com"
          autoCapitalize="none"
          spellCheck={false}
        />
        {!emailOk && <small className="form-error">Escribe un correo válido o déjalo vacío.</small>}
      </label>
      <fieldset className="mtls-fieldset">
        <legend>Cómo demuestra RustMail que el nombre es suyo</legend>
        <div className="adm-radios" role="radiogroup">
          {CHALLENGES.map((c) => (
            <label key={c.id} className={`adm-radio${challenge === c.id ? " on" : ""}`}>
              <input type="radio" name="mtls-challenge" checked={challenge === c.id} onChange={() => setChallenge(c.id)} />
              <span>
                <strong>
                  {c.name}
                  {c.id === "dns-01" && !data.cloudflare_connected && <span className="muted"> · Cloudflare no conectado</span>}
                </strong>
                <span className="muted">{c.text}</span>
              </span>
            </label>
          ))}
        </div>
      </fieldset>
      <label className="adm-check small">
        <input type="checkbox" checked={staging} onChange={(e) => setStaging(e.target.checked)} />
        Usar el entorno de pruebas de Let&apos;s Encrypt (staging): sin límites, pero el certificado no lo aceptan los remitentes
      </label>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <div className="adm-form-actions">
        <button type="button" className="btn primary" disabled={busy !== null || !dirty || !emailOk} onClick={() => void save()}>
          {busy === "save" ? "Guardando…" : "Guardar"}
        </button>
        {a.settings.enabled && (
          <button type="button" className="btn outline" disabled={busy !== null || st.running || dirty} onClick={() => void renew()}>
            <RefreshCw size={16} className={st.running ? "adm-spin" : undefined} /> {st.running ? "Solicitando…" : "Renovar ahora"}
          </button>
        )}
      </div>
      {a.settings.enabled && (
        <dl className="adm-dl mtls-status">
          <dt>Directorio</dt>
          <dd className="adm-mono">{a.directory}</dd>
          <dt>Último intento</dt>
          <dd>
            {st.last_attempt_at ? fullDate(st.last_attempt_at) : "Ninguno todavía"}
            {st.last_method && <span className="muted"> · {st.last_method === "dns-01" ? "por DNS" : "por HTTP"}</span>}
          </dd>
          <dt>Última renovación correcta</dt>
          <dd>{st.last_success_at ? fullDate(st.last_success_at) : "—"}</dd>
          {st.next_check_at && !st.running && (
            <>
              <dt>Próxima comprobación</dt>
              <dd>{listDate(st.next_check_at)}</dd>
            </>
          )}
        </dl>
      )}
      {a.settings.enabled && st.last_error && (
        <div className="adm-banner warn mtls-banner" role="status">
          <AlertTriangle size={18} aria-hidden />
          <div>
            <p>
              <strong>Error en la última renovación{st.failures > 1 ? ` (${st.failures} seguidos)` : ""}:</strong>
            </p>
            <p className="mtls-error">{st.last_error}</p>
            <p className="muted">RustMail lo reintentará solo, cada vez más espaciado (de 1 hora a 1 día).</p>
          </div>
        </div>
      )}
    </section>
  );
}

function DaneCard({ data, onData }: { data: MailTlsOverview; onData: (d: MailTlsOverview) => void }) {
  const toast = useToast();
  const [rotating, setRotating] = useState(false);
  const d = data.dane;
  const ownMx = data.inbound_mode === "smtp";
  return (
    <section className="adm-card" aria-labelledby="mtls-dane">
      <div className="adm-card-head">
        <h2 id="mtls-dane">DANE (registro TLSA)</h2>
        <StatusChip tone="muted">Opcional</StatusChip>
      </div>
      <p className="muted adm-lead">
        Si el DNS de tus dominios tiene <strong>DNSSEC</strong>, publica este registro: los remitentes que usan DANE comprobarán la clave del
        certificado de tu servidor y no aceptarán uno falso. Sin DNSSEC no sirve (y no hace daño). RustMail conserva la misma clave al renovar,
        así que el registro no cambia cada 60 días.
      </p>
      {!ownMx && <p className="adm-hint">Con la recepción por Cloudflare Email Routing el MX es de Cloudflare: DANE no depende de RustMail.</p>}
      {ownMx && !d.current && <p className="adm-hint">Aparecerá en cuanto haya un certificado.</p>}
      {ownMx && d.current && (
        <div className="mtls-records">
          <TlsaRow label="Clave actual" name={d.name} value={d.current} />
          {d.next && <TlsaRow label="Clave siguiente (publícala ya, junto a la actual)" name={d.name} value={d.next} />}
        </div>
      )}
      <p className="adm-hint">
        Para cambiar de clave sin cortes: publica el TLSA de la clave siguiente, espera a que caduque la caché del DNS (al menos dos veces su
        TTL) y entonces rota. Cuando la nueva clave esté en uso, borra el TLSA antiguo.
      </p>
      {ownMx && data.cert?.source === "acme" && data.acme.settings.enabled && (
        <div className="adm-form-actions">
          <button type="button" className="btn outline" onClick={() => setRotating(true)} disabled={data.acme.rotation_pending || data.acme.status.running}>
            <KeyRound size={16} /> {data.acme.rotation_pending ? "Rotación pendiente…" : "Rotar a la clave siguiente"}
          </button>
        </div>
      )}
      {rotating && (
        <ConfirmDialog
          title="Rotar la clave del certificado"
          confirmLabel="Rotar ahora"
          danger
          onClose={() => setRotating(false)}
          onConfirm={async () => {
            onData(await mailTlsApi.rotateKey());
            toast("Pidiendo un certificado con la clave siguiente.");
          }}
        >
          <p>RustMail pedirá ya un certificado nuevo con la clave siguiente y preparará otra clave siguiente.</p>
          <p className="adm-hint danger">
            Si usas DANE y el TLSA de la clave siguiente no está publicado desde hace un tiempo, los remitentes con DANE dejarán de entregarte
            correo.
          </p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function TlsaRow({ label, name, value }: { label: string; name: string; value: string }) {
  return (
    <div className="mtls-record">
      <span className="mtls-record-label">{label}</span>
      <div className="mtls-record-body">
        <span className="adm-kind">TLSA</span>
        <div className="adm-code">
          <code>{name}</code>
          <CopyButton text={name} label={`Copiar nombre ${name}`} />
        </div>
        <div className="adm-code">
          <code className="mtls-break">{value}</code>
          <CopyButton text={value} label="Copiar valor TLSA" />
        </div>
      </div>
    </div>
  );
}

function ReportsCard({ reports, error, loading, onReload }: { reports: TlsReports | null; error: string | null; loading: boolean; onReload: () => void }) {
  return (
    <section className="adm-card" aria-labelledby="mtls-rpt">
      <div className="adm-card-head">
        <h2 id="mtls-rpt">Informes de cifrado (TLS-RPT)</h2>
        <button type="button" className="btn outline" onClick={onReload} disabled={loading}>
          <RefreshCw size={16} className={loading ? "adm-spin" : undefined} /> Actualizar
        </button>
      </div>
      <p className="muted adm-lead">
        Los grandes proveedores de correo mandan cada día un resumen de las conexiones cifradas con tu servidor a{" "}
        <span className="adm-mono">tlsrpt@&lt;tu dominio&gt;</span> (registro <code>_smtp._tls</code>). RustMail los lee y los resume aquí:
        últimos 30 días.
      </p>
      {error && <ErrorBox error={error} onRetry={onReload} />}
      {!reports && loading && <Loading />}
      {reports && reports.orgs.length === 0 && (
        <p className="muted">
          Aún no ha llegado ningún informe. Publica el registro TLS-RPT desde la ficha de cada <Link to="/admin/domains">dominio</Link>; los
          primeros suelen llegar al día siguiente.
        </p>
      )}
      {reports && reports.orgs.length > 0 && (
        <div className="adm-table-wrap flush">
          <table className="adm-table">
            <thead>
              <tr>
                <th>Remitente</th>
                <th className="num">Informes</th>
                <th className="num">Cifradas</th>
                <th className="num">Fallidas</th>
                <th>Fallos más comunes</th>
                <th>Último</th>
              </tr>
            </thead>
            <tbody>
              {reports.orgs.map((o) => (
                <tr key={o.org}>
                  <td className="adm-td-main">{o.org}</td>
                  <td className="num" data-label="Informes">
                    {o.reports}
                  </td>
                  <td className="num" data-label="Cifradas">
                    {o.success}
                  </td>
                  <td className="num" data-label="Fallidas">
                    {o.failure > 0 ? <StatusChip tone="bad">{o.failure}</StatusChip> : 0}
                  </td>
                  <td data-label="Fallos" className="adm-td-wrap">
                    {o.failure_types.length === 0 ? (
                      <span className="muted">—</span>
                    ) : (
                      o.failure_types.slice(0, 3).map(([t, n]) => (
                        <span key={t} className="mtls-fail">
                          <code>{t}</code> ×{n}
                        </span>
                      ))
                    )}
                  </td>
                  <td data-label="Último">{listDate(o.last_end)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}

// ---------- Ficha del dominio: MTA-STS ----------

const MODES: { id: MtaStsMode; name: string; text: string }[] = [
  { id: "off", name: "Apagado", text: "No se publica política. Los remitentes cifran si pueden, pero un atacante podría forzar el envío en claro." },
  {
    id: "testing",
    name: "Probando",
    text: "Los remitentes comprueban el cifrado y el certificado y te informan de los fallos (TLS-RPT), pero entregan igualmente.",
  },
  {
    id: "enforce",
    name: "Exigir",
    text: "Los remitentes compatibles solo entregan por TLS con un certificado válido para tu MX. Actívalo tras unos días en «Probando» sin fallos.",
  },
];

const MAX_AGES: [number, string][] = [
  [86400, "1 día"],
  [604800, "1 semana"],
  [2592000, "30 días"],
  [31557600, "1 año"],
];

export function DomainMailTlsPanel({ domainId, onChanged }: { domainId: string; onChanged?: () => void }) {
  const toast = useToast();
  const { data, setData, error, loading, reload } = useApi(() => mailTlsApi.domain(domainId), [domainId]);
  const [mode, setMode] = useState<MtaStsMode>("off");
  const [maxAge, setMaxAge] = useState(86400);
  const [busy, setBusy] = useState<"save" | "cf" | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [steps, setSteps] = useState<TlsStep[] | null>(null);
  useEffect(() => {
    if (!data) return;
    setMode(data.mode);
    setMaxAge(data.max_age);
  }, [data]);

  if (error) return <ErrorBox error={error} onRetry={() => void reload()} />;
  if (!data) return loading ? <Loading /> : null;

  const pickMode = (m: MtaStsMode) => {
    setMode(m);
    // Al cambiar de modo se propone su max_age habitual.
    if (m !== data.mode) setMaxAge(m === "enforce" ? 604800 : 86400);
  };
  const dirty = mode !== data.mode || (mode !== "off" && maxAge !== data.max_age);
  const save = async () => {
    setBusy("save");
    setFormError(null);
    try {
      const r: DomainMailTls = await mailTlsApi.setDomain(domainId, mode, maxAge);
      setData(r);
      onChanged?.();
      toast(mode === "off" ? "MTA-STS apagado." : `MTA-STS en modo «${MODES.find((m) => m.id === mode)?.name}». Actualiza el registro _mta-sts.`);
    } catch (err) {
      setFormError(errMsg(err));
    } finally {
      setBusy(null);
    }
  };
  const publish = async () => {
    setBusy("cf");
    setSteps(null);
    try {
      const r = await mailTlsApi.publishCloudflare(domainId);
      setSteps(r.steps);
      toast(r.ok ? "Registros publicados en Cloudflare." : r.error ?? "No se pudo completar.");
      onChanged?.();
    } catch (err) {
      toast(errMsg(err));
    } finally {
      setBusy(null);
    }
  };
  const ages = MAX_AGES.some(([v]) => v === maxAge) ? MAX_AGES : [...MAX_AGES, [maxAge, `${maxAge} s`] as [number, string]];
  const served = data.served;

  return (
    <section className="adm-card" aria-labelledby="mtls-domain">
      <div className="adm-card-head">
        <h2 id="mtls-domain">
          <ShieldCheck size={20} aria-hidden className="mtls-h-icon" /> Cifrado de la entrada (MTA-STS)
        </h2>
        <StatusChip tone={data.mode === "enforce" ? "ok" : data.mode === "testing" ? "info" : "muted"}>
          {MODES.find((m) => m.id === data.mode)?.name}
        </StatusChip>
      </div>
      <p className="muted adm-lead">
        MTA-STS pide a los servidores que te envían correo que usen siempre TLS con un certificado válido. Revisa el estado del certificado en{" "}
        <Link to="/admin/tls">Administración → Cifrado</Link>.
      </p>
      <div className="adm-radios" role="radiogroup" aria-labelledby="mtls-domain">
        {MODES.map((m) => {
          const blocked = m.id === "enforce" && data.enforce_problem !== null && data.mode !== "enforce";
          return (
            <label key={m.id} className={`adm-radio${mode === m.id ? " on" : ""}${blocked ? " mtls-disabled" : ""}`}>
              <input type="radio" name={`mtls-mode-${domainId}`} checked={mode === m.id} disabled={blocked} onChange={() => pickMode(m.id)} />
              <span>
                <strong>{m.name}</strong>
                <span className="muted">{m.text}</span>
                {blocked && <span className="mtls-blocked">{data.enforce_problem}</span>}
              </span>
            </label>
          );
        })}
      </div>
      {mode !== "off" && (
        <label className="field mtls-maxage">
          <span>Tiempo que los remitentes recuerdan la política (max_age)</span>
          <select value={maxAge} onChange={(e) => setMaxAge(Number(e.target.value))}>
            {ages.map(([v, label]) => (
              <option key={v} value={v}>
                {label}
              </option>
            ))}
          </select>
        </label>
      )}
      {formError && (
        <p className="form-error" role="alert">
          {formError}
        </p>
      )}
      <div className="adm-form-actions">
        <button type="button" className="btn primary" disabled={busy !== null || !dirty} onClick={() => void save()}>
          {busy === "save" ? "Guardando…" : "Guardar"}
        </button>
      </div>

      {served?.retire_until && (
        <div className="adm-banner warn mtls-banner">
          <AlertTriangle size={18} aria-hidden />
          <p>
            Retirando la política: RustMail sirve <code>mode: none</code> hasta el {fullDate(served.retire_until)}. Mantén los registros hasta
            entonces y después bórralos.
          </p>
        </div>
      )}

      {(served || data.mode !== "off") && (
        <div className="adm-subsection">
          <h3>Registros DNS</h3>
          <p className="adm-hint">
            Añádelos en el DNS de {data.domain}. El <code>id</code> del TXT cambia cada vez que cambias la política: actualízalo para que los
            remitentes la vuelvan a leer. La política se sirve en{" "}
            <a href={data.policy_url} target="_blank" rel="noreferrer" className="adm-mono mtls-break">
              {data.policy_url}
            </a>
            {" "}(tu proxy o Cloudflare deben dar HTTPS a ese nombre).
          </p>
          <div className="mtls-records">
            {data.records.map((r) => (
              <div key={`${r.kind}-${r.host}`} className="mtls-record">
                <div className="mtls-record-body">
                  <span className="adm-kind">{r.kind}</span>
                  <div className="adm-code">
                    <code>{r.host}</code>
                    <CopyButton text={r.host} label={`Copiar nombre ${r.host}`} />
                  </div>
                  <div className="adm-code">
                    <code className="mtls-break">{r.value}</code>
                    <CopyButton text={r.value} label="Copiar valor" />
                  </div>
                </div>
              </div>
            ))}
          </div>
          {served && (
            <details className="mtls-policy">
              <summary>Ver la política publicada</summary>
              <pre>{served.text}</pre>
            </details>
          )}
          <p className="adm-hint">
            Los informes TLS-RPT llegan a <span className="adm-mono">{data.tlsrpt_address}</span>: no hace falta crear ese buzón.
          </p>
          {data.cloudflare_connected && (
            <div className="adm-form-actions">
              <button type="button" className="btn outline" disabled={busy !== null} onClick={() => void publish()}>
                <Cloud size={16} /> {busy === "cf" ? "Publicando…" : "Publicar en Cloudflare"}
              </button>
            </div>
          )}
          {steps && (
            <ul className="mtls-steps">
              {steps.map((s, i) => (
                <li key={i} className={`mtls-step ${s.status}`}>
                  <StatusChip tone={s.status === "ok" ? "ok" : s.status === "skip" ? "muted" : s.status === "warn" ? "warn" : "bad"}>
                    {s.status === "ok" ? "Hecho" : s.status === "skip" ? "Ya estaba" : s.status === "warn" ? "Aviso" : "Error"}
                  </StatusChip>
                  <span>{s.detail}</span>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </section>
  );
}
