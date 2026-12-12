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
import { RecoveryEmailRow } from "./RecoveryEmail";
import { formatDateTime } from "../lib/i18n";
import { t as tr, useT } from "./security.i18n";

// ---------- Security: 2-step verification ----------

export function SecuritySection() {
  const t = useT();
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
        <h2 id="acc-security">{t("sec.title")}</h2>
        {data && (data.mfa_enabled ? <StatusChip tone="ok">{t("sec.mfaOn")}</StatusChip> : <StatusChip tone="muted">{t("sec.mfaOff")}</StatusChip>)}
      </div>
      <p className="muted adm-lead">{t.rich("sec.lead", { b: (c) => <strong>{c}</strong> })}</p>
      {loading && !data && <Loading />}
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
                <strong>{t("sec.totp")}</strong>
                <span className="muted">
                  {data.totp.enabled
                    ? data.totp.enabled_at
                      ? t("sec.totpOnSince", { date: shortDate(data.totp.enabled_at) })
                      : t("sec.totpOn")
                    : t("sec.totpOffHelp")}
                </span>
              </div>
              <div className="sec-row-actions">
                {data.totp.enabled ? (
                  <button type="button" className="btn text danger small" onClick={() => setModal({ kind: "disable-totp" })}>
                    {t("action.disable")}
                  </button>
                ) : (
                  <button type="button" className="btn outline small" onClick={() => setModal({ kind: "totp" })}>
                    {t("sec.setUp")}
                  </button>
                )}
              </div>
            </li>

            <li className="sec-row sec-row-block">
              <span className="sec-icon" aria-hidden="true">
                <KeyRound size={20} />
              </span>
              <div className="sec-row-text">
                <strong>{t("sec.passkeys")}</strong>
                <span className="muted">{t("sec.passkeysHelp")}</span>
                {data.passkeys.length > 0 && (
                  <ul className="sec-keys">
                    {data.passkeys.map((pk) => (
                      <li key={pk.id}>
                        <div className="sec-key-text">
                          <span className="sec-key-name">{pk.name}</span>
                          <span className="muted small">
                            {t("sec.passkeyCreated", { date: shortDate(pk.created_at) })} ·{" "}
                            {pk.last_used_at ? t("sec.passkeyLastUsed", { when: relative(pk.last_used_at) }) : t("sec.passkeyUnused")}
                          </span>
                        </div>
                        <span className="sec-key-actions">
                          <button type="button" className="btn text small" onClick={() => setModal({ kind: "rename", pk })} aria-label={t("sec.renameOf", { name: pk.name })}>
                            <Pencil size={15} /> <span className="sec-hide-xs">{t("sec.rename")}</span>
                          </button>
                          <button type="button" className="btn text danger small" onClick={() => setModal({ kind: "delete", pk })} aria-label={t("sec.deleteOf", { name: pk.name })}>
                            <Trash2 size={15} /> <span className="sec-hide-xs">{t("action.delete")}</span>
                          </button>
                        </span>
                      </li>
                    ))}
                  </ul>
                )}
                {!data.passkeys_supported && <span className="adm-hint">{t("sec.passkeysServer")}</span>}
                {data.passkeys_supported && !passkeysSupported() && <span className="adm-hint">{t("sec.passkeysBrowser")}</span>}
              </div>
              <div className="sec-row-actions">
                <button
                  type="button"
                  className="btn outline small"
                  onClick={() => setModal({ kind: "add-passkey" })}
                  disabled={!data.passkeys_supported || !passkeysSupported()}
                >
                  <Plus size={16} /> {t("sec.addKey")}
                </button>
              </div>
            </li>

            <li className="sec-row">
              <span className="sec-icon" aria-hidden="true">
                <LifeBuoy size={20} />
              </span>
              <div className="sec-row-text">
                <strong>{t("sec.recovery")}</strong>
                <span className="muted">
                  {data.mfa_enabled
                    ? t("sec.recoveryLeft", { count: data.recovery.remaining })
                    : t("sec.recoveryOff")}
                </span>
                {data.mfa_enabled && data.recovery.remaining <= 3 && (
                  <span className="adm-hint danger">{t("sec.recoveryLow")}</span>
                )}
              </div>
              <div className="sec-row-actions">
                <button type="button" className="btn outline small" disabled={!data.mfa_enabled} onClick={() => setModal({ kind: "regenerate" })}>
                  {t("sec.generateNew")}
                </button>
              </div>
            </li>

            <li className="sec-row">
              <span className="sec-icon" aria-hidden="true">
                <ShieldCheck size={20} />
              </span>
              <div className="sec-row-text">
                <strong>{t("sec.trusted")}</strong>
                <span className="muted">
                  {t("sec.trustedCount", { count: data.trusted_devices })}
                </span>
              </div>
              <div className="sec-row-actions">
                <button type="button" className="btn text danger small" disabled={data.trusted_devices === 0} onClick={() => setModal({ kind: "trusted" })}>
                  {t("sec.revokeAll")}
                </button>
              </div>
            </li>
            <RecoveryEmailRow email={data.recovery_email ?? null} onChanged={reload} />
          </ul>
          <EventsList events={data.events} />
        </>
      )}

      {modal?.kind === "totp" && <TotpDialog onClose={() => setModal(null)} onDone={(codes) => void changed(codes)} />}
      {modal?.kind === "add-passkey" && <AddPasskeyDialog onClose={() => setModal(null)} onDone={(codes) => void changed(codes)} />}
      {modal?.kind === "codes" && <RecoveryCodesDialog codes={modal.codes} onClose={() => setModal(null)} />}
      {modal?.kind === "disable-totp" && (
        <PasswordDialog
          title={t("sec.disableTotpTitle")}
          confirmLabel={t("action.disable")}
          danger
          onClose={() => setModal(null)}
          onConfirm={async (password) => {
            await secApi.totpDisable(password);
            toast(t("sec.totpDisabled"));
            await changed();
          }}
        >
          <p>
            {t("sec.disableTotpBody")}{" "}
            {data && data.passkeys.length === 0 && <strong>{t("sec.disableTotpLast")}</strong>}
          </p>
        </PasswordDialog>
      )}
      {modal?.kind === "regenerate" && (
        <PasswordDialog
          title={t("sec.regenTitle")}
          confirmLabel={t("sec.regenConfirm")}
          onClose={() => setModal(null)}
          onConfirm={async (password) => {
            const r = await secApi.regenerateCodes(password);
            await reload();
            setModal({ kind: "codes", codes: r.recovery_codes });
          }}
        >
          <p>{t("sec.regenBody")}</p>
        </PasswordDialog>
      )}
      {modal?.kind === "rename" && (
        <RenameDialog
          pk={modal.pk}
          onClose={() => setModal(null)}
          onSaved={async () => {
            await reload();
            toast(t("sec.nameUpdated"));
          }}
        />
      )}
      {modal?.kind === "delete" && (
        <ConfirmDialog
          title={t("sec.deleteTitle", { name: modal.pk.name })}
          confirmLabel={t("sec.deleteConfirm")}
          danger
          onClose={() => setModal(null)}
          onConfirm={async () => {
            await secApi.deletePasskey(modal.pk.id);
            await reload();
            await refresh();
            toast(t("sec.passkeyDeleted"));
          }}
        >
          <p>{t("sec.deleteBody")}</p>
          {data && !data.totp.enabled && data.passkeys.length === 1 && (
            <p>
              <strong>{t("sec.deleteLast")}</strong>
            </p>
          )}
        </ConfirmDialog>
      )}
      {modal?.kind === "trusted" && (
        <ConfirmDialog
          title={t("sec.trustedTitle")}
          confirmLabel={t("sec.revoke")}
          danger
          onClose={() => setModal(null)}
          onConfirm={async () => {
            await secApi.revokeTrusted();
            await reload();
            toast(t("sec.trustedRevoked"));
          }}
        >
          <p>{t("sec.trustedBody")}</p>
        </ConfirmDialog>
      )}
    </section>
  );
}

