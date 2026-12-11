// Idiomas que se ofrecen para traducir (el servidor acepta cualquier nombre de idioma).

export const LANGUAGES = [
  "español", "inglés", "francés", "alemán", "italiano", "portugués", "catalán", "euskera", "gallego",
  "neerlandés", "polaco", "rumano", "ruso", "árabe", "chino", "japonés", "coreano",
];

const BY_CODE: Record<string, string> = {
  es: "español", en: "inglés", fr: "francés", de: "alemán", it: "italiano", pt: "portugués", ca: "catalán", eu: "euskera",
  gl: "gallego", nl: "neerlandés", pl: "polaco", ro: "rumano", ru: "ruso", ar: "árabe", zh: "chino", ja: "japonés", ko: "coreano",
};

/** Idioma del usuario según el navegador; español por defecto. */
export function userLanguage(): string {
  const code = (navigator.language || "es").slice(0, 2).toLowerCase();
  return BY_CODE[code] ?? "español";
}
