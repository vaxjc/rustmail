// Accounts and security API client: single sign-on (src/api/sso.rs), password recovery
// (src/api/recovery.rs), attempt limits (src/api/security.rs) and the audit log (src/api/audit.rs).
import { req } from "../api";
import type { MfaMethod } from "./securityApi";

export type SsoInfo = { enabled: boolean; provider_name: string };
export type SsoConfig = {
  enabled: boolean;
  provider_name: string;
  issuer: string;
  client_id: string;
  has_secret: boolean;
  allowed_domains: string[];
  auto_create: boolean;
  redirect_uri: string;
};
export type SsoInput = {
  enabled: boolean;
  provider_name: string;
  issuer: string;
  client_id: string;
  /** Empty: keep the saved one. */
  client_secret: string;
  allowed_domains: string[];
  auto_create: boolean;
};
export type FailureEntry = {
  kind: "ip" | "account";
  value: string;
  failures: number;
  limit: number;
  blocked: boolean;
  first_at: number;
  last_at: number;
  blocked_until: number | null;
};
export type Failures = { entries: FailureEntry[]; window_secs: number; max_ip_failures: number; max_account_failures: number };
export type AuditEntry = {
  id: number;
  created_at: number;
  actor_id: string | null;
  actor_email: string;
  via: "web" | "api_key" | "assistant" | "cli" | string;
  action: string;
  target: string | null;
  details: Record<string, unknown> | null;
  ip: string | null;
  status: number | null;
};
export type AuditFilter = { actor?: string; action?: string; target?: string; ip?: string; from?: number; to?: number };

/** Query string of the filters (empty values left out). */
export function auditQuery(f: AuditFilter, extra: Record<string, string | number | undefined> = {}): string {
  const p = new URLSearchParams();
  for (const [k, v] of Object.entries({ ...f, ...extra })) {
    if (v === undefined || v === null || v === "") continue;
    p.set(k, String(v).trim());
  }
  const s = p.toString();
  return s ? `?${s}` : "";
}

/** Error codes of `/login?sso_error=` (see `oidc::Failure`). */
export const SSO_ERRORS = ["state", "denied", "unverified", "domain", "no_account", "disabled", "off", "too_many", "failed"] as const;
export type SsoError = (typeof SSO_ERRORS)[number];

export const accountsApi = {
  ssoInfo: () => req<SsoInfo>("GET", "/api/auth/sso"),
  ssoStart: (next: string) => req<{ url: string }>("POST", "/api/auth/oidc/start", { next }),
  pendingSignIn: () => req<{ mfa_required: true; methods: MfaMethod[]; email: string }>("GET", "/api/auth/mfa/pending"),
  forgotPassword: (email: string) => req<{ ok: true }>("POST", "/api/auth/password/forgot", { email }),
  checkResetToken: (token: string) => req<{ valid: boolean }>("POST", "/api/auth/password/check", { token }),
  resetPassword: (token: string, password: string) => req<{ ok: true; email: string }>("POST", "/api/auth/password/reset", { token, password }),
  setRecoveryEmail: (email: string | null, password: string) =>
    req<{ ok: true; recovery_email: string | null }>("PUT", "/api/account/recovery-email", { email, password }),

  adminSso: () => req<{ config: SsoConfig; linked_accounts: number }>("GET", "/api/admin/sso"),
  adminSaveSso: (c: SsoInput) => req<{ config: SsoConfig }>("PUT", "/api/admin/sso", c),
  adminTestSso: (c: SsoInput) => req<{ ok: boolean; provider?: { issuer?: string }; error?: string }>("POST", "/api/admin/sso/test", c),
  adminFailures: () => req<Failures>("GET", "/api/admin/security/failures"),
  adminUnblock: (kind: "ip" | "account", value: string) => req<{ ok: true; cleared: number }>("POST", "/api/admin/security/failures/unblock", { kind, value }),
  audit: (f: AuditFilter, before?: number) =>
    req<{ entries: AuditEntry[]; next_before: number | null; retention_days: number }>("GET", `/api/admin/audit${auditQuery(f, { before, limit: 50 })}`),
  auditExportUrl: (f: AuditFilter) => `/api/admin/audit/export${auditQuery(f)}`,
  setAuditRetention: (retention_days: number) => req<{ retention_days: number; purged: number }>("PUT", "/api/admin/audit/settings", { retention_days }),
};
