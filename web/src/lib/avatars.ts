/**
 * Fotos de perfil de la organización (`GET /api/users/avatars`), para poner la foto junto a personas de
 * las que solo sabemos el correo o el id (dueños en Drive, presencia en documentos, destinatarios…).
 *
 * Solo se carga cuando hay sesión: `primeAvatars()` lo llama la cabecera de la aplicación (AppShell),
 * que no existe en las páginas públicas (correo protegido, enlaces de Drive): ahí siempre hay iniciales.
 */
import { useSyncExternalStore } from "react";

type Entry = { user_id: string; email: string; avatar_url: string };
type Dir = { byEmail: Map<string, string>; byId: Map<string, string> };

let dir: Dir = { byEmail: new Map(), byId: new Map() };
let loaded = false;
let loading: Promise<void> | null = null;
const subs = new Set<() => void>();

function emit() {
  for (const f of subs) f();
}

async function load(): Promise<void> {
  try {
    const res = await fetch("/api/users/avatars", { credentials: "same-origin" });
    if (!res.ok) return;
    const j = (await res.json()) as { avatars?: Entry[] };
    const next: Dir = { byEmail: new Map(), byId: new Map() };
    for (const e of j.avatars ?? []) {
      next.byEmail.set(e.email.toLowerCase(), e.avatar_url);
      next.byId.set(e.user_id, e.avatar_url);
    }
    dir = next;
    loaded = true;
    emit();
  } catch {
    /* sin red: iniciales */
  } finally {
    loading = null;
  }
}

/** Carga el directorio una vez (con sesión). */
export function primeAvatars(): void {
  if (loaded || loading) return;
  loading = load();
}

/** Vuelve a cargarlo (tras cambiar una foto). */
export function refreshAvatars(): Promise<void> {
  loading = load();
  return loading;
}

/** Olvida el directorio (al cerrar sesión). */
export function clearAvatars(): void {
  dir = { byEmail: new Map(), byId: new Map() };
  loaded = false;
  emit();
}

function subscribe(f: () => void) {
  subs.add(f);
  return () => subs.delete(f);
}

/** URL de la foto de alguien de la organización por correo o id (o `null`). */
export function useAvatarLookup(email?: string | null, userId?: string | null): string | null {
  const d = useSyncExternalStore(subscribe, () => dir);
  if (userId && d.byId.has(userId)) return d.byId.get(userId) ?? null;
  if (email) return d.byEmail.get(email.trim().toLowerCase()) ?? null;
  return null;
}
