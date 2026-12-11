// Cliente de la API de RustMail Drive (/api/drive/...).
import { ApiError, req, type Upload } from "../api";

export type Role = "viewer" | "commenter" | "editor" | "owner";
export type Kind = "folder" | "file" | "doc" | "sheet" | "slides";
export type Audience = "off" | "org" | "anyone";

export type Item = {
  id: string;
  owner_id: string;
  parent_id: string | null;
  kind: Kind;
  name: string;
  mime: string;
  size: number;
  version: number;
  description: string;
  created_by: string;
  modified_by: string;
  created_at: number;
  updated_at: number;
  trashed_at: number | null;
  owner_name: string;
  owner_email: string;
  modified_by_name: string | null;
  starred: boolean;
  shared: boolean;
  role: Role | null;
};
export type Crumb = { id: string; name: string };
export type Usage = { used: number; quota: number | null; trash: number; files: number };
export type Share = { id: string; kind: "user" | "group"; name: string; email: string; role: Role; avatar_url?: string | null };
export type Link = { token: string; audience: Audience; role: Role; has_password: boolean; expires_at: number | null; allow_download: boolean };
export type LinkInput = { audience?: Audience; role?: Role; password?: string; expires_at?: number | null; allow_download?: boolean };
export type Person = { kind: "user" | "group"; name: string; email: string; avatar_url?: string | null };
export type Activity = { action: string; detail: string; at: number; user_name: string; user_email: string };
export type Version = { version: number; size: number; mime: string; created_at: number; created_by_name: string };
export type SearchParams = { q?: string; type?: string; owner?: string; after?: number; before?: number };
export type BatchAction = "star" | "unstar" | "trash" | "restore" | "delete_forever" | "move" | "copy";

export type PublicView = {
  item: Pick<Item, "id" | "kind" | "name" | "mime" | "size" | "updated_at">;
  root: Pick<Item, "id" | "kind" | "name" | "mime" | "size" | "updated_at">;
  owner: { name: string };
  children: Pick<Item, "id" | "kind" | "name" | "mime" | "size" | "updated_at">[];
  path: Crumb[];
  allow_download: boolean;
  role: Role;
  audience: Audience;
  signed_in: boolean;
};

export type StorageSettings = {
  backend: "local" | "s3";
  s3: { endpoint: string; region: string; bucket: string; access_key: string; prefix: string; path_style: boolean; has_secret: boolean } | null;
  default_quota_bytes: number | null;
  max_versions: number;
  dedupe: boolean;
};
export type S3Input = { endpoint: string; region: string; bucket: string; access_key: string; secret_key?: string; prefix: string; path_style: boolean };
export type StorageInput = { backend: "local" | "s3"; s3?: S3Input; default_quota_bytes?: number | null; max_versions?: number; dedupe?: boolean };
export type UsageRow = { id: string; email: string; name: string; used: number; files: number; custom_quota: boolean; quota: number | null };

const e = encodeURIComponent;
const qs = (p: Record<string, string | number | null | undefined>) => {
  const s = new URLSearchParams();
  for (const [k, v] of Object.entries(p)) if (v !== undefined && v !== null && v !== "") s.set(k, String(v));
  const t = s.toString();
  return t ? `?${t}` : "";
};

/** Error de un enlace público, con su código (need_login, need_password, not_found, forbidden). */
export class PublicError extends ApiError {
  constructor(status: number, message: string, public code: string) {
    super(status, message);
  }
}

