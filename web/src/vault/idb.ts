// The Vault's IndexedDB in this browser:
//   device  : non-exportable AES-GCM key per user (WebCrypto: JS can use it but not read it).
//   remember: K wrapped with the device key ("Remember on this device").
//   index   : local search index, each entry encrypted with the device key.

import { fromUtf8, open, seal, utf8, type Bytes, type WrappedBlob } from "./crypto";

const DB = "orbita-boveda";
const AAD_REMEMBER = "orbita-boveda-dispositivo-v1";
const AAD_INDEX = "orbita-boveda-indice-v1";

let dbp: Promise<IDBDatabase> | null = null;

function db(): Promise<IDBDatabase> {
  if (!dbp) {
    dbp = new Promise((resolve, reject) => {
      const r = indexedDB.open(DB, 1);
      r.onupgradeneeded = () => {
        const d = r.result;
        d.createObjectStore("device");
        d.createObjectStore("remember");
        const ix = d.createObjectStore("index");
        ix.createIndex("user", "user");
      };
      r.onsuccess = () => resolve(r.result);
      r.onerror = () => reject(r.error);
    });
  }
  return dbp;
}

function tx<T>(store: string, mode: IDBTransactionMode, fn: (s: IDBObjectStore) => IDBRequest<T> | void): Promise<T> {
  return db().then(
    (d) =>
      new Promise<T>((resolve, reject) => {
        const t = d.transaction(store, mode);
        const r = fn(t.objectStore(store));
        t.oncomplete = () => resolve(r ? r.result : (undefined as T));
        t.onerror = () => reject(t.error);
        t.onabort = () => reject(t.error);
      }),
  );
}

export async function deviceKey(user: string): Promise<CryptoKey> {
  const existing = await tx<CryptoKey | undefined>("device", "readonly", (s) => s.get(user));
  if (existing) return existing;
  const k = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  await tx("device", "readwrite", (s) => void s.put(k, user));
  return k;
}

export async function saveRemembered(user: string, k: Bytes): Promise<void> {
  const blob = await seal(await deviceKey(user), k, AAD_REMEMBER);
  await tx("remember", "readwrite", (s) => void s.put(blob, user));
}

export async function loadRemembered(user: string): Promise<Bytes | null> {
  const blob = await tx<WrappedBlob | undefined>("remember", "readonly", (s) => s.get(user)).catch(() => undefined);
  if (!blob) return null;
  try {
    return await open(await deviceKey(user), blob, AAD_REMEMBER);
  } catch {
    return null;
  }
}

export async function isRemembered(user: string): Promise<boolean> {
  return !!(await tx<WrappedBlob | undefined>("remember", "readonly", (s) => s.get(user)).catch(() => undefined));
}

export async function forget(user: string): Promise<void> {
  await tx("remember", "readwrite", (s) => void s.delete(user)).catch(() => {});
}

// ---------- local index ----------

export type IndexEntry = {
  threadId: string;
  messageId: string;
  folder?: string;
  at: number;
  from: string;
  fromName?: string;
  subject: string;
  snippet: string;
  /** Normalized text (lowercase, no accents) that is searched. */
  words: string;
};

type Stored = { user: string; blob: WrappedBlob };

export async function putIndex(user: string, e: IndexEntry): Promise<void> {
  const blob = await seal(await deviceKey(user), utf8(JSON.stringify(e)), AAD_INDEX);
  await tx("index", "readwrite", (s) => void s.put({ user, blob } satisfies Stored, `${user}:${e.messageId}`));
}

export async function hasIndex(user: string, messageId: string): Promise<boolean> {
  return !!(await tx<Stored | undefined>("index", "readonly", (s) => s.get(`${user}:${messageId}`)).catch(() => undefined));
}

export async function allIndex(user: string): Promise<IndexEntry[]> {
  const rows = await tx<Stored[]>("index", "readonly", (s) => s.index("user").getAll(user));
  const key = await deviceKey(user);
  const out: IndexEntry[] = [];
  for (const r of rows) {
    try {
      out.push(JSON.parse(fromUtf8(await open(key, r.blob, AAD_INDEX))) as IndexEntry);
    } catch {
      /* entry from another device key: ignored */
    }
  }
  return out;
}

export async function clearIndex(user: string): Promise<void> {
  const keys = await tx<IDBValidKey[]>("index", "readonly", (s) => s.index("user").getAllKeys(user));
  await tx("index", "readwrite", (s) => keys.forEach((k) => s.delete(k)));
}
