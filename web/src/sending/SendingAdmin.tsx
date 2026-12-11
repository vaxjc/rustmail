// Administración → Modo de envío: método, estado y pausa, comprobaciones, límites y calentamiento,
// cola de entrega directa, claves DKIM y (servidor de envío dedicado) credenciales.
import { useEffect, useState, type FormEvent } from "react";
import { KeyRound, Pause, Play, Plus, RotateCw, Trash2 } from "lucide-react";
import { useAuth } from "../lib/auth";
import { useToast } from "../lib/toast";
import { Dialog } from "../lib/ui";
import {
  CodeValue,
  ConfirmDialog,
  EmptyState,
  ErrorBox,
  errMsg,
  isDomain,
  Loading,
  PageHead,
  RefreshButton,
  StatusChip,
  useApi,
  usePageTitle,
} from "../admin/common";
import {
  sendingApi,
  type Credential,
  type DirectSettings,
  type DkimKey,
  type QueueFilter,
  type QueueItem,
  type SendingState,
  type ServerRole,
} from "./sendingApi";
import { SendMethodChooser } from "./SendMethod";
import { ReadinessPanel } from "./Readiness";
import "./sending.css";

const fmt = (t: number) => new Date(t * 1000).toLocaleString("es-ES", { dateStyle: "short", timeStyle: "short" });

// Papel del servidor (para el menú de Administración): se pide una vez por carga de la página.
let rolePromise: Promise<ServerRole> | null = null;
export function useServerRole(): ServerRole | null {
  const [role, setRole] = useState<ServerRole | null>(null);
  useEffect(() => {
    rolePromise ??= sendingApi
      .state()
      .then((s) => s.role)
      .catch(() => {
        rolePromise = null;
        return "full" as ServerRole;
      });
    let alive = true;
    void rolePromise.then((r) => alive && setRole(r));
    return () => {
      alive = false;
    };
  }, []);
  return role;
}

export function SendingPage() {
  usePageTitle("Modo de envío");
  const { user } = useAuth();
  const { data, setData, error, loading, reload } = useApi(() => sendingApi.state());
  const relayRole = data?.role === "relay";
  return (
    <>
      <PageHead
        title={relayRole ? "Servidor de envío" : "Modo de envío"}
        subtitle={
          relayRole
            ? "Este servidor solo entrega el correo saliente de otras instalaciones de RustMail, que se conectan con usuario y contraseña."
            : "Cómo sale tu correo hacia Internet: por un servicio de envío o directamente desde este servidor."
        }
        actions={<RefreshButton onClick={() => void reload()} loading={loading} />}
      />
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {!data && loading && <Loading />}
      {data && (
        <>
          {data.pause.paused && <PauseBanner state={data} onState={setData} />}
          {!relayRole && (
            <section className="adm-card" aria-labelledby="snd-method-h">
              <h2 id="snd-method-h">¿Cómo se envía el correo?</h2>
              <SendMethodChooser adminEmail={user?.email ?? ""} onSaved={() => void reload()} />
            </section>
          )}
          {(data.mode === "direct" || relayRole) && (
            <>
              <StatusCard state={data} onState={setData} />
              {relayRole && <ReadinessPanel />}
              {relayRole && <Credentials state={data} />}
              <DirectQueue />
              <SettingsForm state={data} onState={setData} />
              <DkimKeys />
            </>
          )}
        </>
      )}
    </>
  );
}

function PauseBanner({ state, onState }: { state: SendingState; onState: (s: SendingState) => void }) {
  const [busy, setBusy] = useState(false);
  return (
    <div className="adm-banner danger" role="status">
      <Pause size={18} />
      <span>
        <strong>Envío en pausa</strong> desde {fmt(state.pause.at)}. {state.pause.reason} Los mensajes esperan en la cola; nada se pierde.
      </span>
      <button
        type="button"
        className="btn primary"
        disabled={busy}
        onClick={async () => {
          setBusy(true);
          try {
            onState(await sendingApi.resume());
          } finally {
            setBusy(false);
          }
        }}
      >
        <Play size={16} /> Reanudar
      </button>
    </div>
  );
}

