// Sign-in security API client (see src/api/security.rs).
import { req, type User } from "../api";
import { intlLocale } from "./i18n";
import { t } from "./lib.i18n";

export type Enrolment = { required: boolean; deadline: number | null; blocked: boolean };
export type SecuritySummary = { mfa_enabled: boolean; enrolment: Enrolment };
export type MfaMethod = "totp" | "passkey" | "recovery";

/** Password response: session open or second step missing. */
export type LoginResult =
  | { user: User; security: SecuritySummary; recovery_remaining?: number }
  | { mfa_required: true; methods: MfaMethod[]; expires_in: number };

type WebAuthnOptions = { publicKey: Record<string, unknown>; mediation?: string };

export type Passkey = { id: string; name: string; created_at: number; last_used_at: number | null };
export type SecurityEvent = { kind: string; ip: string | null; user_agent: string | null; created_at: number; by_admin: boolean };
export type SecurityOverview = {
  mfa_enabled: boolean;
  totp: { enabled: boolean; enabled_at: number | null };
  recovery: { remaining: number; generated_at: number | null };
  passkeys: Passkey[];
  trusted_devices: number;
  enrolment: Enrolment;
  passkeys_supported: boolean;
  events: SecurityEvent[];
  /** Where password reset links are sent (see src/password_reset.rs). */
  recovery_email?: string | null;
};
export type SessionInfo = {
  id: string;
  current: boolean;
  created_at: number;
  last_seen_at: number | null;
  ip: string | null;
  browser: string;
  os: string;
  method: string | null;
};
export type SecurityPolicy = { require_mfa: boolean; grace_days: number; enabled_at: number | null };
/** Organization sending limits (see src/send_limits.rs). 0 = no limit (rate and quota). */
export type SendLimits = { max_recipients: number; min_interval_secs: number; daily_recipients: number };
export type UserMfa = { id: string; mfa_enabled: boolean; totp: boolean; passkeys: number; recovery_remaining: number };

const enc = encodeURIComponent;

export const secApi = {
  login: (email: string, password: string) => req<LoginResult>("POST", "/api/auth/login", { email, password }),
  me: () => req<{ user: User; security?: SecuritySummary }>("GET", "/api/auth/me"),
  mfaTotp: (code: string, remember: boolean) => req<LoginResult>("POST", "/api/auth/mfa/totp", { code, remember }),
  mfaRecovery: (code: string, remember: boolean) => req<LoginResult>("POST", "/api/auth/mfa/recovery", { code, remember }),
  mfaPasskeyStart: () => req<{ options: WebAuthnOptions }>("POST", "/api/auth/mfa/passkey/start"),
  mfaPasskeyFinish: (credential: unknown, remember: boolean) => req<LoginResult>("POST", "/api/auth/mfa/passkey/finish", { credential, remember }),
  passkeyLoginStart: () => req<{ token: string; options: WebAuthnOptions }>("POST", "/api/auth/passkey/start"),
  passkeyLoginFinish: (token: string, credential: unknown) => req<LoginResult>("POST", "/api/auth/passkey/finish", { token, credential }),

  overview: () => req<SecurityOverview>("GET", "/api/account/security"),
  totpStart: () => req<{ secret: string; uri: string; qr_svg: string }>("POST", "/api/account/security/totp/start"),
  totpConfirm: (code: string) => req<{ ok: true; recovery_codes: string[] | null }>("POST", "/api/account/security/totp/confirm", { code }),
  totpDisable: (password: string) => req<{ ok: true }>("POST", "/api/account/security/totp/disable", { password }),
  regenerateCodes: (password: string) => req<{ recovery_codes: string[] }>("POST", "/api/account/security/recovery-codes", { password }),
  passkeyRegisterStart: () => req<{ token: string; options: WebAuthnOptions }>("POST", "/api/account/security/passkeys/register/start"),
  passkeyRegisterFinish: (token: string, name: string, credential: unknown) =>
    req<{ passkey: Passkey; recovery_codes: string[] | null }>("POST", "/api/account/security/passkeys/register/finish", { token, name, credential }),
  renamePasskey: (id: string, name: string) => req<{ ok: true }>("PATCH", `/api/account/security/passkeys/${enc(id)}`, { name }),
  deletePasskey: (id: string) => req<{ ok: true }>("DELETE", `/api/account/security/passkeys/${enc(id)}`),
  revokeTrusted: () => req<{ ok: true; revoked: number }>("DELETE", "/api/account/security/trusted-devices"),
  sessions: () => req<{ sessions: SessionInfo[] }>("GET", "/api/account/sessions"),
  revokeSession: (id: string) => req<{ ok: true }>("DELETE", `/api/account/sessions/${enc(id)}`),
  revokeOthers: () => req<{ ok: true; revoked: number }>("POST", "/api/account/sessions/revoke-others"),

  adminOverview: () => req<{ policy: SecurityPolicy; users: UserMfa[] }>("GET", "/api/admin/security"),
  adminSetPolicy: (require_mfa: boolean, grace_days: number) => req<{ policy: SecurityPolicy }>("PUT", "/api/admin/security/policy", { require_mfa, grace_days }),
  adminSendLimits: () => req<{ limits: SendLimits; defaults: SendLimits; caps: SendLimits }>("GET", "/api/admin/security/send-limits"),
  adminSetSendLimits: (l: SendLimits) => req<{ limits: SendLimits }>("PUT", "/api/admin/security/send-limits", l),
  adminReset: (id: string) => req<{ ok: true }>("POST", `/api/admin/security/users/${enc(id)}/reset`),
};

/** Short date in the active language («3 dic 2026» / «Dec 3, 2026»). */
export const shortDate = (unix: number) => new Date(unix * 1000).toLocaleDateString(intlLocale(), { day: "numeric", month: "short", year: "numeric" });

/** Text file with the recovery codes. */
export function downloadCodes(codes: string[], email: string) {
  const text = [
    t("codes.fileTitle"),
    t("codes.account", { email }),
    t("codes.generated", { date: new Date().toLocaleString(intlLocale()) }),
    "",
    t("codes.oneUse"),
    "",
    ...codes,
    "",
  ].join("\n");
  const url = URL.createObjectURL(new Blob([text], { type: "text/plain;charset=utf-8" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = t("codes.fileName");
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}
