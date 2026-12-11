import { useState, type FormEvent, type ReactNode } from "react";
import { AlertTriangle, Copy, Download, KeyRound, LifeBuoy, LogOut, Monitor, Pencil, Plus, ShieldCheck, Smartphone, Trash2 } from "lucide-react";
import { useAuth } from "../lib/auth";
import { relative } from "../lib/format";
import { useToast } from "../lib/toast";
import { Dialog } from "../lib/ui";
import { createPasskey, passkeyError, passkeysSupported } from "../lib/webauthn";
import { downloadCodes, secApi, shortDate, type Passkey, type SecurityEvent, type SecurityOverview, type SessionInfo } from "../lib/securityApi";
import { ConfirmDialog, ErrorBox, Loading, StatusChip, errMsg, useApi } from "../admin/common";
import "./security.css";

// ---------- Seguridad: verificación en dos pasos ----------

export function SecuritySection() {
  const toast = useToast();
  const { refresh } = useAuth();
  const { data, error, loading, reload } = useApi(() => secApi.overview());
  const [modal, setModal] = useState<
    | { kind: "totp" }
    | { kind: "codes"; codes: string[] }
    | { kind: "disable-totp" }
    | { kind: "regenerate" }
    | { kind: "add-passkey" }
    | { kind: "rename"; pk: Passkey }
    | { kind: "delete"; pk: Passkey }
    | { kind: "trusted" }
    | null
  >(null);

  const changed = async (codes?: string[] | null) => {
    await reload();
    await refresh();
    if (codes && codes.length) setModal({ kind: "codes", codes });
    else setModal(null);
  };

  return (
    <section className="adm-card sec-card" id="seguridad" aria-labelledby="acc-security">
      <div className="adm-card-head">
        <h2 id="acc-security">Seguridad</h2>
        {data && (data.mfa_enabled ? <StatusChip tone="ok">Verificación en dos pasos activada</StatusChip> : <StatusChip tone="muted">Verificación en dos pasos desactivada</StatusChip>)}
      </div>
      <p className="muted adm-lead">
        <strong>Verificación en dos pasos:</strong> además de la contraseña, pide una segunda prueba al iniciar sesión: un código de tu móvil o una llave de acceso. Así nadie puede entrar
        solo con tu contraseña.
      </p>
      {loading && !data && <Loading text="Cargando…" />}
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {data && (
        <>
          <EnrolmentBanner data={data} />
          <ul className="sec-rows">
            <li className="sec-row">
              <span className="sec-icon" aria-hidden="true">
                <Smartphone size={20} />
              </span>
              <div className="sec-row-text">
                <strong>App de autenticación</strong>
                <span className="muted">
                  {data.totp.enabled
                    ? `Activada${data.totp.enabled_at ? ` el ${shortDate(data.totp.enabled_at)}` : ""}. Códigos de 6 cifras que cambian cada 30 segundos.`
                    : "Usa una app de autenticación del móvil para obtener códigos de 6 cifras."}
                </span>
              </div>
              <div className="sec-row-actions">
                {data.totp.enabled ? (
                  <button type="button" className="btn text danger small" onClick={() => setModal({ kind: "disable-totp" })}>
                    Desactivar
                  </button>
                ) : (
                  <button type="button" className="btn outline small" onClick={() => setModal({ kind: "totp" })}>
                    Configurar
                  </button>
                )}
              </div>
            </li>

            <li className="sec-row sec-row-block">
              <span className="sec-icon" aria-hidden="true">
                <KeyRound size={20} />
              </span>
              <div className="sec-row-text">
                <strong>Llaves de acceso</strong>
                <span className="muted">
                  Entra con la huella, la cara o el PIN de tu dispositivo, sin contraseña. También sirven como segundo paso.
                </span>
                {data.passkeys.length > 0 && (
                  <ul className="sec-keys">
                    {data.passkeys.map((pk) => (
                      <li key={pk.id}>
                        <div className="sec-key-text">
                          <span className="sec-key-name">{pk.name}</span>
                          <span className="muted small">
                            Creada el {shortDate(pk.created_at)} · {pk.last_used_at ? `último uso ${relative(pk.last_used_at)}` : "sin usar todavía"}
                          </span>
                        </div>
                        <span className="sec-key-actions">
                          <button type="button" className="btn text small" onClick={() => setModal({ kind: "rename", pk })} aria-label={`Cambiar el nombre de ${pk.name}`}>
                            <Pencil size={15} /> <span className="sec-hide-xs">Cambiar nombre</span>
                          </button>
                          <button type="button" className="btn text danger small" onClick={() => setModal({ kind: "delete", pk })} aria-label={`Eliminar ${pk.name}`}>
                            <Trash2 size={15} /> <span className="sec-hide-xs">Eliminar</span>
                          </button>
                        </span>
                      </li>
                    ))}
                  </ul>
                )}
                {!data.passkeys_supported && <span className="adm-hint">El servidor necesita una URL pública con nombre de dominio para usar llaves de acceso.</span>}
                {data.passkeys_supported && !passkeysSupported() && <span className="adm-hint">Este navegador no admite llaves de acceso (o la página no se sirve por HTTPS).</span>}
              </div>
              <div className="sec-row-actions">
                <button
                  type="button"
                  className="btn outline small"
                  onClick={() => setModal({ kind: "add-passkey" })}
                  disabled={!data.passkeys_supported || !passkeysSupported()}
                >
                  <Plus size={16} /> Añadir llave
                </button>
              </div>
            </li>

            <li className="sec-row">
              <span className="sec-icon" aria-hidden="true">
                <LifeBuoy size={20} />
              </span>
              <div className="sec-row-text">
                <strong>Códigos de recuperación</strong>
                <span className="muted">
                  {data.mfa_enabled
                    ? `Te quedan ${data.recovery.remaining} de 10. Úsalos si pierdes el móvil o tus llaves.`
                    : "Se generan al activar la verificación en dos pasos."}
                </span>
                {data.mfa_enabled && data.recovery.remaining <= 3 && (
                  <span className="adm-hint danger">Te quedan pocos códigos: genera unos nuevos.</span>
                )}
              </div>
              <div className="sec-row-actions">
                <button type="button" className="btn outline small" disabled={!data.mfa_enabled} onClick={() => setModal({ kind: "regenerate" })}>
                  Generar nuevos
                </button>
              </div>
            </li>

            <li className="sec-row">
              <span className="sec-icon" aria-hidden="true">
                <ShieldCheck size={20} />
              </span>
              <div className="sec-row-text">
                <strong>Dispositivos de confianza</strong>
                <span className="muted">
                  {data.trusted_devices === 0
                    ? "Ninguno. Al iniciar sesión puedes marcar «No volver a preguntar en este dispositivo durante 30 días»."
                    : data.trusted_devices === 1
                      ? "1 dispositivo no pide el segundo paso durante 30 días."
                      : `${data.trusted_devices} dispositivos no piden el segundo paso durante 30 días.`}
                </span>
              </div>
              <div className="sec-row-actions">
                <button type="button" className="btn text danger small" disabled={data.trusted_devices === 0} onClick={() => setModal({ kind: "trusted" })}>
                  Revocar todos
                </button>
              </div>
            </li>
          </ul>
          <EventsList events={data.events} />
        </>
      )}

      {modal?.kind === "totp" && <TotpDialog onClose={() => setModal(null)} onDone={(codes) => void changed(codes)} />}
      {modal?.kind === "add-passkey" && <AddPasskeyDialog onClose={() => setModal(null)} onDone={(codes) => void changed(codes)} />}
      {modal?.kind === "codes" && <RecoveryCodesDialog codes={modal.codes} onClose={() => setModal(null)} />}
      {modal?.kind === "disable-totp" && (
        <PasswordDialog
          title="Desactivar la app de autenticación"
          confirmLabel="Desactivar"
          danger
          onClose={() => setModal(null)}
          onConfirm={async (password) => {
            await secApi.totpDisable(password);
            toast("App de autenticación desactivada.");
            await changed();
          }}
        >
          <p>
            Dejarás de recibir los códigos de la app.{" "}
            {data && data.passkeys.length === 0 && <strong>Como no tienes llaves de acceso, la verificación en dos pasos quedará desactivada.</strong>}
          </p>
        </PasswordDialog>
      )}
      {modal?.kind === "regenerate" && (
        <PasswordDialog
          title="Generar códigos de recuperación nuevos"
          confirmLabel="Generar códigos"
          onClose={() => setModal(null)}
          onConfirm={async (password) => {
            const r = await secApi.regenerateCodes(password);
            await reload();
            setModal({ kind: "codes", codes: r.recovery_codes });
          }}
        >
          <p>Los códigos anteriores dejarán de funcionar.</p>
        </PasswordDialog>
      )}
      {modal?.kind === "rename" && (
        <RenameDialog
          pk={modal.pk}
          onClose={() => setModal(null)}
          onSaved={async () => {
            await reload();
            toast("Nombre actualizado.");
          }}
        />
      )}
      {modal?.kind === "delete" && (
        <ConfirmDialog
          title={`Eliminar «${modal.pk.name}»`}
          confirmLabel="Eliminar llave"
          danger
          onClose={() => setModal(null)}
          onConfirm={async () => {
            await secApi.deletePasskey(modal.pk.id);
            await reload();
            await refresh();
            toast("Llave de acceso eliminada.");
          }}
        >
          <p>Ya no podrás usar esta llave para entrar en RustMail. Bórrala también del dispositivo o del gestor de contraseñas si ya no la quieres.</p>
          {data && !data.totp.enabled && data.passkeys.length === 1 && (
            <p>
              <strong>Es tu único segundo paso: la verificación en dos pasos quedará desactivada.</strong>
            </p>
          )}
        </ConfirmDialog>
      )}
      {modal?.kind === "trusted" && (
        <ConfirmDialog
          title="Revocar los dispositivos de confianza"
          confirmLabel="Revocar"
          danger
          onClose={() => setModal(null)}
          onConfirm={async () => {
            await secApi.revokeTrusted();
            await reload();
            toast("Todos los dispositivos volverán a pedir el segundo paso.");
          }}
        >
          <p>Todos tus dispositivos, también este, volverán a pedir el segundo paso la próxima vez que inicies sesión.</p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function EnrolmentBanner({ data }: { data: SecurityOverview }) {
  if (!data.enrolment.required) return null;
  return (
    <div className={`adm-banner ${data.enrolment.blocked ? "danger" : "warn"}`} role="status">
      <AlertTriangle size={18} />
      <span>
        <strong>Tu organización exige la verificación en dos pasos.</strong>{" "}
        {data.enrolment.blocked
          ? "Actívala para seguir usando RustMail."
          : data.enrolment.deadline
            ? `Actívala antes del ${shortDate(data.enrolment.deadline)}.`
            : "Actívala cuanto antes."}
      </span>
    </div>
  );
}

const EVENT_LABEL: Record<string, string> = {
  "login:password": "Inicio de sesión con contraseña",
  "login:password+trusted": "Inicio de sesión (dispositivo de confianza)",
  "login:totp": "Inicio de sesión con código de la app",
  "login:recovery": "Inicio de sesión con código de recuperación",
  "login:password+passkey": "Inicio de sesión con contraseña y llave de acceso",
  "login:passkey": "Inicio de sesión con llave de acceso",
  login_failed: "Contraseña incorrecta",
  mfa_failed: "Segundo paso incorrecto",
  passkey_failed: "Llave de acceso rechazada",
  totp_enabled: "App de autenticación activada",
  totp_disabled: "App de autenticación desactivada",
  mfa_disabled: "Verificación en dos pasos desactivada",
  mfa_reset_by_admin: "Verificación restablecida por un administrador",
  passkey_added: "Llave de acceso añadida",
  passkey_removed: "Llave de acceso eliminada",
  recovery_regenerated: "Códigos de recuperación nuevos",
  recovery_code_used: "Código de recuperación usado",
  device_trusted: "Dispositivo marcado como de confianza",
  trusted_devices_revoked: "Dispositivos de confianza revocados",
  session_revoked: "Sesión cerrada desde otro dispositivo",
  password_changed: "Contraseña cambiada",
  policy_require_mfa_on: "Política: verificación obligatoria activada",
  policy_require_mfa_off: "Política: verificación obligatoria desactivada",
  policy_send_limits: "Política: límites de envío cambiados",
};

const WARN_EVENTS = new Set(["login_failed", "mfa_failed", "passkey_failed", "mfa_disabled", "mfa_reset_by_admin"]);

function EventsList({ events }: { events: SecurityEvent[] }) {
  const [open, setOpen] = useState(false);
  if (events.length === 0) return null;
  const shown = open ? events : events.slice(0, 4);
  return (
    <div className="sec-events">
      <h3>Actividad de seguridad reciente</h3>
      <ul>
        {shown.map((e, i) => (
          <li key={`${e.created_at}-${i}`} className={WARN_EVENTS.has(e.kind) ? "warn" : undefined}>
            <span className="sec-event-kind">{EVENT_LABEL[e.kind] ?? e.kind}</span>
            <span className="muted small" title={new Date(e.created_at * 1000).toLocaleString("es")}>
              {relative(e.created_at)}
              {e.ip ? ` · ${e.ip}` : ""}
            </span>
          </li>
        ))}
      </ul>
      {events.length > 4 && (
        <button type="button" className="btn text small" onClick={() => setOpen((o) => !o)}>
          {open ? "Ver menos" : "Ver más"}
        </button>
      )}
    </div>
  );
}

// ---------- Diálogos ----------

/** Alta de la app de autenticación: QR, clave manual y confirmación con un código. */
export function TotpDialog({ onClose, onDone }: { onClose: () => void; onDone: (codes: string[] | null) => void }) {
  const setup = useApi(() => secApi.totpStart());
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [manual, setManual] = useState(false);

  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!/^\d{6}$/.test(code.replace(/\s/g, ""))) return setError("Escribe el código de 6 cifras que muestra la app.");
    setBusy(true);
    setError(null);
    try {
      const r = await secApi.totpConfirm(code.replace(/\s/g, ""));
      onDone(r.recovery_codes);
    } catch (err) {
      setError(errMsg(err));
      setBusy(false);
    }
  };

  const secret = setup.data?.secret ?? "";
  const grouped = secret.replace(/(.{4})/g, "$1 ").trim();

  return (
    <Dialog
      title="Configurar la app de autenticación"
      onClose={onClose}
      width={560}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="submit" form="sec-totp" className="btn primary" disabled={busy || !setup.data}>
            {busy ? "Comprobando…" : "Activar"}
          </button>
        </>
      }
    >
      {setup.loading && !setup.data && <Loading text="Generando la clave…" />}
      {setup.error && <ErrorBox error={setup.error} onRetry={() => void setup.reload()} />}
      {setup.data && (
        <form id="sec-totp" onSubmit={(e) => void submit(e)} noValidate>
          <ol className="sec-steps">
            <li>Abre una app de autenticación en el móvil (cualquiera compatible con códigos TOTP).</li>
            <li>Escanea este código QR con la app.</li>
          </ol>
          <div className="sec-qr" role="img" aria-label="Código QR para la app de autenticación" dangerouslySetInnerHTML={{ __html: setup.data.qr_svg }} />
          <p className="sec-center">
            <button type="button" className="btn text small" onClick={() => setManual((m) => !m)} aria-expanded={manual}>
              {manual ? "Ocultar la clave" : "¿No puedes escanearlo? Escribe la clave a mano"}
            </button>
          </p>
          {manual && (
            <div className="sec-manual">
              <span className="muted small">Clave (tipo «basada en tiempo»)</span>
              <div className="sec-manual-row">
                <code className="adm-mono sec-secret">{grouped}</code>
                <button
                  type="button"
                  className="btn outline small"
                  onClick={() => void navigator.clipboard?.writeText(secret).catch(() => undefined)}
                >
                  <Copy size={15} /> Copiar
                </button>
              </div>
            </div>
          )}
          <ol className="sec-steps" start={3}>
            <li>Escribe el código de 6 cifras que aparece en la app.</li>
          </ol>
          <label className="field">
            <span>Código</span>
            <input
              value={code}
              onChange={(e) => {
                setCode(e.target.value);
                setError(null);
              }}
              inputMode="numeric"
              autoComplete="one-time-code"
              maxLength={7}
              placeholder="123456"
              className="sec-code-input"
              aria-invalid={!!error}
            />
          </label>
          {error && (
            <p className="form-error" role="alert">
              {error}
            </p>
          )}
        </form>
      )}
    </Dialog>
  );
}

function guessDeviceName(): string {
  const ua = navigator.userAgent;
  if (/iPhone/.test(ua)) return "iPhone";
  if (/iPad/.test(ua)) return "iPad";
  if (/Android/.test(ua)) return "Android";
  if (/Macintosh|Mac OS X/.test(ua)) return "Mac";
  if (/Windows/.test(ua)) return "Windows";
  if (/CrOS/.test(ua)) return "Chromebook";
  if (/Linux/.test(ua)) return "Linux";
  return "Mi dispositivo";
}

export function AddPasskeyDialog({ onClose, onDone }: { onClose: () => void; onDone: (codes: string[] | null) => void }) {
  const [name, setName] = useState(guessDeviceName);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!name.trim()) return setError("Ponle un nombre para reconocerla.");
    setBusy(true);
    setError(null);
    try {
      const start = await secApi.passkeyRegisterStart();
      const cred = await createPasskey(start.options);
      const r = await secApi.passkeyRegisterFinish(start.token, name.trim(), cred);
      onDone(r.recovery_codes);
    } catch (err) {
      const msg = err instanceof DOMException ? passkeyError(err) : errMsg(err);
      setError(msg);
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Añadir una llave de acceso"
      onClose={onClose}
      width={500}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="submit" form="sec-passkey" className="btn primary" disabled={busy}>
            {busy ? "Esperando al dispositivo…" : "Continuar"}
          </button>
        </>
      }
    >
      <form id="sec-passkey" onSubmit={(e) => void submit(e)} noValidate>
        <p>Tu dispositivo te pedirá la huella, la cara, el PIN o tu llave de seguridad. La llave se guarda en el dispositivo o en tu gestor de contraseñas; RustMail solo guarda su parte pública.</p>
        <label className="field">
          <span>Nombre</span>
          <input value={name} onChange={(e) => setName(e.target.value)} maxLength={60} placeholder="Por ejemplo: MacBook, iPhone" autoComplete="off" />
        </label>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
      </form>
    </Dialog>
  );
}

