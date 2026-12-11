import { useMemo, useState, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { Ban, Camera, CheckCircle2, ImageOff, KeyRound, Pencil, Search, Shield, ShieldOff, Smartphone, Trash2, UserPlus, Users } from "lucide-react";
import { api, type AdminUser } from "../api";
import { useAuth } from "../lib/auth";
import { listDate, relative } from "../lib/format";
import { useToast } from "../lib/toast";
import { Avatar, Dialog } from "../lib/ui";
import {
  ActionMenu, AddressInput, ConfirmDialog, EmptyState, ErrorBox, LOCAL_PART_RE, Loading, PageHead, PasswordGenField, StatusChip,
  errMsg, useApi, usePageTitle,
} from "./common";
import { MfaChip, SecurityPolicyCard, useSecurityAdmin } from "./SecurityPolicy";
import { VaultResetWarning } from "../vault/AdminVault";
import { secApi } from "../lib/securityApi";
import { SendLimitsCard } from "./SendLimits";
import { AvatarEditor } from "../account/AvatarEditor";
import { refreshAvatars } from "../lib/avatars";

const nf = new Intl.NumberFormat("es");

type Modal =
  | { kind: "new" }
  | { kind: "name"; user: AdminUser }
  | { kind: "password"; user: AdminUser }
  | { kind: "disable"; user: AdminUser }
  | { kind: "delete"; user: AdminUser }
  | { kind: "reset-mfa"; user: AdminUser }
  | { kind: "photo"; user: AdminUser };

export function UsersPage() {
  usePageTitle("Usuarios");
  const { user: me } = useAuth();
  const toast = useToast();
  const users = useApi(() => api.adminUsers().then((r) => r.users));
  const domains = useApi(() => api.adminDomains().then((r) => r.domains));
  const [q, setQ] = useState("");
  const [modal, setModal] = useState<Modal | null>(null);
  const sec = useSecurityAdmin();

  const list = useMemo(() => {
    const s = q.trim().toLowerCase();
    const all = [...(users.data ?? [])].sort((a, b) => a.email.localeCompare(b.email));
    return s ? all.filter((u) => u.email.toLowerCase().includes(s) || u.name.toLowerCase().includes(s)) : all;
  }, [users.data, q]);

  const replace = (u: AdminUser) => users.setData((l) => (l ?? []).map((x) => (x.id === u.id ? u : x)));
  const { setUser } = useAuth();
  /** Tras cambiar la foto de alguien: la lista, el directorio de fotos y, si es la propia, la cabecera. */
  const photoChanged = (u: AdminUser, avatar_url: string | null) => {
    replace({ ...u, avatar_url });
    if (me && u.id === me.id) setUser({ ...me, avatar_url });
    void refreshAvatars();
  };

  const patch = async (u: AdminUser, p: Parameters<typeof api.adminUpdateUser>[1], msg: string) => {
    try {
      const r = await api.adminUpdateUser(u.id, p);
      replace(r.user);
      toast(msg);
    } catch (err) {
      toast(errMsg(err));
    }
  };

  return (
    <>
      <PageHead
        title="Usuarios"
        subtitle="Cuentas de correo, calendario y reuniones."
        actions={
          <button type="button" className="btn primary" onClick={() => setModal({ kind: "new" })}>
            <UserPlus size={18} /> Nuevo usuario
          </button>
        }
      />
      {users.error && <ErrorBox error={users.error} onRetry={() => void users.reload()} />}
      {!users.data && users.loading && <Loading />}
      {users.data && (
        <>
          <div className="adm-toolbar">
            <label className="adm-search">
              <Search size={18} aria-hidden="true" />
              <input type="search" placeholder="Buscar por nombre o correo" value={q} onChange={(e) => setQ(e.target.value)} aria-label="Buscar usuarios" />
            </label>
            <span className="muted small">
              {list.length === users.data.length ? `${users.data.length} usuario(s)` : `${list.length} de ${users.data.length}`}
            </span>
          </div>
          {list.length === 0 ? (
            <EmptyState icon={<Users size={28} />} title={q ? "Nadie coincide con la búsqueda" : "Aún no hay usuarios"} />
          ) : (
            <div className="adm-table-wrap">
              <table className="adm-table adm-actions-top">
                <thead>
                  <tr>
                    <th>Usuario</th>
                    <th>Estado</th>
                    <th>Verificación</th>
                    <th>Creado</th>
                    <th>Último acceso</th>
                    <th className="num">Mensajes</th>
                    <th className="adm-th-actions">
                      <span className="adm-sr-only">Acciones</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {list.map((u) => {
                    const self = u.id === me?.id;
                    return (
                      <tr key={u.id} className={u.disabled ? "adm-row-off" : undefined}>
                        <td className="adm-td-main">
                          <div className="adm-person">
                            <button type="button" className="avatar-edit-btn" aria-label={`Cambiar la foto de ${u.email}`} onClick={() => setModal({ kind: "photo", user: u })}>
                              <Avatar name={u.name || u.email} src={u.avatar_url ?? null} size={36} />
                            </button>
                            <div className="adm-person-text">
                              <span className="adm-person-name">
                                {u.name || <span className="muted">Sin nombre</span>}
                                {self && <span className="muted small"> (tú)</span>}
                              </span>
                              <span className="muted adm-break">{u.email}</span>
                            </div>
                          </div>
                        </td>
                        <td data-label="Estado">
                          <span className="adm-badges">
                            {u.is_admin && <StatusChip tone="info">Admin</StatusChip>}
                            {u.disabled ? <StatusChip tone="bad">Desactivado</StatusChip> : !u.is_admin && <span className="muted">Activo</span>}
                          </span>
                        </td>
                        <td data-label="Verificación">
                          <MfaChip mfa={sec.byUser[u.id]} />
                        </td>
                        <td data-label="Creado">{listDate(u.created_at)}</td>
                        <td data-label="Último acceso">{u.last_login_at ? <span title={new Date(u.last_login_at * 1000).toLocaleString("es")}>{relative(u.last_login_at)}</span> : <span className="muted">Nunca</span>}</td>
                        <td className="num" data-label="Mensajes">
                          {nf.format(u.message_count)}
                        </td>
                        <td className="adm-td-actions">
                          <ActionMenu
                            label={`Acciones para ${u.email}`}
                            actions={[
                              { label: "Editar nombre", icon: <Pencil size={16} />, onSelect: () => setModal({ kind: "name", user: u }) },
                              { label: "Cambiar foto", icon: <Camera size={16} />, onSelect: () => setModal({ kind: "photo", user: u }) },
                              {
                                label: "Quitar foto",
                                icon: <ImageOff size={16} />,
                                disabled: !u.avatar_url,
                                title: u.avatar_url ? undefined : "No tiene foto",
                                onSelect: () =>
                                  void api
                                    .adminDeleteAvatar(u.id)
                                    .then(() => {
                                      photoChanged(u, null);
                                      toast(`Foto de ${u.email} quitada.`);
                                    })
                                    .catch((err) => toast(errMsg(err))),
                              },
                              { label: "Restablecer contraseña", icon: <KeyRound size={16} />, onSelect: () => setModal({ kind: "password", user: u }) },
                              {
                                label: "Restablecer verificación en dos pasos",
                                icon: <Smartphone size={16} />,
                                disabled: !sec.byUser[u.id]?.mfa_enabled,
                                title: sec.byUser[u.id]?.mfa_enabled ? undefined : "No tiene la verificación en dos pasos activada",
                                onSelect: () => setModal({ kind: "reset-mfa", user: u }),
                              },
                              u.is_admin
                                ? {
                                    label: "Quitar administrador",
                                    icon: <ShieldOff size={16} />,
                                    disabled: self,
                                    title: self ? "No puedes quitarte tu propio permiso" : undefined,
                                    onSelect: () => void patch(u, { is_admin: false }, `${u.email} ya no es administrador.`),
                                  }
                                : {
                                    label: "Hacer administrador",
                                    icon: <Shield size={16} />,
                                    onSelect: () => void patch(u, { is_admin: true }, `${u.email} ahora es administrador.`),
                                  },
                              u.disabled
                                ? {
                                    label: "Activar",
                                    icon: <CheckCircle2 size={16} />,
                                    onSelect: () => void patch(u, { disabled: false }, `${u.email} vuelve a estar activo.`),
                                  }
                                : {
                                    label: "Desactivar",
                                    icon: <Ban size={16} />,
                                    disabled: self,
                                    title: self ? "No puedes desactivarte" : undefined,
                                    onSelect: () => setModal({ kind: "disable", user: u }),
                                  },
                              {
                                label: "Eliminar",
                                icon: <Trash2 size={16} />,
                                danger: true,
                                disabled: self,
                                title: self ? "No puedes eliminar tu propia cuenta" : undefined,
                                onSelect: () => setModal({ kind: "delete", user: u }),
                              },
                            ]}
                          />
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </>
      )}

      <SecurityPolicyCard
        policy={sec.policy}
        onSaved={(p) => sec.setPolicy(p)}
        pending={(users.data ?? []).filter((u) => !u.disabled && !sec.byUser[u.id]?.mfa_enabled).length}
      />
      {sec.error && <ErrorBox error={sec.error} onRetry={() => void sec.reload()} />}
      <SendLimitsCard />

      {modal?.kind === "photo" && (
        <AvatarEditor
          title={`Foto de ${modal.user.name || modal.user.email}`}
          name={modal.user.name || modal.user.email}
          current={modal.user.avatar_url}
          onUpload={async (img) => {
            const r = await api.adminSetAvatar(modal.user.id, img);
            photoChanged(modal.user, r.avatar_url);
            toast(`Foto de ${modal.user.email} actualizada.`);
          }}
          onRemove={async () => {
            await api.adminDeleteAvatar(modal.user.id);
            photoChanged(modal.user, null);
            toast(`Foto de ${modal.user.email} quitada.`);
          }}
          onClose={() => setModal(null)}
        />
      )}
      {modal?.kind === "reset-mfa" && (
        <ConfirmDialog
          title="Restablecer la verificación en dos pasos"
          confirmLabel="Restablecer"
          danger
          onClose={() => setModal(null)}
          onConfirm={async () => {
            await secApi.adminReset(modal.user.id);
            await sec.reload();
            toast(`Verificación en dos pasos de ${modal.user.email} restablecida.`);
          }}
        >
          <p>
            Se quitarán la app de autenticación, las llaves de acceso, los códigos de recuperación y los dispositivos de confianza de{" "}
            <strong>{modal.user.email}</strong>. Podrá entrar solo con su contraseña y volver a activarla.
          </p>
          <p className="muted">Úsalo cuando haya perdido el móvil o sus llaves. Asegúrate antes de que la petición viene de esa persona. Recibirá un aviso en su correo.</p>
        </ConfirmDialog>
      )}
      {modal?.kind === "new" && (
        <NewUserDialog
          domains={(domains.data ?? []).map((d) => d.name)}
          domainsLoading={!domains.data && domains.loading}
          onClose={() => setModal(null)}
          onCreated={(u) => {
            users.setData((l) => [...(l ?? []), u]);
            toast(`Usuario ${u.email} creado.`);
          }}
        />
      )}
      {modal?.kind === "name" && (
        <EditNameDialog
          user={modal.user}
          onClose={() => setModal(null)}
          onSaved={(u) => {
            replace(u);
            toast("Nombre actualizado.");
          }}
        />
      )}
      {modal?.kind === "password" && (
        <ResetPasswordDialog
          user={modal.user}
          onClose={() => setModal(null)}
          onSaved={() => toast(`Contraseña de ${modal.user.email} cambiada.`)}
        />
      )}
      {modal?.kind === "disable" && (
        <ConfirmDialog
          title="Desactivar usuario"
          confirmLabel="Desactivar"
          danger
          onClose={() => setModal(null)}
          onConfirm={async () => {
            const r = await api.adminUpdateUser(modal.user.id, { disabled: true });
            replace(r.user);
            toast(`${modal.user.email} desactivado.`);
          }}
        >
          <p>
            <strong>{modal.user.email}</strong> no podrá iniciar sesión y se cerrarán sus sesiones abiertas. Su buzón se conserva y seguirá
            recibiendo correo. Puedes volver a activarlo cuando quieras.
          </p>
        </ConfirmDialog>
      )}
      {modal?.kind === "delete" && (
        <ConfirmDialog
          title="Eliminar usuario"
          confirmLabel="Eliminar para siempre"
          danger
          requireText={modal.user.email}
          onClose={() => setModal(null)}
          onConfirm={async () => {
            await api.adminDeleteUser(modal.user.id);
            users.setData((l) => (l ?? []).filter((x) => x.id !== modal.user.id));
            toast(`${modal.user.email} eliminado.`);
          }}
        >
          <p>
            Se borrará <strong>{modal.user.email}</strong> con su buzón y <strong>todo su correo</strong> ({nf.format(modal.user.message_count)}{" "}
            mensajes). No se puede deshacer.
          </p>
          <p className="muted">Si solo quieres impedir el acceso, desactívalo en su lugar.</p>
        </ConfirmDialog>
      )}
    </>
  );
}

function NewUserDialog({
  domains,
  domainsLoading,
  onClose,
  onCreated,
}: {
  domains: string[];
  domainsLoading: boolean;
  onClose: () => void;
  onCreated: (u: AdminUser) => void;
}) {
  const [local, setLocal] = useState("");
  const [domain, setDomain] = useState("");
  const [name, setName] = useState("");
  const [password, setPassword] = useState("");
  const [isAdmin, setIsAdmin] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const dom = domain || domains[0] || "";

  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!LOCAL_PART_RE.test(local)) return setError("Escribe la parte de la dirección antes de la @ (letras, números, puntos o guiones).");
    if (!name.trim()) return setError("Escribe el nombre.");
    if (password.length < 8) return setError("La contraseña debe tener al menos 8 caracteres.");
    setBusy(true);
    setError(null);
    try {
      const r = await api.adminCreateUser({ email: `${local}@${dom}`, name: name.trim(), password, is_admin: isAdmin });
      onCreated(r.user);
      onClose();
    } catch (err) {
      setError(errMsg(err));
      setBusy(false);
    }
  };

  const noDomains = !domainsLoading && domains.length === 0;

  return (
    <Dialog
      title="Nuevo usuario"
      onClose={onClose}
      width={520}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="submit" form="adm-new-user" className="btn primary" disabled={busy || noDomains || domainsLoading}>
            {busy ? "Creando…" : "Crear usuario"}
          </button>
        </>
      }
    >
      {noDomains ? (
        <p>
          Primero necesitas un dominio. <Link to="/admin/domains">Añade uno en Dominios</Link>.
        </p>
      ) : (
        <form id="adm-new-user" onSubmit={submit} noValidate>
          <AddressInput label="Dirección de correo" local={local} domain={dom} domains={domains} onLocal={setLocal} onDomain={setDomain} autoFocus />
          <label className="field">
            <span>Nombre</span>
            <input value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" />
          </label>
          <PasswordGenField label="Contraseña inicial" value={password} onChange={setPassword} />
          <p className="adm-hint">Compártela con la persona por un canal seguro; podrá cambiarla en «Configuración de la cuenta».</p>
          <label className="adm-check">
            <input type="checkbox" checked={isAdmin} onChange={(e) => setIsAdmin(e.target.checked)} />
            <span>
              Administrador <span className="muted">— puede gestionar dominios, usuarios y la configuración del servidor</span>
            </span>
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

function EditNameDialog({ user, onClose, onSaved }: { user: AdminUser; onClose: () => void; onSaved: (u: AdminUser) => void }) {
  const [name, setName] = useState(user.name);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!name.trim()) return setError("El nombre no puede quedar vacío.");
    setBusy(true);
    try {
      const r = await api.adminUpdateUser(user.id, { name: name.trim() });
      onSaved(r.user);
      onClose();
    } catch (err) {
      setError(errMsg(err));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Editar nombre"
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="submit" form="adm-edit-name" className="btn primary" disabled={busy}>
            {busy ? "Guardando…" : "Guardar"}
          </button>
        </>
      }
    >
      <form id="adm-edit-name" onSubmit={submit}>
        <p className="muted adm-break">{user.email}</p>
        <label className="field">
          <span>Nombre</span>
          <input value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" />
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

function ResetPasswordDialog({ user, onClose, onSaved }: { user: AdminUser; onClose: () => void; onSaved: () => void }) {
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (password.length < 8) return setError("La contraseña debe tener al menos 8 caracteres.");
    setBusy(true);
    try {
      await api.adminUpdateUser(user.id, { password });
      onSaved();
      onClose();
    } catch (err) {
      setError(errMsg(err));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Restablecer contraseña"
      onClose={onClose}
      width={520}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="submit" form="adm-reset-pw" className="btn primary" disabled={busy || password.length < 8}>
            {busy ? "Guardando…" : "Cambiar contraseña"}
          </button>
        </>
      }
    >
      <form id="adm-reset-pw" onSubmit={submit} noValidate>
        <p className="muted adm-break">{user.email}</p>
        <PasswordGenField label="Nueva contraseña" value={password} onChange={setPassword} />
        <VaultResetWarning userId={user.id} />
        <p className="adm-hint">Copia la contraseña antes de guardar y compártela con la persona por un canal seguro.</p>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
      </form>
    </Dialog>
  );
}