/** Como `req`, pero un 401 no cierra la sesión de la web: en un enlace significa «falta contraseña». */
async function publicReq<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(path, {
    method,
    credentials: "same-origin",
    headers: body !== undefined ? { "Content-Type": "application/json" } : undefined,
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  const data = (await res.json().catch(() => ({}))) as T & { error?: string; code?: string };
  if (!res.ok) throw new PublicError(res.status, data.error ?? `Error ${res.status}`, data.code ?? "");
  return data;
}

export const driveApi = {
  list: (parent?: string | null) => req<{ folder: Item | null; path: Crumb[]; items: Item[] }>("GET", `/api/drive/items${qs({ parent })}`),
  shared: () => req<{ items: Item[] }>("GET", "/api/drive/shared"),
  recent: () => req<{ items: Item[] }>("GET", "/api/drive/recent"),
  starred: () => req<{ items: Item[] }>("GET", "/api/drive/starred"),
  trash: () => req<{ items: Item[] }>("GET", "/api/drive/trash"),
  emptyTrash: () => req<{ deleted: number }>("POST", "/api/drive/trash/empty"),
  search: (p: SearchParams) => req<{ items: Item[] }>("GET", `/api/drive/search${qs(p)}`),
  usage: () => req<{ usage: Usage }>("GET", "/api/drive/usage"),
  people: (q: string) => req<{ people: Person[] }>("GET", `/api/drive/people${qs({ q })}`),
  get: (id: string) => req<{ item: Item; path: Crumb[]; link?: Link | null }>("GET", `/api/drive/items/${e(id)}`),
  text: (id: string) => req<{ item: Item; text?: string; text_truncated?: boolean }>("GET", `/api/drive/items/${e(id)}?text=1`),
  patch: (id: string, p: { name?: string; parent_id?: string; starred?: boolean; description?: string }) =>
    req<{ item: Item }>("PATCH", `/api/drive/items/${e(id)}`, p),
  trashItem: (id: string) => req<{ ok: true }>("POST", `/api/drive/items/${e(id)}/trash`, {}),
  restore: (id: string) => req<{ item: Item }>("POST", `/api/drive/items/${e(id)}/restore`, {}),
  deleteForever: (id: string) => req<{ ok: true }>("DELETE", `/api/drive/items/${e(id)}`),
  copy: (id: string, parent_id?: string | null) => req<{ item: Item }>("POST", `/api/drive/items/${e(id)}/copy`, { parent_id: parent_id ?? undefined }),
  actions: (ids: string[], action: BatchAction, parent_id?: string) =>
    req<{ ok: boolean; done: number; errors: { id: string; error: string }[] }>("POST", "/api/drive/items/actions", { ids, action, parent_id }),
  createFolder: (name: string, parent_id?: string | null) => req<{ item: Item }>("POST", "/api/drive/folders", { name, parent_id: parent_id ?? undefined }),
  versions: (id: string) => req<{ versions: Version[] }>("GET", `/api/drive/items/${e(id)}/versions`),
  activity: (id: string) => req<{ activity: Activity[] }>("GET", `/api/drive/items/${e(id)}/activity`),
  shares: (id: string) =>
    req<{ item: Item; owner: { name: string; email: string; avatar_url?: string | null }; shares: Share[]; link: Link | null; link_url: string | null; can_manage: boolean }>(
      "GET",
      `/api/drive/items/${e(id)}/shares`,
    ),
  addShare: (id: string, email: string, role: Role) => req<{ share: Share }>("POST", `/api/drive/items/${e(id)}/shares`, { email, role }),
  updateShare: (id: string, sid: string, role: Role) => req<{ ok: true }>("PATCH", `/api/drive/items/${e(id)}/shares/${e(sid)}`, { role }),
  removeShare: (id: string, sid: string) => req<{ ok: true }>("DELETE", `/api/drive/items/${e(id)}/shares/${e(sid)}`),
  setLink: (id: string, input: LinkInput) => req<{ link: Link; link_url: string | null }>("PUT", `/api/drive/items/${e(id)}/link`, input),
  toMail: (id: string) => req<{ upload: Upload }>("POST", `/api/drive/items/${e(id)}/mail-upload`, {}),
  fromMail: (message_id: string, index: number, parent_id?: string | null) =>
    req<{ item: Item }>("POST", "/api/drive/from-mail", { message_id, index, parent_id: parent_id ?? undefined }),
  contentUrl: (id: string, download = false) => `/api/drive/items/${e(id)}/content${download ? "?download=1" : ""}`,

  publicGet: (token: string, item?: string) => publicReq<PublicView>("GET", `/api/drive/public/${e(token)}${qs({ item })}`),
  publicUnlock: (token: string, password: string) => publicReq<{ ok: true }>("POST", `/api/drive/public/${e(token)}/unlock`, { password }),
  publicContentUrl: (token: string, item?: string, download = false) =>
    `/api/drive/public/${e(token)}/content${qs({ item, download: download ? 1 : undefined })}`,

  adminStorage: () => req<{ settings: StorageSettings }>("GET", "/api/admin/drive/storage"),
  adminSaveStorage: (s: StorageInput) => req<{ settings: StorageSettings }>("PUT", "/api/admin/drive/storage", s),
  adminTestStorage: (s3: S3Input) => req<{ ok: boolean; error?: string }>("POST", "/api/admin/drive/storage/test", { s3 }),
  adminUsage: () => req<{ users: UsageRow[]; total: number; stored: number; default_quota_bytes: number | null }>("GET", "/api/admin/drive/usage"),
  adminSetQuota: (userId: string, quota_bytes: number | null, useDefault = false) =>
    req<{ ok: true }>("PUT", `/api/admin/drive/quotas/${e(userId)}`, useDefault ? { default: true } : { quota_bytes }),
};

/** Error de la API como texto para el usuario. */
export function errText(err: unknown): string {
  if (err instanceof ApiError) return err.message;
  if (err instanceof Error && err.message) return err.message;
  return "Algo salió mal. Inténtalo de nuevo.";
}

// ---------- Subidas ----------

/** Por encima de este tamaño, subida reanudable por trozos. */
const RESUMABLE_FROM = 16 * 1024 * 1024;
const CHUNK = 8 * 1024 * 1024;

export type UploadHandle = { promise: Promise<Item>; abort: () => void };

/** PUT/POST con progreso (fetch no informa del progreso de subida). */
function xhr(method: string, url: string, body: Blob | FormData, onProgress: (loaded: number) => void, signal: { xhr?: XMLHttpRequest; aborted: boolean }) {
  return new Promise<unknown>((resolve, reject) => {
    if (signal.aborted) return reject(new DOMException("Cancelado", "AbortError"));
    const x = new XMLHttpRequest();
    signal.xhr = x;
    x.open(method, url);
    x.withCredentials = true;
    x.upload.onprogress = (ev) => onProgress(ev.loaded);
    x.onerror = () => reject(new ApiError(0, "Sin conexión con el servidor"));
    x.onabort = () => reject(new DOMException("Cancelado", "AbortError"));
    x.onload = () => {
      let data: { error?: string } | null = null;
      try {
        data = JSON.parse(x.responseText);
      } catch {
        /* sin JSON */
      }
      if (x.status >= 200 && x.status < 300) resolve(data);
      else reject(new ApiError(x.status, data?.error ?? `Error ${x.status}`));
    };
    x.send(body);
  });
}

/**
 * Sube un archivo a una carpeta (o a la raíz). Los grandes van por trozos de 8 MB y, si un trozo falla
 * por la red, se reintenta desde lo que el servidor confirma tener.
 */
export function uploadFile(file: File, parentId: string | null, onProgress: (loaded: number) => void, name = file.name): UploadHandle {
  const signal: { xhr?: XMLHttpRequest; aborted: boolean } = { aborted: false };
  let uploadId: string | null = null;
  const run = async (): Promise<Item> => {
    if (file.size < RESUMABLE_FROM) {
      const form = new FormData();
      form.append("file", file, name);
      const url = `/api/drive/files${qs({ parent_id: parentId })}`;
      const r = (await xhr("POST", url, form, onProgress, signal)) as { items: Item[] };
      return r.items[0];
    }
    const start = await req<{ upload: { id: string; received: number } }>("POST", "/api/drive/uploads", {
      name,
      size: file.size,
      mime: file.type || undefined,
      parent_id: parentId ?? undefined,
    });
    uploadId = start.upload.id;
    let offset = 0;
    let failures = 0;
    while (offset < file.size) {
      if (signal.aborted) throw new DOMException("Cancelado", "AbortError");
      const end = Math.min(file.size, offset + CHUNK);
      try {
        const r = (await xhr("PUT", `/api/drive/uploads/${e(uploadId)}?offset=${offset}`, file.slice(offset, end), (l) => onProgress(offset + l), signal)) as {
          upload: { received: number };
        };
        offset = r.upload.received;
        failures = 0;
      } catch (err) {
        if (signal.aborted || (err instanceof ApiError && err.status !== 0 && err.status !== 409) || ++failures > 5) throw err;
        await new Promise((res) => setTimeout(res, 1000 * failures));
        const s = await req<{ upload: { received: number } }>("GET", `/api/drive/uploads/${e(uploadId)}`);
        offset = s.upload.received;
      }
      onProgress(offset);
    }
    const done = await req<{ item: Item }>("POST", `/api/drive/uploads/${e(uploadId)}/complete`, {});
    return done.item;
  };
  return {
    promise: run(),
    abort: () => {
      signal.aborted = true;
      signal.xhr?.abort();
      if (uploadId) void req("DELETE", `/api/drive/uploads/${e(uploadId)}`).catch(() => undefined);
    },
  };
}
