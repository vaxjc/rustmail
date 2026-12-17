// Typed API client (see docs/API.md). Every route uses the session cookie.
import { t as tr } from "./lib/lib.i18n";

/** `avatar_url`: profile photo (`/api/users/{id}/avatar?v=…`) or `null`. */
export type User = { id: string; email: string; name: string; is_admin: boolean; avatar_url?: string | null };
/** `avatar_url`: only if it's someone in the organization (and, in mail, the message passes DMARC). */
export type Person = { name: string | null; email: string; avatar_url?: string | null };

export type Folder = "inbox" | "starred" | "sent" | "archive" | "spam" | "trash" | "all" | "snoozed" | "important";
export type Category = "primary" | "promotions" | "notifications";

export type Thread = {
  id: string;
  subject: string | null;
  snippet: string | null;
  participants: Person[];
  message_count: number;
  unread: boolean;
  starred: boolean;
  has_attachments: boolean;
  last_message_at: number;
  labels: string[];
  category: Category;
  // Mailbox management (see mail/settings/mailboxApi.ts).
  important?: boolean;
  muted?: boolean;
  snoozed_until?: number | null;
  /** Only with conversation view off (`view: "messages"`): the message for this row. */
  message_id?: string | null;
  /** Vault: encrypted envelope (subject and snippet) of the latest message; the browser opens it (see vault/). */
  vault_meta?: string | null;
  /** Result from the Vault's local search index (doesn't come from the server). */
  vault_local?: boolean;
};

export type Attachment = {
  index: number;
  filename: string | null;
  content_type: string;
  size: number;
  /** Actual type by content (see src/sniff.rs). */
  actual_type?: string;
  /** The content doesn't match the declared type or extension. */
  type_mismatch?: boolean;
  /** May run code or hides something: confirmation is asked before downloading it. */
  danger?: boolean;
  /** Warning ready to show. */
  warning?: string | null;
};

export type Message = {
  id: string;
  thread_id: string;
  from: Person;
  to: string[];
  cc: string[];
  subject: string | null;
  sent_at: number | null;
  received_at: number;
  snippet: string | null;
  text_body: string | null;
  html_body: string | null;
  is_read: boolean;
  is_starred: boolean;
  folder: string;
  spf: string | null;
  dkim: string | null;
  dmarc: string | null;
  attachments: Attachment[];
  /** Vault: the server only has the encrypted message (see vault/). */
  vault?: boolean;
  vault_meta?: string | null;
};

export type Label = {
  id: string;
  name: string;
  color: string | null;
  /** Sidebar: show | hide | unread (only if it has unread mail). */
  visibility?: "show" | "hide" | "unread";
  unread?: number;
  total?: number;
};

export type ThreadAction =
  | "read" | "unread" | "star" | "unstar" | "archive" | "inbox" | "trash"
  | "spam" | "not_spam" | "delete_forever" | "add_label" | "remove_label";

export type Counts = { inbox_unread: number; primary_unread: number; promotions_unread: number; notifications_unread: number; spam_unread: number };

export type AttendeeStatus = "needs_action" | "accepted" | "declined" | "tentative";
export type CalEvent = {
  id: string;
  title: string;
  description: string | null;
  location: string | null;
  start_at: number;
  end_at: number;
  all_day: boolean;
  color: string | null;
  meet_code: string | null;
  attendees: { email: string; name?: string | null; status: AttendeeStatus }[];
  owner: Person;
  is_owner: boolean;
  /** My answer, when I'm a guest. */
  my_status?: AttendeeStatus | null;
  sequence?: number;
  /** Set when someone booked it from a booking page. */
  booking_id?: string | null;
  /** I can change it (mine, or a calendar shared with me to edit). */
  can_edit?: boolean;
  /** From a calendar shared as free/busy only: no details. */
  busy_only?: boolean;
  calendar_id?: string | null;
  /** IANA zone it's written in. */
  timezone?: string;
  /** iCalendar RRULE of its series. */
  rrule?: string | null;
  exdates?: number[];
  /** For an occurrence of a series: the series and its start in the series. */
  series_id?: string | null;
  recurrence_id?: number | null;
  reminders?: { minutes: number; method: "notify" | "email" }[];
};

