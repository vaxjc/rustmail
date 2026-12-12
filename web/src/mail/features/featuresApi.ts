// Mail features API client: address book, storage quota, mbox import and manual Inbox tabs.
import { ApiError, req } from "../../api";

export type Contact = {
  id: string;
  name: string;
  emails: string[];
  phones: string[];
  company: string;
  notes: string;
  favorite: boolean;
  created_at: number;
  updated_at: number;
};
export type ContactInput = Pick<Contact, "name" | "emails" | "phones" | "company" | "notes" | "favorite">;

export type QuotaLevel = "ok" | "warning" | "full";
export type QuotaStatus = { used: number; quota: number | null; percent: number | null; level: QuotaLevel };

export type AdminQuotaUser = {
  id: string;
  email: string;
  name: string;
  used: number;
  messages: number;
  custom_quota: boolean;
  quota: number | null;
  percent: number | null;
  level: QuotaLevel;
};
export type AdminQuotas = { users: AdminQuotaUser[]; total: number; default_quota_bytes: number | null };

export type ImportStatus = "queued" | "running" | "done" | "failed" | "cancelled";
export type MailImport = {
  id: string;
  filename: string;
  folder: "inbox" | "archive";
  label_id: string | null;
  status: ImportStatus;
  total_bytes: number;
  processed_bytes: number;
  percent: number;
  imported: number;
  duplicates: number;
  failed: number;
  error: string | null;
  created_at: number;
  finished_at: number | null;
};

export type InboxCategory = "primary" | "promotions" | "notifications";
export type SenderCategory = { address: string; category: InboxCategory; created_at: number };

const id = encodeURIComponent;

/** Sends a file as the raw request body. Errors like `req`. */
async function sendFile<T>(path: string, file: Blob): Promise<T> {
  const res = await fetch(path, {
    method: "POST",
    credentials: "same-origin",
    headers: { "Content-Type": "application/octet-stream" },
    body: file,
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

export const features = {
  contacts: (q = "") => req<{ contacts: Contact[] }>("GET", `/api/contacts${q ? `?q=${id(q)}` : ""}`),
  createContact: (c: ContactInput) => req<{ contact: Contact }>("POST", "/api/contacts", c),
  updateContact: (contactId: string, c: Partial<ContactInput>) => req<{ contact: Contact }>("PATCH", `/api/contacts/${id(contactId)}`, c),
  deleteContact: (contactId: string) => req<{ ok: true }>("DELETE", `/api/contacts/${id(contactId)}`),
  importContacts: (file: Blob) => sendFile<{ imported: number; duplicates: number; skipped: number }>("/api/contacts/import", file),
  exportUrl: (format: "vcard" | "csv") => `/api/contacts/export?format=${format}`,

  quota: () => req<QuotaStatus>("GET", "/api/mail/quota"),
  adminQuotas: () => req<AdminQuotas>("GET", "/api/admin/mail/quotas"),
  setDefaultQuota: (bytes: number | null) => req<AdminQuotas>("PUT", "/api/admin/mail/quotas", { default_quota_bytes: bytes }),
  setUserQuota: (userId: string, body: { quota_bytes: number | null } | { default: true }) =>
    req<AdminQuotas>("PUT", `/api/admin/mail/quotas/${id(userId)}`, body),

  imports: () => req<{ imports: MailImport[] }>("GET", "/api/mail/imports"),
  startImport: (file: File, folder: "inbox" | "archive", labelId: string | null) => {
    const q = new URLSearchParams({ folder, filename: file.name });
    if (labelId) q.set("label_id", labelId);
    return sendFile<{ import: MailImport }>(`/api/mail/imports?${q}`, file);
  },
  cancelImport: (importId: string) => req<{ import: MailImport }>("POST", `/api/mail/imports/${id(importId)}/cancel`),

  setCategory: (thread_ids: string[], category: InboxCategory, remember: boolean) =>
    req<{ ok: true; updated: number; senders: string[] }>("POST", "/api/mail/threads/category", { thread_ids, category, remember }),
  senderCategories: () => req<{ senders: SenderCategory[] }>("GET", "/api/mail/sender-categories"),
  deleteSenderCategory: (address: string) => req<{ ok: true }>("DELETE", `/api/mail/sender-categories/${id(address)}`),

  reorderFilters: (ids: string[]) => req<{ filters: unknown[] }>("PUT", "/api/mail/filters/order", { ids }),
};

/** Bytes in a short, human form (B, KB, MB, GB). */
export function fmtBytes(n: number, locale?: string): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  const digits = i === 0 || v >= 100 ? 0 : 1;
  return `${new Intl.NumberFormat(locale, { maximumFractionDigits: digits }).format(v)} ${units[i]}`;
}

/** Parses "2,5" / "2.5" GB into bytes; `null` for empty or invalid. */
export function gbToBytes(s: string): number | null {
  const v = parseFloat(s.replace(",", "."));
  if (!Number.isFinite(v) || v <= 0) return null;
  return Math.round(v * 1024 ** 3);
}

export function bytesToGb(b: number | null): string {
  if (!b) return "";
  return String(+(b / 1024 ** 3).toFixed(2));
}
