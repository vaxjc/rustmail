/**
 * Organization profile photos (`GET /api/users/avatars`), to show the photo next to people
 * we only know by email or id (owners in Drive, presence in documents, recipients…).
 *
 * Only loaded with a session: `primeAvatars()` is called by the app header (AppShell),
 * which doesn't exist on public pages (protected mail, Drive links): there it's always initials.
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
    /* no network: initials */
  } finally {
    loading = null;
  }
}

/** Loads the directory once (with a session). */
export function primeAvatars(): void {
  if (loaded || loading) return;
  loading = load();
}

/** Loads it again (after changing a photo). */
export function refreshAvatars(): Promise<void> {
  loading = load();
  return loading;
}

/** Forgets the directory (on sign-out). */
export function clearAvatars(): void {
  dir = { byEmail: new Map(), byId: new Map() };
  loaded = false;
  emit();
}

function subscribe(f: () => void) {
  subs.add(f);
  return () => subs.delete(f);
}

/** Photo URL of someone in the organization by email or id (or `null`). */
export function useAvatarLookup(email?: string | null, userId?: string | null): string | null {
  const d = useSyncExternalStore(subscribe, () => dir);
  if (userId && d.byId.has(userId)) return d.byId.get(userId) ?? null;
  if (email) return d.byEmail.get(email.trim().toLowerCase()) ?? null;
  return null;
}