/** Ranges of each weekday in minutes from midnight: `{ mon: [[540, 1020]] }`. */
export type Availability = Partial<Record<"mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun", [number, number][]>>;
export type BookingPage = {
  id: string;
  slug: string;
  url: string;
  title: string;
  description: string;
  duration_min: number;
  buffer_before_min: number;
  buffer_after_min: number;
  min_notice_min: number;
  max_days_ahead: number;
  max_per_day: number;
  timezone: string;
  availability: Availability;
  location: string | null;
  with_meet: boolean;
  color: string | null;
  active: boolean;
  /** One person, round robin among the hosts, or all of them together. */
  mode?: "single" | "round_robin" | "collective";
  hosts?: { email: string; name: string }[];
};
export type BookingPageInput = Partial<Omit<BookingPage, "id" | "url" | "hosts">> & { hosts?: string[] };
export type Booking = {
  id: string;
  page_id: string;
  event_id: string | null;
  name: string;
  email: string;
  notes: string;
  start_at: number;
  end_at: number;
  status: "confirmed" | "cancelled";
};
export type PublicBookingPage = {
  slug: string;
  title: string;
  description: string;
  duration_min: number;
  timezone: string;
  location: string | null;
  with_meet: boolean;
  max_days_ahead: number;
  owner: { name: string; avatar_url: string | null };
  mode?: "single" | "round_robin" | "collective";
  team?: string[];
};
export type Invitation = {
  event_id: string;
  title: string;
  description: string | null;
  location: string | null;
  start_at: number;
  end_at: number;
  all_day: boolean;
  meet_code: string | null;
  organizer: string;
  email: string;
  status: AttendeeStatus;
};
export type EventInput = {
  title: string;
  description?: string | null;
  location?: string | null;
  start_at: number;
  end_at: number;
  all_day?: boolean;
  color?: string | null;
  attendees?: string[];
  with_meet?: boolean;
  calendar_id?: string | null;
  timezone?: string;
  /** "" stops repeating. */
  rrule?: string;
  reminders?: { minutes: number; method: "notify" | "email" }[];
};

export type Room = {
  code: string;
  name: string;
  owner: Person;
  lobby_enabled: boolean;
  live_count: number;
  waiting_count: number;
  /** Only for accounts of the organization. */
  members_are_hosts?: boolean;
  chat_retention_days?: number;
  is_owner?: boolean;
  my_role?: "host" | "member";
};

// ---------- Setup, account and admin (see docs/ADMIN_API.md) ----------

export type SetupStatus = { needed: boolean; hostname: string; version?: string; license?: string; source_url?: string };
export type InboundMode = "smtp" | "cloudflare";

export type AdminOverview = {
  version: string;
  hostname: string;
  base_url: string;
  smtp_addr: string;
  counts: { users: number; domains: number; aliases: number; messages: number };
  queue: { pending: number; dead: number };
  relay_configured: boolean;
  inbound_mode: InboundMode;
};

export type UpdateRun = {
  from: string;
  to: string;
  stage: "backup" | "installing" | "done" | "failed";
  started_at: number;
  updated_at: number;
  reason: "backup" | "interrupted" | "request" | "rejected" | "host" | "timeout" | null;
  detail: string | null;
  backup: string | null;
};
export type UpdateStatus = {
  /** Who installs it when "Update now" is pressed; `null`: it can only be done on the server. */
  method: "host" | "webhook" | null;
  run: UpdateRun | null;
  current: string;
  enabled: boolean;
  /** Turned off on the server with RUSTMAIL_UPDATE_CHECK. */
  locked: boolean;
  available: boolean;
  checked_at: number | null;
  latest: { version: string; url: string; published_at: string | null } | null;
  error: string | null;
};

export type Domain = {
  id: string;
  name: string;
  created_at: number;
  users: number;
  aliases: number;
  catch_all: string | null;
};

