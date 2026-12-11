// Strings of the AI model picker (lib/ModelPicker.tsx).
import { defineCatalog, type Translations } from "./i18n";

const en = {
  "hint.noKey": "Enter your key to see the models",
  "error.load": "Couldn't load the models",
  "status.loading": "Loading models…",
  "status.count": { one: "{count} model available", other: "{count, number} models available" },
  "status.none": "The provider didn't return any models",
  "reload.label": "Reload models",
  "reload.title": "Reload",
  "option.unavailable": "{id} (unavailable)",
  "manual.placeholder": "Exact model name",
  "manual.fromList": "Choose from the list",
  "manual.link": "Type the name manually",
  "manual.option": "Type the name manually…",
  "select.listFailed": "Couldn't load the list",
  "select.choose": "Choose a model",
  "search.placeholder": "Search models…",
  "search.label": "Models",
  "search.noMatch": "No models match.",
};

const es: Translations<typeof en> = {
  "hint.noKey": "Pon tu clave para ver los modelos",
  "error.load": "No se pudieron cargar los modelos",
  "status.loading": "Cargando modelos…",
  "status.count": { one: "{count} modelo disponible", other: "{count, number} modelos disponibles" },
  "status.none": "El proveedor no devolvió ningún modelo",
  "reload.label": "Recargar modelos",
  "reload.title": "Recargar",
  "option.unavailable": "{id} (no disponible)",
  "manual.placeholder": "Nombre exacto del modelo",
  "manual.fromList": "Elegir de la lista",
  "manual.link": "Escribir el nombre a mano",
  "manual.option": "Escribir el nombre a mano…",
  "select.listFailed": "No se pudo cargar la lista",
  "select.choose": "Elige un modelo",
  "search.placeholder": "Buscar modelo…",
  "search.label": "Modelos",
  "search.noMatch": "Ningún modelo coincide.",
};

export const { t, useT, messages, id } = defineCatalog({ en, es }, "lib.modelPicker");
