// Cliente tipado de la API (ver docs/API.md). Todas las rutas van con la cookie de sesión.

/** `avatar_url`: foto de perfil (`/api/users/{id}/avatar?v=…`) o `null`. */
export type User = { id: string; email: string; name: string; is_admin: boolean; avatar_url?: string | null };
/** `avatar_url`: solo si es alguien de la organización (y, en el correo, el mensaje pasa DMARC). */
export type Person = { name: string | null; email: string; avatar_url?: string | null };

export type Folder = "inbox" | "starred" | "sent" | "archive" | "spam" | "trash" | "all" | "snoozed" | "important";
export type Category = "primary" | "promotions";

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
  // Gestión del buzón (ver mail/settings/mailboxApi.ts).
  important?: boolean;
  muted?: boolean;
  snoozed_until?: number | null;
  /** Solo con la vista de conversación desactivada (`view: "messages"`): el mensaje de esta fila. */
  message_id?: string | null;
  /** Bóveda: sobre cifrado (asunto y fragmento) del último mensaje; lo abre el navegador (ver vault/). */
  vault_meta?: string | null;
  /** Resultado del índice de búsqueda local de la Bóveda (no viene del servidor). */
  vault_local?: boolean;
};

export type Attachment = {
  index: number;
  filename: string | null;
  content_type: string;
  size: number;
  /** Tipo real por el contenido (ver src/sniff.rs). */
  actual_type?: string;
  /** El contenido no coincide con el tipo o la extensión declarados. */
  type_mismatch?: boolean;
  /** Puede ejecutar código o esconde algo: se pide confirmación antes de descargarlo. */
  danger?: boolean;
  /** Aviso listo para mostrar. */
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
  /** Bóveda: el servidor solo tiene el mensaje cifrado (ver vault/). */
  vault?: boolean;
  vault_meta?: string | null;
};

export type Label = {
  id: string;
  name: string;
  color: string | null;
  /** Barra lateral: show | hide | unread (solo si tiene no leídos). */
  visibility?: "show" | "hide" | "unread";
  unread?: number;
  total?: number;
};

export type ThreadAction =
  | "read" | "unread" | "star" | "unstar" | "archive" | "inbox" | "trash"
  | "spam" | "not_spam" | "delete_forever" | "add_label" | "remove_label";

export type Counts = { inbox_unread: number; primary_unread: number; promotions_unread: number; spam_unread: number };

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
  attendees: { email: string; status: AttendeeStatus }[];
  owner: Person;
  is_owner: boolean;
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
};

export type Room = {
  code: string;
  name: string;
  owner: Person;
  lobby_enabled: boolean;
  live_count: number;
  waiting_count: number;
};

// ---------- Instalación, cuenta y administración (ver docs/ADMIN_API.md) ----------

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

export type Domain = {
  id: string;
  name: string;
  created_at: number;
  users: number;
  aliases: number;
  catch_all: string | null;
};

/* Cloudflare (configuración automática) */
export type CfZone = { id: string; name: string; status: string; account: { id: string; name: string } | null };
export type CfConnection = { connected: boolean; token_hint?: string; worker_name?: string; zones?: CfZone[]; error?: string | null };
/** Resultado parcial de una comprobación: el valor o el error de Cloudflare. */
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
    catch_all_to_worker: CfPart<boolean>;
    worker_deployed: CfPart<boolean>;
    inbound_mode: "smtp" | "cloudflare";
  };
  send?: {
    ready: boolean;
    subdomain: CfPart<{ tag: string; name: string; enabled: boolean } | null>;
    records: CfPart<{ record: CfRecord; present: boolean }[]>;
    relay_is_cloudflare: boolean;
  };
};
export type CfStep = { step: string; status: "ok" | "skip" | "warn" | "error"; detail: string };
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

// ---------- Claves de API y OpenAPI (ver docs/AUTOMATION_CONTRACT.md) ----------

export type ApiKeyScope = "read" | "write" | "admin";
export type ApiKey = {
  id: string;
  name: string;
  /** `obk_` + 8 primeros caracteres: identifica la clave sin revelarla. */
  prefix: string;
  scope: ApiKeyScope;
  created_at: number;
  last_used_at: number | null;
  expires_at: number | null;
};
/** `expires_in_days`: 1–365; `null` = sin caducidad. */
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
      /* cuerpo no JSON */
    }
    if (res.status === 401) window.dispatchEvent(new CustomEvent("rustmail:unauthorized"));
    throw new ApiError(res.status, msg);
  }
  if (res.status === 204) return undefined as T;
  return (await res.json()) as T;
}

