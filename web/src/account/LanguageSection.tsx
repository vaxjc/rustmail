// Account settings → Language. The choice is saved for this user (and this browser)
// and the interface switches without reloading (see lib/i18n).
import { LanguageSelect } from "../lib/LanguageSelect";
import { useT } from "./i18n";

export function LanguageSection() {
  const t = useT();
  return (
    <section className="adm-card" id="idioma" aria-labelledby="acc-language">
      <h2 id="acc-language">{t("language.title")}</h2>
      <label className="field">
        <span>{t("language.label")}</span>
        <LanguageSelect id="acc-language-select" label={t("language.label")} />
      </label>
      <p className="adm-hint">{t("language.hint")}</p>
    </section>
  );
}