/* Cloudflare (automatic setup) */
export type CfZone = { id: string; name: string; status: string; account: { id: string; name: string } | null };
export type CfConnection = {
  connected: boolean;
  /** How it's connected: pasted API token or "Connect with Cloudflare". */
  method?: "token" | "oauth";
  oauth: { client_id: string | null; from_env: boolean; redirect_uri: string };
  token_hint?: string; worker_name?: string; zones?: CfZone[];
  error?: string | null;
};
/** Partial result of a check: the value or the Cloudflare error. */
export type CfPart<T> = { ok: true; value: T } | { ok: false; error: string };
export type CfRecord = { id?: string; type: string; name: string; content: string; priority?: number };
export type CfDomainStatus = {
  domain: string;
  zone: CfZone | null;
  worker_name?: string;
  inbound_url: string;
  receive?: {
    ready: boolean;
    routing: CfPart<{ enabled: boolean; status: string }>;
    dns: CfPart<{ records: CfRecord[]; missing: CfRecord[] }>;
    conflicting_mx: CfPart<CfRecord[]>;
    /** The domain is below its zone (mail.company.com in company.com): one rule per address instead of a catch-all. */
    below_zone: boolean;
    catch_all_to_worker: CfPart<boolean> | null;
    address_rules: CfPart<{ total: number; missing: string[] }> | null;
    worker_deployed: CfPart<boolean>;
    inbound_mode: "smtp" | "cloudflare";
  };
  send?: {
    ready: boolean;
    subdomain: CfPart<{ tag: string; name: string; enabled: boolean } | null>;
    records: CfPart<{ record: CfRecord; present: boolean }[]>;
    relay_is_cloudflare: boolean;
    /** Another sending server already in use, or null. */
    other_relay: string | null;
  };
};
export type CfStep = { step: string; status: "ok" | "skip" | "warn" | "error"; detail: string };
/* Other sending services (setup with one key or with "Connect") */
export type SendingProviderId = "resend" | "sendgrid" | "mailgun" | "postmark" | "ses";
export type SendingSetupInfo = {
  domain: string;
  nameservers: string[];
  dns_at_cloudflare: boolean;
  cloudflare_connected: boolean;
  resend_connected: boolean;
  providers: { id: SendingProviderId; name: string; regions: string[]; per_domain: boolean; connect: boolean; active: boolean }[];
};
export type SendingSetupResult = {
  ok: boolean;
  /** Waiting for the DNS records to be verified: repeating it carries on. */
  pending: boolean;
  error: string | null;
  steps: CfStep[];
  records: { type: string; name: string; content: string; priority: number | null; published: boolean }[];
  dns_link: string | null;
};
export type CfApplyResult = { ok: boolean; error?: string; steps: CfStep[] };

export type DnsRecord = {
  purpose: "receive" | "spf" | "dmarc" | "dkim" | "host" | "mta-sts" | "mta-sts-host" | "tlsrpt" | "dane";
  kind: "MX" | "TXT" | "CNAME" | "A" | "TLSA";
  host: string;
  value: string;
  priority?: number;
  status: "ok" | "missing" | "mismatch" | "manual" | "optional";
  found: string[];
  note?: string;
};

export type AdminUser = {
  id: string;
  email: string;
  name: string;
  is_admin: boolean;
  disabled: boolean;
  created_at: number;
  last_login_at: number | null;
  message_count: number;
  avatar_url?: string | null;
};
export type AdminUserPatch = { name?: string; is_admin?: boolean; disabled?: boolean; password?: string };

export type Alias = { id: string; address: string; targets: string[]; created_at: number };

export type RelaySecurity = "tls" | "starttls" | "none";
export type Relay = { host: string; port: number; username: string; security: RelaySecurity; has_password: boolean };
export type RelayInput = { host: string; port: number; username: string; password?: string; security: RelaySecurity };
export type AdminSettings = {
  relay: Relay | null;
  relay_source: "settings" | "env" | "none";
  inbound_mode: InboundMode;
  inbound_secret: string;
  inbound_url: string;
  hostname: string;
  base_url: string;
  smtp_addr: string;
  max_message_mb: number;
  ice_servers: object[];
};
export type AdminSettingsUpdate = { relay?: RelayInput | null; inbound_mode?: InboundMode; ice_servers?: object[] };

export type QueueJob = {
  id: string | number;
  kind: string;
  status: string;
  attempts: number;
  last_error: string | null;
  run_at: number;
  updated_at: number;
};
export type QueueState = { pending: number; dead: number; jobs: QueueJob[] };

// ---------- API keys and OpenAPI (see docs/AUTOMATION_CONTRACT.md) ----------

export type ApiKeyScope = "read" | "write" | "admin";
export type ApiKey = {
  id: string;
  name: string;
  /** `obk_` + first 8 characters: identifies the key without revealing it. */
  prefix: string;
  scope: ApiKeyScope;
  created_at: number;
  last_used_at: number | null;
  expires_at: number | null;
};
/** `expires_in_days`: 1–365; `null` = no expiry. */
export type ApiKeyInput = { name: string; scope: ApiKeyScope; expires_in_days: number | null };

