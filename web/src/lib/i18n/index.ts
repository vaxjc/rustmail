// Public entry point of the i18n layer. See README.md.
export {
  LOCALES,
  LOCALE_NAMES,
  DEFAULT_LOCALE,
  FIRST_DAY_OF_WEEK,
  compareText,
  detectBrowserLocale,
  formatCurrency,
  formatDate,
  formatDateTime,
  formatList,
  formatNumber,
  formatRelative,
  formatTime,
  uses12Hour,
  getLocale,
  isLocaleLoaded,
  loadLocale,
  localeData,
  localeReady,
  BUILTIN_LOCALES,
  intlLocale,
  isLocale,
  setLocale,
  setLocaleUser,
  subscribeLocale,
  type Locale,
} from "./core";
export { defineCatalog, useLocale, type Catalog, type CommonKey, type Message, type Messages, type Plural, type RichVars, type TFunction, type Translations, type Vars } from "./catalog";

import { defineCatalog } from "./catalog";

/** `t` / `useT` with only the shared keys (for code that has no catalogue of its own). */
export const { t, useT } = defineCatalog({ en: {}, es: {} }, "lib.i18n.index");
