// Language selector («English» / «Español»): changes the UI language at once and remembers it
// (per device and per signed-in user, see lib/i18n/core.ts).
import { LOCALES, LOCALE_NAMES, isLocale, setLocale, useLocale } from "./i18n";

export function LanguageSelect({ className, id, label }: { className?: string; id?: string; label?: string }) {
  const locale = useLocale();
  return (
    <select
      id={id}
      className={className}
      value={locale}
      aria-label={label ?? "Language / Idioma"}
      onChange={(e) => isLocale(e.target.value) && setLocale(e.target.value)}
    >
      {LOCALES.map((l) => (
        <option key={l} value={l} lang={l}>
          {LOCALE_NAMES[l]}
        </option>
      ))}
    </select>
  );
}
