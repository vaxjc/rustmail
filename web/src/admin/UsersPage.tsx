import { MailQuotaDefaultCard, UserQuotaDialog } from "../mail/features/AdminQuotas";
import { useT as useMailFeaturesT } from "../mail/features/features.i18n";
import { useMemo, useState, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { Ban, Camera, CheckCircle2, HardDrive, ImageOff, KeyRound, Pencil, Search, Shield, ShieldOff, Smartphone, Trash2, UserPlus, Users } from "lucide-react";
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
import { intlLocale } from "../lib/i18n";
import { useT } from "./i18n";

const nf = { format: (n: number) => n.toLocaleString(intlLocale()) };

type Modal =
  | { kind: "new" }
  | { kind: "name"; user: AdminUser }
  | { kind: "password"; user: AdminUser }
  | { kind: "disable"; user: AdminUser }
  | { kind: "delete"; user: AdminUser }
  | { kind: "reset-mfa"; user: AdminUser }
  | { kind: "photo"; user: AdminUser };

export function UsersPage() {
  const t = useT();
  const ft = useMailFeaturesT();
  usePageTitle(t("nav.users"));
  // Mail storage of one user (⋮ menu → "Mail storage…"); `quotaVersion` refreshes the default card.
  const [quotaUser, setQuotaUser] = useState<AdminUser | null>(null);
  const [quotaVersion, setQuotaVersion] = useState(0);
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
  /** After changing someone's photo: the list, the photo directory and, if it's your own, the header. */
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
        title={t("nav.users")}
        subtitle={t("users.subtitle")}
        actions={
          <button type="button" className="btn primary" onClick={() => setModal({ kind: "new" })}>
            <UserPlus size={18} /> {t("users.new")}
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
              <input type="search" placeholder={t("users.searchPlaceholder")} value={q} onChange={(e) => setQ(e.target.value)} aria-label={t("users.searchLabel")} />
            </label>
            <span className="muted small">
              {list.length === users.data.length ? t("users.count", { count: users.data.length }) : t("users.filtered", { shown: list.length, total: users.data.length })}
            </span>
          </div>
          {list.length === 0 ? (
            <EmptyState icon={<Users size={28} />} title={q ? t("users.noMatch") : t("users.empty")} />
          ) : (
            <div className="adm-table-wrap">
              <table className="adm-table adm-actions-top">
                <thead>
                  <tr>
                    <th>{t("users.col.user")}</th>
                    <th>{t("users.col.status")}</th>
                    <th>{t("users.col.mfa")}</th>
                    <th>{t("users.col.created")}</th>
                    <th>{t("users.col.lastLogin")}</th>
                    <th className="num">{t("users.col.messages")}</th>
                    <th className="adm-th-actions">
                      <span className="adm-sr-only">{t("word.actions")}</span>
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
                            <button type="button" className="avatar-edit-btn" aria-label={t("users.changePhotoOf", { email: u.email })} onClick={() => setModal({ kind: "photo", user: u })}>
                              <Avatar name={u.name || u.email} src={u.avatar_url ?? null} size={36} />
                            </button>
                            <div className="adm-person-text">
                              <span className="adm-person-name">
                                {u.name || <span className="muted">{t("users.noName")}</span>}
                                {self && <span className="muted small">{t("users.you")}</span>}
                              </span>
                              <span className="muted adm-break">{u.email}</span>
                            </div>
                          </div>
                        </td>
                        <td data-label={t("users.col.status")}>
                          <span className="adm-badges">
                            {u.is_admin && <StatusChip tone="info">{t("users.admin")}</StatusChip>}
                            {u.disabled ? <StatusChip tone="bad">{t("users.disabled")}</StatusChip> : !u.is_admin && <span className="muted">{t("users.active")}</span>}
                          </span>
                        </td>
                        <td data-label={t("users.col.mfa")}>
                          <MfaChip mfa={sec.byUser[u.id]} />
                        </td>
                        <td data-label={t("users.col.created")}>{listDate(u.created_at)}</td>
                        <td data-label={t("users.col.lastLogin")}>{u.last_login_at ? <span title={new Date(u.last_login_at * 1000).toLocaleString(intlLocale())}>{relative(u.last_login_at)}</span> : <span className="muted">{t("word.never")}</span>}</td>
                        <td className="num" data-label={t("users.col.messages")}>
                          {nf.format(u.message_count)}
                        </td>
                        <td className="adm-td-actions">
                          <ActionMenu
                            label={t("users.actionsFor", { email: u.email })}
                            actions={[
                              { label: t("users.editName"), icon: <Pencil size={16} />, onSelect: () => setModal({ kind: "name", user: u }) },
                              { label: t("users.changePhoto"), icon: <Camera size={16} />, onSelect: () => setModal({ kind: "photo", user: u }) },
                              {
                                label: t("users.removePhoto"),
                                icon: <ImageOff size={16} />,
                                disabled: !u.avatar_url,
                                title: u.avatar_url ? undefined : t("users.noPhoto"),
                                onSelect: () =>
                                  void api
                                    .adminDeleteAvatar(u.id)
                                    .then(() => {
                                      photoChanged(u, null);
                                      toast(t("users.photoRemoved", { email: u.email }));
                                    })
                                    .catch((err) => toast(errMsg(err))),
                              },
                              { label: ft("admin.menuItem"), icon: <HardDrive size={16} />, onSelect: () => setQuotaUser(u) },
                              { label: t("users.resetPassword"), icon: <KeyRound size={16} />, onSelect: () => setModal({ kind: "password", user: u }) },
                              {
                                label: t("users.resetMfa"),
                                icon: <Smartphone size={16} />,
                                disabled: !sec.byUser[u.id]?.mfa_enabled,
                                title: sec.byUser[u.id]?.mfa_enabled ? undefined : t("users.noMfa"),
                                onSelect: () => setModal({ kind: "reset-mfa", user: u }),
                              },
                              u.is_admin
                                ? {
                                    label: t("users.removeAdmin"),
                                    icon: <ShieldOff size={16} />,
                                    disabled: self,
                                    title: self ? t("users.cantRemoveOwnAdmin") : undefined,
                                    onSelect: () => void patch(u, { is_admin: false }, t("users.noLongerAdmin", { email: u.email })),
                                  }
                                : {
                                    label: t("users.makeAdmin"),
                                    icon: <Shield size={16} />,
                                    onSelect: () => void patch(u, { is_admin: true }, t("users.nowAdmin", { email: u.email })),
                                  },
                              u.disabled
                                ? {
                                    label: t("users.enable"),
                                    icon: <CheckCircle2 size={16} />,
                                    onSelect: () => void patch(u, { disabled: false }, t("users.activeAgain", { email: u.email })),
                                  }
                                : {
                                    label: t("users.disable"),
                                    icon: <Ban size={16} />,
                                    disabled: self,
                                    title: self ? t("users.cantDisableSelf") : undefined,
                                    onSelect: () => setModal({ kind: "disable", user: u }),
                                  },
                              {
                                label: t("action.delete"),
                                icon: <Trash2 size={16} />,
                                danger: true,
                                disabled: self,
                                title: self ? t("users.cantDeleteSelf") : undefined,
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

      <div className="adm-sections">
      <SecurityPolicyCard
        policy={sec.policy}
        onSaved={(p) => sec.setPolicy(p)}
        pending={(users.data ?? []).filter((u) => !u.disabled && !sec.byUser[u.id]?.mfa_enabled).length}
      />
      {sec.error && <ErrorBox error={sec.error} onRetry={() => void sec.reload()} />}
      <SendLimitsCard />
      {/* Mail storage: the default limit here; each user's own limit from the row's ⋮ menu. */}
      <MailQuotaDefaultCard version={quotaVersion} />
      </div>
      {quotaUser && (
        <UserQuotaDialog userId={quotaUser.id} email={quotaUser.email} onClose={() => setQuotaUser(null)} onSaved={() => setQuotaVersion((v) => v + 1)} />
      )}

      {modal?.kind === "photo" && (
        <AvatarEditor
          title={t("users.photoTitle", { name: modal.user.name || modal.user.email })}
          name={modal.user.name || modal.user.email}
          current={modal.user.avatar_url}
          onUpload={async (img) => {
            const r = await api.adminSetAvatar(modal.user.id, img);
            photoChanged(modal.user, r.avatar_url);
            toast(t("users.photoUpdated", { email: modal.user.email }));
          }}
          onRemove={async () => {
            await api.adminDeleteAvatar(modal.user.id);
            photoChanged(modal.user, null);
            toast(t("users.photoRemoved", { email: modal.user.email }));
          }}
          onClose={() => setModal(null)}
        />
      )}
      {modal?.kind === "reset-mfa" && (
        <ConfirmDialog
          title={t("users.resetMfaTitle")}
          confirmLabel={t("users.reset")}
          danger
          onClose={() => setModal(null)}
          onConfirm={async () => {
            await secApi.adminReset(modal.user.id);
            await sec.reload();
            toast(t("users.mfaReset", { email: modal.user.email }));
          }}
        >
          <p>{t.rich("users.resetMfaBody", { email: modal.user.email, b: (c) => <strong>{c}</strong> })}</p>
          <p className="muted">{t("users.resetMfaHint")}</p>
        </ConfirmDialog>
      )}
      {modal?.kind === "new" && (
        <NewUserDialog
          domains={(domains.data ?? []).map((d) => d.name)}
          domainsLoading={!domains.data && domains.loading}
          onClose={() => setModal(null)}
          onCreated={(u) => {
            users.setData((l) => [...(l ?? []), u]);
            toast(t("users.created", { email: u.email }));
          }}
        />
      )}
      {modal?.kind === "name" && (
        <EditNameDialog
          user={modal.user}
          onClose={() => setModal(null)}
          onSaved={(u) => {
            replace(u);
            toast(t("users.nameUpdated"));
          }}
        />
      )}
      {modal?.kind === "password" && (
        <ResetPasswordDialog
          user={modal.user}
          onClose={() => setModal(null)}
          onSaved={() => toast(t("users.passwordChanged", { email: modal.user.email }))}
        />
      )}
      {modal?.kind === "disable" && (
        <ConfirmDialog
          title={t("users.disableTitle")}
          confirmLabel={t("users.disable")}
          danger
          onClose={() => setModal(null)}
          onConfirm={async () => {
            const r = await api.adminUpdateUser(modal.user.id, { disabled: true });
            replace(r.user);
            toast(t("users.disabledToast", { email: modal.user.email }));
          }}
        >
          <p>{t.rich("users.disableBody", { email: modal.user.email, b: (c) => <strong>{c}</strong> })}</p>
        </ConfirmDialog>
      )}
      {modal?.kind === "delete" && (
        <ConfirmDialog
          title={t("users.deleteTitle")}
          confirmLabel={t("users.deleteForever")}
          danger
          requireText={modal.user.email}
          onClose={() => setModal(null)}
          onConfirm={async () => {
            await api.adminDeleteUser(modal.user.id);
            users.setData((l) => (l ?? []).filter((x) => x.id !== modal.user.id));
            toast(t("users.deleted", { email: modal.user.email }));
          }}
        >
          <p>
            {t.rich("users.deleteBody", {
              email: modal.user.email,
              count: modal.user.message_count,
              b: (c) => <strong>{c}</strong>,
              all: (c) => <strong>{c}</strong>,
            })}
          </p>
          <p className="muted">{t("users.deleteHint")}</p>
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
  const t = useT();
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
    if (!LOCAL_PART_RE.test(local)) return setError(t("users.errLocal"));
    if (!name.trim()) return setError(t("users.errName"));
    if (password.length < 8) return setError(t("users.errPassword"));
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
      title={t("users.new")}
      onClose={onClose}
      width={520}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="submit" form="adm-new-user" className="btn primary" disabled={busy || noDomains || domainsLoading}>
            {busy ? t("users.creating") : t("users.create")}
          </button>
        </>
      }
    >
      {noDomains ? (
        <p>{t.rich("users.needDomain", { a: (c) => <Link to="/admin/domains">{c}</Link> })}</p>
      ) : (
        <form id="adm-new-user" onSubmit={submit} noValidate>
          <AddressInput label={t("users.address")} local={local} domain={dom} domains={domains} onLocal={setLocal} onDomain={setDomain} autoFocus />
          <label className="field">
            <span>{t("word.name")}</span>
            <input value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" />
          </label>
          <PasswordGenField label={t("users.initialPassword")} value={password} onChange={setPassword} />
          <p className="adm-hint">{t("users.initialPasswordHint")}</p>
          <label className="adm-check">
            <input type="checkbox" checked={isAdmin} onChange={(e) => setIsAdmin(e.target.checked)} />
            <span>{t.rich("users.adminCheck", { muted: (c) => <span className="muted">{c}</span> })}</span>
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
  const t = useT();
  const [name, setName] = useState(user.name);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!name.trim()) return setError(t("users.errNameEmpty"));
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
      title={t("users.editName")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="submit" form="adm-edit-name" className="btn primary" disabled={busy}>
            {busy ? t("action.saving") : t("action.save")}
          </button>
        </>
      }
    >
      <form id="adm-edit-name" onSubmit={submit}>
        <p className="muted adm-break">{user.email}</p>
        <label className="field">
          <span>{t("word.name")}</span>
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
  const t = useT();
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (password.length < 8) return setError(t("users.errPassword"));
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
      title={t("users.resetPassword")}
      onClose={onClose}
      width={520}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="submit" form="adm-reset-pw" className="btn primary" disabled={busy || password.length < 8}>
            {busy ? t("action.saving") : t("users.changePassword")}
          </button>
        </>
      }
    >
      <form id="adm-reset-pw" onSubmit={submit} noValidate>
        <p className="muted adm-break">{user.email}</p>
        <PasswordGenField label={t("users.newPassword")} value={password} onChange={setPassword} />
        <VaultResetWarning userId={user.id} />
        <p className="adm-hint">{t("users.resetPasswordHint")}</p>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
      </form>
    </Dialog>
  );
}
