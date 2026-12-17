// Client for /api/admin/sending/* (direct sending, checks, queue, DKIM and credentials).
import { req } from "../api";

export type SendMode = "relay" | "direct";
export type ServerRole = "full" | "relay";
export type IpFamily = "ipv4" | "ipv6" | "both";

export type DirectSettings = {
  ehlo_name: string;
  ip_family: IpFamily;
  bind_ipv4: string;
  bind_ipv6: string;
  public_ip: string;
  per_destination: number;
  concurrency: number;
  sender_hour: number;
  sender_day: number;
  domain_hour: number;
  domain_day: number;
  warmup: boolean;
  warmup_schedule: number[];
  warmup_started_at: number | null;
  spike_10min: number;
  max_age_hours: number;
  delay_notice_hours: number;
};

export type QueueCounts = { pending: number; deferred: number; sent_24h: number; bounced_7d: number };

export type SendingState = {
  role: ServerRole;
  mode: SendMode;
  settings: DirectSettings;
  pause: { paused: boolean; reason: string; at: number; notified: boolean };
  counts: QueueCounts;
  hostname: string;
  warmup: { day: number | null; cap_today: number | null };
  submission: { starttls: string | null; implicit_tls: string | null; tls_ready: boolean; enabled: boolean };
};

export type Level = "ok" | "warn" | "fail" | "unknown";
export type Check = { id: string; title: string; status: Level; detail: string; fix?: string; code?: string; params?: Record<string, string> };
export type DnsLine = { kind: string; host: string; value: string; note: string; status: Level };
export type Readiness = { ip: string | null; hostname: string; checks: Check[]; records: DnsLine[]; ready: boolean; checked_at: number };

export type Recipient = { address: string; status: "pending" | "sent" | "failed"; code?: number | null; message?: string | null };
export type QueueItem = {
  id: string;
  from: string;
  rcpt_domain: string;
  recipients: Recipient[];
  status: "queued" | "sending" | "deferred" | "sent" | "bounced" | "expired";
  attempts: number;
  next_attempt_at: number;
  last_error: string | null;
  last_mx: string | null;
  source: string;
  is_dsn: boolean;
  size: number;
  created_at: number;
  updated_at: number;
  expires_at: number;
};
export type QueueFilter = "pending" | "deferred" | "bounced" | "sent";

export type DkimKey = {
  id: string;
  domain: string;
  selector: string;
  algorithm: "rsa" | "ed25519";
  active: boolean;
  created_at: number;
  dns_host: string;
  dns_value: string;
};

export type Credential = {
  id: string;
  username: string;
  allowed_domains: string[];
  note: string | null;
  disabled: boolean;
  created_at: number;
  last_used_at: number | null;
};

const enc = encodeURIComponent;

export const sendingApi = {
  state: () => req<SendingState>("GET", "/api/admin/sending"),
  update: (b: { mode?: SendMode; settings?: DirectSettings }) => req<SendingState>("PUT", "/api/admin/sending", b),
  pause: (reason = "") => req<SendingState>("POST", "/api/admin/sending/pause", { reason }),
  resume: () => req<SendingState>("POST", "/api/admin/sending/resume", {}),
  readiness: (probe = true) => req<Readiness>("GET", `/api/admin/sending/readiness${probe ? "" : "?probe=0"}`),
  test: (to: string) => req<{ id: string | null }>("POST", "/api/admin/sending/test", { to }),
  queue: (filter: QueueFilter) => req<{ counts: QueueCounts; items: QueueItem[] }>("GET", `/api/admin/sending/queue?filter=${filter}`),
  retry: (id: string) => req<{ ok: true }>("POST", `/api/admin/sending/queue/${enc(id)}/retry`, {}),
  remove: (id: string) => req<{ ok: true }>("DELETE", `/api/admin/sending/queue/${enc(id)}`),
  dkim: () => req<{ keys: DkimKey[] }>("GET", "/api/admin/sending/dkim"),
  dkimGenerate: (domain: string) => req<{ keys: DkimKey[] }>("POST", "/api/admin/sending/dkim", { domain }),
  dkimActive: (id: string, active: boolean) => req<{ keys: DkimKey[] }>("PATCH", `/api/admin/sending/dkim/${enc(id)}`, { active }),
  dkimDelete: (id: string) => req<{ keys: DkimKey[] }>("DELETE", `/api/admin/sending/dkim/${enc(id)}`),
  credentials: () => req<{ credentials: Credential[] }>("GET", "/api/admin/sending/credentials"),
  createCredential: (b: { username: string; password?: string; allowed_domains: string[]; note?: string }) =>
    req<{ credential: Credential; password: string }>("POST", "/api/admin/sending/credentials", b),
  setCredentialDisabled: (id: string, disabled: boolean) =>
    req<{ credentials: Credential[] }>("PATCH", `/api/admin/sending/credentials/${enc(id)}`, { disabled }),
  deleteCredential: (id: string) => req<{ ok: true }>("DELETE", `/api/admin/sending/credentials/${enc(id)}`),
};
