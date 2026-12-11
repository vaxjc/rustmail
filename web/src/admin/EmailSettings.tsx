import { useEffect, useMemo, useState, type FormEvent } from "react";
import { AlertTriangle, CheckCircle2, Eye, EyeOff, Info, RefreshCw, Send } from "lucide-react";
import { api, type AdminSettings, type InboundMode, type RelayInput, type RelaySecurity } from "../api";
import { useAuth } from "../lib/auth";
import { isEmail } from "../lib/format";
import { useToast } from "../lib/toast";
import { IconButton } from "../lib/ui";
import { CodeValue, ConfirmDialog, CopyButton, ErrorBox, Loading, PageHead, StatusChip, errMsg, useApi, usePageTitle } from "./common";

type ProviderId = "ses" | "cloudflare" | "resend" | "postmark" | "mailgun" | "brevo" | "sendgrid" | "zeptomail" | "zoho" | "rustmail" | "other";
type Provider = { id: ProviderId; name: string; host?: string; port?: number; security?: RelaySecurity; username?: string };

const PROVIDERS: Provider[] = [
  { id: "ses", name: "Amazon SES", port: 465, security: "tls" },
  { id: "cloudflare", name: "Cloudflare Email Service", host: "smtp.mx.cloudflare.net", port: 465, security: "tls", username: "api_token" },
  { id: "resend", name: "Resend", host: "smtp.resend.com", port: 465, security: "tls", username: "resend" },
  { id: "postmark", name: "Postmark", host: "smtp.postmarkapp.com", port: 587, security: "starttls" },
  { id: "mailgun", name: "Mailgun", host: "smtp.mailgun.org", port: 587, security: "starttls" },
  { id: "brevo", name: "Brevo", host: "smtp-relay.brevo.com", port: 587, security: "starttls" },
  { id: "sendgrid", name: "SendGrid", host: "smtp.sendgrid.net", port: 465, security: "tls", username: "apikey" },
  { id: "zeptomail", name: "Zoho ZeptoMail", host: "smtp.zeptomail.com", port: 587, security: "starttls", username: "emailapikey" },
  { id: "zoho", name: "Zoho Mail", host: "smtp.zoho.com", port: 465, security: "tls" },
  { id: "rustmail", name: "Servidor RustMail propio", port: 587, security: "starttls" },
  { id: "other", name: "Otro" },
];

const SES_REGIONS: [string, string][] = [
  ["us-east-1", "EE. UU. Este (Norte de Virginia)"],
  ["us-east-2", "EE. UU. Este (Ohio)"],
  ["us-west-1", "EE. UU. Oeste (Norte de California)"],
  ["us-west-2", "EE. UU. Oeste (Oregón)"],
  ["ca-central-1", "Canadá (Central)"],
  ["sa-east-1", "Sudamérica (São Paulo)"],
  ["mx-central-1", "México (Central)"],
  ["eu-west-1", "Europa (Irlanda)"],
  ["eu-west-2", "Europa (Londres)"],
  ["eu-west-3", "Europa (París)"],
  ["eu-central-1", "Europa (Fráncfort)"],
  ["eu-south-1", "Europa (Milán)"],
  ["eu-south-2", "Europa (España)"],
  ["eu-north-1", "Europa (Estocolmo)"],
  ["ap-south-1", "Asia Pacífico (Bombay)"],
  ["ap-northeast-1", "Asia Pacífico (Tokio)"],
  ["ap-northeast-2", "Asia Pacífico (Seúl)"],
  ["ap-southeast-1", "Asia Pacífico (Singapur)"],
  ["ap-southeast-2", "Asia Pacífico (Sídney)"],
  ["me-central-1", "Oriente Medio (EAU)"],
  ["af-south-1", "África (Ciudad del Cabo)"],
];
const sesHost = (region: string) => `email-smtp.${region}.amazonaws.com`;

function detectProvider(host: string): { provider: ProviderId; region: string } {
  const h = host.trim().toLowerCase();
  const m = h.match(/^email-smtp\.([a-z0-9-]+)\.amazonaws\.com$/);
  if (m) return { provider: "ses", region: m[1] };
  const p = PROVIDERS.find((x) => x.host && x.host === h);
  return { provider: p?.id ?? "other", region: "eu-west-1" };
}

