// Web Push in this browser: the service worker (`/sw.js`), the subscription with the server's VAPID
// key, and the calls to the API (see src/push.rs).
import { req } from "../../api";
import { getLocale } from "../../lib/i18n";

export type PushDevice = { id: string; label: string; lang: string; created_at: number; last_used_at: number | null };

export const pushApi = {
  key: () => req<{ public_key: string }>("GET", "/api/push/key"),
  list: () => req<{ subscriptions: PushDevice[] }>("GET", "/api/push/subscriptions"),
  subscribe: (sub: PushSubscriptionJSON, label: string, lang: string) =>
    req<{ subscription: PushDevice }>("POST", "/api/push/subscriptions", { ...sub, label, lang }),
  remove: (id: string, endpoint?: string) => req<{ ok: true }>("DELETE", `/api/push/subscriptions/${encodeURIComponent(id)}`, endpoint ? { endpoint } : undefined),
  test: () => req<{ sent: number }>("POST", "/api/push/test"),
};

const MY_ID = "rustmail.push.id";
/** Id of this browser's subscription on the server (to mark it in the list). */
export const myPushId = () => localStorage.getItem(MY_ID);

async function sendSubscription(sub: PushSubscription): Promise<void> {
  const r = await pushApi.subscribe(sub.toJSON(), deviceLabel(), getLocale());
  localStorage.setItem(MY_ID, r.subscription.id);
}

export function pushSupported(): boolean {
  return typeof window !== "undefined" && "serviceWorker" in navigator && "PushManager" in window && typeof Notification !== "undefined";
}

function keyBytes(b64url: string): Uint8Array<ArrayBuffer> {
  const pad = "=".repeat((4 - (b64url.length % 4)) % 4);
  const raw = atob((b64url + pad).replace(/-/g, "+").replace(/_/g, "/"));
  const out = new Uint8Array(new ArrayBuffer(raw.length));
  for (let i = 0; i < raw.length; i++) out[i] = raw.charCodeAt(i);
  return out;
}

/** A short name for this device: browser and system. */
export function deviceLabel(ua = navigator.userAgent): string {
  const browser = /Edg\//.test(ua) ? "Edge" : /Firefox\//.test(ua) ? "Firefox" : /Chrome\//.test(ua) ? "Chrome" : /Safari\//.test(ua) ? "Safari" : "Browser";
  const os = /Android/.test(ua) ? "Android" : /iPhone|iPad/.test(ua) ? "iOS" : /Mac OS X/.test(ua) ? "macOS" : /Windows/.test(ua) ? "Windows" : /Linux/.test(ua) ? "Linux" : "";
  return os ? `${browser} · ${os}` : browser;
}

async function registration(): Promise<ServiceWorkerRegistration> {
  return navigator.serviceWorker.register("/sw.js", { scope: "/" });
}

/** This browser's subscription, if it has one. */
export async function currentSubscription(): Promise<PushSubscription | null> {
  if (!pushSupported()) return null;
  const reg = await navigator.serviceWorker.getRegistration("/");
  return (await reg?.pushManager.getSubscription()) ?? null;
}

/** Asks for permission, subscribes this browser and tells the server. */
export async function enablePush(): Promise<"on" | "denied"> {
  const perm = Notification.permission === "granted" ? "granted" : await Notification.requestPermission();
  if (perm !== "granted") return "denied";
  const reg = await registration();
  await navigator.serviceWorker.ready;
  const { public_key } = await pushApi.key();
  let sub = await reg.pushManager.getSubscription();
  if (!sub) sub = await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: keyBytes(public_key) });
  await sendSubscription(sub);
  return "on";
}

/** Unsubscribes this browser here and on the server. */
export async function disablePush(): Promise<void> {
  const sub = await currentSubscription();
  if (!sub) return;
  await pushApi.remove("-", sub.endpoint).catch(() => undefined);
  localStorage.removeItem(MY_ID);
  await sub.unsubscribe();
}

/** Keeps the server's copy up to date (language, renewed keys) when the app starts. */
export async function refreshPush(): Promise<void> {
  const sub = await currentSubscription().catch(() => null);
  if (sub && Notification.permission === "granted") await sendSubscription(sub).catch(() => undefined);
}
