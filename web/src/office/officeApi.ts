// Cliente de la capa común de los editores (/api/office/...). Ver docs/office-internals.md.
import type * as Y from "yjs";
import { req } from "../api";
import type { Crumb, Item } from "../drive/driveApi";

export type OfficeKind = "doc" | "sheet" | "slides";

export type OfficeVersion = {
  version: number;
  size: number;
  created_at: number;
  created_by_name: string;
  name: string | null;
  current: boolean;
};

export type OfficeComment = {
  id: string;
  item_id: string;
  parent_id: string | null;
  author_id: string;
  author_name: string;
  author_email: string;
  body: string;
  /** Opaco para el servidor: lo define cada editor (p. ej. posiciones relativas Yjs). */
  anchor: string;
  quote: string;
  resolved_at: number | null;
  resolved_by_name: string | null;
  created_at: number;
  updated_at: number;
  /** Foto de perfil del autor o `null`. */
  avatar_url?: string | null;
};

/** Instantánea guardada en Drive (contenido JSON del documento nativo). */
export type Snapshot = { format: "rustmail.office/1"; kind: OfficeKind; epoch: string; ydoc: string; text: string };

const e = encodeURIComponent;

export function toB64(data: Uint8Array): string {
  let s = "";
  for (let i = 0; i < data.length; i += 0x8000) s += String.fromCharCode(...data.subarray(i, i + 0x8000));
  return btoa(s);
}

export function fromB64(s: string): Uint8Array {
  const bin = atob(s);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export const officeApi = {
  /** Crea un documento. `ydoc`: estado inicial (p. ej. `Y.encodeStateAsUpdate(doc)` de una plantilla o un archivo importado). */
  create: (p: { kind: OfficeKind; name?: string; parent_id?: string | null; ydoc?: Uint8Array; markdown?: string; text?: string; preview?: string }) =>
    req<{ item: Item; url: string }>("POST", "/api/office/items", {
      kind: p.kind,
      name: p.name ?? "",
      parent_id: p.parent_id ?? undefined,
      ydoc: p.ydoc ? toB64(p.ydoc) : undefined,
      markdown: p.markdown,
      text: p.text,
      preview: p.preview,
    }),
  info: (id: string) => req<{ item: Item; path: Crumb[]; present: { id: string; name: string; email: string }[]; url: string }>("GET", `/api/office/items/${e(id)}/info`),
  previews: (ids: string[]) => req<{ previews: Record<string, string> }>("GET", `/api/office/previews?ids=${e(ids.join(","))}`),
  flush: (id: string) => req<{ version: number; item: Item }>("POST", `/api/office/items/${e(id)}/flush`, {}),
  versions: (id: string) => req<{ versions: OfficeVersion[]; current: number; pending: boolean }>("GET", `/api/office/items/${e(id)}/versions`),
  nameVersion: (id: string, version: number | null, name: string) =>
    req<{ ok: true; version: number }>("POST", `/api/office/items/${e(id)}/versions/name`, { version: version ?? undefined, name }),
  restore: (id: string, version: number) => req<{ item: Item; version: number }>("POST", `/api/office/items/${e(id)}/restore`, { version }),
  comments: (id: string) => req<{ comments: OfficeComment[] }>("GET", `/api/office/items/${e(id)}/comments`),
  addComment: (id: string, p: { body: string; anchor?: string; quote?: string; parent_id?: string }) =>
    req<{ comment: OfficeComment; notified: string[]; mentioned_without_access: string[]; mention_emails: "sent" | "skipped" }>("POST", `/api/office/items/${e(id)}/comments`, p),
  updateComment: (id: string, cid: string, p: { body?: string; resolved?: boolean; anchor?: string }) =>
    req<{ comment: OfficeComment }>("PATCH", `/api/office/items/${e(id)}/comments/${e(cid)}`, p),
  deleteComment: (id: string, cid: string) => req<{ ok: true }>("DELETE", `/api/office/items/${e(id)}/comments/${e(cid)}`),
  /** Solo documentos: Markdown o texto generado en el servidor. */
  docExport: (id: string, format: "markdown" | "text") => req<{ content: string }>("GET", `/api/office/items/${e(id)}/doc?format=${format}`),

  /** Lee una versión de Drive como `Y.Doc` (para previsualizarla). `null` si no es una instantánea de RustMail. */
  async readVersion(id: string, version?: number): Promise<{ doc: Y.Doc; snapshot: Snapshot } | null> {
    const res = await fetch(`/api/drive/items/${e(id)}/content${version ? `?version=${version}` : ""}`, { credentials: "same-origin" });
    if (!res.ok) throw new Error(`Error ${res.status}`);
    const snap = (await res.json()) as Snapshot;
    // «orbita.office/1»: instantáneas guardadas antes de llamarse RustMail.
    if (snap?.format !== "rustmail.office/1" && (snap?.format as string) !== "orbita.office/1") return null;
    const Yjs = await import("yjs");
    const doc = new Yjs.Doc();
    if (snap.ydoc) Yjs.applyUpdate(doc, fromB64(snap.ydoc));
    return { doc, snapshot: snap };
  },
};
