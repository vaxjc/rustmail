// Locale state for the web UI: which language is active, how it is chosen and persisted, and
// locale-aware formatting helpers. No React here (see ./catalog.ts and ./react.ts for hooks).
//
// - English is the source language. English and Spanish are built into the app; the other languages
//   live in src/locales/<locale>/*.json and are downloaded the first time someone picks one.
// - Initial value: the choice saved for the signed-in user, else the last choice on this device,
//   else the first browser language we support, else English.
// - Under vitest the default is always English, independent of the machine locale.

export type Locale = "en" | "es" | "de" | "fr" | "pt" | "it" | "nl" | "pl" | "zh";
export const LOCALES: readonly Locale[] = ["en", "es", "de", "fr", "pt", "it", "nl", "pl", "zh"];
/** Languages whose texts are built into the app; the rest are loaded on demand. */
export const BUILTIN_LOCALES: readonly Locale[] = ["en", "es"];
export const DEFAULT_LOCALE: Locale = "en";
/** Name of each language in itself (for the selector). */
export const LOCALE_NAMES: Record<Locale, string> = {
  en: "English",
  es: "Español",
  de: "Deutsch",
  fr: "Français",
  pt: "Português (Brasil)",
  it: "Italiano",
  nl: "Nederlands",
  pl: "Polski",
  zh: "中文（简体）",
};
/** BCP 47 tag used with `Intl` when it differs from the locale code. */
const INTL_TAGS: Partial<Record<Locale, string>> = { pt: "pt-BR", zh: "zh-CN" };

const DEVICE_KEY = "rustmail.locale";
const userKey = (id: string) => `rustmail.locale.${id}`;

const isTest = typeof import.meta !== "undefined" && import.meta.env?.MODE === "test";

export function isLocale(v: unknown): v is Locale {
  return typeof v === "string" && (LOCALES as readonly string[]).includes(v);
}

// ---------- Languages loaded on demand ----------

/** One file per catalogue (or template set): src/locales/<locale>/<id>.json. */
const LOADERS = import.meta.glob<{ default: unknown }>("/src/locales/*/*.json");
const loaded = new Map<Locale, Record<string, unknown>>();
const loading = new Map<Locale, Promise<void>>();

/** Whether the texts of `loc` are available right now. */
export function isLocaleLoaded(loc: Locale): boolean {
  return BUILTIN_LOCALES.includes(loc) || loaded.has(loc);
}

/** Downloads the texts of a non-built-in language (once). */
export function loadLocale(loc: Locale): Promise<void> {
  if (isLocaleLoaded(loc)) return Promise.resolve();
  let p = loading.get(loc);
  if (!p) {
    const prefix = `/src/locales/${loc}/`;
    const files = Object.entries(LOADERS).filter(([path]) => path.startsWith(prefix));
    p = Promise.all(files.map(async ([path, load]) => [path.slice(prefix.length, -".json".length), (await load()).default] as const)).then(
      (entries) => {
        loaded.set(loc, Object.fromEntries(entries));
      },
      (err) => {
        loading.delete(loc);
        throw err;
      },
    );
    loading.set(loc, p);
  }
  return p;
}

/** Data file `id` of a loaded non-built-in language (a catalogue or template texts), if any. */
export function localeData<T = unknown>(id: string, loc: Locale = current): T | undefined {
  return loaded.get(loc)?.[id] as T | undefined;
}

function storage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

function read(key: string): Locale | null {
  try {
    const v = storage()?.getItem(key);
    return isLocale(v) ? v : null;
  } catch {
    return null;
  }
}

function write(key: string, v: Locale) {
  try {
    storage()?.setItem(key, v);
  } catch {
    /* storage unavailable (private mode, quota): the choice lasts until reload */
  }
}

/** Browser preference: the first browser language we support ("de-AT" → German), otherwise English. */
export function detectBrowserLocale(langs?: readonly string[]): Locale {
  const list = langs ?? (typeof navigator !== "undefined" ? (navigator.languages?.length ? navigator.languages : [navigator.language]) : []);
  for (const lang of list) {
    const base = (lang ?? "").toLowerCase().split(/[-_]/)[0];
    if (isLocale(base)) return base;
  }
  return DEFAULT_LOCALE;
}

function initialLocale(): Locale {
  if (isTest) return DEFAULT_LOCALE;
  return read(DEVICE_KEY) ?? detectBrowserLocale();
}

/** Language wanted at start-up; if its texts must be downloaded, English shows until `localeReady`. */
const wanted: Locale = initialLocale();
let current: Locale = isLocaleLoaded(wanted) ? wanted : DEFAULT_LOCALE;
let currentUser: string | null = null;
const listeners = new Set<() => void>();

function applyDocumentLang() {
  if (typeof document !== "undefined" && document.documentElement) document.documentElement.lang = intlLocale(current);
}
applyDocumentLang();

/** Resolves once the start-up language is ready (await it before the first render to avoid a flash of English). */
export const localeReady: Promise<void> = wanted === current ? Promise.resolve() : loadLocale(wanted).then(() => switchTo(wanted), () => undefined);

/** Active locale. */
export function getLocale(): Locale {
  return current;
}