export class ApiError extends Error {
  constructor(public status: number, message: string) {
    super(message);
  }
}

export async function req<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(path, {
    method,
    credentials: "same-origin",
    headers: body !== undefined ? { "Content-Type": "application/json" } : undefined,
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  if (!res.ok) {
    let msg = `Error ${res.status}`;
    try {
      const j = (await res.json()) as { error?: string };
      if (j.error) msg = j.error;
    } catch {
      /* non-JSON body */
    }
    if (res.status === 401) window.dispatchEvent(new CustomEvent("rustmail:unauthorized"));
    throw new ApiError(res.status, msg);
  }
  if (res.status === 204) return undefined as T;
  return (await res.json()) as T;
}

/** `PUT` with the image as is as the body (profile photos). Errors like `req`. */
async function putImage<T>(path: string, img: Blob, method: "PUT" | "POST" = "PUT"): Promise<T> {
  const res = await fetch(path, {
    method,
    credentials: "same-origin",
    headers: { "Content-Type": img.type || "application/octet-stream" },
    body: img,
  });
  if (!res.ok) {
    let msg = `Error ${res.status}`;
    try {
      const j = (await res.json()) as { error?: string };
      if (j.error) msg = j.error;
    } catch {
      /* non-JSON body */
    }
    if (res.status === 401) window.dispatchEvent(new CustomEvent("rustmail:unauthorized"));
    throw new ApiError(res.status, msg);
  }
  return (await res.json()) as T;
}

const qs = (params: Record<string, string | number | null | undefined>) => {
  const p = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v !== undefined && v !== null && v !== "") p.set(k, String(v));
  const s = p.toString();
  return s ? `?${s}` : "";
};