function EnrolmentBanner({ data }: { data: SecurityOverview }) {
  const t = useT();
  if (!data.enrolment.required) return null;
  return (
    <div className={`adm-banner ${data.enrolment.blocked ? "danger" : "warn"}`} role="status">
      <AlertTriangle size={18} />
      <span>
        <strong>{t("sec.required")}</strong>{" "}
        {data.enrolment.blocked
          ? t("sec.requiredBlocked")
          : data.enrolment.deadline
            ? t("sec.requiredBy", { date: shortDate(data.enrolment.deadline) })
            : t("sec.requiredSoon")}
      </span>
    </div>
  );
}

const EVENT_KINDS = new Set([
  "login:password", "login:password+trusted", "login:totp", "login:recovery", "login:password+passkey", "login:passkey",
  "login_failed", "mfa_failed", "passkey_failed", "totp_enabled", "totp_disabled", "mfa_disabled", "mfa_reset_by_admin",
  "passkey_added", "passkey_removed", "recovery_regenerated", "recovery_code_used", "device_trusted", "trusted_devices_revoked",
  "session_revoked", "password_changed", "policy_require_mfa_on", "policy_require_mfa_off", "policy_send_limits",
  "login:sso", "login:sso+trusted", "recovery_email_set", "recovery_email_removed", "password_reset_requested",
  "password_reset_by_email", "password_reset_no_recovery_email",
]);
type SecKey = Parameters<typeof tr>[0];
/** Text for a security event (the raw type if it's one we don't know). */
const eventLabel = (kind: string) => (EVENT_KINDS.has(kind) ? tr(`event.${kind}` as SecKey) : kind);

