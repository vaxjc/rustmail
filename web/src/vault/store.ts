// Estado de la Bóveda en este navegador: la clave desbloqueada vive solo en memoria (o, si se pidió,
// envuelta con la clave no exportable del dispositivo en IndexedDB). Un único almacén para toda la app.

import { useEffect, useSyncExternalStore } from "react";
import * as openpgp from "openpgp";
import { api, req, type Thread } from "../api";
import { openEnvelope, openSecret, readPublic, unwrapWithPassword, unwrapWithPhrase, wrapWithPassword, type Envelope, type Unlocked } from "./crypto";
import { vaultApi, type ContactKey, type VaultStatus } from "./api";
import * as idb from "./idb";
import { readMime, type Shown } from "./mime";

type State = {
  user: string | null;
  status: VaultStatus | null;
  unlocked: Unlocked | null;
  remembered: boolean;
  /** Tras recuperar con la frase con la contraseña ya cambiada por un administrador. */
  needsPasswordWrap: boolean;
  indexing: { done: number; total: number } | null;
};

let state: State = { user: null, status: null, unlocked: null, remembered: false, needsPasswordWrap: false, indexing: null };
const listeners = new Set<() => void>();
const set = (p: Partial<State>) => {
  state = { ...state, ...p };
  listeners.forEach((l) => l());
};

export function useVault(userId?: string | null): State {
  const s = useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => state,
  );
  useEffect(() => {
    if (userId) void ensureUser(userId);
  }, [userId]);
  return s;
}

export const vaultState = () => state;

// ---------- sesión ----------

let loginPassword: { pw: string; at: number } | null = null;

/** La pantalla de acceso deja aquí la contraseña (solo en memoria, 2 minutos) para desbloquear la clave. */
export function rememberLoginPassword(pw: string) {
  loginPassword = { pw, at: Date.now() };
}

let loading: Promise<void> | null = null;

export function ensureUser(userId: string): Promise<void> {
  if (state.user === userId && (state.status || loading)) return loading ?? Promise.resolve();
  if (state.user !== userId) {
    caches.clear();
    set({ user: userId, status: null, unlocked: null, remembered: false, needsPasswordWrap: false });
  }
  loading = (async () => {
    try {
      await refreshStatus();
      await autoUnlock();
    } finally {
      loading = null;
    }
  })();
  return loading;
}

export async function refreshStatus(): Promise<VaultStatus | null> {
  try {
    const status = await vaultApi.status();
    set({ status });
    return status;
  } catch {
    return null;
  }
}

async function autoUnlock() {
  const user = state.user;
  if (!user || !state.status?.key || state.unlocked) return;
  const remembered = await idb.isRemembered(user).catch(() => false);
  set({ remembered });
  const pw = loginPassword && Date.now() - loginPassword.at < 120_000 ? loginPassword.pw : null;
  loginPassword = null;
  try {
    if (remembered) {
      const k = await idb.loadRemembered(user);
      if (k) return await finishUnlock(k);
    }
    if (pw) await unlockWithPassword(pw);
  } catch {
    /* se pedirá a mano */
  }
}

async function finishUnlock(k: Uint8Array<ArrayBuffer>) {
  const s = await vaultApi.secret();
  const unlocked = await openSecret(k, s.secret_blob);
  set({ unlocked, needsPasswordWrap: s.password_stale });
  void indexInBackground();
}

export async function unlockWithPassword(password: string) {
  const s = await vaultApi.secret();
  if (!s.password_wrap) throw new Error("Tu clave no tiene contraseña asociada: usa la frase de recuperación");
  if (s.password_stale) throw new Error("Tu contraseña se restableció: usa la frase de recuperación para desbloquear la clave");
  const k = await unwrapWithPassword(s.password_wrap, password);
  const unlocked = await openSecret(k, s.secret_blob);
  set({ unlocked, needsPasswordWrap: false });
  if (state.remembered && state.user) await idb.saveRemembered(state.user, k);
  void indexInBackground();
}

export async function unlockWithPhrase(phrase: string) {
  const s = await vaultApi.secret();
  if (!s.recovery_wrap) throw new Error("Tu clave no tiene frase de recuperación");
  const k = await unwrapWithPhrase(s.recovery_wrap, phrase);
  const unlocked = await openSecret(k, s.secret_blob);
  set({ unlocked, needsPasswordWrap: true });
  void indexInBackground();
}

