# Contrato de la API (v1)

Marca del producto: **RustMail** (Correo · Calendario · Reuniones). Configurable; nunca se usan marcas, logos ni nombres de productos de terceros.

- Servidor HTTP: `RUSTMAIL_HTTP_ADDR` (por defecto `127.0.0.1:8080`). Todo JSON bajo `/api`.
- Sesión: cookie `sid` (HttpOnly, SameSite=Lax). Las rutas privadas responden `401 {"error":"..."}` sin sesión.
- Errores: `{"error": "mensaje legible"}` con código 4xx/5xx.
- Fechas: segundos Unix (enteros).
- El SPA se sirve desde `web/dist` en `/` con fallback a `index.html`.
- Desarrollo: Vite en `:5173` con proxy de `/api` (incluidos WebSocket) a `127.0.0.1:8080`.

## Auth
| Método | Ruta | Cuerpo | Respuesta |
| --- | --- | --- | --- |
| POST | `/api/auth/login` | `{email, password}` | `{user}` + cookie |
| POST | `/api/auth/logout` | — | `{ok:true}` |
| GET | `/api/auth/me` | — | `{user}` o 401 |

`user = {id, email, name}`. Los usuarios se crean por CLI: `rustmail add-user <email> <nombre> <contraseña>`.

## Correo
`folder`: `inbox | starred | snoozed | important | sent | archive | spam | trash | all`. `category` (solo inbox): `primary | promotions`. `sort` (solo inbox sin `q`): `important_first | unread_first | starred_first`. `view=messages`: una fila por mensaje.

Redactar (borradores, adjuntos, firmas, plantillas, «Deshacer», programados), etiquetas anidadas, estado de conversación (posponer, silenciar, importante), preferencias, filtros, bloqueos, reenvío y respuesta automática: ver `docs/openapi.json` (etiquetas *Redactar*, *Etiquetas y estado* y *Configuración del correo*) y [API](api-http.md).

| Método | Ruta | Detalle |
| --- | --- | --- |
| GET | `/api/mail/threads?folder=&category=&label=&q=&cursor=&limit=&sort=&view=` | `{threads: Thread[], next_cursor: number\|null}` |
| GET | `/api/mail/threads/:id` | `{thread:{id,subject,labels:string[],important,muted,snoozed_until}, messages: Message[]}` |
| POST | `/api/mail/threads/actions` | `{thread_ids:string[], action, label_id?}` → `{ok:true}` |
| PATCH | `/api/mail/messages/:id` | `{is_read?, is_starred?}` → `{ok:true}` |
| GET | `/api/mail/messages/:id/attachments/:index` | descarga del adjunto |
| POST | `/api/mail/send` | `{to:string[], cc?:string[], bcc?:string[], subject, text, html?, reply_to_message_id?, from?, attachments?:string[]}` → `{message_id, thread_id, external}` |
| GET | `/api/mail/counts` | `{inbox_unread, primary_unread, promotions_unread, spam_unread}` |
| GET | `/api/mail/labels` | `{labels: Label[]}` |
| POST | `/api/mail/labels` | `{name, color?, visibility?}` → `{label}` |
| PATCH | `/api/mail/labels/:id` | `{name?, color?, visibility?}` → `{label}` |
| DELETE | `/api/mail/labels/:id` | `{ok:true}` (también sus subetiquetas) |

`action`: `read | unread | star | unstar | archive | inbox | trash | spam | not_spam | delete_forever | add_label | remove_label`.

```ts
type Person = { name: string | null; email: string };
type Thread = {
  id: string; subject: string | null; snippet: string | null;
  participants: Person[];          // remitentes distintos, el más reciente al final
  message_count: number; unread: boolean; starred: boolean; has_attachments: boolean;
  last_message_at: number; labels: string[]; category: "primary" | "promotions";
  important: boolean; muted: boolean; snoozed_until: number | null;
  message_id: string | null;       // solo con view=messages
};
type Message = {
  id: string; thread_id: string; from: Person; to: string[]; cc: string[];
  subject: string | null; sent_at: number | null; received_at: number;
  snippet: string | null; text_body: string | null;
  html_body: string | null;        // ya saneado por el servidor; mostrar en <iframe sandbox srcdoc>
  is_read: boolean; is_starred: boolean; folder: string;
  spf: string | null; dkim: string | null; dmarc: string | null;
  attachments: { index: number; filename: string | null; content_type: string; size: number }[];
};
type Label = { id: string; name: string; color: string | null;   // name «Padre/Hijo» si es anidada
               visibility: "show" | "hide" | "unread"; unread: number; total: number };
```

Búsqueda `q` con operadores: `from:` `to:` `subject:` `is:unread` `is:read` `is:starred` `has:attachment` `in:<folder>` `label:<nombre>` `after:AAAA-MM-DD` `before:AAAA-MM-DD` `"frase"` `-excluir`, más texto libre.

