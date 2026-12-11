// Strings of the shared UI pieces in src/lib (and the API client's own messages in src/api.ts).
import { defineCatalog, type Translations } from "./i18n";

const en = {
  "ui.loading": "Loading",
  "chips.invalid": "Invalid address",
  "chips.remove": "Remove {value}",
  "about.source": "Source code",
  "about.freeSoftware": "RustMail is free software ({license})",
  "codes.fileTitle": "RustMail · Recovery codes",
  "codes.account": "Account: {email}",
  "codes.generated": "Generated: {date}",
  "codes.oneUse": "Each code works only once. Keep them somewhere safe.",
  "codes.fileName": "rustmail-recovery-codes.txt",
  "passkey.noneCreated": "No passkey was created",
  "passkey.noneChosen": "No passkey was chosen",
  "passkey.cancelled": "Cancelled or timed out. Try again.",
  "passkey.alreadyRegistered": "This passkey is already registered to your account.",
  "passkey.notAllowedHere": "This browser doesn't allow passkeys at this address.",
  "passkey.notSupported": "This device doesn't support passkeys.",
  "passkey.failed": "Couldn't use the passkey",
  "api.tooLarge": "The file is too large",
};

const es: Translations<typeof en> = {
  "ui.loading": "Cargando",
  "chips.invalid": "Dirección no válida",
  "chips.remove": "Quitar {value}",
  "about.source": "Código fuente",
  "about.freeSoftware": "RustMail es software libre ({license})",
  "codes.fileTitle": "RustMail · Códigos de recuperación",
  "codes.account": "Cuenta: {email}",
  "codes.generated": "Generados: {date}",
  "codes.oneUse": "Cada código sirve una sola vez. Guárdalos en un lugar seguro.",
  "codes.fileName": "rustmail-codigos-de-recuperacion.txt",
  "passkey.noneCreated": "No se creó ninguna llave de acceso",
  "passkey.noneChosen": "No se eligió ninguna llave de acceso",
  "passkey.cancelled": "Se canceló o se agotó el tiempo. Vuelve a intentarlo.",
  "passkey.alreadyRegistered": "Esta llave de acceso ya está registrada en tu cuenta.",
  "passkey.notAllowedHere": "Este navegador no permite usar llaves de acceso en esta dirección.",
  "passkey.notSupported": "Este dispositivo no admite llaves de acceso.",
  "passkey.failed": "No se pudo usar la llave de acceso",
  "api.tooLarge": "El archivo es demasiado grande",
};

export const { t, useT, messages, id } = defineCatalog({ en, es }, "lib.lib");
