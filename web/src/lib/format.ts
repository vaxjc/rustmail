const MONTHS_SHORT = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"];

/** Formato de hora del usuario (Configuración del correo → General). */
let hour12 = false;
export function setHour12(v: boolean) {
  hour12 = v;
}

/** Fecha estilo bandeja: hora si es hoy, "3 dic" este año, "3/12/25" si es de otro año. */
export function listDate(unix: number, now = new Date()): string {
  const d = new Date(unix * 1000);
  if (d.toDateString() === now.toDateString()) return d.toLocaleTimeString("es", { hour: "2-digit", minute: "2-digit", hour12 });
  if (d.getFullYear() === now.getFullYear()) return `${d.getDate()} ${MONTHS_SHORT[d.getMonth()]}`;
  return d.toLocaleDateString("es", { day: "numeric", month: "numeric", year: "2-digit" });
}

/** Fecha completa con hace cuánto: "10 dic 2026, 14:03 (hace 2 horas)". */
export function fullDate(unix: number): string {
  const d = new Date(unix * 1000);
  const base = d.toLocaleString("es", { day: "numeric", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit", hour12 });
  return `${base} (${relative(unix)})`;
}

export function relative(unix: number, now = Date.now()): string {
  const diff = Math.round((now / 1000 - unix));
  const rtf = new Intl.RelativeTimeFormat("es", { numeric: "auto" });
  const abs = Math.abs(diff);
  if (abs < 60) return rtf.format(-diff, "second");
  if (abs < 3600) return rtf.format(-Math.round(diff / 60), "minute");
  if (abs < 86400) return rtf.format(-Math.round(diff / 3600), "hour");
  if (abs < 86400 * 30) return rtf.format(-Math.round(diff / 86400), "day");
  if (abs < 86400 * 365) return rtf.format(-Math.round(diff / (86400 * 30)), "month");
  return rtf.format(-Math.round(diff / (86400 * 365)), "year");
}

/** "3 min", "1 h 05 min": tiempo de espera en la sala. */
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

/** Color estable a partir de un texto (para avatares). Paleta propia. */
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
