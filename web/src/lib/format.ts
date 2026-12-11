import { formatRelative, intlLocale, uses12Hour } from "./i18n";

/** User's time format (Mail settings → General); `undefined` = follow the interface language. */
let hour12: boolean | undefined;
export function setHour12(v: boolean | undefined) {
  hour12 = v;
}
/** Options for a short time ("17:30" / "5:30 PM") with the user's clock. */
export function timeOpts(): Intl.DateTimeFormatOptions {
  const h12 = hour12 ?? uses12Hour();
  return { hour: h12 ? "numeric" : "2-digit", minute: "2-digit", hour12: h12 };
}

/** Inbox-style date: time if today, "3 dic" / "Dec 3" this year, "3/12/25" / "12/3/25" if another year. */
export function listDate(unix: number, now = new Date()): string {
  const d = new Date(unix * 1000);
  if (d.toDateString() === now.toDateString()) return d.toLocaleTimeString(intlLocale(), timeOpts());
  if (d.getFullYear() === now.getFullYear()) return d.toLocaleDateString(intlLocale(), { day: "numeric", month: "short" }).replace(".", "");
  return d.toLocaleDateString(intlLocale(), { day: "numeric", month: "numeric", year: "2-digit" });
}

/** Full date with how long ago: "10 dic 2026, 14:03 (hace 2 horas)" / "Dec 10, 2026, 2:03 PM (2 hours ago)". */
export function fullDate(unix: number): string {
  const d = new Date(unix * 1000);
  const base = d.toLocaleString(intlLocale(), { day: "numeric", month: "short", year: "numeric", ...timeOpts() });
  return `${base} (${relative(unix)})`;
}

/** "hace 2 horas" / "2 hours ago" (active language). */
export function relative(unix: number, now = Date.now()): string {
  return formatRelative(unix, now);
}

/** "3 min", "1 h 05 min": waiting time in the lobby. */
export function waited(sinceUnix: number, nowMs = Date.now()): string {
  const s = Math.max(0, Math.floor(nowMs / 1000 - sinceUnix));
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min`;
  return `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, "0")} min`;
}

export function displayName(p: { name: string | null; email: string }): string {
  return p.name?.trim() || p.email.split("@")[0];
}

export function initials(nameOrEmail: string): string {
  const parts = nameOrEmail.replace(/@.*/, "").split(/[\s._-]+/).filter(Boolean);
  return ((parts[0]?.[0] ?? "?") + (parts[1]?.[0] ?? "")).toUpperCase();
}

/** Stable colour from a text (for avatars). Custom palette. */
const AVATAR_COLORS = ["#6d5dfc", "#0d9488", "#db2777", "#ea580c", "#2563eb", "#65a30d", "#9333ea", "#0891b2", "#c2410c", "#4f46e5"];
export function colorFor(text: string): string {
  let h = 0;
  for (const ch of text) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return AVATAR_COLORS[h % AVATAR_COLORS.length];
}

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(0)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

export function isEmail(s: string): boolean {
  return /^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]+$/.test(s.trim());
}
