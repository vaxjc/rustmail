// Admin → Overview: new version notice.
import { defineCatalog, type Translations } from "../lib/i18n";

const en = {
  "updates.title": "New versions",
  "updates.available": "RustMail {version} is available.",
  "updates.using": "You're using {current}.",
  "updates.notes": "What's new",
  "updates.howTo": "How to update",
  "updates.backup": "Make a backup before updating.",
  "updates.upToDate": "You have the latest version.",
  "updates.latest": "Latest version: {version} ({date})",
  "updates.never": "Not checked yet.",
  "updates.checked": "Checked {date}",
  "updates.failed": "Couldn't check: {error}",
  "updates.checkNow": "Check now",
  "updates.checking": "Checking…",
  "updates.toggle": "Check once a day whether there's a new version",
  "updates.hint": "Only asks GitHub for the latest version. It sends nothing about this server or its users, though GitHub sees the server's IP. Nothing is installed automatically.",
  "updates.locked": "Turned off on the server with {variable}.",
  "updates.saveFailed": "Couldn't save the change",
};

const es: Translations<typeof en> = {
  "updates.title": "Versiones nuevas",
  "updates.available": "RustMail {version} está disponible.",
  "updates.using": "Usas la {current}.",
  "updates.notes": "Novedades",
  "updates.howTo": "Cómo actualizar",
  "updates.backup": "Haz una copia de seguridad antes de actualizar.",
  "updates.upToDate": "Tienes la última versión.",
  "updates.latest": "Última versión: {version} ({date})",
  "updates.never": "Aún no se ha comprobado.",
  "updates.checked": "Comprobado: {date}",
  "updates.failed": "No se pudo comprobar: {error}",
  "updates.checkNow": "Comprobar ahora",
  "updates.checking": "Comprobando…",
  "updates.toggle": "Comprobar una vez al día si hay una versión nueva",
  "updates.hint": "Solo pregunta a GitHub cuál es la última versión. No envía nada de este servidor ni de sus usuarios, aunque GitHub ve la IP del servidor. No se instala nada automáticamente.",
  "updates.locked": "Desactivado en el servidor con {variable}.",
  "updates.saveFailed": "No se pudo guardar el cambio",
};

export const { t, useT, messages, id } = defineCatalog({ en, es }, "admin.updates");
