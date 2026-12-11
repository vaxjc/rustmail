// «¿Cómo enviará el correo a Internet?»: lo usan el asistente de instalación (paso «Envío de correo»)
// y Administración → Modo de envío. Guarda el relay en /api/admin/settings y el modo en /api/admin/sending.
import { useEffect, useState, type FormEvent } from "react";
import { CheckCircle2, Info, Send } from "lucide-react";
import { api, type AdminSettings, type RelayInput, type RelaySecurity } from "../api";
import { errMsg, Loading, ErrorBox } from "../admin/common";
import { sendingApi, type SendMode } from "./sendingApi";
import { ReadinessPanel } from "./Readiness";
import "./sending.css";

export type MethodId = "ses" | "cloudflare" | "zeptomail" | "rustmail" | "smtp" | "direct";

type Method = { id: MethodId; name: string; badge?: string; pro: string; con: string };

export const METHODS: Method[] = [
  {
    id: "ses",
    name: "Amazon SES",
    badge: "Recomendado",
    pro: "La mejor entregabilidad por muy poco dinero.",
    con: "Hay que verificar el dominio y pedir salir del «sandbox».",
  },
  {
    id: "cloudflare",
    name: "Cloudflare Email Service",
    pro: "Cómodo si tu DNS ya está en Cloudflare.",
    con: "Servicio reciente y con límites de volumen.",
  },
  {
    id: "zeptomail",
    name: "ZeptoMail",
    pro: "Buena entregabilidad para correo de aplicaciones.",
    con: "Prepago por créditos.",
  },
  {
    id: "rustmail",
    name: "Servidor RustMail propio",
    pro: "Tu propio servidor de envío dedicado (instalado con el papel «Servidor de envío»).",
    con: "Tienes que mantener esa máquina, su IP y su reputación.",
  },
  {
    id: "smtp",
    name: "Otro servidor SMTP",
    pro: "Cualquier proveedor que dé usuario y contraseña SMTP.",
    con: "Tú pones el servidor, el puerto y las credenciales.",
  },
  {
    id: "direct",
    name: "Desde este servidor (entrega directa)",
    pro: "Sin terceros ni cuotas: entrega a los servidores de destino.",
    con: "Exige puerto 25 abierto, DNS inverso (PTR) y calentar la IP poco a poco.",
  },
];

const SES_REGIONS = [
  "us-east-1",
  "us-east-2",
  "us-west-2",
  "ca-central-1",
  "sa-east-1",
  "mx-central-1",
  "eu-west-1",
  "eu-west-2",
  "eu-west-3",
  "eu-central-1",
  "eu-south-1",
  "eu-south-2",
  "eu-north-1",
  "ap-south-1",
  "ap-northeast-1",
  "ap-southeast-1",
  "ap-southeast-2",
];

function detect(mode: SendMode, relay: AdminSettings["relay"]): { method: MethodId; region: string } {
  if (mode === "direct") return { method: "direct", region: "eu-west-1" };
  const h = (relay?.host ?? "").toLowerCase();
  const m = h.match(/^email-smtp\.([a-z0-9-]+)\.amazonaws\.com$/);
  if (m) return { method: "ses", region: m[1] };
  if (h === "smtp.mx.cloudflare.net") return { method: "cloudflare", region: "eu-west-1" };
  if (h.startsWith("smtp.zeptomail.")) return { method: "zeptomail", region: "eu-west-1" };
  if (h) return { method: "smtp", region: "eu-west-1" };
  return { method: "ses", region: "eu-west-1" };
}

