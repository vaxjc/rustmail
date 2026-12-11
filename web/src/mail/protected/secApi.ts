// Client for the protected mail, expiry and random aliases API (see src/api/protected.rs and
// src/api/hidden_aliases.rs).
import { ApiError, req } from "../../api";
import type { messages } from "./protected.i18n";

type DurKey = Extract<keyof typeof messages.en, `dur.${string}`>;

export type HiddenAlias = {
  id: string;
  address: string;
  note: string;
  enabled: boolean;
  on_disabled: "reject" | "drop";
  received: number;
  blocked: number;
  last_used_at: number | null;
  created_at: number;
};
export type AliasSettings = { enabled: boolean; max_per_user: number; domain: string | null };
export type AdminAliasSettings = { settings: AliasSettings; domains: string[]; total: number };

export type ProtectionInput = { salt: string; iterations: number; iv: string; verifier: string; hint: string | null; expires_in: number; ciphertext: string };
export type DraftSecurity = { expires_in: number | null; protected: boolean; hint: string | null; link_expires_in: number | null; external: string[] };

export type MessageAliasInfo = { id: string; address: string; note: string; enabled: boolean; deleted: boolean };
export type ProtectedInfo = {
  id: string;
  status: "active" | "expired" | "revoked";
  expires_at: number;
  hint: string | null;
  created_at: number;
  recipients: { address: string; opened_at: number | null; open_count: number; failures: number; locked: boolean }[];
  replies: number;
};
export type MessageSecurity = {
  alias?: MessageAliasInfo;
  expires_at?: number;
  expired?: boolean;
  protected?: ProtectedInfo;
  protected_reply?: { id: string; protected_id: string; from: string; available: boolean; created_at: number };
};
export type EncryptedReply = { id: string; from: string; iv: string; ciphertext: string; created_at: number };

export type PublicMeta = {
  status: "active" | "locked" | "expired" | "revoked";
  sender: { name: string | null; email: string };
  recipient?: string;
  hint?: string | null;
  expires_at?: number;
  salt?: string;
  iterations?: number;
  locked_until?: number | null;
};
export type Unlocked = {
  iv: string;
  ciphertext: string;
  expires_at: number;
  sender: { name: string | null; email: string };
  recipient: string;
  owner: boolean;
  replies: EncryptedReply[];
};

/** Public page error with the server's extra data. */
export class PublicError extends Error {
  constructor(
    public status: number,
    message: string,
    public extra: { remaining?: number; locked_until?: number | null; status?: string },
  ) {
    super(message);
  }
}