/** `PUT` con la imagen tal cual como cuerpo (fotos de perfil). Errores como `req`. */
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
      /* cuerpo no JSON */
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

  // Correo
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

  // Calendario
  events: (from: number, to: number) => req<{ events: CalEvent[] }>("GET", `/api/calendar/events${qs({ from, to })}`),
  createEvent: (e: EventInput) => req<{ event: CalEvent }>("POST", "/api/calendar/events", e),
  updateEvent: (id: string, e: Partial<EventInput>) => req<{ event: CalEvent }>("PATCH", `/api/calendar/events/${encodeURIComponent(id)}`, e),
  deleteEvent: (id: string) => req<{ ok: true }>("DELETE", `/api/calendar/events/${encodeURIComponent(id)}`),

  // Reuniones
  rooms: () => req<{ rooms: Room[] }>("GET", "/api/meet/rooms"),
  createRoom: (name: string, lobby_enabled: boolean) => req<{ room: Room }>("POST", "/api/meet/rooms", { name, lobby_enabled }),
  room: (code: string) => req<{ room: Room }>("GET", `/api/meet/rooms/${encodeURIComponent(code)}`),
  deleteRoom: (code: string) => req<{ ok: true }>("DELETE", `/api/meet/rooms/${encodeURIComponent(code)}`),
  ice: () => req<{ ice_servers: RTCIceServer[] }>("GET", "/api/meet/ice"),

  // Instalación inicial
  setupStatus: () => req<SetupStatus>("GET", "/api/setup"),
  setup: (b: { domain: string; name: string; email: string; password: string }) => req<{ user: User }>("POST", "/api/setup", b),

  // Mi cuenta
  updateAccount: (name: string) => req<{ user: User }>("PATCH", "/api/account", { name }),
  /** Foto de perfil: la imagen ya recortada (la web manda 512×512 WebP o JPEG). */
  setAvatar: (img: Blob) => putImage<{ avatar_url: string }>("/api/account/avatar", img),
  deleteAvatar: () => req<{ ok: true }>("DELETE", "/api/account/avatar"),
  adminSetAvatar: (userId: string, img: Blob) => putImage<{ avatar_url: string }>(`/api/admin/users/${encodeURIComponent(userId)}/avatar`, img),
  adminDeleteAvatar: (userId: string) => req<{ ok: true }>("DELETE", `/api/admin/users/${encodeURIComponent(userId)}/avatar`),
  changePassword: (current_password: string, new_password: string) =>
    req<{ ok: true }>("POST", "/api/account/password", { current_password, new_password }),
  revokeOtherSessions: () => req<{ ok: true; revoked: number }>("POST", "/api/account/sessions/revoke-others"),

  // Claves de API (solo con sesión web)
  apiKeys: () => req<{ keys: ApiKey[] }>("GET", "/api/account/api-keys"),
  createApiKey: (k: ApiKeyInput) => req<{ key: ApiKey; token: string }>("POST", "/api/account/api-keys", k),
  revokeApiKey: (id: string) => req<{ ok: true }>("DELETE", `/api/account/api-keys/${encodeURIComponent(id)}`),

  // Especificación OpenAPI (pública). Se tipa en developers/openapi.ts.
  openapi: <T>() => req<T>("GET", "/api/openapi.json"),

  // Administración
  adminOverview: () => req<AdminOverview>("GET", "/api/admin/overview"),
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

// ---------- Redactar: borradores, adjuntos, firmas, plantillas, alias y envío diferido ----------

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
/** Imagen de firma: `url` = `/api/mail/signature-images/{id}` (solo la ve su dueño; al enviar va incrustada). */
export type SignatureImage = { id: string; url: string; content_type: string; size: number; width: number; height: number; created_at: number };
export type Template = { id: string; name: string; subject: string; html: string; text: string; created_at: number; updated_at: number };
export type ComposePrefs = {
  undo_seconds: number;
  default_signature_new: string | null;
  default_signature_reply: string | null;
  undo_choices: number[];
};
export type Identity = { email: string; name: string; primary: boolean; /** Alias aleatorio («Ocultar mi correo»): sale sin el nombre real. */ hidden?: boolean };
export type Contact = { email: string; name: string | null; avatar_url?: string | null };

/** Sube un archivo para adjuntarlo, con progreso (XHR: fetch no informa del envío). */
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
        /* cuerpo no JSON */
      }
      if (xhr.status >= 200 && xhr.status < 300 && body.uploads?.[0]) return resolve(body.uploads[0]);
      if (xhr.status === 401) window.dispatchEvent(new CustomEvent("rustmail:unauthorized"));
      const msg = body.error ?? (xhr.status === 413 ? "El archivo es demasiado grande" : `Error ${xhr.status}`);
      reject(new ApiError(xhr.status, msg));
    };
    xhr.onerror = () => reject(new ApiError(0, "Sin conexión con el servidor"));
    xhr.onabort = () => reject(new ApiError(0, "Subida cancelada"));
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
  /** `warnings`: avisos sobre el contenido (p. ej. imágenes externas). */
  createSignature: (s: { name: string; html: string; text?: string }) =>
    req<{ signature: Signature; warnings?: string[] }>("POST", "/api/mail/signatures", s),
  updateSignature: (id: string, s: { name?: string; html?: string; text?: string }) =>
    req<{ signature: Signature; warnings?: string[] }>("PATCH", `/api/mail/signatures/${encodeURIComponent(id)}`, s),
  deleteSignature: (id: string) => req<{ ok: true }>("DELETE", `/api/mail/signatures/${encodeURIComponent(id)}`),
  /** Imagen para una firma (PNG, JPEG, GIF o WebP; hasta 1 MB). Devuelve su `url` para el `<img>`. */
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
  /** Sin opciones: con el margen para deshacer de las preferencias. */
  sendDraft: (id: string, o: { delay_seconds?: number; send_at?: number } = {}) =>
    req<SendDraftResult>("POST", `/api/mail/drafts/${encodeURIComponent(id)}/send`, o),
  cancelDraft: (id: string) => req<{ draft: ServerDraft }>("POST", `/api/mail/drafts/${encodeURIComponent(id)}/cancel`, {}),
};