/** Elección del método de envío con sus credenciales, «Guardar» y «Probar». */
export function SendMethodChooser({
  adminEmail,
  onSaved,
  autoCheck = false,
}: {
  adminEmail: string;
  onSaved?: (m: MethodId) => void;
  /** Comprobar en cuanto la entrega directa esté elegida (el asistente); en Administración, con el botón. */
  autoCheck?: boolean;
}) {
  const [settings, setSettings] = useState<AdminSettings | null>(null);
  const [mode, setMode] = useState<SendMode>("relay");
  const [loadError, setLoadError] = useState<string | null>(null);
  const [method, setMethod] = useState<MethodId>("ses");
  const [saved, setSaved] = useState<MethodId | null>(null);

  const [region, setRegion] = useState("eu-west-1");
  const [host, setHost] = useState("");
  const [port, setPort] = useState("587");
  const [security, setSecurity] = useState<RelaySecurity>("starttls");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [testTo, setTestTo] = useState(adminEmail);
  const [testMsg, setTestMsg] = useState<{ ok: boolean; text: string } | null>(null);

  const load = async () => {
    try {
      const [s, st] = await Promise.all([api.adminSettings(), sendingApi.state()]);
      setSettings(s);
      setMode(st.mode);
      const d = detect(st.mode, s.relay);
      setMethod(d.method);
      setRegion(d.region);
      setSaved(st.mode === "direct" || s.relay ? d.method : null);
      if (s.relay && d.method !== "ses" && d.method !== "cloudflare" && d.method !== "zeptomail") {
        setHost(s.relay.host);
        setPort(String(s.relay.port));
        setSecurity(s.relay.security);
        setUsername(s.relay.username);
      } else if (s.relay) {
        setUsername(s.relay.username);
      }
      setLoadError(null);
    } catch (e) {
      setLoadError(errMsg(e, "No se pudo cargar la configuración de envío"));
    }
  };
  useEffect(() => {
    void load();
  }, []);

  if (loadError) return <ErrorBox error={loadError} onRetry={() => void load()} />;
  if (!settings) return <Loading />;

  const hasStoredPassword = !!settings.relay?.has_password && saved === method;

  const relayInput = (): RelayInput | string => {
    switch (method) {
      case "ses":
        if (!username.trim()) return "Escribe el usuario SMTP de SES (empieza por AKIA…).";
        return { host: `email-smtp.${region}.amazonaws.com`, port: 465, security: "tls", username: username.trim() };
      case "cloudflare":
        return { host: "smtp.mx.cloudflare.net", port: 465, security: "tls", username: "api_token" };
      case "zeptomail":
        return { host: "smtp.zeptomail.com", port: 587, security: "starttls", username: "emailapikey" };
      default: {
        const p = Number(port);
        if (!host.trim()) return "Escribe el servidor (host).";
        if (!Number.isInteger(p) || p < 1 || p > 65535) return "El puerto debe ser un número entre 1 y 65535.";
        if (method === "rustmail" && !username.trim()) return "Escribe el usuario que te dio el servidor de envío.";
        return { host: host.trim().toLowerCase(), port: p, security, username: username.trim() };
      }
    }
  };

  const save = async (e?: FormEvent) => {
    e?.preventDefault();
    setError(null);
    setTestMsg(null);
    setBusy(true);
    try {
      if (method === "direct") {
        const st = await sendingApi.update({ mode: "direct" });
        setMode(st.mode);
      } else {
        const r = relayInput();
        if (typeof r === "string") throw new Error(r);
        if (password) r.password = password;
        else if (!hasStoredPassword) throw new Error(method === "cloudflare" || method === "zeptomail" ? "Pega el token." : "Escribe la contraseña.");
        const s = await api.adminUpdateSettings({ relay: r });
        setSettings(s);
        const st = await sendingApi.update({ mode: "relay" });
        setMode(st.mode);
        setPassword("");
      }
      setSaved(method);
      onSaved?.(method);
      return true;
    } catch (err) {
      setError(errMsg(err, "No se pudo guardar"));
      return false;
    } finally {
      setBusy(false);
    }
  };

  const test = async () => {
    setTestMsg(null);
    if (saved !== method && !(await save())) return;
    setBusy(true);
    try {
      if (method === "direct") {
        await sendingApi.test(testTo.trim());
        setTestMsg({ ok: true, text: `Mensaje en la cola de entrega directa hacia ${testTo.trim()}. Sigue su estado en la cola de abajo.` });
      } else {
        await api.adminRelayTest(testTo.trim());
        setTestMsg({ ok: true, text: `Enviado. Revisa la bandeja de ${testTo.trim()} (y la carpeta de spam).` });
      }
    } catch (err) {
      setTestMsg({ ok: false, text: errMsg(err, "La prueba falló") });
    } finally {
      setBusy(false);
    }
  };

  const tokenLabel = method === "cloudflare" ? "Token de la API de Cloudflare" : method === "zeptomail" ? "Token SMTP de ZeptoMail" : "Contraseña";

  return (
    <div className="snd-chooser">
      <fieldset className="snd-methods">
        <legend className="snd-sr">Método de envío</legend>
        {METHODS.map((m) => (
          <label key={m.id} className={`snd-method${method === m.id ? " on" : ""}`}>
            <input
              type="radio"
              name="snd-method"
              value={m.id}
              checked={method === m.id}
              onChange={() => {
                setMethod(m.id);
                setError(null);
                setTestMsg(null);
                if (m.id === "rustmail") {
                  setPort("587");
                  setSecurity("starttls");
                }
              }}
            />
            <span className="snd-method-body">
              <span className="snd-method-name">
                {m.name}
                {m.badge && <span className="adm-chip info">{m.badge}</span>}
                {saved === m.id && <span className="adm-chip ok">En uso</span>}
              </span>
              <span className="snd-pro">{m.pro}</span>
              <span className="snd-con">{m.con}</span>
            </span>
          </label>
        ))}
      </fieldset>

      <form className="snd-creds" onSubmit={(e) => void save(e)} noValidate>
        {method === "ses" && (
          <>
            <div className="adm-banner info adm-help">
              <Info size={18} />
              <span>
                En la consola de SES: verifica tu dominio, crea <strong>credenciales SMTP</strong> (no las claves IAM) y pide salir del
                «sandbox».
              </span>
            </div>
            <div className="adm-grid-2 snd-grid">
              <label className="field">
                <span>Región</span>
                <select value={region} onChange={(e) => setRegion(e.target.value)}>
                  {SES_REGIONS.includes(region) ? null : <option value={region}>{region}</option>}
                  {SES_REGIONS.map((r) => (
                    <option key={r} value={r}>
                      {r}
                    </option>
                  ))}
                </select>
              </label>
              <label className="field">
                <span>Usuario SMTP</span>
                <input value={username} onChange={(e) => setUsername(e.target.value)} autoCapitalize="none" autoComplete="off" spellCheck={false} placeholder="AKIA…" />
              </label>
            </div>
          </>
        )}
        {method === "cloudflare" && (
          <p className="adm-hint">
            Da de alta el dominio en Email Service (Cloudflare publica SPF y DKIM) y crea un token de API con el permiso «Email Sending: Edit».
          </p>
        )}
        {method === "zeptomail" && <p className="adm-hint">Crea un «Mail Agent», verifica el dominio y copia su token SMTP.</p>}
        {(method === "rustmail" || method === "smtp") && (
          <>
            {method === "rustmail" && (
              <p className="adm-hint">
                Los datos los da el administrador del servidor de envío (Administración → Modo de envío → Credenciales). Puerto 587 con
                STARTTLS o 465 con TLS.
              </p>
            )}
            <div className="adm-grid-host snd-grid">
              <label className="field">
                <span>Servidor (host)</span>
                <input
                  value={host}
                  onChange={(e) => setHost(e.target.value)}
                  autoCapitalize="none"
                  autoComplete="off"
                  spellCheck={false}
                  placeholder={method === "rustmail" ? "envio.empresa.com" : "smtp.proveedor.com"}
                />
              </label>
              <label className="field">
                <span>Puerto</span>
                <input
                  value={port}
                  onChange={(e) => {
                    const v = e.target.value.replace(/\D/g, "");
                    setPort(v);
                    if (v === "465") setSecurity("tls");
                    if (v === "587") setSecurity("starttls");
                  }}
                  inputMode="numeric"
                  maxLength={5}
                />
              </label>
            </div>
            {method === "smtp" && (
              <label className="field">
                <span>Seguridad</span>
                <select value={security} onChange={(e) => setSecurity(e.target.value as RelaySecurity)}>
                  <option value="tls">TLS (normalmente puerto 465)</option>
                  <option value="starttls">STARTTLS (normalmente puerto 587)</option>
                  <option value="none">Ninguna (no recomendado)</option>
                </select>
              </label>
            )}
            <label className="field">
              <span>Usuario</span>
              <input value={username} onChange={(e) => setUsername(e.target.value)} autoCapitalize="none" autoComplete="off" spellCheck={false} />
            </label>
          </>
        )}
        {method !== "direct" && (
          <label className="field">
            <span>{tokenLabel}</span>
            <input
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              autoComplete="new-password"
              placeholder={hasStoredPassword ? "•••••• (sin cambios)" : ""}
            />
          </label>
        )}
        {method === "direct" && (
          <div className="adm-banner warn">
            <Info size={18} />
            <span>
              Este servidor entregará el correo él mismo. Antes de usarlo de verdad, comprueba abajo el puerto 25, el DNS inverso (PTR), las
              listas negras y los registros SPF, DKIM y DMARC. Empieza enviando poco: RustMail limita el volumen los primeros días.
            </span>
          </div>
        )}
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="snd-actions">
          <label className="field snd-test-to">
            <span>Enviar prueba a</span>
            <input type="email" value={testTo} onChange={(e) => setTestTo(e.target.value)} autoCapitalize="none" spellCheck={false} />
          </label>
          <button type="button" className="btn outline" disabled={busy || !testTo.includes("@")} onClick={() => void test()}>
            <Send size={16} /> Probar
          </button>
          <button className="btn primary" disabled={busy}>
            {busy ? "Guardando…" : saved === method ? "Guardar cambios" : "Usar este método"}
          </button>
        </div>
        {testMsg && (
          <p className={testMsg.ok ? "snd-test ok" : "form-error"} role={testMsg.ok ? "status" : "alert"}>
            {testMsg.ok && <CheckCircle2 size={16} />} {testMsg.text}
          </p>
        )}
      </form>

      {method === "direct" && <ReadinessPanel key={mode} auto={autoCheck && saved === "direct"} />}
    </div>
  );
}
