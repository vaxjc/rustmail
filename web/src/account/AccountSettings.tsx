import { useEffect, useState, type FormEvent } from "react";
import { Link, useLocation } from "react-router-dom";
import { AlertTriangle, Camera, Code2, Key, Plus } from "lucide-react";
import { api, type ApiKey, type ApiKeyScope } from "../api";
import { useAuth } from "../lib/auth";
import { relative } from "../lib/format";
import { useToast } from "../lib/toast";
import { Avatar, Dialog } from "../lib/ui";
import { AppShell } from "../shell/AppShell";
import { ConfirmDialog, EmptyState, ErrorBox, Loading, PageHead, StatusChip, errMsg, useApi, usePageTitle } from "../admin/common";
import { CodeBlock } from "../developers/CodeBlock";
import { SCOPES, cliLogin, exportToken, mcpAdd } from "../developers/snippets";
import { VaultSettings } from "../vault/VaultSettings";
import { changePasswordWithVault } from "../vault/store";
import { SecuritySection, SessionsSection } from "./SecuritySection";
import { AvatarEditor } from "./AvatarEditor";
import { refreshAvatars } from "../lib/avatars";

export function AccountSettings() {
  usePageTitle("Configuración de la cuenta", null);
  const { user } = useAuth();
  const location = useLocation();
  // Enlaces como /settings#claves (desde Desarrolladores): llevar la sección a la vista.
  useEffect(() => {
    const id = location.hash.slice(1);
    if (!id) return;
    const t = window.setTimeout(() => document.getElementById(id)?.scrollIntoView({ block: "start", behavior: "smooth" }), 50);
    return () => window.clearTimeout(t);
  }, [location.hash]);
  if (!user) return null;
  return (
    <AppShell app="account">
      <div className="adm-page">
        <div className="adm-inner adm-narrow">
          <PageHead
            title="Configuración de la cuenta"
            subtitle="Tu perfil, tu contraseña, la verificación en dos pasos, tus sesiones abiertas y tus claves de API."
            actions={
              <Link to="/developers" className="btn outline">
                <Code2 size={16} /> Desarrolladores
              </Link>
            }
          />
          <ProfileSection />
          <PasswordSection />
          <SecuritySection />
          {/* Configuración → Seguridad → Cifrado: clave OpenPGP y Bóveda (ver vault/). */}
          <VaultSettings />
          <SessionsSection />
          <ApiKeysSection />
        </div>
      </div>
    </AppShell>
  );
}