export const api = {
  // Auth
  login: (email: string, password: string) => req<{ user: User }>("POST", "/api/auth/login", { email, password }),
  logout: () => req<{ ok: true }>("POST", "/api/auth/logout"),
  me: () => req<{ user: User }>("GET", "/api/auth/me"),

  // Mail
  threads: (p: { folder: Folder; category?: Category; label?: string; q?: string; cursor?: number | null; limit?: number; sort?: string; view?: "messages" }) =>
    req<{ threads: Thread[]; next_cursor: number | null }>("GET", `/api/mail/threads${qs(p)}`),
  thread: (id: string) =>
    req<{
      thread: { id: string; subject: string | null; labels: string[]; important?: boolean; muted?: boolean; snoozed_until?: number | null };
      messages: Message[];
    }>("GET", `/api/mail/threads/${encodeURIComponent(id)}`),
  threadActions: (thread_ids: string[], action: ThreadAction, label_id?: string) =>
    req<{ ok: true }>("POST", "/api/mail/threads/actions", { thread_ids, action, label_id }),
  patchMessage: (id: string, patch: { is_read?: boolean; is_starred?: boolean }) =>
    req<{ ok: true }>("PATCH", `/api/mail/messages/${encodeURIComponent(id)}`, patch),
  attachmentUrl: (messageId: string, index: number) =>
    `/api/mail/messages/${encodeURIComponent(messageId)}/attachments/${index}`,
  send: (m: { to: string[]; cc?: string[]; bcc?: string[]; subject: string; text: string; html?: string; reply_to_message_id?: string }) =>
    req<{ message_id: string; thread_id: string }>("POST", "/api/mail/send", m),
  counts: () => req<Counts>("GET", "/api/mail/counts"),
  labels: () => req<{ labels: Label[] }>("GET", "/api/mail/labels"),
  createLabel: (name: string, color?: string) => req<{ label: Label }>("POST", "/api/mail/labels", { name, color }),
  deleteLabel: (id: string) => req<{ ok: true }>("DELETE", `/api/mail/labels/${encodeURIComponent(id)}`),

  // Calendar
  events: (from: number, to: number) => req<{ events: CalEvent[] }>("GET", `/api/calendar/events${qs({ from, to })}`),
  createEvent: (e: EventInput) => req<{ event: CalEvent }>("POST", "/api/calendar/events", e),
  updateEvent: (id: string, e: Partial<EventInput>) => req<{ event: CalEvent }>("PATCH", `/api/calendar/events/${encodeURIComponent(id)}`, e),
  deleteEvent: (id: string) => req<{ ok: true }>("DELETE", `/api/calendar/events/${encodeURIComponent(id)}`),
  rsvp: (id: string, status: Exclude<AttendeeStatus, "needs_action">) =>
    req<{ event: CalEvent }>("POST", `/api/calendar/events/${encodeURIComponent(id)}/rsvp`, { status }),
  freeBusy: (emails: string[], from: number, to: number) =>
    req<{ people: { email: string; busy: [number, number][] }[]; unknown: string[] }>(
      "GET",
      `/api/calendar/freebusy${qs({ emails: emails.join(","), from, to })}`,
    ),
  bookingPages: () => req<{ pages: BookingPage[]; bookings: Booking[] }>("GET", "/api/calendar/booking-pages"),
  createBookingPage: (p: BookingPageInput) => req<{ page: BookingPage }>("POST", "/api/calendar/booking-pages", p),
  updateBookingPage: (id: string, p: BookingPageInput) =>
    req<{ page: BookingPage }>("PATCH", `/api/calendar/booking-pages/${encodeURIComponent(id)}`, p),
  deleteBookingPage: (id: string) => req<{ ok: true }>("DELETE", `/api/calendar/booking-pages/${encodeURIComponent(id)}`),
  // Public (no account): booking pages, a booking from its link, an invitation from its link.
  publicBookingPage: (slug: string) => req<{ page: PublicBookingPage }>("GET", `/api/public/book/${encodeURIComponent(slug)}`),
  publicSlots: (slug: string, from: number, to: number) =>
    req<{ slots: number[]; duration_min: number }>("GET", `/api/public/book/${encodeURIComponent(slug)}/slots${qs({ from, to })}`),
  book: (slug: string, b: { start: number; name: string; email: string; notes: string }) =>
    req<{ booking: Booking; token: string; manage_url: string; meet_url: string | null }>("POST", `/api/public/book/${encodeURIComponent(slug)}`, b),
  publicBooking: (token: string) =>
    req<{
      booking: Booking;
      page: { slug: string; title: string; active: boolean; timezone: string; location: string | null } | null;
      owner: string | null;
      meet_url: string | null;
    }>("GET", `/api/public/bookings/${encodeURIComponent(token)}`),
  cancelBooking: (token: string) => req<{ ok: true }>("POST", `/api/public/bookings/${encodeURIComponent(token)}/cancel`, {}),
  invitation: (token: string) => req<{ invitation: Invitation; meet_url: string | null }>("GET", `/api/public/invitations/${encodeURIComponent(token)}`),
  answerInvitation: (token: string, status: Exclude<AttendeeStatus, "needs_action">) =>
    req<{ invitation: Invitation }>("POST", `/api/public/invitations/${encodeURIComponent(token)}`, { status }),

  // Meet
  rooms: () => req<{ rooms: Room[] }>("GET", "/api/meet/rooms"),
  createRoom: (name: string, lobby_enabled: boolean) => req<{ room: Room }>("POST", "/api/meet/rooms", { name, lobby_enabled }),
  room: (code: string) => req<{ room: Room }>("GET", `/api/meet/rooms/${encodeURIComponent(code)}`),
  deleteRoom: (code: string) => req<{ ok: true }>("DELETE", `/api/meet/rooms/${encodeURIComponent(code)}`),
  ice: () => req<{ ice_servers: RTCIceServer[] }>("GET", "/api/meet/ice"),

  // First-run setup
  setupStatus: () => req<SetupStatus>("GET", "/api/setup"),
  setup: (b: { domain: string; name: string; email: string; password: string }) => req<{ user: User }>("POST", "/api/setup", b),

  // My account
  updateAccount: (name: string) => req<{ user: User }>("PATCH", "/api/account", { name }),
  /** Profile photo: the already cropped image (the web sends 512×512 WebP or JPEG). */
  setAvatar: (img: Blob) => putImage<{ avatar_url: string }>("/api/account/avatar", img),
  deleteAvatar: () => req<{ ok: true }>("DELETE", "/api/account/avatar"),
  adminSetAvatar: (userId: string, img: Blob) => putImage<{ avatar_url: string }>(`/api/admin/users/${encodeURIComponent(userId)}/avatar`, img),
  adminDeleteAvatar: (userId: string) => req<{ ok: true }>("DELETE", `/api/admin/users/${encodeURIComponent(userId)}/avatar`),
  changePassword: (current_password: string, new_password: string) =>
    req<{ ok: true }>("POST", "/api/account/password", { current_password, new_password }),
  revokeOtherSessions: () => req<{ ok: true; revoked: number }>("POST", "/api/account/sessions/revoke-others"),

  // API keys (web session only)
  apiKeys: () => req<{ keys: ApiKey[] }>("GET", "/api/account/api-keys"),
  createApiKey: (k: ApiKeyInput) => req<{ key: ApiKey; token: string }>("POST", "/api/account/api-keys", k),
  revokeApiKey: (id: string) => req<{ ok: true }>("DELETE", `/api/account/api-keys/${encodeURIComponent(id)}`),

  // OpenAPI specification (public). Typed in developers/openapi.ts.
  openapi: <T>() => req<T>("GET", "/api/openapi.json"),

  // Admin
  adminOverview: () => req<AdminOverview>("GET", "/api/admin/overview"),
  adminUpdates: () => req<UpdateStatus>("GET", "/api/admin/updates"),
  adminSetUpdates: (enabled: boolean) => req<UpdateStatus>("PUT", "/api/admin/updates", { enabled }),
  adminCheckUpdates: () => req<UpdateStatus>("POST", "/api/admin/updates/check"),
  adminInstallUpdate: () => req<UpdateStatus>("POST", "/api/admin/updates/install"),
  adminSetUpdateWebhook: (url: string | null) => req<UpdateStatus>("PUT", "/api/admin/updates/webhook", { url }),
  adminDomains: () => req<{ domains: Domain[] }>("GET", "/api/admin/domains"),
  adminCreateDomain: (name: string) => req<{ domain: Domain }>("POST", "/api/admin/domains", { name }),
  adminUpdateDomain: (id: string, catch_all: string | null) =>
    req<{ domain: Domain }>("PATCH", `/api/admin/domains/${encodeURIComponent(id)}`, { catch_all }),
  adminDeleteDomain: (id: string) => req<{ ok: true }>("DELETE", `/api/admin/domains/${encodeURIComponent(id)}`),
  adminDomainDns: (id: string) =>
    req<{ records: DnsRecord[]; mode: InboundMode }>("GET", `/api/admin/domains/${encodeURIComponent(id)}/dns`),
  adminUsers: () => req<{ users: AdminUser[] }>("GET", "/api/admin/users"),
  adminCreateUser: (u: { email: string; name: string; password: string; is_admin?: boolean }) =>
    req<{ user: AdminUser }>("POST", "/api/admin/users", u),
  adminUpdateUser: (id: string, patch: AdminUserPatch) =>
    req<{ user: AdminUser }>("PATCH", `/api/admin/users/${encodeURIComponent(id)}`, patch),
  adminDeleteUser: (id: string) => req<{ ok: true }>("DELETE", `/api/admin/users/${encodeURIComponent(id)}`),
  adminAliases: () => req<{ aliases: Alias[] }>("GET", "/api/admin/aliases"),
  adminCreateAlias: (address: string, targets: string[]) => req<{ alias: Alias }>("POST", "/api/admin/aliases", { address, targets }),
  adminUpdateAlias: (id: string, targets: string[]) =>
    req<{ alias: Alias }>("PATCH", `/api/admin/aliases/${encodeURIComponent(id)}`, { targets }),
  adminDeleteAlias: (id: string) => req<{ ok: true }>("DELETE", `/api/admin/aliases/${encodeURIComponent(id)}`),
  adminSettings: () => req<AdminSettings>("GET", "/api/admin/settings"),
  adminUpdateSettings: (b: AdminSettingsUpdate) => req<AdminSettings>("PUT", "/api/admin/settings", b),
  adminRelayTest: (to: string) => req<{ ok: true }>("POST", "/api/admin/settings/relay-test", { to }),
  adminRotateInboundSecret: () => req<{ inbound_secret: string }>("POST", "/api/admin/settings/inbound-secret"),
  adminQueue: () => req<QueueState>("GET", "/api/admin/queue"),
  adminRetryJob: (id: string | number) => req<{ ok: true }>("POST", `/api/admin/queue/${encodeURIComponent(String(id))}/retry`),
  adminCloudflare: () => req<CfConnection>("GET", "/api/admin/cloudflare"),
  adminCloudflareConnect: (token: string, worker_name?: string) => req<CfConnection>("PUT", "/api/admin/cloudflare", { token, worker_name }),
  adminCloudflareOauthClient: (client_id: string) => req<CfConnection>("PUT", "/api/admin/cloudflare/oauth", { client_id }),
  adminCloudflareOauthStart: (next: string) => req<{ url: string }>("POST", "/api/admin/cloudflare/oauth/start", { next }),
  sendingSetup: (id: string) => req<SendingSetupInfo>("GET", `/api/admin/domains/${encodeURIComponent(id)}/sending-setup`),
  sendingSetupRun: (id: string, b: { provider: SendingProviderId; key?: string; secret?: string; region?: string }) =>
    req<SendingSetupResult>("POST", `/api/admin/domains/${encodeURIComponent(id)}/sending-setup`, b),
  resendStart: (next: string) => req<{ url: string }>("POST", "/api/admin/providers/resend/start", { next }),
  adminCloudflareDisconnect: () => req<CfConnection>("DELETE", "/api/admin/cloudflare"),
  adminCloudflareDomain: (id: string) => req<CfDomainStatus>("GET", `/api/admin/domains/${encodeURIComponent(id)}/cloudflare`),
  adminCloudflareReceive: (id: string, b: { inbound_url?: string; replace_mx?: boolean }) =>
    req<CfApplyResult>("POST", `/api/admin/domains/${encodeURIComponent(id)}/cloudflare/receive`, b),
  adminCloudflareSend: (id: string, b: { set_relay: boolean }) =>
    req<CfApplyResult>("POST", `/api/admin/domains/${encodeURIComponent(id)}/cloudflare/send`, b),
};