## Calendario
| Método | Ruta | Detalle |
| --- | --- | --- |
| GET | `/api/calendar/events?from=&to=` | `{events: Event[]}` (eventos propios y a los que estoy invitado) |
| POST | `/api/calendar/events` | `{title, description?, location?, start_at, end_at, all_day?, color?, attendees?:string[], with_meet?:boolean}` → `{event}` |
| PATCH | `/api/calendar/events/:id` | campos parciales → `{event}` |
| DELETE | `/api/calendar/events/:id` | `{ok:true}` |

```ts
type Event = {
  id: string; title: string; description: string | null; location: string | null;
  start_at: number; end_at: number; all_day: boolean; color: string | null;
  meet_code: string | null;        // enlace: /meet/<code>
  attendees: { email: string; status: "needs_action" | "accepted" | "declined" | "tentative" }[];
  owner: Person; is_owner: boolean;
};
```
Crear un evento con invitados les envía una invitación por correo (con el enlace a la reunión si hay).

## Reuniones
Los miembros con sesión son **anfitriones** (personal de ventas); quien entra sin sesión es **invitado** y espera en la sala de espera si `lobby_enabled`.

| Método | Ruta | Detalle |
| --- | --- | --- |
| GET | `/api/meet/rooms` | `{rooms: Room[]}` (las de toda la organización, para poder derivar) |
| POST | `/api/meet/rooms` | `{name, lobby_enabled?}` → `{room}` |
| GET | `/api/meet/rooms/:code` | público: `{room}` o 404 |
| DELETE | `/api/meet/rooms/:code` | solo el propietario |
| GET | `/api/meet/ice` | `{ice_servers: RTCIceServer[]}` |

```ts
type Room = { code: string; name: string; owner: Person; lobby_enabled: boolean; live_count: number; waiting_count: number };
```
`code` con formato `abc-defg-hij`.

### WebSocket `/api/meet/ws/:code?name=<nombre>&transfer=<token>`
Mensajes JSON `{type, ...}`. Topología WebRTC en malla: **el que acaba de entrar envía la oferta a cada participante existente**.

Servidor → cliente
- `welcome {self_id, role:"host"|"guest", state:"waiting"|"joined", room}`
- `participants {participants: {id,name,role,mic,cam,screen}[]}`: a los que están dentro, en cada cambio
- `lobby {waiting: {id,name,since}[]}`: solo a anfitriones, en cada cambio
- `admitted {}`: al invitado; después llega `participants` y empieza WebRTC
- `denied {reason}`
- `moved {code, token}`: el cliente se reconecta a `/api/meet/ws/<code>?transfer=<token>` y entra directamente
- `peer_left {id}`
- `signal {from, data}`: `data = {sdp: RTCSessionDescriptionInit} | {candidate: RTCIceCandidateInit}`
- `chat {from, name, text, at}`
- `kicked {}`, `error {message}`

Cliente → servidor
- `signal {to, data}`, `chat {text}`, `media {mic, cam, screen}`
- Solo anfitriones: `admit {id}`, `admit_all {}`, `deny {id}`, `move {id, code}` (participante en espera o dentro → otra sala), `kick {id}`

## Tiempo real general
WebSocket `/api/ws` (con sesión): el servidor envía `{type:"mail_changed"}` y `{type:"calendar_changed"}`; el cliente vuelve a pedir los datos.

### Subsalas dentro de una llamada

Cada persona admitida está en la sala principal o en una subsala. Audio, vídeo (señalización) y chat solo se
comparten dentro del mismo espacio. Los invitados nunca ven quién hay en otras subsalas.

Cliente → servidor (solo anfitriones):
- `create_breakout {name, take?}`: crea una subsala; con `take: <id>` el anfitrión se lleva a esa persona a la nueva subsala.
- `rename_breakout {id, name}`, `close_breakout {id}` (quienes estén dentro vuelven a la principal), `close_all_breakouts {}`.
- `assign {id, breakout: string|null, with_me?: boolean}`: mueve a una persona (null = principal); con `with_me` el anfitrión va también.
- `go {breakout: string|null}`: el anfitrión cambia de espacio él solo.
- `announce {text}`: aviso a todas las subsalas.

Servidor → cliente:
- `space {breakout, name}`: tu espacio actual. Al cambiar, el cliente cierra sus conexiones y, con el siguiente
  `participants`, ofrece a los del nuevo espacio (igual que al entrar).
- `participants`: ahora solo incluye a los de tu mismo espacio (cada entrada lleva `breakout`).
- `breakouts {breakouts: [{id, name}], roster: Participant[]}`: solo a anfitriones, mapa completo.
- `announce {from, name, text, at}`.