/** Tras recuperar con la frase: K vuelve a quedar envuelta con la contraseña actual. */
export async function rewrapWithPassword(password: string) {
  const u = requireUnlocked();
  await vaultApi.putPasswordWrap(await wrapWithPassword(u.k, password), password);
  set({ needsPasswordWrap: false });
  await refreshStatus();
}

export function setUnlocked(unlocked: Unlocked) {
  set({ unlocked, needsPasswordWrap: false });
}

export function lock() {
  caches.clear();
  set({ unlocked: null });
}

export async function setRemember(on: boolean) {
  const user = state.user;
  if (!user) return;
  if (on) {
    const u = requireUnlocked();
    await idb.saveRemembered(user, u.k);
  } else {
    await idb.forget(user);
  }
  set({ remembered: on });
}

/** Al cerrar sesión: se olvida la clave en memoria (la recordada en el dispositivo se queda si se pidió). */
export function onLogout() {
  lock();
  set({ user: null, status: null });
}

export function requireUnlocked(): Unlocked {
  if (!state.unlocked) throw new Error("Desbloquea tu clave primero");
  return state.unlocked;
}

/** Cambio de contraseña: envoltorio nuevo de K (si hay clave). Necesita la clave desbloqueada o la contraseña actual. */
export async function passwordWrapFor(current: string, next: string) {
  if (!state.status?.key) {
    const s = await refreshStatus();
    if (!s?.key) return undefined;
  }
  let k = state.unlocked?.k;
  if (!k) {
    const s = await vaultApi.secret();
    if (!s.password_wrap || s.password_stale) throw new Error("Desbloquea tu clave con la frase de recuperación antes de cambiar la contraseña");
    k = await unwrapWithPassword(s.password_wrap, current);
  }
  return wrapWithPassword(k, next);
}

// ---------- claves de remitentes ----------

const caches = {
  keys: new Map<string, Promise<openpgp.PublicKey[]>>(),
  envelopes: new Map<string, Promise<Envelope | null>>(),
  messages: new Map<string, Promise<Shown>>(),
  clear() {
    this.keys.clear();
    this.envelopes.clear();
    this.messages.clear();
  },
};

export function forgetKeys(email?: string) {
  if (email) caches.keys.delete(email.toLowerCase());
  else caches.keys.clear();
  // El estado de las firmas depende de las claves conocidas: se vuelve a comprobar al abrir.
  caches.messages.clear();
}

/** Claves con las que comprobar la firma de `email`: contactos, organización (y la propia si es mía). */
export function keysFor(email: string): Promise<openpgp.PublicKey[]> {
  const e = email.toLowerCase();
  let p = caches.keys.get(e);
  if (!p) {
    p = (async () => {
      const out: openpgp.PublicKey[] = [];
      if (state.unlocked && state.unlocked.publicKey.getUserIDs().some((u) => u.toLowerCase().includes(`<${e}>`))) out.push(state.unlocked.publicKey);
      try {
        const r = await vaultApi.lookup([e]);
        const k = r.keys[e];
        if (k) out.push(await readPublic(k.public_key));
      } catch {
        /* sin clave conocida */
      }
      return out;
    })();
    caches.keys.set(e, p);
  }
  return p;
}

export async function lookupRecipients(emails: string[], wkd: boolean): Promise<Record<string, ContactKey>> {
  if (!emails.length) return {};
  return (await vaultApi.lookup(emails, wkd)).keys;
}

// ---------- descifrado ----------

export function envelopeOf(id: string, meta: string): Promise<Envelope | null> {
  const u = state.unlocked;
  if (!u) return Promise.resolve(null);
  let p = caches.envelopes.get(id);
  if (!p) {
    p = openEnvelope(meta, u.privateKey).catch(() => null);
    caches.envelopes.set(id, p);
  }
  return p;
}

/** Mensaje completo para leerlo: descarga el MIME (cifrado si es de la Bóveda) y deshace OpenPGP. */
export function showMessage(id: string, fromEmail: string): Promise<Shown> {
  let p = caches.messages.get(id);
  if (!p) {
    p = (async () => {
      const r = await vaultApi.raw(id);
      const u = state.unlocked;
      let mime = r.data;
      if (r.vault) {
        if (!u) throw new Error("Desbloquea tu clave para leer este mensaje");
        const { decrypt } = await import("./crypto");
        mime = (await decrypt(r.data, u.privateKey)).data;
      }
      return readMime(mime, fromEmail, { privateKey: u?.privateKey, verify: keysFor });
    })();
    p.catch(() => caches.messages.delete(id));
    caches.messages.set(id, p);
  }
  return p;
}

// ---------- índice de búsqueda local ----------

export const normalize = (s: string) => s.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();