export function wsUrl(path: string): string {
  const proto = location.protocol === "https:" ? "wss:" : "ws:";
  return `${proto}//${location.host}${path}`;
}

// ---------- Compose: drafts, attachments, signatures, templates, aliases and scheduled sending ----------

export type Upload = { id: string; filename: string; content_type: string; size: number; created_at: number };
export type ServerDraft = {
  id: string;
  from: string | null;
  to: string[];
  cc: string[];
  bcc: string[];
  subject: string;
  text: string;
  html: string | null;
  snippet: string;
  reply_to_message_id: string | null;
  thread_id: string | null;
  attachments: Upload[];
  status: "draft" | "scheduled";
  schedule_kind: "undo" | "later" | null;
  send_at: number | null;
  last_error: string | null;
  created_at: number;
  updated_at: number;
};
export type DraftInput = {
  from?: string | null;
  to: string[];
  cc: string[];
  bcc: string[];
  subject: string;
  text: string;
  html?: string | null;
  reply_to_message_id?: string | null;
  attachments: string[];
};
export type SendDraftResult =
  | { status: "sent"; draft_id: string; message_id: string; thread_id: string; external: number }
  | { status: "scheduled"; draft_id: string; schedule_kind: "undo" | "later"; send_at: number };
export type Signature = { id: string; name: string; html: string; text: string; created_at: number; updated_at: number };
/** Signature image: `url` = `/api/mail/signature-images/{id}` (only its owner sees it; embedded when sending). */
export type SignatureImage = { id: string; url: string; content_type: string; size: number; width: number; height: number; created_at: number };
export type Template = { id: string; name: string; subject: string; html: string; text: string; created_at: number; updated_at: number };
export type ComposePrefs = {
  undo_seconds: number;
  default_signature_new: string | null;
  default_signature_reply: string | null;
  undo_choices: number[];
};
export type Identity = { email: string; name: string; primary: boolean; /** Random alias ("Hide my email"): goes out without the real name. */ hidden?: boolean };
export type Contact = { email: string; name: string | null; avatar_url?: string | null };

