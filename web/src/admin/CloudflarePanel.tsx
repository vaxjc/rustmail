import { useEffect, useState, type FormEvent } from "react";
import { AlertTriangle, CheckCircle2, Circle, Cloud, Inbox, MinusCircle, Send, XCircle } from "lucide-react";
import { api, type CfApplyResult, type CfDomainStatus, type CfPart, type CfStep } from "../api";
import { useToast } from "../lib/toast";
import { ConfirmDialog, ErrorBox, Loading, StatusChip, errMsg, useApi } from "./common";

const TOKEN_PERMS: [string, string][] = [
  ["Zona · DNS", "Editar"],
  ["Zona · Zona", "Leer"],
  ["Zona · Configuración de zona (Zone Settings)", "Editar"],
  ["Zona · Reglas de Email Routing", "Editar"],
  ["Cuenta · Workers Scripts", "Editar"],
  ["Cuenta · Email Sending (solo para enviar)", "Editar"],
];

/**
 * Enlace que abre el formulario de tokens de Cloudflare con los permisos ya marcados
 * (plantilla de URL documentada por Cloudflare). Las claves que Cloudflare no reconozca se
 * ignoran sin error, así que en el peor caso faltará marcar alguna a mano.
 */
const TOKEN_TEMPLATE_KEYS = [
  { key: "dns", type: "edit" },
  { key: "zone", type: "read" },
  { key: "zone_settings", type: "edit" },
  { key: "email_routing_rules", type: "edit" },
  { key: "workers_scripts", type: "edit" },
  { key: "email_sending", type: "edit" },
  { key: "account_settings", type: "read" },
];
export function tokenTemplateUrl(): string {
  const p = new URLSearchParams({
    permissionGroupKeys: JSON.stringify(TOKEN_TEMPLATE_KEYS),
    accountId: "*",
    zoneId: "all",
    name: "RustMail (correo)",
  });
  return `https://dash.cloudflare.com/profile/api-tokens?${p.toString()}`;
}

