# RustMail — API de instalación, cuenta y administración

Complementa `docs/API.md`. Mismas reglas: JSON, cookie de sesión `sid`, errores `{error: string}` con 4xx/5xx,
mutaciones solo desde el mismo origen. Fechas en segundos Unix.

`GET /api/auth/me` devuelve ahora `{user: {id, email, name, is_admin: boolean}}`.

## Instalación inicial (asistente)

| Método | Ruta | Cuerpo → respuesta |
|---|---|---|
| GET | `/api/setup` | `{needed: boolean, hostname: string}`. `needed` es true solo si no existe ningún usuario. Público. |
| POST | `/api/setup` | `{domain, name, email, password}` → `{user}` y deja la sesión iniciada (cookie). Crea el dominio y el primer usuario como administrador. `409` si ya está instalado. `email` debe pertenecer a `domain`. Contraseña ≥ 8. |

## Mi cuenta (cualquier usuario con sesión)

| Método | Ruta | Cuerpo → respuesta |
|---|---|---|
| PATCH | `/api/account` | `{name}` → `{user}` |
| POST | `/api/account/password` | `{current_password, new_password}` → `{ok: true}`. Cierra las demás sesiones. `400` si la actual no coincide. |
| POST | `/api/account/sessions/revoke-others` | → `{ok: true, revoked: number}` |

## Administración (solo `is_admin`; si no, `403`)

### Resumen
`GET /api/admin/overview` →
```ts
{
  version: string; hostname: string; base_url: string; smtp_addr: string;
  counts: { users: number; domains: number; aliases: number; messages: number };
  queue: { pending: number; dead: number };
  relay_configured: boolean;
  inbound_mode: "smtp" | "cloudflare";
}
```

### Dominios
```ts
type Domain = { id: string; name: string; created_at: number; users: number; aliases: number; catch_all: string | null /* email de usuario */ };
type DnsRecord = {
  purpose: "receive" | "spf" | "dmarc" | "dkim" | "host";
  kind: "MX" | "TXT" | "CNAME" | "A";
  host: string;            // nombre completo, p. ej. "_dmarc.ejemplo.com"
  value: string;           // lo que hay que poner
  priority?: number;       // solo MX
  status: "ok" | "missing" | "mismatch" | "manual";  // "manual": no se puede comprobar (p. ej. DKIM del proveedor)
  found: string[];         // lo que hay publicado ahora
  note?: string;           // explicación breve en español
};
```
| Método | Ruta | Cuerpo → respuesta |
|---|---|---|
| GET | `/api/admin/domains` | `{domains: Domain[]}` |
| POST | `/api/admin/domains` | `{name}` → `{domain}` (`409` si existe; `400` si no es un dominio válido) |
| PATCH | `/api/admin/domains/:id` | `{catch_all: string \| null}` → `{domain}` (email de un usuario existente, o null) |
| DELETE | `/api/admin/domains/:id` | `{ok}`; `409` si aún tiene usuarios o alias |
| GET | `/api/admin/domains/:id/dns` | `{records: DnsRecord[], mode: "smtp" \| "cloudflare"}` — comprueba en DNS en vivo |

### Usuarios
```ts
type AdminUser = { id: string; email: string; name: string; is_admin: boolean; disabled: boolean;
                   created_at: number; last_login_at: number | null; message_count: number };
```
| Método | Ruta | Cuerpo → respuesta |
|---|---|---|
| GET | `/api/admin/users` | `{users: AdminUser[]}` |
| POST | `/api/admin/users` | `{email, name, password, is_admin?}` → `{user: AdminUser}`. El dominio debe existir (`400` si no). `409` si el correo ya existe (usuario o alias). |
| PATCH | `/api/admin/users/:id` | `{name?, is_admin?, disabled?, password?}` → `{user}`. No puedes quitarte tu propio admin ni desactivarte. Desactivar cierra sus sesiones; sigue recibiendo correo. |
| DELETE | `/api/admin/users/:id` | `{ok}`. Borra usuario, buzón y todo su correo. No puedes borrarte. |

### Alias y listas
Un alias recibe correo y lo entrega a uno o varios usuarios (p. ej. `ventas@` → todo el equipo).
| Método | Ruta | Cuerpo → respuesta |
|---|---|---|
| GET | `/api/admin/aliases` | `{aliases: {id, address, targets: string[], created_at}[]}` |
| POST | `/api/admin/aliases` | `{address, targets: string[]}` → `{alias}`. Destinos = emails de usuarios. |
| PATCH | `/api/admin/aliases/:id` | `{targets: string[]}` → `{alias}` |
| DELETE | `/api/admin/aliases/:id` | `{ok}` |