/** Uploads a file to attach, with progress (XHR: fetch doesn't report upload progress). */
function uploadFile(file: File, onProgress?: (fraction: number) => void, signal?: AbortSignal): Promise<Upload> {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open("POST", "/api/mail/uploads");
    xhr.withCredentials = true;
    xhr.upload.onprogress = (e) => e.lengthComputable && onProgress?.(e.loaded / e.total);
    xhr.onload = () => {
      let body: { uploads?: Upload[]; error?: string } = {};
      try {
        body = JSON.parse(xhr.responseText);
      } catch {
        /* non-JSON body */
      }
      if (xhr.status >= 200 && xhr.status < 300 && body.uploads?.[0]) return resolve(body.uploads[0]);
      if (xhr.status === 401) window.dispatchEvent(new CustomEvent("rustmail:unauthorized"));
      const msg = body.error ?? (xhr.status === 413 ? tr("api.tooLarge") : `Error ${xhr.status}`);
      reject(new ApiError(xhr.status, msg));
    };
    xhr.onerror = () => reject(new ApiError(0, tr("error.offline")));
    xhr.onabort = () => reject(new ApiError(0, tr("error.uploadCancelled")));
    signal?.addEventListener("abort", () => xhr.abort());
    const fd = new FormData();
    fd.append("file", file, file.name || "archivo");
    xhr.send(fd);
  });
}