export function RecoveryCodesDialog({ codes, onClose }: { codes: string[]; onClose: () => void }) {
  const { user } = useAuth();
  const toast = useToast();
  const text = codes.join("\n");
  return (
    <Dialog
      title="Guarda tus códigos de recuperación"
      onClose={onClose}
      width={520}
      footer={
        <button type="button" className="btn primary" onClick={onClose}>
          Hecho, los he guardado
        </button>
      }
    >
      <div className="adm-banner warn" role="alert">
        <AlertTriangle size={18} />
        <span>
          <strong>Solo se muestran ahora.</strong> Si pierdes el móvil o tus llaves, cada código te deja entrar una vez. Guárdalos en un gestor de
          contraseñas o imprímelos.
        </span>
      </div>
      <ol className="sec-codes" aria-label="Códigos de recuperación">
        {codes.map((c) => (
          <li key={c} className="adm-mono">
            {c}
          </li>
        ))}
      </ol>
      <div className="sec-codes-actions">
        <button
          type="button"
          className="btn outline small"
          onClick={() =>
            void navigator.clipboard
              ?.writeText(text)
              .then(() => toast("Códigos copiados."))
              .catch(() => toast("No se pudo copiar. Selecciónalos y cópialos a mano."))
          }
        >
          <Copy size={15} /> Copiar
        </button>
        <button type="button" className="btn outline small" onClick={() => downloadCodes(codes, user?.email ?? "")}>
          <Download size={15} /> Descargar .txt
        </button>
      </div>
    </Dialog>
  );
}