async function pub<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(path, {
    method,
    credentials: "same-origin",
    headers: body !== undefined ? { "Content-Type": "application/json" } : undefined,
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  const j = (await res.json().catch(() => ({}))) as Record<string, unknown>;
  if (!res.ok) throw new PublicError(res.status, typeof j.error === "string" ? j.error : `Error ${res.status}`, j as PublicError["extra"]);
  return j as T;
}

const enc = encodeURIComponent;

export const secApi = {
  // Drafts
  draftSecurity: (id: string) => req<DraftSecurity>("GET", `/api/mail/drafts/${enc(id)}/security`),
  putDraftSecurity: (id: string, body: { expires_in: number | null; protection: ProtectionInput | null }) =>
    req<DraftSecurity>("PUT", `/api/mail/drafts/${enc(id)}/security`, body),
  // Conversation and sender
  threadSecurity: (threadId: string) => req<{ messages: Record<string, MessageSecurity> }>("GET", `/api/mail/threads/${enc(threadId)}/security`),
  revoke: (id: string) => req<{ ok: boolean }>("POST", `/api/mail/protected/${enc(id)}/revoke`),
  replies: (id: string) => req<{ salt: string; iterations: number; replies: EncryptedReply[] }>("GET", `/api/mail/protected/${enc(id)}/replies`),
  // Public page
  meta: (token: string) => pub<PublicMeta>("GET", `/api/protected/${enc(token)}`),
  unlock: (token: string, auth: string) => pub<Unlocked>("POST", `/api/protected/${enc(token)}/unlock`, { auth }),
  reply: (token: string, body: { auth: string; iv: string; ciphertext: string }) => pub<{ id: string; created_at: number }>("POST", `/api/protected/${enc(token)}/reply`, body),
  // Random aliases
  aliases: () => req<{ aliases: HiddenAlias[]; settings: AliasSettings }>("GET", "/api/mail/hidden-aliases"),
  createAlias: (note: string) => req<{ alias: HiddenAlias }>("POST", "/api/mail/hidden-aliases", { note }),
  updateAlias: (id: string, patch: Partial<Pick<HiddenAlias, "note" | "enabled" | "on_disabled">>) =>
    req<{ alias: HiddenAlias }>("PATCH", `/api/mail/hidden-aliases/${enc(id)}`, patch),
  deleteAlias: (id: string) => req<{ ok: boolean }>("DELETE", `/api/mail/hidden-aliases/${enc(id)}`),
  aliasForMessage: (messageId: string) => req<{ alias: MessageAliasInfo | null }>("GET", `/api/mail/hidden-aliases/for-message/${enc(messageId)}`),
  adminAliases: () => req<AdminAliasSettings>("GET", "/api/admin/hidden-aliases"),
  adminSaveAliases: (s: AliasSettings) => req<AdminAliasSettings>("PUT", "/api/admin/hidden-aliases", s),
};

export { ApiError };

// ---------- Alias settings (shared between Compose and Settings) ----------

let aliasSettings: AliasSettings | null = null;
let aliasInflight: Promise<AliasSettings | null> | null = null;

export function loadAliasSettings(force = false): Promise<AliasSettings | null> {
  if (aliasSettings && !force) return Promise.resolve(aliasSettings);
  if (!aliasInflight || force)
    aliasInflight = secApi
      .aliases()
      .then((r) => (aliasSettings = r.settings))
      .catch(() => null)
      .finally(() => (aliasInflight = null));
  return aliasInflight;
}

// ---------- Security data per conversation (short cache, shared by the messages) ----------

type Entry = { at: number; data: Record<string, MessageSecurity>; p?: Promise<void> };
const cache = new Map<string, Entry>();
const subs = new Map<string, Set<() => void>>();

export function threadSecurityCached(threadId: string): Record<string, MessageSecurity> | null {
  return cache.get(threadId)?.data ?? null;
}

export function refreshThreadSecurity(threadId: string, maxAgeMs = 4000): Promise<void> {
  const e = cache.get(threadId);
  if (e?.p) return e.p;
  if (e && Date.now() - e.at < maxAgeMs) return Promise.resolve();
  const p = secApi
    .threadSecurity(threadId)
    .then((r) => {
      cache.set(threadId, { at: Date.now(), data: r.messages });
    })
    .catch(() => {
      cache.set(threadId, { at: Date.now(), data: e?.data ?? {} });
    })
    .finally(() => subs.get(threadId)?.forEach((f) => f()));
  cache.set(threadId, { at: e?.at ?? 0, data: e?.data ?? {}, p });
  return p;
}

export function subscribeThreadSecurity(threadId: string, f: () => void): () => void {
  if (!subs.has(threadId)) subs.set(threadId, new Set());
  subs.get(threadId)!.add(f);
  return () => {
    subs.get(threadId)?.delete(f);
  };
}

/** "2 d 3 h", "45 min"… */
export function remaining(seconds: number): string {
  if (seconds <= 0) return "0 min";
  const d = Math.floor(seconds / 86400);
  const h = Math.floor((seconds % 86400) / 3600);
  const m = Math.max(1, Math.floor((seconds % 3600) / 60));
  if (d > 0) return h ? `${d} d ${h} h` : `${d} d`;
  if (h > 0) return m && h < 6 ? `${h} h ${m} min` : `${h} h`;
  return `${m} min`;
}

/** Duration choices: labels are catalogue keys (translated when rendering). */
export type DurationChoice = { s: number; labelKey: DurKey };

export const EXPIRY_CHOICES: DurationChoice[] = [
  { s: 3600, labelKey: "dur.1h" },
  { s: 12 * 3600, labelKey: "dur.12h" },
  { s: 86400, labelKey: "dur.1d" },
  { s: 3 * 86400, labelKey: "dur.3d" },
  { s: 7 * 86400, labelKey: "dur.1w" },
  { s: 28 * 86400, labelKey: "dur.4w" },
];

export const LINK_CHOICES: DurationChoice[] = [
  { s: 3600, labelKey: "dur.1h" },
  { s: 86400, labelKey: "dur.1d" },
  { s: 3 * 86400, labelKey: "dur.3d" },
  { s: 7 * 86400, labelKey: "dur.7d" },
  { s: 14 * 86400, labelKey: "dur.14d" },
  { s: 28 * 86400, labelKey: "dur.28d" },
];
