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
import { LanguageSection } from "./LanguageSection";
import { useT } from "./i18n";
import { formatDateTime, intlLocale } from "../lib/i18n";

export function AccountSettings() {
  const t = useT();
  usePageTitle(t("page.title"), null);
  const { user } = useAuth();
  const location = useLocation();
  // Links like /settings#claves (from Developers): scroll the section into view.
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
            title={t("page.title")}
            subtitle={t("page.subtitle")}
            actions={
              <Link to="/developers" className="btn outline">
                <Code2 size={16} /> {t("app.developers")}
              </Link>
            }
          />
          <ProfileSection />
          <PasswordSection />
          <LanguageSection />
          <SecuritySection />
          {/* Settings → Security → Encryption: OpenPGP key and Vault (see vault/). */}
          <VaultSettings />
          <SessionsSection />
          <ApiKeysSection />
        </div>
      </div>
    </AppShell>
  );
}

function ProfileSection() {
  const t = useT();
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
    toast(t("profile.photoUpdated"));
  };
  const removePhoto = async () => {
    await api.deleteAvatar();
    setUser({ ...user, avatar_url: null });
    void refreshAvatars();
    toast(t("profile.photoRemoved"));
  };

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return setError(t("profile.nameRequired"));
    setBusy(true);
    setError(null);
    try {
      const r = await api.updateAccount(name.trim());
      setUser(r.user);
      toast(t("profile.nameUpdated"));
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="acc-profile">
      <h2 id="acc-profile">{t("profile.title")}</h2>
      <div className="adm-profile">
        <button type="button" className="avatar-edit-btn" aria-label={t("profile.changePhotoAria")} onClick={() => setPhoto(true)}>
          <Avatar name={user.name || user.email} src={user.avatar_url ?? null} size={56} />
          <span className="avatar-edit-badge" aria-hidden="true">
            <Camera size={13} />
          </span>
        </button>
        <div className="adm-profile-text">
          <strong>{user.name || t("profile.noName")}</strong>
          <span className="muted">{user.email}</span>
          <span className="adm-profile-photo-actions">
            <button type="button" className="btn text small" onClick={() => setPhoto(true)}>
              {t("profile.changePhoto")}
            </button>
            {user.avatar_url && (
              <button type="button" className="btn text small danger" onClick={() => void removePhoto().catch((e) => setError(errMsg(e)))}>
                {t("profile.removePhoto")}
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
          <span>{t("profile.displayName")}</span>
          <input value={name} onChange={(e) => setName(e.target.value)} autoComplete="name" maxLength={120} />
        </label>
        <p className="adm-hint">{t("profile.displayNameHint")}</p>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="adm-form-actions">
          <button className="btn primary" disabled={busy || !dirty}>
            {busy ? t("action.saving") : t("action.save")}
          </button>
        </div>
      </form>
    </section>
  );
}

function PasswordSection() {
  const t = useT();
  const { user } = useAuth();
  const toast = useToast();
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!current) return setError(t("password.currentRequired"));
    if (next.length < 8) return setError(t("password.tooShort"));
    if (next !== confirm) return setError(t("password.mismatch"));
    setBusy(true);
    setError(null);
    try {
      // With an encryption key, K is rewrapped here with the new password.
      await changePasswordWithVault(current, next);
      setCurrent("");
      setNext("");
      setConfirm("");
      toast(t("password.changed"));
    } catch (err) {
      setError(errMsg(err, t("password.failed")));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="adm-card" aria-labelledby="acc-password">
      <h2 id="acc-password">{t("password.title")}</h2>
      <form onSubmit={save}>
        {/* Hidden field so password managers associate the account. */}
        <input type="email" autoComplete="username" value={user?.email ?? ""} readOnly hidden />
        <label className="field">
          <span>{t("password.current")}</span>
          <input type="password" value={current} onChange={(e) => setCurrent(e.target.value)} autoComplete="current-password" />
        </label>
        <div className="adm-grid-2">
          <label className="field">
            <span>{t("password.new")}</span>
            <input type="password" value={next} onChange={(e) => setNext(e.target.value)} autoComplete="new-password" minLength={8} />
          </label>
          <label className="field">
            <span>{t("password.repeat")}</span>
            <input
              type="password"
              value={confirm}
              onChange={(e) => setConfirm(e.target.value)}
              autoComplete="new-password"
              aria-invalid={!!confirm && confirm !== next}
            />
          </label>
        </div>
        <p className="adm-hint">{t("password.hint")}</p>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="adm-form-actions">
          <button className="btn primary" disabled={busy || !current || !next || !confirm}>
            {busy ? t("password.changing") : t("password.submit")}
          </button>
        </div>
      </form>
    </section>
  );
}

// ---------- API keys ----------

const EXPIRY_OPTIONS = ["30", "90", "180", "365", "never"] as const;

const shortDate = (unix: number) => new Date(unix * 1000).toLocaleDateString(intlLocale(), { day: "numeric", month: "short", year: "numeric" });

function ScopeTag({ scope }: { scope: ApiKeyScope }) {
  return <span className={`dev-scope ${scope}`} title={SCOPES[scope].help}>{SCOPES[scope].label}</span>;
}

function Expiry({ k }: { k: ApiKey }) {
  const t = useT();
  if (k.expires_at === null) return <span className="muted">{t("word.never")}</span>;
  const now = Date.now() / 1000;
  if (k.expires_at <= now) return <StatusChip tone="bad">{t("keys.expired")}</StatusChip>;
  if (k.expires_at - now < 7 * 86400) return <StatusChip tone="warn">{shortDate(k.expires_at)}</StatusChip>;
  return <span>{shortDate(k.expires_at)}</span>;
}