function PasswordDialog({
  title,
  confirmLabel,
  danger,
  children,
  onConfirm,
  onClose,
}: {
  title: string;
  confirmLabel: string;
  danger?: boolean;
  children: ReactNode;
  onConfirm: (password: string) => Promise<void>;
  onClose: () => void;
}) {
  const { user } = useAuth();
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!password) return setError("Escribe tu contraseña.");
    setBusy(true);
    setError(null);
    try {
      await onConfirm(password);
    } catch (err) {
      setError(errMsg(err));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={title}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="submit" form="sec-password" className={`btn primary${danger ? " adm-danger" : ""}`} disabled={busy || !password}>
            {busy ? "Un momento…" : confirmLabel}
          </button>
        </>
      }
    >
      <form id="sec-password" onSubmit={(e) => void submit(e)} noValidate>
        <div className="adm-confirm">{children}</div>
        <input type="email" autoComplete="username" value={user?.email ?? ""} readOnly hidden />
        <label className="field">
          <span>Confirma con tu contraseña</span>
          <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="current-password" />
        </label>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
      </form>
    </Dialog>
  );
}

function RenameDialog({ pk, onClose, onSaved }: { pk: Passkey; onClose: () => void; onSaved: () => Promise<void> }) {
  const [name, setName] = useState(pk.name);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!name.trim()) return setError("El nombre no puede quedar vacío.");
    setBusy(true);
    try {
      await secApi.renamePasskey(pk.id, name.trim());
      await onSaved();
      onClose();
    } catch (err) {
      setError(errMsg(err));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Cambiar el nombre de la llave"
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="submit" form="sec-rename" className="btn primary" disabled={busy}>
            {busy ? "Guardando…" : "Guardar"}
          </button>
        </>
      }
    >
      <form id="sec-rename" onSubmit={(e) => void submit(e)}>
        <label className="field">
          <span>Nombre</span>
          <input value={name} onChange={(e) => setName(e.target.value)} maxLength={60} autoComplete="off" />
        </label>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
      </form>
    </Dialog>
  );
}

