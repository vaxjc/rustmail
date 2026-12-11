// Spreadsheet conventions for each interface language: formula language, decimal separator,
// currency and date formats. Used for new workbooks, imports without settings and templates.
import { getLocale, type Locale } from "../../lib/i18n";

type SheetConventions = {
  /** Function names: Spanish (SUMA, SI…) only for Spanish; every other language uses English names. */
  lang: "es" | "en";
  decimal: "." | ",";
  /** Number format for money in templates. */
  money: string;
  /** Number format for dates in templates. */
  date: string;
};

const EUR = '#,##0.00 "€"';
const CONVENTIONS: Record<Locale, SheetConventions> = {
  en: { lang: "en", decimal: ".", money: '"$"#,##0.00', date: "mm/dd/yyyy" },
  es: { lang: "es", decimal: ",", money: EUR, date: "dd/mm/yyyy" },
  de: { lang: "en", decimal: ",", money: EUR, date: "dd.mm.yyyy" },
  fr: { lang: "en", decimal: ",", money: EUR, date: "dd/mm/yyyy" },
  pt: { lang: "en", decimal: ",", money: '"R$" #,##0.00', date: "dd/mm/yyyy" },
  it: { lang: "en", decimal: ",", money: EUR, date: "dd/mm/yyyy" },
  nl: { lang: "en", decimal: ",", money: '"€" #,##0.00', date: "dd-mm-yyyy" },
  pl: { lang: "en", decimal: ",", money: '#,##0.00 "zł"', date: "dd.mm.yyyy" },
  zh: { lang: "en", decimal: ".", money: '"¥"#,##0.00', date: "yyyy-mm-dd" },
};

/** Conventions of the active interface language. */
export function sheetConventions(loc: Locale = getLocale()): SheetConventions {
  return CONVENTIONS[loc] ?? CONVENTIONS.en;
}