export async function indexEnvelope(t: { id: string; message_id?: string | null }, messageId: string, env: Envelope, extra: { from: string; fromName?: string; at: number; folder?: string }) {
  const user = state.user;
  if (!user) return;
  await idb.putIndex(user, {
    threadId: t.id,
    messageId,
    folder: extra.folder,
    at: extra.at,
    from: extra.from,
    fromName: extra.fromName,
    subject: env.subject ?? "",
    snippet: env.snippet ?? "",
    words: normalize([env.subject ?? "", env.snippet ?? "", env.text ?? "", extra.from, extra.fromName ?? "", ...(env.attachments ?? []).map((a) => a.filename ?? "")].join(" ")),
  });
}

let indexRun: Promise<void> | null = null;

/**
 * Recorre los mensajes de la Bóveda (vista por mensaje, todas las carpetas) y guarda en el índice local
 * asunto, remitente y el comienzo del texto (del sobre cifrado). Solo lo que falta; por tandas.
 */
export function indexInBackground(): Promise<void> {
  if (indexRun || !state.unlocked || !state.user || !state.status?.vault.enabled) return indexRun ?? Promise.resolve();
  const user = state.user;
  indexRun = (async () => {
    let cursor: number | null = null;
    let done = 0;
    const total = state.status?.counts.vault ?? 0;
    set({ indexing: { done, total } });
    try {
      for (let page = 0; page < 200; page++) {
        const r: { threads: Thread[]; next_cursor: number | null } = await api.threads({ folder: "all", view: "messages", limit: 100, cursor });
        for (const t of r.threads) {
          const mid = t.message_id;
          if (!mid || !t.vault_meta) continue;
          done++;
          if (await idb.hasIndex(user, mid)) continue;
          const env = await envelopeOf(mid, t.vault_meta);
          const from = t.participants[0];
          if (env) await indexEnvelope(t, mid, env, { from: from?.email ?? "", fromName: from?.name ?? undefined, at: t.last_message_at });
        }
        set({ indexing: { done, total } });
        if (!r.next_cursor || state.user !== user || !state.unlocked) break;
        cursor = r.next_cursor;
      }
    } catch {
      /* se reintenta en el próximo desbloqueo */
    } finally {
      set({ indexing: null });
      indexRun = null;
    }
  })();
  return indexRun;
}

/** Búsqueda local: todas las palabras deben aparecer (sin tildes ni mayúsculas). Devuelve hilos. */
export async function searchLocal(q: string): Promise<Thread[]> {
  const user = state.user;
  if (!user || !state.unlocked) return [];
  const terms = normalize(q)
    .replace(/\b(in|is|label|category|from|to|has|before|after|larger|smaller):\S+/g, "")
    .split(/\s+/)
    .filter((w) => w.length > 1);
  if (!terms.length) return [];
  const all = await idb.allIndex(user);
  const hits = all.filter((e) => terms.every((t) => e.words.includes(t))).sort((a, b) => b.at - a.at);
  const seen = new Set<string>();
  const out: Thread[] = [];
  for (const h of hits) {
    if (seen.has(h.threadId)) continue;
    seen.add(h.threadId);
    out.push({
      id: h.threadId,
      subject: h.subject,
      snippet: h.snippet,
      participants: [{ email: h.from, name: h.fromName ?? null }],
      message_count: 1,
      unread: false,
      starred: false,
      has_attachments: false,
      last_message_at: h.at,
      labels: [],
      category: "primary",
      vault_local: true,
    });
    if (out.length >= 100) break;
  }
  return out;
}

/** La búsqueda del servidor solo ve metadatos: se le suman los resultados del índice local. */
export async function mergeLocalSearch(q: string | null | undefined, threads: Thread[]): Promise<Thread[]> {
  if (!q || !state.status?.vault.enabled || !state.unlocked) return threads;
  const local = await searchLocal(q).catch(() => []);
  if (!local.length) return threads;
  const ids = new Set(threads.map((t) => t.id));
  return [...threads, ...local.filter((t) => !ids.has(t.id))].sort((a, b) => b.last_message_at - a.last_message_at);
}

export async function clearLocalIndex() {
  if (state.user) await idb.clearIndex(state.user);
}

/** Cambiar la contraseña de RustMail: si hay clave, K se vuelve a envolver aquí con la nueva. */
export async function changePasswordWithVault(current: string, next: string) {
  const vault_password_wrap = await passwordWrapFor(current, next);
  await req<{ ok: true }>("POST", "/api/account/password", { current_password: current, new_password: next, vault_password_wrap });
}