function StatusCard({ state, onState }: { state: SendingState; onState: (s: SendingState) => void }) {
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const c = state.counts;
  const s = state.submission;
  return (
    <section className="adm-card" aria-labelledby="snd-status-h">
      <div className="adm-card-head">
        <h2 id="snd-status-h">Entrega directa</h2>
        {state.pause.paused ? <StatusChip tone="bad">En pausa</StatusChip> : <StatusChip tone="ok">Activa</StatusChip>}
      </div>
      <div className="snd-stats">
        <div>
          <span className="snd-num">{c.pending}</span>
          <span className="muted">en cola</span>
        </div>
        <div>
          <span className="snd-num">{c.deferred}</span>
          <span className="muted">reintentando</span>
        </div>
        <div>
          <span className="snd-num">{c.sent_24h}</span>
          <span className="muted">entregados (24 h)</span>
        </div>
        <div>
          <span className="snd-num">{c.bounced_7d}</span>
          <span className="muted">rebotados (7 días)</span>
        </div>
      </div>
      <dl className="adm-dl snd-dl">
        <dt>Nombre en EHLO</dt>
        <dd className="adm-mono">{state.settings.ehlo_name || state.hostname}</dd>
        <dt>Calentamiento de la IP</dt>
        <dd>
          {state.settings.warmup && state.warmup.cap_today != null
            ? `Día ${state.warmup.day ?? 1}: hasta ${state.warmup.cap_today} destinatarios hoy.`
            : state.settings.warmup
              ? "Terminado: solo se aplican los límites por remitente y dominio."
              : "Desactivado."}
        </dd>
        {state.role === "relay" && (
          <>
            <dt>Envío autenticado</dt>
            <dd>
              {s.enabled ? `Puertos 587 (STARTTLS) y 465 (TLS) en ${state.hostname}.` : "Desactivado."}{" "}
              {s.enabled && !s.tls_ready && <StatusChip tone="warn">Falta el certificado TLS (Administración → Cifrado)</StatusChip>}
            </dd>
          </>
        )}
      </dl>
      {!state.pause.paused && (
        <div className="adm-form-actions snd-left">
          <button
            type="button"
            className="btn outline"
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              try {
                onState(await sendingApi.pause());
                toast("Envío en pausa.");
              } catch (e) {
                toast(errMsg(e));
              } finally {
                setBusy(false);
              }
            }}
          >
            <Pause size={16} /> Pausar el envío
          </button>
        </div>
      )}
    </section>
  );
}

const FILTERS: { id: QueueFilter; name: string }[] = [
  { id: "pending", name: "Pendientes" },
  { id: "deferred", name: "Reintentando" },
  { id: "bounced", name: "Rebotados" },
  { id: "sent", name: "Entregados" },
];

const STATUS: Record<QueueItem["status"], [string, "ok" | "bad" | "warn" | "muted" | "info"]> = {
  queued: ["En cola", "info"],
  sending: ["Enviando", "info"],
  deferred: ["Reintentando", "warn"],
  sent: ["Entregado", "ok"],
  bounced: ["Rebotado", "bad"],
  expired: ["Caducado", "bad"],
};