/** Configuración automática del dominio con la API de Cloudflare. */
export function CloudflarePanel({ domainId, domainName, onChanged }: { domainId: string; domainName: string; onChanged: () => void }) {
  const conn = useApi(() => api.adminCloudflare(), []);
  const [editing, setEditing] = useState(false);
  const [disconnecting, setDisconnecting] = useState(false);
  const toast = useToast();

  if (conn.error) return <section className="adm-card"><ErrorBox error={conn.error} onRetry={() => void conn.reload()} /></section>;
  if (!conn.data) return <section className="adm-card"><Loading /></section>;

  const connected = conn.data.connected && !editing;
  return (
    <section className="adm-card cf-card" aria-labelledby="cf-title">
      <div className="adm-card-head">
        <h2 id="cf-title" className="cf-title">
          <Cloud size={20} aria-hidden /> Configurar con Cloudflare
        </h2>
        {conn.data.connected && !editing && <StatusChip tone="ok">Conectado · token {conn.data.token_hint}</StatusChip>}
      </div>
      {!connected ? (
        <ConnectForm
          domainName={domainName}
          canCancel={conn.data.connected}
          onCancel={() => setEditing(false)}
          onConnected={(c) => {
            conn.setData(c);
            setEditing(false);
            toast("Cloudflare conectado.");
          }}
        />
      ) : (
        <>
          {conn.data.error && (
            <div className="adm-banner danger" role="alert">
              <AlertTriangle size={18} aria-hidden /> <span>{conn.data.error}</span>
            </div>
          )}
          <DomainSetup domainId={domainId} domainName={domainName} onChanged={onChanged} />
          <div className="cf-foot">
            <button type="button" className="btn text small" onClick={() => setEditing(true)}>
              Cambiar token
            </button>
            <button type="button" className="btn text small danger" onClick={() => setDisconnecting(true)}>
              Desconectar
            </button>
          </div>
        </>
      )}
      {disconnecting && (
        <ConfirmDialog
          title="¿Desconectar Cloudflare?"
          confirmLabel="Desconectar"
          danger
          onClose={() => setDisconnecting(false)}
          onConfirm={async () => {
            conn.setData(await api.adminCloudflareDisconnect());
            toast("Token de Cloudflare olvidado. Lo ya configurado en Cloudflare sigue funcionando.");
          }}
        >
          <p>
            RustMail olvidará el token. Lo que ya está configurado en Cloudflare (registros, Worker, reglas) sigue igual. Si este token
            solo servía para RustMail, revócalo también en el panel de Cloudflare.
          </p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function ConnectForm({
  domainName,
  canCancel,
  onCancel,
  onConnected,
}: {
  domainName: string;
  canCancel: boolean;
  onCancel: () => void;
  onConnected: (c: Awaited<ReturnType<typeof api.adminCloudflare>>) => void;
}) {
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onConnected(await api.adminCloudflareConnect(token.trim()));
      setToken("");
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form onSubmit={(e) => void submit(e)}>
      <p className="muted adm-lead">
        Si <strong>{domainName}</strong> usa los DNS de Cloudflare, RustMail puede dejarlo listo sola: activa Email Routing, publica los
        registros, despliega el Worker que entrega el correo a este servidor y da de alta el dominio para enviar. No hace falta tocar el
        panel de Cloudflare.
      </p>
      <ol className="cf-steps">
        <li>
          <a className="btn outline" href={tokenTemplateUrl()} target="_blank" rel="noopener noreferrer">
            <Cloud size={16} aria-hidden /> Crear el token en Cloudflare
          </a>
          <span className="adm-hint">
            Se abre con los permisos ya marcados. Pulsa <strong>Continuar con el resumen</strong> y <strong>Crear token</strong>, y copia el
            secreto. Si quieres, limita las zonas a tus dominios antes de crearlo.
          </span>
        </li>
        <li>Pégalo aquí y pulsa Conectar.</li>
        <li>Pulsa <strong>Configurar todo</strong>.</li>
      </ol>
      <details className="cf-details">
        <summary>Permisos que necesita (por si falta alguno)</summary>
        <ol>
          <li>
            En Cloudflare: <strong>Mi perfil → Tokens de API → Crear token → Token personalizado</strong>.
          </li>
          <li>Añade estos permisos:</li>
        </ol>
        <ul className="cf-perms">
          {TOKEN_PERMS.map(([p, a]) => (
            <li key={p}>
              <span>{p}</span> <strong>{a}</strong>
            </li>
          ))}
        </ul>
        <ol start={3}>
          <li>
            En <strong>Recursos de zona</strong> elige tus dominios y en <strong>Recursos de cuenta</strong> tu cuenta.
          </li>
          <li>Copia el secreto del token (se muestra una sola vez) y pégalo aquí.</li>
        </ol>
        <p className="adm-hint">
          RustMail guarda el token en su base de datos y nunca lo vuelve a mostrar. Para enviar con Cloudflare necesitas el plan de pago de
          Workers y tener el dominio en <em>Email Service</em>.
        </p>
      </details>
      <label className="field">
        <span>Token de API de Cloudflare</span>
        <input
          type="password"
          value={token}
          onChange={(e) => setToken(e.target.value)}
          autoComplete="off"
          spellCheck={false}
          autoCapitalize="none"
          placeholder="Pega aquí el secreto del token"
          required
        />
      </label>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <div className="adm-form-actions">
        {canCancel && (
          <button type="button" className="btn text" onClick={onCancel}>
            Cancelar
          </button>
        )}
        <button type="submit" className="btn primary" disabled={busy || token.trim().length < 20}>
          {busy ? "Comprobando…" : "Conectar"}
        </button>
      </div>
    </form>
  );
}

function defaultInboundUrl(st: CfDomainStatus): string {
  if (st.inbound_url.startsWith("https://")) return st.inbound_url;
  if (window.location.protocol === "https:") return `${window.location.origin}/api/inbound`;
  return "";
}

function Check({ label, part, okWhen = (v) => v === true, hint }: { label: string; part?: CfPart<unknown>; okWhen?: (v: unknown) => boolean; hint?: string }) {
  let icon = <Circle size={18} aria-hidden className="cf-i-pending" />;
  let state = "Pendiente";
  let detail: string | undefined = hint;
  if (part && !part.ok) {
    icon = <XCircle size={18} aria-hidden className="cf-i-bad" />;
    state = "No se pudo comprobar";
    detail = part.error;
  } else if (part && part.ok && okWhen(part.value)) {
    icon = <CheckCircle2 size={18} aria-hidden className="cf-i-ok" />;
    state = "Hecho";
    detail = undefined;
  }
  return (
    <li className="cf-check">
      {icon}
      <div>
        <span>{label}</span>
        <span className="sr-only">: {state}</span>
        {detail && <small>{detail}</small>}
      </div>
    </li>
  );
}

function StepsList({ result }: { result: CfApplyResult }) {
  const icon = (s: CfStep) =>
    s.status === "ok" ? <CheckCircle2 size={16} className="cf-i-ok" aria-hidden /> :
    s.status === "skip" ? <MinusCircle size={16} className="cf-i-pending" aria-hidden /> :
    s.status === "warn" ? <AlertTriangle size={16} className="cf-i-warn" aria-hidden /> :
    <XCircle size={16} className="cf-i-bad" aria-hidden />;
  return (
    <div className={`cf-result ${result.ok ? "ok" : "bad"}`} role="status">
      <strong>{result.ok ? "Listo" : "Se detuvo en un paso"}</strong>
      <ul>
        {result.steps.map((s, i) => (
          <li key={i}>
            {icon(s)} <span>{s.detail}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

function DomainSetup({ domainId, domainName, onChanged }: { domainId: string; domainName: string; onChanged: () => void }) {
  const st = useApi(() => api.adminCloudflareDomain(domainId), [domainId]);
  const toast = useToast();
  const [url, setUrl] = useState("");
  const [replace, setReplace] = useState(false);
  const [setRelay, setSetRelay] = useState(true);
  const [busy, setBusy] = useState<"receive" | "send" | "all" | null>(null);
  const [result, setResult] = useState<{ kind: "receive" | "send" | "all"; r: CfApplyResult } | null>(null);

  useEffect(() => {
    if (st.data) {
      setUrl((u) => u || defaultInboundUrl(st.data!));
      setSetRelay(!st.data.send?.relay_is_cloudflare);
    }
  }, [st.data]);

  if (st.error) return <ErrorBox error={st.error} onRetry={() => void st.reload()} />;
  if (!st.data) return <Loading text="Consultando Cloudflare…" />;
  const s = st.data;
  if (!s.zone)
    return (
      <div className="adm-banner warn">
        <AlertTriangle size={18} aria-hidden />
        <span>
          El token no ve ninguna zona que contenga <strong>{domainName}</strong>. Comprueba que el dominio está en tu cuenta de Cloudflare y
          que el token lo incluye en «Recursos de zona».
        </span>
      </div>
    );

  const rec = s.receive!;
  const send = s.send!;
  const conflicts = rec.conflicting_mx.ok ? rec.conflicting_mx.value : [];
  const urlOk = /^https:\/\/\S+$/.test(url.trim());

  const apply = async (kind: "receive" | "send") => {
    setBusy(kind);
    setResult(null);
    try {
      const r =
        kind === "receive"
          ? await api.adminCloudflareReceive(domainId, { inbound_url: url.trim(), replace_mx: replace })
          : await api.adminCloudflareSend(domainId, { set_relay: setRelay });
      setResult({ kind, r });
      if (r.ok) toast(kind === "receive" ? "Recepción configurada en Cloudflare." : "Envío configurado en Cloudflare.");
      await st.reload();
      onChanged();
    } catch (err) {
      toast(errMsg(err));
    } finally {
      setBusy(null);
    }
  };

  /** Recepción y envío seguidos; se detiene en el primer fallo. */
  const applyAll = async () => {
    setBusy("all");
    setResult(null);
    try {
      const r1 = await api.adminCloudflareReceive(domainId, { inbound_url: url.trim(), replace_mx: replace });
      let r: CfApplyResult = r1;
      if (r1.ok) {
        const r2 = await api.adminCloudflareSend(domainId, { set_relay: setRelay });
        r = { ok: r2.ok, error: r2.error, steps: [...r1.steps, ...r2.steps] };
      }
      setResult({ kind: "all", r });
      if (r.ok) toast(`${domainName} listo para recibir y enviar con Cloudflare.`);
      await st.reload();
      onChanged();
    } catch (err) {
      toast(errMsg(err));
    } finally {
      setBusy(null);
    }
  };
  const allReady = rec.ready && send.ready;
  const blockedByMx = conflicts.length > 0 && !replace;

  return (
    <>
    <div className={`cf-oneclick ${allReady ? "ok" : ""}`}>
      <div>
        <strong>{allReady ? `${domainName} está listo en Cloudflare` : "Un clic para dejarlo todo listo"}</strong>
        <span className="adm-hint">
          {allReady
            ? "Recepción y envío configurados. Puedes volver a aplicarlo cuando quieras: lo que ya está bien se salta."
            : !urlOk
              ? "Escribe abajo la URL pública HTTPS de RustMail para el Worker."
              : blockedByMx
                ? "Confirma abajo que quieres reemplazar los MX del otro proveedor."
                : "Activa Email Routing, despliega el Worker, publica DKIM/SPF/DMARC y usa Cloudflare para enviar."}
        </span>
      </div>
      <button type="button" className="btn primary" onClick={() => void applyAll()} disabled={busy !== null || !urlOk || blockedByMx}>
        {busy === "all" ? "Configurando…" : allReady ? "Volver a aplicar todo" : "Configurar todo"}
      </button>
    </div>
    {result?.kind === "all" && <StepsList result={result.r} />}
    <div className="cf-grid">
      <div className="cf-block">
        <div className="cf-block-head">
          <h3>
            <Inbox size={18} aria-hidden /> Recibir correo
          </h3>
          <StatusChip tone={rec.ready ? "ok" : "warn"}>{rec.ready ? "Listo" : "Pendiente"}</StatusChip>
        </div>
        <ul className="cf-checks">
          <Check label="Email Routing activado" part={rec.routing} okWhen={(v) => (v as { enabled: boolean }).enabled} />
          <Check
            label="Registros MX y SPF de Cloudflare"
            part={rec.dns}
            okWhen={(v) => (v as { missing: unknown[] }).missing.length === 0}
          />
          <Check label={`Worker «${s.worker_name}» desplegado`} part={rec.worker_deployed} />
          <Check label="Regla catch-all hacia el Worker" part={rec.catch_all_to_worker} />
          <Check label="RustMail en modo de recepción Cloudflare" part={{ ok: true, value: rec.inbound_mode === "cloudflare" }} />
        </ul>
        {conflicts.length > 0 && (
          <div className="adm-banner warn">
            <AlertTriangle size={18} aria-hidden />
            <div>
              <p>
                {domainName} recibe hoy el correo en otro servicio:{" "}
                {conflicts.map((c) => (
                  <code key={c.id ?? c.content} className="cf-code">
                    {c.priority ?? 0} {c.content}
                  </code>
                ))}
              </p>
              <label className="cf-confirm">
                <input type="checkbox" checked={replace} onChange={(e) => setReplace(e.target.checked)} /> Reemplazar esos MX (ese servicio
                dejará de recibir el correo del dominio)
              </label>
            </div>
          </div>
        )}
        <label className="field">
          <span>URL pública de RustMail para el Worker</span>
          <input
            type="url"
            inputMode="url"
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            placeholder="https://correo.tuempresa.com/api/inbound"
            spellCheck={false}
            autoCapitalize="none"
          />
          <small className="adm-hint">Cloudflare entrega cada mensaje aquí por HTTPS, con el secreto de recepción de este servidor.</small>
        </label>
        <div className="adm-form-actions">
          <button
            type="button"
            className="btn primary"
            onClick={() => void apply("receive")}
            disabled={busy !== null || !urlOk || (conflicts.length > 0 && !replace)}
          >
            {busy === "receive" ? "Configurando…" : rec.ready ? "Volver a aplicar" : "Configurar recepción"}
          </button>
        </div>
        {result?.kind === "receive" && <StepsList result={result.r} />}
      </div>

      <div className="cf-block">
        <div className="cf-block-head">
          <h3>
            <Send size={18} aria-hidden /> Enviar correo
          </h3>
          <StatusChip tone={send.ready ? "ok" : "warn"}>{send.ready ? "Listo" : "Pendiente"}</StatusChip>
        </div>
        <ul className="cf-checks">
          <Check label="Dominio dado de alta en Email Service" part={send.subdomain} okWhen={(v) => v !== null} />
          <Check
            label="Registros DKIM, SPF y DMARC de envío"
            part={send.records}
            okWhen={(v) => {
              const list = v as { present: boolean }[];
              return list.length > 0 && list.every((r) => r.present);
            }}
          />
          <Check label="Servidor de envío: Cloudflare Email Service" part={{ ok: true, value: send.relay_is_cloudflare }} />
        </ul>
        <label className="cf-confirm">
          <input type="checkbox" checked={setRelay} onChange={(e) => setSetRelay(e.target.checked)} /> Usar Cloudflare como servidor de envío
          (reemplaza el actual)
        </label>
        <p className="adm-hint">Email Service está en beta y necesita el plan de pago de Workers.</p>
        <div className="adm-form-actions">
          <button type="button" className="btn primary" onClick={() => void apply("send")} disabled={busy !== null}>
            {busy === "send" ? "Configurando…" : send.ready ? "Volver a aplicar" : "Configurar envío"}
          </button>
        </div>
        {result?.kind === "send" && <StepsList result={result.r} />}
      </div>
    </div>
    </>
  );
}
