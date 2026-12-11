// Calls to /api/vault/* (see src/vault/http.rs).
import { req } from "../api";
import type { WrappedBlob } from "./crypto";
import { t as tr } from "./i18n";

export type Policy = { allow_vault: boolean; allow_pgp: boolean };
export type VaultStatus = {
  policy: Policy;
  key: null | {
    fingerprint: string;
    public_key: string;
    created_at: number;
    expires_at: number | null;
    has_recovery: boolean;
    password_stale: boolean;
    publish_wkd: boolean;
    attach_key: boolean;
  };
  vault: { enabled: boolean; since: number | null };
  counts: { plain: number; vault: number };
  wkd: { hash: string; domain: string };
};
export type Secret = { secret_blob: WrappedBlob; password_wrap: WrappedBlob | null; recovery_wrap: WrappedBlob | null; password_stale: boolean };
export type ContactKey = { email: string; fingerprint: string; public_key: string; source: "manual" | "wkd" | "autocrypt" | "org"; verified: boolean; expires_at: number | null; updated_at?: number };
export type AdminVault = {
  policy: Policy;
  users: { id: string; email: string; name: string; disabled: boolean; has_key: boolean; fingerprint: string | null; expires_at: number | null; vault_enabled: boolean; vault_since: number | null; password_stale: boolean; has_recovery: boolean; publish_wkd: boolean }[];
  dns: { domain: string; records: { type: string; name: string; value: string; note: string }[]; check_url: string }[];
};

const enc = encodeURIComponent;

export const vaultApi = {
  status: () => req<VaultStatus>("GET", "/api/vault/status"),
  secret: () => req<Secret>("GET", "/api/vault/key/secret"),
  putKey: (b: { public_key: string; secret_blob: WrappedBlob; password_wrap: WrappedBlob; recovery_wrap: WrappedBlob; current_password: string }) =>
    req<{ fingerprint: string; expires_at: number | null }>("PUT", "/api/vault/key", b),
  deleteKey: (current_password: string) => req<{ ok: true }>("DELETE", "/api/vault/key", { current_password }),
  renew: (public_key: string, secret_blob: WrappedBlob) => req<{ fingerprint: string; expires_at: number | null }>("PUT", "/api/vault/key/public", { public_key, secret_blob }),
  putRecovery: (recovery_wrap: WrappedBlob) => req<{ ok: true }>("PUT", "/api/vault/key/recovery", { recovery_wrap }),
  putPasswordWrap: (password_wrap: WrappedBlob, current_password: string) => req<{ ok: true }>("PUT", "/api/vault/key/password-wrap", { password_wrap, current_password }),
  options: (o: { publish_wkd?: boolean; attach_key?: boolean }) => req<{ ok: true }>("PATCH", "/api/vault/key/options", o),
  enable: () => req<{ ok: true }>("POST", "/api/vault/enable", {}),
  disable: () => req<{ ok: true }>("POST", "/api/vault/disable", {}),
  raw: async (id: string): Promise<{ data: Uint8Array<ArrayBuffer>; vault: boolean }> => {
    const r = await fetch(`/api/vault/messages/${enc(id)}/raw`, { credentials: "same-origin" });
    if (!r.ok) throw new Error(tr("err.download", { status: r.status }));
    return { data: new Uint8Array(await r.arrayBuffer()), vault: r.headers.get("x-rustmail-vault") === "1" };
  },
  migration: (direction: "to" | "from", limit = 10) =>
    req<{ messages: { id: string; size: number; thread_id: string; folder: string }[]; remaining: number }>("GET", `/api/vault/migration?direction=${direction}&limit=${limit}`),
  /** When encryption finishes: the server compacts the search index. */
  migrationFinish: () => req<{ ok: true }>("POST", "/api/vault/migration/finish", {}),
  encryptMessage: (id: string, data: string, meta: string) => req<{ ok: true }>("POST", `/api/vault/messages/${enc(id)}/encrypt`, { data, meta }),
  decryptMessage: (id: string, raw: string) => req<{ ok: true }>("POST", `/api/vault/messages/${enc(id)}/decrypt`, { raw }),
  send: (b: { raw: string; bcc: string[]; sent_copy: string; sent_meta: string; reply_to_message_id?: string | null }) =>
    req<{ message_id: string; thread_id: string; external: number }>("POST", "/api/vault/send", b),
  contacts: () => req<{ contacts: ContactKey[] }>("GET", "/api/vault/contacts"),
  putContact: (email: string, public_key: string, verified = false) => req<ContactKey>("PUT", "/api/vault/contacts", { email, public_key, verified }),
  verifyContact: (email: string, verified: boolean, fingerprint?: string) => req<{ ok: true }>("PATCH", `/api/vault/contacts/${enc(email)}`, { verified, fingerprint }),
  deleteContact: (email: string) => req<{ ok: true }>("DELETE", `/api/vault/contacts/${enc(email)}`),
  lookup: (emails: string[], wkd = false) => req<{ keys: Record<string, ContactKey> }>("POST", "/api/vault/lookup", { emails, wkd }),
  admin: () => req<AdminVault>("GET", "/api/admin/vault"),
  adminPolicy: (p: Policy) => req<{ policy: Policy }>("PUT", "/api/admin/vault/policy", p),
};