function ApiKeysSection() {
  const t = useT();
  const toast = useToast();
  const { data, error, loading, reload } = useApi(() => api.apiKeys());
  const [creating, setCreating] = useState(false);
  const [revoking, setRevoking] = useState<ApiKey | null>(null);
  const keys = data?.keys ?? [];

  return (
    <section className="adm-card dev-keys" id="claves" aria-labelledby="acc-keys">
      <div className="adm-card-head">
        <h2 id="acc-keys">{t("keys.title")}</h2>
        <button type="button" className="btn primary small" onClick={() => setCreating(true)}>
          <Plus size={16} /> {t("keys.new")}
        </button>
      </div>
      <p className="muted adm-lead">{t.rich("keys.lead", { code: (c) => <code>{c}</code>, link: (c) => <Link to="/developers">{c}</Link> })}</p>

      {loading && !data && <Loading text={t("keys.loading")} />}
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {data && keys.length === 0 && (
        <EmptyState icon={<Key size={24} />} title={t("keys.emptyTitle")}>
          {t("keys.emptyBody")}
        </EmptyState>
      )}
      {keys.length > 0 && (
        <div className="adm-table-wrap">
          <table className="adm-table adm-actions-top dev-keys-table">
            <thead>
              <tr>
                <th>{t("word.name")}</th>
                <th>{t("keys.col.scope")}</th>
                <th>{t("keys.col.created")}</th>
                <th>{t("keys.col.lastUsed")}</th>
                <th>{t("keys.col.expires")}</th>
                <th className="adm-th-actions">
                  <span className="adm-sr-only">{t("word.actions")}</span>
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
                  <td data-label={t("keys.col.scope")}>
                    <ScopeTag scope={k.scope} />
                  </td>
                  <td data-label={t("keys.col.created")}>{shortDate(k.created_at)}</td>
                  <td data-label={t("keys.col.lastUsed")} title={k.last_used_at ? formatDateTime(k.last_used_at * 1000) : undefined}>
                    {k.last_used_at ? relative(k.last_used_at) : <span className="muted">{t("word.never")}</span>}
                  </td>
                  <td data-label={t("keys.col.expires")}>
                    <Expiry k={k} />
                  </td>
                  <td className="adm-td-actions">
                    <button type="button" className="btn text danger small" onClick={() => setRevoking(k)}>
                      {t("keys.revoke")}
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
          title={t("keys.revokeTitle", { name: revoking.name })}
          confirmLabel={t("keys.revokeConfirm")}
          danger
          onClose={() => setRevoking(null)}
          onConfirm={async () => {
            await api.revokeApiKey(revoking.id);
            await reload();
            toast(t("keys.revoked", { name: revoking.name }));
          }}
        >
          <p>{t.rich("keys.revokeBody", { prefix: revoking.prefix, code: (c) => <code className="adm-mono">{c}</code> })}</p>
          <p>{t("keys.revokeUndo")}</p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function NewKeyDialog({ onClose, onCreated }: { onClose: () => void; onCreated: () => void }) {
  const t = useT();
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
    if (!name.trim()) return setError(t("newKey.nameRequired"));
    setBusy(true);
    setError(null);
    try {
      const r = await api.createApiKey({ name: name.trim(), scope, expires_in_days: expiry === "never" ? null : Number(expiry) });
      setCreated(r);
      onCreated();
    } catch (err) {
      setError(errMsg(err, t("newKey.failed")));
    } finally {
      setBusy(false);
    }
  };

  if (created) {
    return (
      <Dialog
        title={t("newKey.createdTitle")}
        onClose={onClose}
        width={600}
        footer={
          <button type="button" className="btn primary" onClick={onClose}>
            {t("newKey.saved")}
          </button>
        }
      >
        <div className="adm-banner warn" role="alert">
          <AlertTriangle size={18} />
          <span>{t.rich("newKey.copyNow", { b: (c) => <strong>{c}</strong> })}</span>
        </div>
        <CodeBlock code={created.token} label={`${created.key.name} · ${SCOPES[created.key.scope].label}`} copyLabel={t("newKey.copy")} wrap />
        <h3 className="dev-snippets-title">{t("newKey.useIt")}</h3>
        <CodeBlock code={exportToken(created.token)} label={t("newKey.envVar")} copyLabel={t("action.copy")} compact wrap />
        <CodeBlock code={mcpAdd()} label={t("newKey.mcp")} copyLabel={t("action.copy")} compact />
        <CodeBlock code={cliLogin()} label={t("newKey.cli")} copyLabel={t("action.copy")} compact />
      </Dialog>
    );
  }

  return (
    <Dialog
      title={t("newKey.title")}
      onClose={onClose}
      width={560}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy || !name.trim()} onClick={() => void submit()}>
            {busy ? t("newKey.creating") : t("newKey.create")}
          </button>
        </>
      }
    >
      <form onSubmit={(e) => void submit(e)}>
        <label className="field">
          <span>{t("word.name")}</span>
          <input value={name} onChange={(e) => setName(e.target.value)} maxLength={80} placeholder={t("newKey.namePlaceholder")} autoComplete="off" />
        </label>
        <fieldset className="adm-fieldset">
          <legend>{t("newKey.scope")}</legend>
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
          <span>{t("newKey.expiry")}</span>
          <select value={expiry} onChange={(e) => setExpiry(e.target.value)}>
            {EXPIRY_OPTIONS.map((o) => (
              <option key={o} value={o}>
                {t(`keys.expiry.${o}`)}
              </option>
            ))}
          </select>
        </label>
        {expiry === "never" && <p className="adm-hint">{t("newKey.neverHint")}</p>}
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