export function EmailSettingsPage() {
  usePageTitle("Envío y recepción");
  const { data, setData, error, loading, reload } = useApi(() => api.adminSettings());

  return (
    <>
      <PageHead title="Envío y recepción" subtitle="Cómo sale el correo hacia Internet y cómo llega a este servidor." />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && (
        <>
          <RelaySection settings={data} onSettings={setData} />
          <InboundSection settings={data} onSettings={setData} />
          <MeetSection settings={data} onSettings={setData} />
          <section className="adm-card" aria-labelledby="es-info">
            <h2 id="es-info">Datos del servidor</h2>
            <p className="adm-hint">Se configuran con variables de entorno al arrancar el servidor; aquí solo se muestran.</p>
            <dl className="adm-dl">
              <dt>Nombre del servidor</dt>
              <dd className="adm-mono">{data.hostname}</dd>
              <dt>URL pública</dt>
              <dd className="adm-mono">{data.base_url}</dd>
              <dt>SMTP de entrada</dt>
              <dd className="adm-mono">{data.smtp_addr}</dd>
              <dt>Tamaño máximo por mensaje</dt>
              <dd>{data.max_message_mb} MB</dd>
            </dl>
          </section>
        </>
      )}
    </>
  );
}

type SectionProps = { settings: AdminSettings; onSettings: (s: AdminSettings) => void };

