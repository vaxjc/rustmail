// Administration → AI: how long AI results are cached and how many times a failed classification is retried.
import { defineCatalog, type Translations } from "../lib/i18n";

const en = {
  "cacheTtl": "Keep cached results (days)",
  "cacheTtlHint": "Summaries, translations and suggested actions are reused for this long. 0 keeps them until the message changes.",
  "cacheTtlInvalid": "Enter a number of days between 0 and 3650.",
  "triageAttempts": "Classification attempts",
  "triageAttemptsHint": "If the AI provider fails, the message is retried later through the job queue, up to this many times in all.",
  "triageAttemptsInvalid": "Enter a number between 1 and 10.",
};

const es: Translations<typeof en> = {
  "cacheTtl": "Conservar los resultados en caché (días)",
  "cacheTtlHint": "Los resúmenes, traducciones y acciones sugeridas se reutilizan durante este tiempo. Con 0 se conservan hasta que cambie el mensaje.",
  "cacheTtlInvalid": "Indica un número de días entre 0 y 3650.",
  "triageAttempts": "Intentos de clasificación",
  "triageAttemptsHint": "Si el proveedor de IA falla, el mensaje se vuelve a intentar más tarde a través de la cola de trabajos, hasta este número de veces en total.",
  "triageAttemptsInvalid": "Indica un número entre 1 y 10.",
};

export const { t, useT, messages, id } = defineCatalog({ en, es }, "admin.aiLimits");