function DirectQueue() {
  const toast = useToast();
  const [filter, setFilter] = useState<QueueFilter>("pending");
  const { data, error, loading, reload } = useApi(() => sendingApi.queue(filter), [filter]);
  const [removing, setRemoving] = useState<QueueItem | null>(null);
  return (
    <section className="adm-card" aria-labelledby="snd-queue-h">
      <div className="adm-card-head">
        <h2 id="snd-queue-h">Cola de salida</h2>
        <RefreshButton onClick={() => void reload()} loading={loading} />
      </div>
      <div className="snd-tabs" role="tablist" aria-label="Filtrar la cola">
        {FILTERS.map((f) => (
          <button key={f.id} type="button" role="tab" aria-selected={filter === f.id} className={filter === f.id ? "on" : undefined} onClick={() => setFilter(f.id)}>
            {f.name}
            {data && f.id === "pending" && data.counts.pending > 0 && <span className="snd-count">{data.counts.pending}</span>}
            {data && f.id === "deferred" && data.counts.deferred > 0 && <span className="snd-count">{data.counts.deferred}</span>}
          </button>
        ))}
      </div>
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {data && data.items.length === 0 && <EmptyState title="Nada por aquí">No hay envíos en este apartado.</EmptyState>}
      {data && data.items.length > 0 && (
        <ul className="snd-queue">
          {data.items.map((it) => {
            const [label, tone] = STATUS[it.status];
            const failed = it.recipients.filter((r) => r.status === "failed");
            return (
              <li key={it.id}>
                <div className="snd-q-head">
                  <span className="snd-q-route">
                    <span className="adm-mono">{it.from || "<> (aviso)"}</span> → <strong>{it.rcpt_domain}</strong>
                  </span>
                  <StatusChip tone={tone}>{label}</StatusChip>
                </div>
                <p className="snd-q-rcpts adm-mono">{it.recipients.map((r) => r.address).join(", ")}</p>
                <p className="muted snd-q-meta">
                  {it.attempts} {it.attempts === 1 ? "intento" : "intentos"} · creado {fmt(it.created_at)}
                  {(it.status === "deferred" || it.status === "queued") && ` · próximo ${fmt(it.next_attempt_at)}`}
                  {it.last_mx && ` · MX ${it.last_mx}`}
                  {it.source.startsWith("relay:") && ` · credencial ${it.source.slice(6)}`}
                </p>
                {it.last_error && it.status !== "sent" && <p className="snd-q-err">{it.last_error}</p>}
                {failed.length > 0 && it.status !== "sent" && (
                  <p className="snd-q-err">
                    {failed.map((r) => `${r.address}: ${r.code ?? ""} ${r.message ?? ""}`).join(" · ")}
                  </p>
                )}
                {it.status !== "sent" && it.status !== "sending" && (
                  <div className="snd-q-actions">
                    <button
                      type="button"
                      className="btn small outline"
                      onClick={async () => {
                        try {
                          await sendingApi.retry(it.id);
                          toast("Se reintentará ahora.");
                          void reload();
                        } catch (e) {
                          toast(errMsg(e));
                        }
                      }}
                    >
                      <RotateCw size={14} /> Reintentar ahora
                    </button>
                    <button type="button" className="btn small text danger" onClick={() => setRemoving(it)}>
                      <Trash2 size={14} /> Borrar
                    </button>
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {removing && (
        <ConfirmDialog
          title="Borrar de la cola"
          confirmLabel="Borrar"
          danger
          onClose={() => setRemoving(null)}
          onConfirm={async () => {
            await sendingApi.remove(removing.id);
            void reload();
          }}
        >
          <p>
            El mensaje de <strong>{removing.from || "<>"}</strong> para <strong>{removing.rcpt_domain}</strong> no se volverá a intentar y no se
            avisará al remitente. No se puede deshacer.
          </p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function numField(v: string) {
  const n = Number(v.replace(/\D/g, ""));
  return Number.isFinite(n) ? n : 0;
}

function SettingsForm({ state, onState }: { state: SendingState; onState: (s: SendingState) => void }) {
  const toast = useToast();
  const [s, setS] = useState<DirectSettings>(state.settings);
  const [schedule, setSchedule] = useState(state.settings.warmup_schedule.join(", "));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setS(state.settings);
    setSchedule(state.settings.warmup_schedule.join(", "));
  }, [state.settings]);
  const set = <K extends keyof DirectSettings>(k: K, v: DirectSettings[K]) => setS((o) => ({ ...o, [k]: v }));
  const num = (k: keyof DirectSettings, label: string, hint?: string) => (
    <label className="field">
      <span>{label}</span>
      <input inputMode="numeric" value={String(s[k] ?? "")} onChange={(e) => set(k, numField(e.target.value) as never)} />
      {hint && <span className="adm-hint">{hint}</span>}
    </label>
  );
  const save = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    const plan = schedule
      .split(/[\s,;]+/)
      .filter(Boolean)
      .map(Number);
    if (plan.some((n) => !Number.isInteger(n) || n <= 0)) return setError("El plan de calentamiento son números enteros positivos separados por comas.");
    setBusy(true);
    try {
      onState(await sendingApi.update({ settings: { ...s, warmup_schedule: plan } }));
      toast("Ajustes de envío guardados.");
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="adm-card" aria-labelledby="snd-settings-h">
      <h2 id="snd-settings-h">Límites y calentamiento</h2>
      <p className="muted adm-lead">
        Una IP nueva sin historial debe empezar enviando poco y subir día a día; los grandes buzones desconfían de los picos. Si se supera un
        límite, los mensajes esperan en la cola (no se pierden).
      </p>
      <form onSubmit={save} noValidate>
        <h3 className="snd-sub">Por remitente y por dominio (destinatarios; 0 = sin límite)</h3>
        <div className="snd-grid-4">
          {num("sender_hour", "Remitente / hora")}
          {num("sender_day", "Remitente / día")}
          {num("domain_hour", "Dominio / hora")}
          {num("domain_day", "Dominio / día")}
        </div>
        <label className="snd-check-row">
          <input type="checkbox" checked={s.warmup} onChange={(e) => set("warmup", e.target.checked)} />
          <span>Calentar la IP (tope diario de destinatarios que sube cada día)</span>
        </label>
        {s.warmup && (
          <label className="field">
            <span>Plan (destinatarios por día, día 1, día 2…)</span>
            <input value={schedule} onChange={(e) => setSchedule(e.target.value)} spellCheck={false} />
            <span className="adm-hint">Al acabar el plan ya no hay tope diario global.</span>
          </label>
        )}
        <div className="snd-grid-4">
          {num("spike_10min", "Pausa por pico", "Destinatarios en 10 min que pausan todo y avisan.")}
          {num("per_destination", "Conexiones por destino")}
          {num("concurrency", "Entregas simultáneas")}
          {num("max_age_hours", "Reintentar durante (h)", "Después, rebote con aviso.")}
          {num("delay_notice_hours", "Avisar de retraso tras (h)", "0 = no avisar.")}
        </div>
        <h3 className="snd-sub">Red</h3>
        <div className="adm-grid-2 snd-grid">
          <label className="field">
            <span>Nombre en EHLO</span>
            <input value={s.ehlo_name} onChange={(e) => set("ehlo_name", e.target.value)} placeholder={state.hostname} autoCapitalize="none" spellCheck={false} />
            <span className="adm-hint">Debe coincidir con el PTR de la IP. Vacío = {state.hostname}.</span>
          </label>
          <label className="field">
            <span>Familia de IP</span>
            <select value={s.ip_family} onChange={(e) => set("ip_family", e.target.value as DirectSettings["ip_family"])}>
              <option value="ipv4">Solo IPv4 (recomendado)</option>
              <option value="both">IPv4 e IPv6</option>
              <option value="ipv6">Solo IPv6</option>
            </select>
          </label>
          <label className="field">
            <span>IP pública (si hay NAT)</span>
            <input value={s.public_ip} onChange={(e) => set("public_ip", e.target.value.trim())} placeholder="automática" spellCheck={false} />
          </label>
          <label className="field">
            <span>IP de origen IPv4 (opcional)</span>
            <input value={s.bind_ipv4} onChange={(e) => set("bind_ipv4", e.target.value.trim())} placeholder="la de la ruta por defecto" spellCheck={false} />
            <span className="adm-hint">Solo si el servidor tiene varias IP. En Docker requiere la red del host.</span>
          </label>
        </div>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="adm-form-actions">
          <button className="btn primary" disabled={busy}>
            {busy ? "Guardando…" : "Guardar"}
          </button>
        </div>
      </form>
    </section>
  );
}

function DkimKeys() {
  const { data, setData, error, reload } = useApi(() => sendingApi.dkim());
  const [domain, setDomain] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [removing, setRemoving] = useState<DkimKey | null>(null);
  const add = async (e: FormEvent) => {
    e.preventDefault();
    const d = domain.trim().toLowerCase();
    if (!isDomain(d)) return setErr("Escribe un dominio válido, por ejemplo empresa.com.");
    setBusy(true);
    setErr(null);
    try {
      setData(await sendingApi.dkimGenerate(d));
      setDomain("");
    } catch (x) {
      setErr(errMsg(x));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="adm-card" aria-labelledby="snd-dkim-h">
      <h2 id="snd-dkim-h">Firma DKIM</h2>
      <p className="muted adm-lead">
        RustMail firma cada mensaje con la clave activa de su dominio (RSA-2048 y, cuando la publiques, también Ed25519). Para rotar, genera
        claves nuevas, publica su TXT y actívalas; las antiguas siguen publicadas unos días.
      </p>
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {data && data.keys.length === 0 && <EmptyState title="Sin claves">Se crean solas al elegir la entrega directa.</EmptyState>}
      {data && data.keys.length > 0 && (
        <ul className="snd-keys">
          {data.keys.map((k) => (
            <li key={k.id}>
              <div className="snd-rec-head">
                <KeyRound size={16} />
                <strong>{k.domain}</strong>
                <span className="adm-mono">{k.selector}</span>
                <span className="snd-kind">{k.algorithm === "rsa" ? "RSA-2048" : "Ed25519"}</span>
                {k.active ? <StatusChip tone="ok">Firmando</StatusChip> : <StatusChip tone="muted">Inactiva</StatusChip>}
              </div>
              <p className="adm-hint">
                TXT en <span className="adm-mono">{k.dns_host}</span>
              </p>
              <CodeValue value={k.dns_value} copyLabel={`Copiar DKIM ${k.selector} de ${k.domain}`} />
              <div className="snd-q-actions">
                <button type="button" className="btn small outline" onClick={async () => setData(await sendingApi.dkimActive(k.id, !k.active))}>
                  {k.active ? "Desactivar" : "Activar"}
                </button>
                {!k.active && (
                  <button type="button" className="btn small text danger" onClick={() => setRemoving(k)}>
                    <Trash2 size={14} /> Borrar
                  </button>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
      <form className="snd-inline" onSubmit={add} noValidate>
        <label className="field">
          <span>Generar claves nuevas para</span>
          <input value={domain} onChange={(e) => setDomain(e.target.value)} placeholder="empresa.com" autoCapitalize="none" spellCheck={false} />
        </label>
        <button className="btn outline" disabled={busy || !domain.trim()}>
          <Plus size={16} /> Generar
        </button>
      </form>
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
      {removing && (
        <ConfirmDialog
          title="Borrar clave DKIM"
          confirmLabel="Borrar"
          danger
          onClose={() => setRemoving(null)}
          onConfirm={async () => setData(await sendingApi.dkimDelete(removing.id))}
        >
          <p>
            Se borrará la clave <strong className="adm-mono">{removing.selector}</strong> de {removing.domain}. Los mensajes ya firmados con
            ella dejarán de verificar si también quitas su TXT. No se puede deshacer.
          </p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function Credentials({ state }: { state: SendingState }) {
  const { data, setData, error, reload } = useApi(() => sendingApi.credentials());
  const [creating, setCreating] = useState(false);
  const [shown, setShown] = useState<{ username: string; password: string } | null>(null);
  const [removing, setRemoving] = useState<Credential | null>(null);
  return (
    <section className="adm-card" aria-labelledby="snd-creds-h">
      <div className="adm-card-head">
        <h2 id="snd-creds-h">Credenciales</h2>
        <button type="button" className="btn primary small" onClick={() => setCreating(true)}>
          <Plus size={16} /> Nueva
        </button>
      </div>
      <p className="muted adm-lead">
        Una por cada RustMail que envíe por aquí. En esa instalación: Administración → Modo de envío → «Servidor RustMail propio», servidor{" "}
        <span className="adm-mono">{state.hostname}</span>, puerto 587. Sin credencial válida no se acepta ningún mensaje.
      </p>
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {data && data.credentials.length === 0 && <EmptyState title="Sin credenciales">Crea una para que otra RustMail pueda enviar.</EmptyState>}
      {data && data.credentials.length > 0 && (
        <ul className="snd-keys">
          {data.credentials.map((c) => (
            <li key={c.id}>
              <div className="snd-rec-head">
                <strong className="adm-mono">{c.username}</strong>
                {c.disabled ? <StatusChip tone="muted">Desactivada</StatusChip> : <StatusChip tone="ok">Activa</StatusChip>}
              </div>
              <p className="muted snd-q-meta">
                {c.allowed_domains.length ? `Puede enviar como: ${c.allowed_domains.join(", ")}` : "Puede enviar como cualquier dominio"}
                {" · "}
                {c.last_used_at ? `último uso ${fmt(c.last_used_at)}` : "sin usar"}
                {c.note && ` · ${c.note}`}
              </p>
              <div className="snd-q-actions">
                <button type="button" className="btn small outline" onClick={async () => setData(await sendingApi.setCredentialDisabled(c.id, !c.disabled))}>
                  {c.disabled ? "Activar" : "Desactivar"}
                </button>
                <button type="button" className="btn small text danger" onClick={() => setRemoving(c)}>
                  <Trash2 size={14} /> Borrar
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
      {creating && (
        <NewCredential
          onClose={() => setCreating(false)}
          onCreated={(username, password) => {
            setCreating(false);
            setShown({ username, password });
            void reload();
          }}
        />
      )}
      {shown && (
        <Dialog
          title="Credencial creada"
          onClose={() => setShown(null)}
          footer={
            <button type="button" className="btn primary" onClick={() => setShown(null)}>
              Hecho
            </button>
          }
        >
          <p>Cópiala ahora: la contraseña no se vuelve a mostrar.</p>
          <dl className="adm-dl snd-dl">
            <dt>Servidor</dt>
            <dd className="adm-mono">{state.hostname}</dd>
            <dt>Puerto</dt>
            <dd>587 (STARTTLS) o 465 (TLS)</dd>
            <dt>Usuario</dt>
            <dd className="adm-mono">{shown.username}</dd>
          </dl>
          <CodeValue value={shown.password} copyLabel="Copiar contraseña" />
        </Dialog>
      )}
      {removing && (
        <ConfirmDialog
          title="Borrar credencial"
          confirmLabel="Borrar"
          danger
          onClose={() => setRemoving(null)}
          onConfirm={async () => {
            await sendingApi.deleteCredential(removing.id);
            void reload();
          }}
        >
          <p>
            La RustMail que use <strong className="adm-mono">{removing.username}</strong> dejará de poder enviar por este servidor. No se puede
            deshacer.
          </p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function NewCredential({ onClose, onCreated }: { onClose: () => void; onCreated: (u: string, p: string) => void }) {
  const [username, setUsername] = useState("");
  const [domains, setDomains] = useState("");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      const list = domains.split(/[\s,;]+/).filter(Boolean);
      const r = await sendingApi.createCredential({ username: username.trim(), allowed_domains: list, note: note.trim() || undefined });
      onCreated(r.credential.username, r.password);
    } catch (e) {
      setError(errMsg(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Nueva credencial"
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" disabled={busy || username.trim().length < 3} onClick={() => void submit()}>
            {busy ? "Creando…" : "Crear"}
          </button>
        </>
      }
    >
      <label className="field">
        <span>Usuario</span>
        <input value={username} onChange={(e) => setUsername(e.target.value)} placeholder="rustmail-oficina" autoCapitalize="none" spellCheck={false} />
      </label>
      <label className="field">
        <span>Dominios remitentes permitidos</span>
        <input value={domains} onChange={(e) => setDomains(e.target.value)} placeholder="empresa.com, otra.com" autoCapitalize="none" spellCheck={false} />
        <span className="adm-hint">Separados por comas. Vacío = cualquiera (no recomendado). Se crean sus claves DKIM.</span>
      </label>
      <label className="field">
        <span>Nota (opcional)</span>
        <input value={note} onChange={(e) => setNote(e.target.value)} placeholder="RustMail de la oficina de Madrid" />
      </label>
      <p className="adm-hint">La contraseña se genera al crear y solo se muestra una vez.</p>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
    </Dialog>
  );
}
