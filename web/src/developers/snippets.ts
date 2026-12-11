// Comandos listos para copiar (página de desarrolladores y Claves de API en Mi cuenta).

/** Origen de esta instancia, p. ej. `https://correo.empresa.com`. */
export const origin = () => window.location.origin;

export const exportToken = (token = "obk_…") => `export RUSTMAIL_TOKEN=${token}`;
export const exportUrl = () => `export RUSTMAIL_URL=${origin()}`;
export const mcpAdd = () => `claude mcp add --transport http rustmail ${origin()}/mcp --header "Authorization: Bearer $RUSTMAIL_TOKEN"`;
export const cliLogin = () => `rustmail-cli login --url ${origin()}`;
export const curlMe = () => `curl "${origin()}/api/auth/me" -H "Authorization: Bearer $RUSTMAIL_TOKEN"`;

/** Alcances de las claves: nombre y explicación de una línea. */
export const SCOPES = {
  read: { label: "Lectura", help: "Solo consultar: leer correo, calendario y reuniones (y la administración si eres administrador)." },
  write: { label: "Escritura", help: "Lectura y además enviar correo, marcar mensajes y crear o cambiar eventos y salas." },
  admin: { label: "Administración", help: "Escritura y además gestionar dominios, usuarios, alias, envío y la cola." },
} as const;