### Envío y recepción
```ts
type Relay = { host: string; port: number; username: string; security: "tls" | "starttls" | "none"; has_password: boolean };
type Settings = {
  relay: Relay | null;                 // null = sin servidor de envío (solo correo interno)
  relay_source: "settings" | "env" | "none";
  inbound_mode: "smtp" | "cloudflare"; // por dónde llega el correo de Internet
  inbound_secret: string;              // para el Worker de Cloudflare
  inbound_url: string;                 // base_url + "/api/inbound"
  hostname: string; base_url: string; smtp_addr: string; max_message_mb: number;
  ice_servers: object[];               // STUN/TURN para las reuniones
};
```
| Método | Ruta | Cuerpo → respuesta |
|---|---|---|
| GET | `/api/admin/settings` | `Settings` |
| PUT | `/api/admin/settings` | `{relay?: {host, port, username, password?, security} \| null, inbound_mode?, ice_servers?}` → `Settings`. `password` vacío u omitido = conservar la actual. |
| POST | `/api/admin/settings/relay-test` | `{to}` → `{ok: true}` o `400 {error}` con el motivo del servidor SMTP |
| POST | `/api/admin/settings/inbound-secret` | → `{inbound_secret}` (genera uno nuevo) |

Proveedores típicos (la interfaz ofrece plantillas; solo rellenan host/puerto/seguridad):
- Amazon SES: `email-smtp.<región>.amazonaws.com`, 465 tls (usuario/contraseña SMTP de SES, no las claves IAM).
- Resend: `smtp.resend.com`, 465 tls, usuario `resend`, contraseña = API key.
- Postmark: `smtp.postmarkapp.com`, 587 starttls. Mailgun: `smtp.mailgun.org`, 587 starttls.
- Brevo: `smtp-relay.brevo.com`, 587 starttls. SendGrid: `smtp.sendgrid.net`, 465 tls, usuario `apikey`.

### Cloudflare (configuración automática)
| Método | Ruta | Cuerpo → respuesta |
|---|---|---|
| GET | `/api/admin/cloudflare` | `{connected: false}` o `{connected: true, token_hint, worker_name, zones: Zone[], error: string \| null}` (el token nunca se devuelve) |
| PUT | `/api/admin/cloudflare` | `{token, worker_name?}` → igual que GET. `400` si el token no ve ninguna zona; `502 {error}` si Cloudflare lo rechaza |
| DELETE | `/api/admin/cloudflare` | `{connected: false}` (solo olvida el token) |
| GET | `/api/admin/domains/:id/cloudflare` | `{domain, zone, worker_name, inbound_url, receive: {ready, routing, dns, conflicting_mx, catch_all_to_worker, worker_deployed, inbound_mode}, send: {ready, subdomain, records, relay_is_cloudflare}}`; cada comprobación es `{ok, value}` o `{ok: false, error}`; `zone: null` si el token no la ve |
| POST | `/api/admin/domains/:id/cloudflare/receive` | `{inbound_url?, replace_mx?}` → `{ok, error?, steps: {step, status: "ok"\|"skip"\|"warn"\|"error", detail}[]}`. `409` si hay MX de otro proveedor sin `replace_mx` |
| POST | `/api/admin/domains/:id/cloudflare/send` | `{set_relay?}` → `{ok, error?, steps}` |

Un paso fallido a mitad responde `200` con `ok: false` y los pasos ya aplicados. Detalle en [Recepción de correo](recepcion-de-correo.md#configuración-automática-con-cloudflare) y `docs/openapi.json` (etiqueta *Cloudflare*).

### Cola de trabajos
| Método | Ruta | Cuerpo → respuesta |
|---|---|---|
| GET | `/api/admin/queue` | `{pending, dead, jobs: {id, kind, status, attempts, last_error, run_at, created_at, updated_at}[]}` (los 100 sin terminar más recientes; fallidos primero) |
| POST | `/api/admin/queue/:id/retry` | `{ok}` — vuelve a poner un trabajo muerto en cola |

## Entrada por HTTP (Cloudflare Email Routing)

`POST /api/inbound` — sin cookie. Cabeceras:
- `Authorization: Bearer <inbound_secret>`
- `X-Envelope-From: remitente@dominio` (puede ir vacío en rebotes)
- `X-Envelope-To: a@tudominio, b@tudominio`
- `X-Remote-IP: 203.0.113.5` (opcional; IP del servidor que envió, para SPF)

Cuerpo: el mensaje RFC 5322 crudo (`Content-Type: message/rfc822`). Respuestas: `202 {ok}`, `401`,
`404 {error}` si ningún destinatario existe, `413` si supera el tamaño máximo.