function ProfileSection() {
  const { user, setUser } = useAuth();
  const toast = useToast();
  const [name, setName] = useState(user?.name ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [photo, setPhoto] = useState(false);
  useEffect(() => setName(user?.name ?? ""), [user?.name]);
  if (!user) return null;
  const dirty = name.trim() !== user.name;

  const upload = async (img: Blob) => {
    const r = await api.setAvatar(img);
    setUser({ ...user, avatar_url: r.avatar_url });
    void refreshAvatars();
    toast("Foto actualizada.");
  };
  const removePhoto = async () => {
    await api.deleteAvatar();
    setUser({ ...user, avatar_url: null });
    void refreshAvatars();
    toast("Foto quitada.");
  };

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return setError("El nombre no puede quedar vacío.");
    setBusy(true);
    setError(null);
    try {
      const r = await api.updateAccount(name.trim());
      setUser(r.user);
      toast("Nombre actualizado.");
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="acc-profile">
      <h2 id="acc-profile">Perfil</h2>
      <div className="adm-profile">
        <button type="button" className="avatar-edit-btn" aria-label="Cambiar foto de perfil" onClick={() => setPhoto(true)}>
          <Avatar name={user.name || user.email} src={user.avatar_url ?? null} size={56} />
          <span className="avatar-edit-badge" aria-hidden="true">
            <Camera size={13} />
          </span>
        </button>
        <div className="adm-profile-text">
          <strong>{user.name || "Sin nombre"}</strong>
          <span className="muted">{user.email}</span>
          <span className="adm-profile-photo-actions">
            <button type="button" className="btn text small" onClick={() => setPhoto(true)}>
              Cambiar foto
            </button>
            {user.avatar_url && (
              <button type="button" className="btn text small danger" onClick={() => void removePhoto().catch((e) => setError(errMsg(e)))}>
                Quitar foto
              </button>
            )}
          </span>
        </div>
      </div>
      {photo && (
        <AvatarEditor
          name={user.name || user.email}
          current={user.avatar_url}
          onUpload={upload}
          onRemove={removePhoto}
          onClose={() => setPhoto(false)}
        />
      )}
      <form onSubmit={save}>
        <label className="field">
          <span>Nombre visible</span>
          <input value={name} onChange={(e) => setName(e.target.value)} autoComplete="name" maxLength={120} />
        </label>
        <p className="adm-hint">Es el nombre que verán los destinatarios de tus correos e invitaciones. La dirección de correo solo la puede cambiar un administrador.</p>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="adm-form-actions">
          <button className="btn primary" disabled={busy || !dirty}>
            {busy ? "Guardando…" : "Guardar"}
          </button>
        </div>
      </form>
    </section>
  );
}

function PasswordSection() {
  const { user } = useAuth();
  const toast = useToast();
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!current) return setError("Escribe tu contraseña actual.");
    if (next.length < 8) return setError("La nueva contraseña debe tener al menos 8 caracteres.");
    if (next !== confirm) return setError("Las contraseñas nuevas no coinciden.");
    setBusy(true);
    setError(null);
    try {
      // Con clave de cifrado, K se vuelve a envolver aquí con la contraseña nueva.
      await changePasswordWithVault(current, next);
      setCurrent("");
      setNext("");
      setConfirm("");
      toast("Contraseña cambiada. Se han cerrado tus demás sesiones.");
    } catch (err) {
      setError(errMsg(err, "No se pudo cambiar la contraseña"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="acc-password">
      <h2 id="acc-password">Contraseña</h2>
      <form onSubmit={save}>
        {/* Campo oculto para que los gestores de contraseñas asocien la cuenta. */}
        <input type="email" autoComplete="username" value={user?.email ?? ""} readOnly hidden />
        <label className="field">
          <span>Contraseña actual</span>
          <input type="password" value={current} onChange={(e) => setCurrent(e.target.value)} autoComplete="current-password" />
        </label>
        <div className="adm-grid-2">
          <label className="field">
            <span>Nueva contraseña</span>
            <input type="password" value={next} onChange={(e) => setNext(e.target.value)} autoComplete="new-password" minLength={8} />
          </label>
          <label className="field">
            <span>Repite la nueva contraseña</span>
            <input
              type="password"
              value={confirm}
              onChange={(e) => setConfirm(e.target.value)}
              autoComplete="new-password"
              aria-invalid={!!confirm && confirm !== next}
            />
          </label>
        </div>
        <p className="adm-hint">Mínimo 8 caracteres. Al cambiarla se cerrará la sesión en tus otros dispositivos.</p>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="adm-form-actions">
          <button className="btn primary" disabled={busy || !current || !next || !confirm}>
            {busy ? "Cambiando…" : "Cambiar contraseña"}
          </button>
        </div>
      </form>
    </section>
  );
}

// ---------- Claves de API ----------

const EXPIRY_OPTIONS: { value: string; label: string }[] = [
  { value: "30", label: "30 días" },
  { value: "90", label: "90 días" },
  { value: "180", label: "180 días" },
  { value: "365", label: "365 días" },
  { value: "never", label: "Sin caducidad" },
];

const shortDate = (unix: number) => new Date(unix * 1000).toLocaleDateString("es", { day: "numeric", month: "short", year: "numeric" });

function ScopeTag({ scope }: { scope: ApiKeyScope }) {
  return <span className={`dev-scope ${scope}`} title={SCOPES[scope].help}>{SCOPES[scope].label}</span>;
}

function Expiry({ k }: { k: ApiKey }) {
  if (k.expires_at === null) return <span className="muted">Nunca</span>;
  const now = Date.now() / 1000;
  if (k.expires_at <= now) return <StatusChip tone="bad">Caducada</StatusChip>;
  if (k.expires_at - now < 7 * 86400) return <StatusChip tone="warn">{shortDate(k.expires_at)}</StatusChip>;
  return <span>{shortDate(k.expires_at)}</span>;
}

function ApiKeysSection() {
  const toast = useToast();
  const { data, error, loading, reload } = useApi(() => api.apiKeys());
  const [creating, setCreating] = useState(false);
  const [revoking, setRevoking] = useState<ApiKey | null>(null);
  const keys = data?.keys ?? [];

  return (
    <section className="adm-card dev-keys" id="claves" aria-labelledby="acc-keys">
      <div className="adm-card-head">
        <h2 id="acc-keys">Claves de API</h2>
        <button type="button" className="btn primary small" onClick={() => setCreating(true)}>
          <Plus size={16} /> Nueva clave
        </button>
      </div>
      <p className="muted adm-lead">
        Para scripts, la CLI <code>rustmail-cli</code> y asistentes de IA (MCP). Cada clave actúa en tu nombre con el alcance que elijas y se puede revocar
        en cualquier momento. <Link to="/developers">Guía para desarrolladores</Link>
      </p>

      {loading && !data && <Loading text="Cargando claves…" />}
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {data && keys.length === 0 && (
        <EmptyState icon={<Key size={24} />} title="Todavía no tienes claves">
          Crea una para usar la API, la CLI o un asistente de IA.
        </EmptyState>
      )}
      {keys.length > 0 && (
        <div className="adm-table-wrap">
          <table className="adm-table adm-actions-top dev-keys-table">
            <thead>
              <tr>
                <th>Nombre</th>
                <th>Alcance</th>
                <th>Creada</th>
                <th>Último uso</th>
                <th>Caduca</th>
                <th className="adm-th-actions">
                  <span className="adm-sr-only">Acciones</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {keys.map((k) => (
                <tr key={k.id}>
                  <td className="adm-td-main">
                    <div className="adm-person-text">
                      <span className="adm-person-name">{k.name}</span>
                      <code className="adm-mono muted">{k.prefix}…</code>
                    </div>
                  </td>
                  <td data-label="Alcance">
                    <ScopeTag scope={k.scope} />
                  </td>
                  <td data-label="Creada">{shortDate(k.created_at)}</td>
                  <td data-label="Último uso" title={k.last_used_at ? new Date(k.last_used_at * 1000).toLocaleString("es") : undefined}>
                    {k.last_used_at ? relative(k.last_used_at) : <span className="muted">Nunca</span>}
                  </td>
                  <td data-label="Caduca">
                    <Expiry k={k} />
                  </td>
                  <td className="adm-td-actions">
                    <button type="button" className="btn text danger small" onClick={() => setRevoking(k)}>
                      Revocar
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {creating && <NewKeyDialog onClose={() => setCreating(false)} onCreated={() => void reload()} />}
      {revoking && (
        <ConfirmDialog
          title={`Revocar «${revoking.name}»`}
          confirmLabel="Revocar clave"
          danger
          onClose={() => setRevoking(null)}
          onConfirm={async () => {
            await api.revokeApiKey(revoking.id);
            await reload();
            toast(`Clave «${revoking.name}» revocada.`);
          }}
        >
          <p>
            La clave <code className="adm-mono">{revoking.prefix}…</code> dejará de funcionar al instante. Los scripts, la CLI o los asistentes que la
            usen recibirán un error 401.
          </p>
          <p>No se puede deshacer: si la necesitas de nuevo, crea otra.</p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function NewKeyDialog({ onClose, onCreated }: { onClose: () => void; onCreated: () => void }) {
  const { user } = useAuth();
  const [name, setName] = useState("");
  const [scope, setScope] = useState<ApiKeyScope>("read");
  const [expiry, setExpiry] = useState("90");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [created, setCreated] = useState<{ key: ApiKey; token: string } | null>(null);
  const scopes: ApiKeyScope[] = user?.is_admin ? ["read", "write", "admin"] : ["read", "write"];

  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!name.trim()) return setError("Ponle un nombre para reconocerla.");
    setBusy(true);
    setError(null);
    try {
      const r = await api.createApiKey({ name: name.trim(), scope, expires_in_days: expiry === "never" ? null : Number(expiry) });
      setCreated(r);
      onCreated();
    } catch (err) {
      setError(errMsg(err, "No se pudo crear la clave"));
    } finally {
      setBusy(false);
    }
  };

  if (created) {
    return (
      <Dialog
        title="Clave creada"
        onClose={onClose}
        width={600}
        footer={
          <button type="button" className="btn primary" onClick={onClose}>
            Hecho, ya la he guardado
          </button>
        }
      >
        <div className="adm-banner warn" role="alert">
          <AlertTriangle size={18} />
          <span>
            <strong>Cópiala ahora: no volverás a verla.</strong> Guárdala como una contraseña (en un gestor de contraseñas o un secreto de CI). Si la
            pierdes, revócala y crea otra.
          </span>
        </div>
        <CodeBlock code={created.token} label={`${created.key.name} · ${SCOPES[created.key.scope].label}`} copyLabel="Copiar clave" wrap />
        <h3 className="dev-snippets-title">Úsala</h3>
        <CodeBlock code={exportToken(created.token)} label="Variable de entorno (scripts y curl)" copyLabel="Copiar" compact wrap />
        <CodeBlock code={mcpAdd()} label="Asistente de IA (MCP) — con la variable anterior definida" copyLabel="Copiar" compact />
        <CodeBlock code={cliLogin()} label="CLI rustmail-cli — pega la clave cuando te la pida" copyLabel="Copiar" compact />
      </Dialog>
    );
  }

  return (
    <Dialog
      title="Nueva clave de API"
      onClose={onClose}
      width={560}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" disabled={busy || !name.trim()} onClick={() => void submit()}>
            {busy ? "Creando…" : "Crear clave"}
          </button>
        </>
      }
    >
      <form onSubmit={(e) => void submit(e)}>
        <label className="field">
          <span>Nombre</span>
          <input value={name} onChange={(e) => setName(e.target.value)} maxLength={80} placeholder="Por ejemplo: Informes semanales" autoComplete="off" />
        </label>
        <fieldset className="adm-fieldset">
          <legend>Alcance</legend>
          <div className="adm-radios">
            {scopes.map((s) => (
              <label key={s} className={`adm-radio${scope === s ? " on" : ""}`}>
                <input type="radio" name="scope" value={s} checked={scope === s} onChange={() => setScope(s)} />
                <span>
                  <strong>{SCOPES[s].label}</strong>
                  <span className="muted small">{SCOPES[s].help}</span>
                </span>
              </label>
            ))}
          </div>
        </fieldset>
        <label className="field">
          <span>Caducidad</span>
          <select value={expiry} onChange={(e) => setExpiry(e.target.value)}>
            {EXPIRY_OPTIONS.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </select>
        </label>
        {expiry === "never" && <p className="adm-hint">Una clave sin caducidad funciona hasta que la revoques. Úsala solo si la guardas en un sitio seguro.</p>}
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <button type="submit" hidden aria-hidden="true" tabIndex={-1} />
      </form>
    </Dialog>
  );
}