/** BCP 47 tag for `Intl` / `toLocale*String` (same as the locale today; kept separate on purpose). */
export function intlLocale(loc: Locale = current): string {
  return INTL_TAGS[loc] ?? loc;
}

/** Subscribe to locale changes. Returns the unsubscribe function. */
export function subscribeLocale(fn: () => void): () => void {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}

/**
 * Change the language. Updates `<html lang>` and every component that uses `useT()` / `useLocale()`
 * without reloading. By default the choice is saved for this device and, if someone is signed in,
 * for that user. `{ persist: false }` changes it only in memory (tests).
 */
export function setLocale(loc: Locale, opts: { persist?: boolean } = {}) {
  if (opts.persist !== false) {
    write(DEVICE_KEY, loc);
    if (currentUser) write(userKey(currentUser), loc);
  }
  target = loc;
  if (isLocaleLoaded(loc)) return switchTo(loc);
  loadLocale(loc).then(
    () => target === loc && switchTo(loc),
    () => console.warn(`[i18n] could not load the "${loc}" texts`),
  );
}

/** Last language asked for (a download may still be under way). */
let target: Locale = current;

function switchTo(loc: Locale) {
  if (loc === current) return;
  current = loc;
  applyDocumentLang();
  for (const fn of [...listeners]) fn();
}

/**
 * Tell the i18n layer who is signed in (called by the auth provider). If that user saved a
 * language, it becomes active. `null` on sign-out: the device choice stays.
 */
export function setLocaleUser(userId: string | null) {
  currentUser = userId;
  if (!userId) return;
  const saved = read(userKey(userId));
  if (saved) setLocale(saved);
}

// ---------- Formatting (always follows the active locale) ----------

type DateLike = Date | number;
const toDate = (d: DateLike) => (d instanceof Date ? d : new Date(d));

/** Number: `formatNumber(1234.5)` → "1,234.5" / "1234,5". */
export function formatNumber(n: number, opts?: Intl.NumberFormatOptions): string {
  return new Intl.NumberFormat(intlLocale(), opts).format(n);
}

/** Money: `formatCurrency(3.5, "USD")`. */
export function formatCurrency(n: number, currency: string, opts?: Intl.NumberFormatOptions): string {
  return new Intl.NumberFormat(intlLocale(), { style: "currency", currency, ...opts }).format(n);
}

/** Date (a `Date` or milliseconds). Default: "Dec 3, 2026" / "3 dic 2026". */
export function formatDate(d: DateLike, opts: Intl.DateTimeFormatOptions = { day: "numeric", month: "short", year: "numeric" }): string {
  return toDate(d).toLocaleDateString(intlLocale(), opts);
}

/** Time of day. Default: hours and minutes. */
export function formatTime(d: DateLike, opts: Intl.DateTimeFormatOptions = { hour: "2-digit", minute: "2-digit" }): string {
  // A 12-hour clock reads "4:38 PM", not "04:38 PM": drop the leading zero there.
  if (opts.hour === "2-digit" && !opts.hourCycle && opts.hour12 === undefined && uses12Hour()) opts = { ...opts, hour: "numeric" };
  return toDate(d).toLocaleTimeString(intlLocale(), opts);
}

/** Whether the interface language writes times with a 12-hour clock (English: yes; Spanish: no). */
export function uses12Hour(): boolean {
  const hc = new Intl.DateTimeFormat(intlLocale(), { hour: "numeric" }).resolvedOptions().hourCycle;
  return hc === "h11" || hc === "h12";
}

/** Date and time. Without options, the locale's default. */
export function formatDateTime(d: DateLike, opts?: Intl.DateTimeFormatOptions): string {
  return toDate(d).toLocaleString(intlLocale(), opts);
}

/** Relative time from a Unix timestamp in seconds: "2 hours ago" / "hace 2 horas". */
export function formatRelative(unix: number, nowMs = Date.now()): string {
  const diff = Math.round(nowMs / 1000 - unix);
  const rtf = new Intl.RelativeTimeFormat(intlLocale(), { numeric: "auto" });
  const abs = Math.abs(diff);
  if (abs < 60) return rtf.format(-diff, "second");
  if (abs < 3600) return rtf.format(-Math.round(diff / 60), "minute");
  if (abs < 86400) return rtf.format(-Math.round(diff / 3600), "hour");
  if (abs < 86400 * 30) return rtf.format(-Math.round(diff / 86400), "day");
  if (abs < 86400 * 365) return rtf.format(-Math.round(diff / (86400 * 30)), "month");
  return rtf.format(-Math.round(diff / (86400 * 365)), "year");
}

/** "a, b and c" / "a, b y c". */
export function formatList(items: string[], type: "conjunction" | "disjunction" = "conjunction"): string {
  return new Intl.ListFormat(intlLocale(), { style: "long", type }).format(items);
}

/** Locale-aware string comparison (for sorting names). */
export function compareText(a: string, b: string, opts: Intl.CollatorOptions = { sensitivity: "base", numeric: true }): number {
  return a.localeCompare(b, intlLocale(), opts);
}

/** Weeks start on Monday in every locale (ISO 8601). 0 = Sunday … 6 = Saturday. */
export const FIRST_DAY_OF_WEEK = 1;
