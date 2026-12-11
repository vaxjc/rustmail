// Languages offered for translation (the server accepts any language name).

import { getLocale } from "../../../lib/i18n";

export const LANGUAGES = [
  "español", "inglés", "francés", "alemán", "italiano", "portugués", "catalán", "euskera", "gallego",
  "neerlandés", "polaco", "rumano", "ruso", "árabe", "chino", "japonés", "coreano",
];

const BY_CODE: Record<string, string> = {
  es: "español", en: "inglés", fr: "francés", de: "alemán", it: "italiano", pt: "portugués", ca: "catalán", eu: "euskera",
  gl: "gallego", nl: "neerlandés", pl: "polaco", ro: "rumano", ru: "ruso", ar: "árabe", zh: "chino", ja: "japonés", ko: "coreano",
};

/** The user's language: the interface language they chose in RustMail (English by default). */
export function userLanguage(): string {
  return BY_CODE[getLocale()] ?? "inglés";
}