function RelaySection({ settings, onSettings }: SectionProps) {
  const toast = useToast();
  const { user } = useAuth();
  const relay = settings.relay;
  // Clave estable: guardar otras secciones no debe reiniciar este formulario.
  const relayKey = JSON.stringify(relay);
  const initial = useMemo(() => {
    const d = detectProvider(relay?.host ?? "");
    return {
      provider: d.provider,
      region: d.region,
      host: relay?.host ?? "",
      port: relay ? String(relay.port) : "",
      security: relay?.security ?? ("tls" as RelaySecurity),
      username: relay?.username ?? "",
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [relayKey]);

  const [provider, setProvider] = useState<ProviderId>(initial.provider);
  const [region, setRegion] = useState(initial.region);
  const [host, setHost] = useState(initial.host);
  const [port, setPort] = useState(initial.port);
  const [security, setSecurity] = useState<RelaySecurity>(initial.security);
  const [username, setUsername] = useState(initial.username);
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [removing, setRemoving] = useState(false);

  // Al guardar (o quitar) se vuelve a partir de lo que devuelve el servidor.
  useEffect(() => {
    setProvider(initial.provider);
    setRegion(initial.region);
    setHost(initial.host);
    setPort(initial.port);
    setSecurity(initial.security);
    setUsername(initial.username);
    setPassword("");
  }, [initial]);

  const applyTemplate = (id: ProviderId, reg = region) => {
    setProvider(id);
    const p = PROVIDERS.find((x) => x.id === id)!;
    if (id === "ses") setHost(sesHost(reg));
    else if (p.host) setHost(p.host);
    if (p.port) setPort(String(p.port));
    if (p.security) setSecurity(p.security);
    // Solo cambia el usuario si estaba vacío o era el de otra plantilla.
    const templateUsers = PROVIDERS.map((x) => x.username).filter(Boolean);
    if (p.username && (!username || templateUsers.includes(username))) setUsername(p.username);
    else if (!p.username && templateUsers.includes(username)) setUsername("");
  };

  const dirty =
    host !== initial.host || port !== initial.port || security !== initial.security || username !== initial.username || password !== "";

  const save = async (e: FormEvent) => {
    e.preventDefault();
    const portN = Number(port);
    if (!host.trim()) return setError("Escribe el servidor (host).");
    if (!Number.isInteger(portN) || portN < 1 || portN > 65535) return setError("El puerto debe ser un número entre 1 y 65535.");
    setBusy(true);
    setError(null);
    const body: RelayInput = { host: host.trim(), port: portN, username: username.trim(), security };
    if (password) body.password = password;
    try {
      const s = await api.adminUpdateSettings({ relay: body });
      onSettings(s);
      toast("Servidor de envío guardado.");
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="es-relay">
      <div className="adm-card-head">
        <h2 id="es-relay">Servidor de envío (SMTP de salida)</h2>
        {relay ? <StatusChip tone="ok">Configurado</StatusChip> : <StatusChip tone="warn">Sin configurar</StatusChip>}
      </div>
      <p className="muted adm-lead">
        Para que tus mensajes lleguen a buzones de fuera (y no acaben en spam), RustMail los entrega a través de un servicio de envío
        profesional. Sin él, solo funciona el correo entre cuentas de este servidor.
      </p>
      {settings.relay_source === "env" && (
        <div className="adm-banner info">
          <Info size={18} />
          <span>
            La configuración actual viene de la variable de entorno <code>RUSTMAIL_RELAY_URL</code>. Si guardas aquí, esta configuración
            tendrá prioridad sobre la variable.
          </span>
        </div>
      )}

      <form onSubmit={save} noValidate>
        <div className="adm-grid-2">
          <label className="field">
            <span>Proveedor</span>
            <select value={provider} onChange={(e) => applyTemplate(e.target.value as ProviderId)}>
              {PROVIDERS.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>
          {provider === "ses" && (
            <label className="field">
              <span>Región de SES</span>
              <select
                value={region}
                onChange={(e) => {
                  setRegion(e.target.value);
                  setHost(sesHost(e.target.value));
                }}
              >
                {SES_REGIONS.some(([r]) => r === region) ? null : <option value={region}>{region}</option>}
                {SES_REGIONS.map(([r, n]) => (
                  <option key={r} value={r}>
                    {n} — {r}
                  </option>
                ))}
              </select>
            </label>
          )}
        </div>

        {provider === "ses" && (
          <div className="adm-banner info adm-help">
            <Info size={18} />
            <ul>
              <li>
                Usa las <strong>credenciales SMTP</strong> que genera la consola de SES (apartado «SMTP settings»), no las claves de acceso IAM.
              </li>
              <li>Verifica tu dominio en SES (identidades) para poder enviar desde él.</li>
              <li>Solicita salir del modo «sandbox»; mientras tanto, solo puedes enviar a direcciones verificadas.</li>
            </ul>
          </div>
        )}
        {provider === "cloudflare" && (
          <p className="adm-hint">
            Usuario «api_token» y, como contraseña, un token de API de Cloudflare con el permiso «Email Sending: Edit». El dominio debe estar
            dado de alta en Email Service (Cloudflare publica sus registros SPF y DKIM). Servicio en beta.
          </p>
        )}
        {provider === "resend" && <p className="adm-hint">Usuario «resend» y, como contraseña, una API key de Resend.</p>}
        {provider === "zeptomail" && (
          <p className="adm-hint">
            Usuario «emailapikey» y, como contraseña, el token SMTP de tu Mail Agent en ZeptoMail. Es el servicio de Zoho pensado para
            enviar desde aplicaciones. Si tu cuenta está en la UE o la India, usa smtp.zeptomail.eu o smtp.zeptomail.in.
          </p>
        )}
        {provider === "zoho" && (
          <div className="adm-banner warn">
            Zoho Mail es un buzón, no un servicio de envío: solo deja enviar como la cuenta con la que te autenticas (y sus alias), con
            límites diarios bajos. Con varios usuarios en RustMail, los correos de los demás se rechazarán. Para eso usa Zoho ZeptoMail.
            Usuario: tu dirección completa de Zoho; contraseña: una contraseña de aplicación. Región UE: smtp.zoho.eu.
          </div>
        )}
        {provider === "rustmail" && (
          <p className="adm-hint">
            Tu servidor de envío dedicado (RustMail instalada con el papel «Servidor de envío»). Usuario y contraseña: los de una credencial
            creada en ese servidor (Modo de envío → Credenciales).
          </p>
        )}
        {provider === "sendgrid" && <p className="adm-hint">Usuario «apikey» y, como contraseña, una API key de SendGrid.</p>}

        <div className="adm-grid-host">
          <label className="field">
            <span>Servidor (host)</span>
            <input value={host} onChange={(e) => setHost(e.target.value)} autoCapitalize="none" autoComplete="off" spellCheck={false} placeholder="smtp.proveedor.com" />
          </label>
          <label className="field">
            <span>Puerto</span>
            <input value={port} onChange={(e) => setPort(e.target.value.replace(/\D/g, ""))} inputMode="numeric" placeholder="587" maxLength={5} />
          </label>
        </div>
        <label className="field">
          <span>Seguridad</span>
          <select value={security} onChange={(e) => setSecurity(e.target.value as RelaySecurity)}>
            <option value="tls">TLS (normalmente puerto 465)</option>
            <option value="starttls">STARTTLS (normalmente puerto 587)</option>
            <option value="none">Ninguna (no recomendado)</option>
          </select>
        </label>
        <div className="adm-grid-2">
          <label className="field">
            <span>Usuario</span>
            <input value={username} onChange={(e) => setUsername(e.target.value)} autoCapitalize="none" autoComplete="off" spellCheck={false} />
          </label>
          <label className="field">
            <span>Contraseña</span>
            <input
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              autoComplete="new-password"
              placeholder={relay?.has_password ? "•••••• (sin cambios)" : ""}
            />
          </label>
        </div>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="adm-form-actions">
          {relay && settings.relay_source === "settings" && (
            <button type="button" className="btn text danger" onClick={() => setRemoving(true)} disabled={busy}>
              Quitar
            </button>
          )}
          <button className="btn primary" disabled={busy || !dirty}>
            {busy ? "Guardando…" : "Guardar"}
          </button>
        </div>
      </form>

      <RelayTest configured={!!relay} dirty={dirty} defaultTo={user?.email ?? ""} />

      {removing && (
        <ConfirmDialog
          title="Quitar servidor de envío"
          confirmLabel="Quitar"
          danger
          onClose={() => setRemoving(false)}
          onConfirm={async () => {
            const s = await api.adminUpdateSettings({ relay: null });
            onSettings(s);
            toast(s.relay ? "Configuración quitada; se usa la de la variable de entorno." : "Servidor de envío quitado.");
          }}
        >
          <p>Se borrará la configuración guardada. Sin servidor de envío, los mensajes a direcciones de fuera se quedarán en la cola.</p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function RelayTest({ configured, dirty, defaultTo }: { configured: boolean; dirty: boolean; defaultTo: string }) {
  const toast = useToast();
  const [to, setTo] = useState(defaultTo);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ ok: true } | { ok: false; error: string } | null>(null);

  const run = async (e: FormEvent) => {
    e.preventDefault();
    if (!isEmail(to)) return setResult({ ok: false, error: "Escribe una dirección de correo válida." });
    setBusy(true);
    setResult(null);
    try {
      await api.adminRelayTest(to.trim());
      setResult({ ok: true });
      toast(`Correo de prueba enviado a ${to.trim()}.`);
    } catch (err) {
      setResult({ ok: false, error: errMsg(err, "El envío ha fallado") });
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className="adm-subsection" onSubmit={run} noValidate>
      <h3>Probar el envío</h3>
      <p className="adm-hint">
        Envía un mensaje de prueba con la configuración guardada.
        {dirty && <strong> Tienes cambios sin guardar: guárdalos antes de probar.</strong>}
      </p>
      <div className="adm-inline adm-wrap">
        <label className="field grow adm-no-mb">
          <span>Enviar a</span>
          <input type="email" value={to} onChange={(e) => setTo(e.target.value)} autoCapitalize="none" spellCheck={false} />
        </label>
        <button className="btn outline adm-align-end" disabled={busy || !configured || !to.trim()}>
          <Send size={16} /> {busy ? "Enviando…" : "Enviar correo de prueba"}
        </button>
      </div>
      {!configured && <p className="adm-hint">Guarda primero un servidor de envío.</p>}
      {result?.ok && (
        <p className="adm-result ok" role="status">
          <CheckCircle2 size={18} /> El servidor aceptó el mensaje. Revisa la bandeja de entrada (y la carpeta de spam) del destinatario.
        </p>
      )}
      {result && !result.ok && (
        <div className="adm-result bad" role="alert">
          <span className="adm-inline-icon">
            <AlertTriangle size={18} /> No se pudo enviar. Respuesta del servidor:
          </span>
          <pre className="adm-pre">{result.error}</pre>
        </div>
      )}
    </form>
  );
}

function InboundSection({ settings, onSettings }: SectionProps) {
  const toast = useToast();
  const [mode, setMode] = useState<InboundMode>(settings.inbound_mode);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [showSecret, setShowSecret] = useState(false);
  const [rotating, setRotating] = useState(false);
  useEffect(() => setMode(settings.inbound_mode), [settings.inbound_mode]);

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      const s = await api.adminUpdateSettings({ inbound_mode: mode });
      onSettings(s);
      toast("Modo de recepción guardado.");
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };

  const secret = settings.inbound_secret;
  const masked = secret ? "•".repeat(Math.min(32, Math.max(12, secret.length))) : "(sin generar)";

  return (
    <section className="adm-card" aria-labelledby="es-inbound">
      <h2 id="es-inbound">Recepción</h2>
      <p className="muted adm-lead">Por dónde llega a este servidor el correo que te envían desde Internet.</p>
      <div className="adm-radios" role="radiogroup" aria-labelledby="es-inbound">
        <label className={`adm-radio${mode === "smtp" ? " on" : ""}`}>
          <input type="radio" name="inbound" value="smtp" checked={mode === "smtp"} onChange={() => setMode("smtp")} />
          <span>
            <strong>SMTP directo</strong>
            <span className="muted">
              RustMail recibe el correo él mismo en el puerto 25 ({settings.smtp_addr}). Los registros MX de tus dominios apuntan a{" "}
              <span className="adm-mono">{settings.hostname}</span>. Tu proveedor de hosting tiene que permitir conexiones entrantes al
              puerto 25.
            </span>
          </span>
        </label>
        <label className={`adm-radio${mode === "cloudflare" ? " on" : ""}`}>
          <input type="radio" name="inbound" value="cloudflare" checked={mode === "cloudflare"} onChange={() => setMode("cloudflare")} />
          <span>
            <strong>Cloudflare Email Routing</strong>
            <span className="muted">
              Cloudflare recibe el correo de tus dominios y un pequeño Worker lo reenvía a RustMail por HTTPS. Útil si tu servidor no puede
              abrir el puerto 25. Los registros MX los gestiona Cloudflare.
            </span>
          </span>
        </label>
      </div>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <div className="adm-form-actions">
        <button type="button" className="btn primary" onClick={() => void save()} disabled={busy || mode === settings.inbound_mode}>
          {busy ? "Guardando…" : "Guardar"}
        </button>
      </div>

      {mode === "cloudflare" && (
        <div className="adm-subsection">
          <h3>Datos para el Worker de Cloudflare</h3>
          <p className="adm-hint">
            Tienes el Worker listo para desplegar en la carpeta <code>deploy/cloudflare/</code> del repositorio, con instrucciones. Configúralo
            con estos dos valores:
          </p>
          <div className="field">
            <span>URL de entrada</span>
            <CodeValue value={settings.inbound_url} copyLabel="Copiar URL de entrada" />
          </div>
          <div className="field">
            <span>Secreto compartido</span>
            <div className="adm-code">
              <code>{showSecret ? secret || "(sin generar)" : masked}</code>
              <IconButton label={showSecret ? "Ocultar secreto" : "Mostrar secreto"} onClick={() => setShowSecret((v) => !v)}>
                {showSecret ? <EyeOff size={18} /> : <Eye size={18} />}
              </IconButton>
              {secret && <CopyButton text={secret} label="Copiar secreto" />}
            </div>
          </div>
          <button type="button" className="btn outline" onClick={() => setRotating(true)}>
            <RefreshCw size={16} /> Generar nuevo secreto
          </button>
        </div>
      )}

      {rotating && (
        <ConfirmDialog
          title="Generar nuevo secreto"
          confirmLabel="Generar"
          danger
          onClose={() => setRotating(false)}
          onConfirm={async () => {
            const r = await api.adminRotateInboundSecret();
            onSettings({ ...settings, inbound_secret: r.inbound_secret });
            setShowSecret(true);
            toast("Nuevo secreto generado. Actualízalo en el Worker de Cloudflare.");
          }}
        >
          <p>
            El secreto actual dejará de funcionar de inmediato. Hasta que pongas el nuevo en el Worker de Cloudflare,{" "}
            <strong>el correo entrante será rechazado</strong>.
          </p>
        </ConfirmDialog>
      )}
    </section>
  );
}

const ICE_EXAMPLE = `[
  { "urls": "stun:stun.tudominio.com:3478" },
  { "urls": ["turn:turn.tudominio.com:3478"], "username": "usuario", "credential": "secreto" }
]`;

function validateIce(text: string): { value: object[] } | { error: string } {
  let v: unknown;
  try {
    v = JSON.parse(text);
  } catch (e) {
    return { error: `JSON no válido: ${errMsg(e, "revisa comas y comillas")}` };
  }
  if (!Array.isArray(v)) return { error: "Debe ser una lista entre corchetes: [ … ]." };
  for (let i = 0; i < v.length; i++) {
    const s: unknown = v[i];
    if (!s || typeof s !== "object" || Array.isArray(s)) return { error: `El elemento ${i + 1} debe ser un objeto { … }.` };
    const urls = (s as { urls?: unknown }).urls;
    const okUrls =
      (typeof urls === "string" && urls.trim() !== "") ||
      (Array.isArray(urls) && urls.length > 0 && urls.every((u) => typeof u === "string" && u.trim() !== ""));
    if (!okUrls) return { error: `El elemento ${i + 1} necesita "urls" (texto o lista de textos).` };
  }
  return { value: v as object[] };
}

function MeetSection({ settings, onSettings }: SectionProps) {
  const toast = useToast();
  const iceKey = JSON.stringify(settings.ice_servers ?? []);
  const original = useMemo(() => JSON.stringify(JSON.parse(iceKey), null, 2), [iceKey]);
  const [text, setText] = useState(original);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => setText(original), [original]);
  const check = validateIce(text);
  const invalid = "error" in check ? check.error : null;

  const save = async () => {
    if ("error" in check) return;
    setBusy(true);
    setError(null);
    try {
      const s = await api.adminUpdateSettings({ ice_servers: check.value });
      onSettings(s);
      toast("Servidores de reuniones guardados.");
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="es-meet">
      <h2 id="es-meet">Reuniones</h2>
      <p className="muted adm-lead">
        Servidores STUN/TURN que usan las videollamadas para conectar a personas detrás de routers y cortafuegos. Con una lista vacía solo
        funcionarán bien las llamadas dentro de la misma red; para llamadas por Internet conviene al menos un servidor TURN propio.
      </p>
      <label className="field">
        <span>Servidores ICE (JSON)</span>
        <textarea
          className="adm-json"
          value={text}
          onChange={(e) => setText(e.target.value)}
          rows={8}
          spellCheck={false}
          autoCapitalize="none"
          aria-invalid={!!invalid}
          aria-describedby="es-ice-help"
        />
      </label>
      <p className="adm-hint" id="es-ice-help">
        {invalid ? <span className="danger">{invalid}</span> : "Formato válido."} Ejemplo:
      </p>
      <pre className="adm-pre muted">{ICE_EXAMPLE}</pre>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <div className="adm-form-actions">
        {text !== original && (
          <button type="button" className="btn text" onClick={() => setText(original)}>
            Descartar cambios
          </button>
        )}
        <button type="button" className="btn primary" onClick={() => void save()} disabled={busy || !!invalid || text === original}>
          {busy ? "Guardando…" : "Guardar"}
        </button>
      </div>
    </section>
  );
}