// ---------- Sesiones abiertas ----------

const METHOD_TEXT: Record<string, string> = {
  password: "contraseña",
  "password+trusted": "contraseña · dispositivo de confianza",
  totp: "contraseña y código",
  recovery: "contraseña y código de recuperación",
  "password+passkey": "contraseña y llave de acceso",
  passkey: "llave de acceso",
  setup: "instalación",
};

export function SessionsSection() {
  const toast = useToast();
  const { data, error, loading, reload } = useApi(() => secApi.sessions());
  const [closing, setClosing] = useState<SessionInfo | null>(null);
  const [closingAll, setClosingAll] = useState(false);
  const list = data?.sessions ?? [];
  const others = list.filter((s) => !s.current).length;

  return (
    <section className="adm-card" id="sesiones" aria-labelledby="acc-sessions">
      <div className="adm-card-head">
        <h2 id="acc-sessions">Sesiones abiertas</h2>
        <button type="button" className="btn outline small" onClick={() => setClosingAll(true)} disabled={others === 0}>
          <LogOut size={16} /> Cerrar sesión en todos los demás dispositivos
        </button>
      </div>
      <p className="muted adm-lead">Dispositivos y navegadores con tu cuenta abierta. Si no reconoces alguno, cierra su sesión y cambia tu contraseña.</p>
      {loading && !data && <Loading text="Cargando sesiones…" />}
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {list.length > 0 && (
        <ul className="sec-sessions">
          {list.map((s) => (
            <li key={s.id} className={s.current ? "current" : undefined}>
              <span className="sec-icon" aria-hidden="true">
                {s.os === "iPhone" || s.os === "Android" ? <Smartphone size={20} /> : <Monitor size={20} />}
              </span>
              <div className="sec-session-text">
                <span className="sec-session-title">
                  {s.browser} en {s.os}
                  {s.current && <StatusChip tone="ok">Este dispositivo</StatusChip>}
                </span>
                <span className="muted small">
                  {[
                    s.ip ? `IP ${s.ip}` : null,
                    s.current ? "Activa ahora" : s.last_seen_at ? `Última actividad ${relative(s.last_seen_at)}` : null,
                    `Abierta el ${shortDate(s.created_at)}`,
                    s.method && METHOD_TEXT[s.method] ? `con ${METHOD_TEXT[s.method]}` : null,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
              </div>
              {!s.current && (
                <button type="button" className="btn text danger small" onClick={() => setClosing(s)}>
                  Cerrar sesión
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      {closing && (
        <ConfirmDialog
          title="Cerrar sesión"
          confirmLabel="Cerrar sesión"
          onClose={() => setClosing(null)}
          onConfirm={async () => {
            await secApi.revokeSession(closing.id);
            await reload();
            toast("Sesión cerrada.");
          }}
        >
          <p>
            Se cerrará la sesión de <strong>{closing.browser} en {closing.os}</strong>
            {closing.ip ? ` (IP ${closing.ip})` : ""}. Tendrá que volver a iniciar sesión.
          </p>
        </ConfirmDialog>
      )}
      {closingAll && (
        <ConfirmDialog
          title="Cerrar las demás sesiones"
          confirmLabel="Cerrar sesiones"
          onClose={() => setClosingAll(false)}
          onConfirm={async () => {
            const r = await secApi.revokeOthers();
            await reload();
            toast(r.revoked === 0 ? "No había otras sesiones abiertas." : r.revoked === 1 ? "Se ha cerrado 1 sesión." : `Se han cerrado ${r.revoked} sesiones.`);
          }}
        >
          <p>Se cerrará tu sesión en todos los demás dispositivos y navegadores. Esta sesión seguirá abierta.</p>
        </ConfirmDialog>
      )}
    </section>
  );
}
