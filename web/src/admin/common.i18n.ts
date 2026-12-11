// Strings of the shared admin/account building blocks (admin/common.tsx).
import { defineCatalog, type Translations } from "../lib/i18n";

const en = {
  "title.withModule": "{title} · {module} · RustMail",
  "title.plain": "{title} · RustMail",
  "confirm.typeToConfirm": "Type <b>{text}</b> to confirm",
  "address.localLabel": "Address name (before the @)",
  "address.localPlaceholder": "name",
  "address.domain": "Domain",
  "password.generate": "Generate",
  "password.copy": "Copy password",
  "password.show": "Show password",
};

const es: Translations<typeof en> = {
  "title.withModule": "{title} · {module} · RustMail",
  "title.plain": "{title} · RustMail",
  "confirm.typeToConfirm": "Escribe <b>{text}</b> para confirmar",
  "address.localLabel": "Nombre de la dirección (antes de la @)",
  "address.localPlaceholder": "nombre",
  "address.domain": "Dominio",
  "password.generate": "Generar",
  "password.copy": "Copiar contraseña",
  "password.show": "Mostrar contraseña",
};

export const { t, useT, messages, id } = defineCatalog({ en, es }, "admin.common");
