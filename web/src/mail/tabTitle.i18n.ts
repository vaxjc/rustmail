// Browser tab title of the mail app (kept apart so the mail translators own src/mail/i18n.ts).
import { defineCatalog, type Translations } from "../lib/i18n";

const en = {
  "tab.unread": "Inbox ({count, number}) · RustMail",
};

const es: Translations<typeof en> = {
  "tab.unread": "Recibidos ({count, number}) · RustMail",
};

export const { t, useT, messages, id } = defineCatalog({ en, es }, "mail.tabTitle");
