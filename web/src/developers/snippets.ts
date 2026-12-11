// Ready-to-copy commands (developers page and API keys in My account).
import { t } from "./i18n";

/** Origin of this instance, e.g. `https://mail.company.com`. */
export const origin = () => window.location.origin;

export const exportToken = (token = "obk_…") => `export RUSTMAIL_TOKEN=${token}`;
export const exportUrl = () => `export RUSTMAIL_URL=${origin()}`;
export const mcpAdd = () => `claude mcp add --transport http rustmail ${origin()}/mcp --header "Authorization: Bearer $RUSTMAIL_TOKEN"`;
export const cliLogin = () => `rustmail-cli login --url ${origin()}`;
export const curlMe = () => `curl "${origin()}/api/auth/me" -H "Authorization: Bearer $RUSTMAIL_TOKEN"`;

/** Scope of a key with a name and one-line explanation, translated when read. */
const scope = (id: "read" | "write" | "admin") => ({
  get label() {
    return t(`scope.${id}`);
  },
  get help() {
    return t(`scope.${id}.help`);
  },
});

/** Key scopes: name and one-line explanation (in the active language). */
export const SCOPES = {
  read: scope("read"),
  write: scope("write"),
  admin: scope("admin"),
} as const;