const WARN_EVENTS = new Set(["login_failed", "mfa_failed", "passkey_failed", "mfa_disabled", "mfa_reset_by_admin"]);

function EventsList({ events }: { events: SecurityEvent[] }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  if (events.length === 0) return null;
  const shown = open ? events : events.slice(0, 4);
  return (
    <div className="sec-events">
      <h3>{t("events.title")}</h3>
      <ul>
        {shown.map((e, i) => (
          <li key={`${e.created_at}-${i}`} className={WARN_EVENTS.has(e.kind) ? "warn" : undefined}>
            <span className="sec-event-kind">{eventLabel(e.kind)}</span>
            <span className="muted small" title={formatDateTime(e.created_at * 1000)}>
              {relative(e.created_at)}
              {e.ip ? ` · ${e.ip}` : ""}
            </span>
          </li>
        ))}
      </ul>
      {events.length > 4 && (
        <button type="button" className="btn text small" onClick={() => setOpen((o) => !o)}>
          {open ? t("events.showLess") : t("events.showMore")}
        </button>
      )}
    </div>
  );
}

// ---------- Dialogs ----------

/** Authenticator app enrolment: QR code, manual key and confirmation with a code. */
export function TotpDialog({ onClose, onDone }: { onClose: () => void; onDone: (codes: string[] | null) => void }) {
  const t = useT();
  const setup = useApi(() => secApi.totpStart());
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [manual, setManual] = useState(false);

  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!/^\d{6}$/.test(code.replace(/\s/g, ""))) return setError(t("totp.codeInvalid"));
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
      title={t("totp.title")}
      onClose={onClose}
      width={560}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="submit" form="sec-totp" className="btn primary" disabled={busy || !setup.data}>
            {busy ? t("totp.checking") : t("totp.activate")}
          </button>
        </>
      }
    >
      {setup.loading && !setup.data && <Loading text={t("totp.generating")} />}
      {setup.error && <ErrorBox error={setup.error} onRetry={() => void setup.reload()} />}
      {setup.data && (
        <form id="sec-totp" onSubmit={(e) => void submit(e)} noValidate>
          <ol className="sec-steps">
            <li>{t("totp.step1")}</li>
            <li>{t("totp.step2")}</li>
          </ol>
          <div className="sec-qr" role="img" aria-label={t("totp.qr")} dangerouslySetInnerHTML={{ __html: setup.data.qr_svg }} />
          <p className="sec-center">
            <button type="button" className="btn text small" onClick={() => setManual((m) => !m)} aria-expanded={manual}>
              {manual ? t("totp.hideKey") : t("totp.manual")}
            </button>
          </p>
          {manual && (
            <div className="sec-manual">
              <span className="muted small">{t("totp.keyType")}</span>
              <div className="sec-manual-row">
                <code className="adm-mono sec-secret">{grouped}</code>
                <button
                  type="button"
                  className="btn outline small"
                  onClick={() => void navigator.clipboard?.writeText(secret).catch(() => undefined)}
                >
                  <Copy size={15} /> {t("action.copy")}
                </button>
              </div>
            </div>
          )}
          <ol className="sec-steps" start={3}>
            <li>{t("totp.step3")}</li>
          </ol>
          <label className="field">
            <span>{t("totp.code")}</span>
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
  return tr("passkey.myDevice");
}

export function AddPasskeyDialog({ onClose, onDone }: { onClose: () => void; onDone: (codes: string[] | null) => void }) {
  const t = useT();
  const [name, setName] = useState(guessDeviceName);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!name.trim()) return setError(t("passkey.nameRequired"));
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
      title={t("passkey.addTitle")}
      onClose={onClose}
      width={500}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="submit" form="sec-passkey" className="btn primary" disabled={busy}>
            {busy ? t("passkey.waiting") : t("action.continue")}
          </button>
        </>
      }
    >
      <form id="sec-passkey" onSubmit={(e) => void submit(e)} noValidate>
        <p>{t("passkey.lead")}</p>
        <label className="field">
          <span>{t("word.name")}</span>
          <input value={name} onChange={(e) => setName(e.target.value)} maxLength={60} placeholder={t("passkey.namePlaceholder")} autoComplete="off" />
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
  const t = useT();
  const { user } = useAuth();
  const toast = useToast();
  const text = codes.join("\n");
  return (
    <Dialog
      title={t("codes.title")}
      onClose={onClose}
      width={520}
      footer={
        <button type="button" className="btn primary" onClick={onClose}>
          {t("codes.done")}
        </button>
      }
    >
      <div className="adm-banner warn" role="alert">
        <AlertTriangle size={18} />
        <span>{t.rich("codes.warning", { b: (c) => <strong>{c}</strong> })}</span>
      </div>
      <ol className="sec-codes" aria-label={t("codes.list")}>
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
              .then(() => toast(t("codes.copied")))
              .catch(() => toast(t("codes.copyFailed")))
          }
        >
          <Copy size={15} /> {t("action.copy")}
        </button>
        <button type="button" className="btn outline small" onClick={() => downloadCodes(codes, user?.email ?? "")}>
          <Download size={15} /> {t("codes.download")}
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
  const t = useT();
  const { user } = useAuth();
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!password) return setError(t("password.required"));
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
            {t("action.cancel")}
          </button>
          <button type="submit" form="sec-password" className={`btn primary${danger ? " adm-danger" : ""}`} disabled={busy || !password}>
            {busy ? t("state.oneMoment") : confirmLabel}
          </button>
        </>
      }
    >
      <form id="sec-password" onSubmit={(e) => void submit(e)} noValidate>
        <div className="adm-confirm">{children}</div>
        <input type="email" autoComplete="username" value={user?.email ?? ""} readOnly hidden />
        <label className="field">
          <span>{t("password.confirm")}</span>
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
  const t = useT();
  const [name, setName] = useState(pk.name);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (e?: FormEvent) => {
    e?.preventDefault();
    if (!name.trim()) return setError(t("rename.empty"));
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
      title={t("rename.title")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="submit" form="sec-rename" className="btn primary" disabled={busy}>
            {busy ? t("action.saving") : t("action.save")}
          </button>
        </>
      }
    >
      <form id="sec-rename" onSubmit={(e) => void submit(e)}>
        <label className="field">
          <span>{t("word.name")}</span>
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

// ---------- Open sessions ----------

const METHODS = new Set(["password", "password+trusted", "totp", "recovery", "password+passkey", "passkey", "setup", "sso", "sso+trusted"]);
const methodText = (m: string) => (METHODS.has(m) ? tr(`method.${m}` as SecKey) : null);

export function SessionsSection() {
  const t = useT();
  const toast = useToast();
  const { data, error, loading, reload } = useApi(() => secApi.sessions());
  const [closing, setClosing] = useState<SessionInfo | null>(null);
  const [closingAll, setClosingAll] = useState(false);
  const list = data?.sessions ?? [];
  const others = list.filter((s) => !s.current).length;

  return (
    <section className="adm-card" id="sesiones" aria-labelledby="acc-sessions">
      <div className="adm-card-head">
        <h2 id="acc-sessions">{t("sessions.title")}</h2>
        <button type="button" className="btn outline small" onClick={() => setClosingAll(true)} disabled={others === 0}>
          <LogOut size={16} /> {t("sessions.signOutOthers")}
        </button>
      </div>
      <p className="muted adm-lead">{t("sessions.lead")}</p>
      {loading && !data && <Loading text={t("sessions.loading")} />}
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
                  {t("sessions.device", { browser: s.browser, os: s.os })}
                  {s.current && <StatusChip tone="ok">{t("sessions.thisDevice")}</StatusChip>}
                </span>
                <span className="muted small">
                  {[
                    s.ip ? t("sessions.ip", { ip: s.ip }) : null,
                    s.current ? t("sessions.activeNow") : s.last_seen_at ? t("sessions.lastActive", { when: relative(s.last_seen_at) }) : null,
                    t("sessions.openedOn", { date: shortDate(s.created_at) }),
                    s.method && methodText(s.method) ? t("sessions.with", { method: methodText(s.method)! }) : null,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
              </div>
              {!s.current && (
                <button type="button" className="btn text danger small" onClick={() => setClosing(s)}>
                  {t("action.signOut")}
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      {closing && (
        <ConfirmDialog
          title={t("sessions.closeTitle")}
          confirmLabel={t("action.signOut")}
          onClose={() => setClosing(null)}
          onConfirm={async () => {
            await secApi.revokeSession(closing.id);
            await reload();
            toast(t("sessions.closed"));
          }}
        >
          <p>
            {t.rich("sessions.closeBody", {
              device: t("sessions.device", { browser: closing.browser, os: closing.os }),
              ip: closing.ip ? t("sessions.closeBodyIp", { ip: closing.ip }) : "",
              b: (c) => <strong>{c}</strong>,
            })}
          </p>
        </ConfirmDialog>
      )}
      {closingAll && (
        <ConfirmDialog
          title={t("sessions.closeAllTitle")}
          confirmLabel={t("sessions.closeAllConfirm")}
          onClose={() => setClosingAll(false)}
          onConfirm={async () => {
            const r = await secApi.revokeOthers();
            await reload();
            toast(t("sessions.closedCount", { count: r.revoked }));
          }}
        >
          <p>{t("sessions.closeAllBody")}</p>
        </ConfirmDialog>
      )}
    </section>
  );
}
