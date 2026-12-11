// Helpers for vitest. Tests run in English by default (see test-setup.ts); use these when a test
// needs another language.
import { getLocale, setLocale, type Locale } from "./core";

/** Runs `fn` with `locale` active and restores the previous one (also for async functions). */
export function withLocale<T>(locale: Locale, fn: () => T): T {
  const prev = getLocale();
  setLocale(locale, { persist: false });
  let async = false;
  try {
    const r = fn();
    if (r instanceof Promise) {
      async = true;
      return r.finally(() => setLocale(prev, { persist: false })) as T;
    }
    return r;
  } finally {
    if (!async) setLocale(prev, { persist: false });
  }
}

/** Shorthand: `inSpanish(() => renderToStaticMarkup(<X />))`. */
export const inSpanish = <T,>(fn: () => T): T => withLocale("es", fn);
