// Settings → General: push notifications on this device, and the time zone (Settings → AI).
import { defineCatalog, type Translations } from "../../lib/i18n";

const en = {
  "push.title": "Push notifications",
  "push.hint": "Get notified on this device about important mail and people waiting to join your meetings, even with RustMail closed.",
  "push.on": "On for this device",
  "push.off": "Off",
  "push.unsupported": "This browser can't receive push notifications.",
  "push.denied": "The browser blocks notifications for this site. Allow them in the site settings and try again.",
  "push.failed": "Couldn't turn on push notifications.",
  "push.test": "Send a test",
  "push.testSent": "Test sent.",
  "push.testNone": "No device is subscribed.",
  "push.devices": "Subscribed devices",
  "push.thisDevice": "this device",
  "push.remove": "Remove {name}",
  "push.removed": "Device removed.",
  "tz.title": "Time zone",
  "tz.hint": "Used for the daily summary, the dates in suggested actions and the names of recordings.",
  "tz.browser": "This browser's time zone ({zone})",
  "tz.saved": "Time zone saved.",
};

const es: Translations<typeof en> = {
  "push.title": "Notificaciones push",
  "push.hint": "Recibe avisos en este dispositivo del correo importante y de quien espera para entrar a tus reuniones, aunque RustMail esté cerrado.",
  "push.on": "Activadas en este dispositivo",
  "push.off": "Desactivadas",
  "push.unsupported": "Este navegador no puede recibir notificaciones push.",
  "push.denied": "El navegador bloquea las notificaciones de este sitio. Permítelas en la configuración del sitio y vuelve a intentarlo.",
  "push.failed": "No se pudieron activar las notificaciones push.",
  "push.test": "Enviar una prueba",
  "push.testSent": "Prueba enviada.",
  "push.testNone": "No hay ningún dispositivo suscrito.",
  "push.devices": "Dispositivos suscritos",
  "push.thisDevice": "este dispositivo",
  "push.remove": "Quitar {name}",
  "push.removed": "Dispositivo quitado.",
  "tz.title": "Zona horaria",
  "tz.hint": "Se usa para el resumen diario, las fechas de las acciones sugeridas y el nombre de las grabaciones.",
  "tz.browser": "La de este navegador ({zone})",
  "tz.saved": "Zona horaria guardada.",
};

export const { t, useT, messages, id } = defineCatalog({ en, es }, "mail.settings.push");