export const composeApi = {
  settings: () => req<ComposePrefs>("GET", "/api/mail/compose/settings"),
  updateSettings: (p: Partial<Omit<ComposePrefs, "undo_choices">>) => req<ComposePrefs>("PUT", "/api/mail/compose/settings", p),
  signatures: () =>
    req<{ signatures: Signature[]; default_signature_new: string | null; default_signature_reply: string | null }>("GET", "/api/mail/signatures"),
  /** `warnings`: content warnings (e.g. external images). */
  createSignature: (s: { name: string; html: string; text?: string }) =>
    req<{ signature: Signature; warnings?: string[] }>("POST", "/api/mail/signatures", s),
  updateSignature: (id: string, s: { name?: string; html?: string; text?: string }) =>
    req<{ signature: Signature; warnings?: string[] }>("PATCH", `/api/mail/signatures/${encodeURIComponent(id)}`, s),
  deleteSignature: (id: string) => req<{ ok: true }>("DELETE", `/api/mail/signatures/${encodeURIComponent(id)}`),
  /** Image for a signature (PNG, JPEG, GIF or WebP; up to 1 MB). Returns its `url` for the `<img>`. */
  uploadSignatureImage: (img: Blob) => putImage<{ image: SignatureImage }>("/api/mail/signature-images", img, "POST"),
  deleteSignatureImage: (id: string) => req<{ ok: true }>("DELETE", `/api/mail/signature-images/${encodeURIComponent(id)}`),
  templates: () => req<{ templates: Template[] }>("GET", "/api/mail/templates"),
  createTemplate: (t: { name: string; subject?: string; html: string; text?: string }) => req<{ template: Template }>("POST", "/api/mail/templates", t),
  updateTemplate: (id: string, t: { name?: string; subject?: string; html?: string; text?: string }) =>
    req<{ template: Template }>("PATCH", `/api/mail/templates/${encodeURIComponent(id)}`, t),
  deleteTemplate: (id: string) => req<{ ok: true }>("DELETE", `/api/mail/templates/${encodeURIComponent(id)}`),
  identities: () => req<{ identities: Identity[] }>("GET", "/api/mail/identities"),
  contacts: (q: string, limit = 8) => req<{ contacts: Contact[] }>("GET", `/api/mail/contacts${qs({ q, limit })}`),
  upload: uploadFile,
  uploadFromMessage: (message_id: string, index: number) => req<{ upload: Upload }>("POST", "/api/mail/uploads/from-message", { message_id, index }),
  uploadUrl: (id: string) => `/api/mail/uploads/${encodeURIComponent(id)}`,
  deleteUpload: (id: string) => req<{ ok: true }>("DELETE", `/api/mail/uploads/${encodeURIComponent(id)}`),
  drafts: (p: { status?: "draft" | "scheduled"; thread_id?: string; limit?: number } = {}) =>
    req<{ drafts: ServerDraft[] }>("GET", `/api/mail/drafts${qs(p)}`),
  draftCounts: () => req<{ drafts: number; scheduled: number }>("GET", "/api/mail/drafts/counts"),
  draft: (id: string) => req<{ draft: ServerDraft }>("GET", `/api/mail/drafts/${encodeURIComponent(id)}`),
  createDraft: (d: DraftInput) => req<{ draft: ServerDraft }>("POST", "/api/mail/drafts", d),
  updateDraft: (id: string, d: DraftInput) => req<{ draft: ServerDraft }>("PUT", `/api/mail/drafts/${encodeURIComponent(id)}`, d),
  deleteDraft: (id: string) => req<{ ok: true }>("DELETE", `/api/mail/drafts/${encodeURIComponent(id)}`),
  /** No options: with the undo window from preferences. */
  sendDraft: (id: string, o: { delay_seconds?: number; send_at?: number } = {}) =>
    req<SendDraftResult>("POST", `/api/mail/drafts/${encodeURIComponent(id)}/send`, o),
  cancelDraft: (id: string) => req<{ draft: ServerDraft }>("POST", `/api/mail/drafts/${encodeURIComponent(id)}/cancel`, {}),
};
