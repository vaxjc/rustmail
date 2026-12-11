# Contrato de automatización: claves de API, CLI y MCP

Fuente de verdad para el backend, la CLI `rustmail-cli`, la página de desarrolladores y la documentación.
La API es la misma que usa la web (ver `docs/API.md` y `docs/ADMIN_API.md`); aquí se añade cómo
usarla sin navegador.

## Claves de API

- Formato: `obk_` + 64 caracteres hexadecimales (32 bytes aleatorios). En la BD solo se guarda su SHA-256.
- Se muestran **una sola vez** al crearlas. Se identifican después por su prefijo visible (`obk_` + 8 primeros hex).
- Se envían en cada petición: `Authorization: Bearer obk_…`. Valen para cualquier ruta bajo `/api` y para `/mcp`.
- Una clave actúa como su dueño, limitada por su **alcance**:

| Alcance | Permite |
|---|---|
| `read` | Solo lecturas (`GET`): correo, calendario, reuniones; y `GET /api/admin/*` si el dueño es administrador. |
| `write` | `read` + cualquier otro método fuera de `/api/admin/*`: enviar correo, borradores, adjuntos, etiquetas, filtros, bloqueos, respuesta automática, preferencias, eventos y salas. |
| `admin` | `write` + todo `/api/admin/*`. Solo puede crearla un administrador; si el dueño deja de serlo, la clave pierde lo de administración. |

- **Nunca** con una clave (solo con sesión web): crear/listar/borrar claves (`/api/account/api-keys*`), cambiar
  contraseña (`/api/account/password`), cerrar sesiones (`/api/account/sessions/*`), el asistente `/api/setup`,
  los WebSocket (`/api/ws`, `/api/meet/ws/*`), el reenvío automático del correo (`/api/mail/forwarding*`), los ajustes de IA
  (`/api/ai/settings*`, `/api/admin/ai*`: pueden llevar claves de proveedores), la seguridad del inicio de sesión
  (`/api/auth/mfa/*`, `/api/auth/passkey/*`, `/api/account/security*`, `/api/admin/security*`; salvo `GET
  /api/admin/security/send-limits`, que se puede leer con clave si el dueño es administrador), el almacenamiento de Drive
  (`/api/admin/drive/storage*`), el cifrado en reposo (`/api/admin/encryption*`), la clave de la Bóveda (`/api/vault/key`,
  `/api/vault/key/{secret,public,recovery,password-wrap,options}`, `/api/vault/enable`, `/api/vault/disable`) y la edición en
  tiempo real `/api/office/{id}/ws`. Respuesta: `403 {"error":"Esto solo se puede hacer desde la web, no con una clave de API"}`,
  decidida en `apikeys::check` antes de llegar a la ruta y sin gastar el cupo de peticiones de la clave (los manejadores de la
  Bóveda y del WebSocket lo comprueban otra vez, como defensa en profundidad).
  El Asistente RustMail (`/api/ai/assistant/*`) tampoco admite claves (lo comprueba su propio extractor):
  `403 {"error":"El asistente solo se puede usar desde la web"}`.
- Con una clave, los comentarios de Documentos/Hojas/Presentaciones se guardan, pero las menciones `@correo` **no**
  envían correo (`mention_emails: "skipped"`); con sesión web sí (`"sent"`).
- Alcance insuficiente: `403 {"error":"La clave de API no tiene permiso para esto (alcance: read)"}`.
- Clave inválida, caducada o revocada, o dueño desactivado: `401 {"error":"Clave de API no válida o caducada"}`.
- Las peticiones con clave no pasan la comprobación de `Origin` (no hay cookie que robar).
- Límite: 120 peticiones por minuto por clave → `429`. Los límites de envío de la organización (tiempo entre envíos,
  cupo diario) también responden `429`, con `Retry-After` en segundos; el máximo de destinatarios por mensaje es `400`.
- Errores: siempre `{"error": "…"}` en español, también los rechazos del servidor HTTP (`400` JSON mal formado, `415` sin
  `Content-Type: application/json`, `422` campos que faltan o con otro tipo, `405`, `413`). `409` solo para conflictos
  con el estado actual (duplicados, precondiciones); `403` también para límites de política (p. ej. máximo de alias).
- Los `PUT`/`PATCH` de `/api/admin/*` son cambios parciales: lo que no se envía se conserva; `null` explícito donde
  tenga sentido (cuota `null` = sin límite, dominio `null` = ninguno).

### Endpoints (solo con sesión web)

```ts
type ApiKey = { id: string; name: string; prefix: string; scope: "read" | "write" | "admin";
                created_at: number; last_used_at: number | null; expires_at: number | null };
```
| Método | Ruta | Cuerpo → respuesta |
|---|---|---|
| GET | `/api/account/api-keys` | `{keys: ApiKey[]}` (solo las tuyas, más recientes primero) |
| POST | `/api/account/api-keys` | `{name, scope, expires_in_days?: number \| null}` → `{key: ApiKey, token: "obk_…"}`. `expires_in_days` 1–365; `null` = sin caducidad; omitido = 90. Máx. 50 claves por usuario. `scope: "admin"` exige ser administrador (`403`). |
| DELETE | `/api/account/api-keys/:id` | `{ok: true}` — revoca al instante |

## OpenAPI

- `GET /api/openapi.json` (público): OpenAPI 3.1 de toda la API. El archivo fuente es `docs/openapi.json`
  (se incrusta en el binario al compilar). Documenta cada ruta de los routers (también las públicas fuera de `/api`:
  `/.well-known/openpgpkey/*`, `/.well-known/mta-sts.txt`, `/.well-known/acme-challenge/*`, `/.well-known/security.txt`) y en
  `x-rustmail-scope` el alcance mínimo, `web-only` o `public`. Las rutas WebSocket (`/api/ws`, `/api/meet/ws/{code}`,
  `/api/office/{id}/ws`) solo figuran con su `101`; su protocolo está en `docs/api-http.md`.
- Página web `/developers` (pública): referencia navegable generada desde ese JSON, con ejemplos `curl`
  y enlaces a CLI y MCP.

## Servidor MCP

- `POST /mcp` — MCP *Streamable HTTP* **sin estado**, JSON-RPC 2.0, respuestas `application/json` (sin SSE).
  `GET /mcp` y `DELETE /mcp` → `405`. Versión de protocolo anunciada: `2025-06-18` (acepta la que pida el cliente si es conocida).
- Autenticación: `Authorization: Bearer obk_…` (misma clave y alcances que la API). Sin clave: `401` HTTP.
- Métodos: `initialize`, `ping`, `tools/list`, `tools/call`, `notifications/*` (→ `202` sin cuerpo).
  Un lote (array) de peticiones también se acepta.
- Cada herramienta llama internamente a la API HTTP con la misma clave, así que valida y autoriza igual.
  El resultado es `content: [{type:"text", text:<JSON bonito>}]` y `structuredContent` con el JSON;
  los errores de la API devuelven `isError: true` con el mensaje.
- Herramientas (alcance mínimo):

| Herramienta | Qué hace | Alcance |
|---|---|---|
| `whoami` | Usuario de la clave | read |
| `list_threads` | Hilos de una carpeta (`folder` incluye `snoozed` e `important`; `label`, `limit`) | read |
| `get_thread` | Hilo completo con mensajes en texto | read |
| `search_mail` | Búsqueda (`q` con `from:` `subject:` `is:unread` `has:attachment`…) | read |
| `mail_counts` | No leídos por carpeta | read |
| `list_priority_mail` | Correo de prioridad alta o pendiente de respuesta según la IA (`days` 1–60, `limit`); `GET /api/ai/organize/priority` | read |
| `get_digest` | Último resumen diario de la IA; `GET /api/ai/organize/digest` | read |
| `list_followups` | Enviados que esperan respuesta; `GET /api/ai/organize/followups` | read |
| `send_email` | Enviar (`from`, `to`, `cc`, `bcc`, `subject`, `text`, `html`, `attachments` en base64, `signature`, `reply_to_message_id`) | write |
| `list_identities` / `list_signatures` | Remitentes posibles (tu dirección y alias) y firmas | read |
| `create_draft` / `list_drafts` / `send_draft` | Borradores: guardar sin enviar, listar, enviar ya | write / read / write |
| `schedule_email` / `list_scheduled` / `cancel_scheduled` | Envíos programados (`send_at` ISO 8601, `AAAA-MM-DD HH:MM` o Unix) | write / read / write |
| `mark_thread` | Leído/no leído, destacar, archivar, papelera, spam, importante, quitar aplazamiento o silencio, etiquetar (`label_id`) | write |
| `snooze_thread` / `mute_thread` | Posponer (`until`) y silenciar conversaciones | write |
| `list_labels` | Etiquetas (anidadas como `Padre/Hijo`) con no leídos | read |
| `list_filters` / `create_filter` / `delete_filter` | Filtros del correo entrante (`apply_existing` para lo ya recibido) | read / write |
| `block_sender` | Bloquear dirección o `@dominio` (a Spam) | write |
| `get_vacation` / `set_vacation` | Respuesta automática | read / write |
| `list_events` | Eventos entre `from` y `to` (ISO 8601 o Unix) | read |
| `find_free_time` | Huecos libres en el calendario propio (`from`, `to` ≤ 62 días, `duration_minutes`, `work_start_hour`, `work_end_hour`, `include_weekends`, `utc_offset_minutes`, `limit`) → `{free_slots: [{start, end}], duration_minutes, working_hours, utc_offset, busy_events}` | read |
| `create_event` / `update_event` / `delete_event` | Calendario | write |
| `list_task_lists` / `list_tasks` | Listas y tareas (`list`, `starred`, `include_completed`, `due_from`, `due_to`, `limit`); `GET /api/tasks/lists`, `GET /api/tasks` | read |
| `create_task` / `update_task` / `complete_task` / `delete_task` | Tareas y subtareas (`title`, `notes`, `list`, `due`, `starred`, `repeat`, `parent_id`, `thread_id`); `POST /api/tasks`, `PATCH`/`DELETE /api/tasks/{id}`, `POST …/complete`/`…/uncomplete` | write |
| `drive_list` / `drive_search` / `drive_get` | Drive: carpeta o vista (`my`, `shared`, `recent`, `starred`, `trash`), búsqueda por nombre con filtros, metadatos (y texto ≤ 256 KB) | read |
| `drive_create_folder` / `drive_upload` / `drive_move` / `drive_share` / `drive_trash` | Crear carpeta, subir en base64 (≤ 10 MB), mover, compartir (`email` + `role`, `link`: `off`/`org`/`anyone`) y papelera | write |
| `docs_get` | Documento en Markdown o texto; `GET /api/office/items/{id}/doc` | read |
| `docs_create` / `docs_append` / `docs_replace_text` | Crear desde Markdown, añadir al final, reemplazar texto; `POST /api/office/items`, `…/doc/append`, `…/doc/replace` | write |
| `sheets_get_range` | Leer un rango A1 (valores y fórmulas); `GET /api/sheets/items/{id}/range` | read |
| `sheets_create` / `sheets_update_range` / `sheets_append_rows` | Crear libro con datos, escribir un rango, añadir filas; `POST /api/sheets/items`, `PUT …/range`, `POST …/append` | write |
| `slides_get` | Esquema de una presentación; `GET /api/slides/items/{id}/outline` | read |
| `slides_create` / `slides_add_slide` | Crear desde un esbozo, añadir diapositiva; `POST /api/slides/items`, `POST …/slides` | write |
| `list_hidden_aliases` | Alias aleatorios («Ocultar mi correo»); `GET /api/mail/hidden-aliases` | read |
| `create_hidden_alias` / `toggle_hidden_alias` | Crear (`note`) y activar o desactivar (`alias`, `enabled`, `on_disabled`) | write |
| `list_rooms` / `create_room` | Salas de reunión (con o sin sala de espera); devuelve el enlace | read / write |
| `admin_overview` | Estado del servidor | admin (read si solo lee) |
| `list_users` / `create_user` / `update_user` | Cuentas | read / admin |
| `list_domains` / `add_domain` / `check_domain_dns` | Dominios y DNS en vivo | read / admin |
| `list_aliases` / `create_alias` / `update_alias` | Alias y listas | read / admin |
| `queue_status` / `retry_job` | Cola de envío | read / admin |

Las herramientas de administración solo aparecen en `tools/list` si el dueño de la clave es administrador.
Borrar usuarios, dominios o alias, y cambiar el servidor de envío **no** están en MCP: solo en la web o la CLI. El reenvío automático (`/api/mail/forwarding*`) es solo web.

El Asistente RustMail (`src/api/ai_agent.rs`) usa este mismo registro de herramientas por dentro (`mcp::execute_as_user`, sin clave;
alcance `write`, o `admin` si el usuario lo es) salvo `create_user`. Solo ejecuta sin confirmación las herramientas de su lista
`READ_ONLY`, `create_draft` y `mark_thread` con `read`/`unread`/`star`/`unstar`/`important`/`unimportant`; todo lo demás queda
como acción pendiente (`POST /api/ai/assistant/actions/{id}` con `confirm`, `cancel` o `edit`).

Configuración en clientes:
```sh
claude mcp add --transport http rustmail https://correo.empresa.com/mcp --header "Authorization: Bearer $RUSTMAIL_TOKEN"
```

## CLI `rustmail-cli`

Binario aparte (`cargo install --path . --bin rustmail-cli`), cliente de la API HTTP.

- `rustmail-cli login --url https://correo.empresa.com` → pide la clave sin eco (o la lee de stdin si no es TTY),
  la verifica con `GET /api/auth/me` y la guarda en `$XDG_CONFIG_HOME/rustmail/config.json` (o `~/.config/rustmail/config.json`)
  con permisos `0600`. Se niega a leer un config con permisos más abiertos. Nunca acepta la clave como argumento.
  Solo `https://`, salvo `http://localhost`/`127.0.0.1`.
- Variables `RUSTMAIL_URL` y `RUSTMAIL_TOKEN` tienen prioridad sobre el config (para CI). `--profile <nombre>` para varias instancias.
- `--json` en cualquier comando: salida JSON cruda de la API (para `jq`). Sin él, tablas legibles.
- Códigos de salida: 0 bien, 1 error de la API, 2 uso incorrecto, 3 sin autenticar.

Comandos:
```
rustmail-cli login | logout | whoami | version
rustmail-cli mail list [--folder inbox] [--query Q] [--limit N]
rustmail-cli mail read <thread-id>
rustmail-cli mail send --to a@b.com [--cc …] [--bcc …] --subject S (--text T | --file cuerpo.txt | stdin)
rustmail-cli mail counts
rustmail-cli cal list [--from 2026-12-01] [--to 2026-12-31]
rustmail-cli cal create --title T --start "2026-12-11 10:00" [--end …|--duration 30m] [--attendees a@b,c@d] [--meet]
rustmail-cli cal delete <event-id>
rustmail-cli meet list | create --name N [--no-lobby] | delete <code>
rustmail-cli tasks list [--list L] [--all] [--starred] | add <título…> [--list L] [--due F] [--notes T] [--starred] [--parent ID] | done <id> [--undo] | rm <id>
rustmail-cli drive ls [carpeta] [--shared|--recent|--starred|--trash] | upload <archivo…> [--to C] | download <id> [-o RUTA] | mkdir <nombre> [--in C]
rustmail-cli drive share <id> [--with CORREO] [--role viewer|commenter|editor] [--link off|org|anyone] | rm <id…> [--forever --yes]
rustmail-cli alias ls | new [--note T] | off <alias> [--drop] | on <alias>
rustmail-cli admin overview
rustmail-cli admin domains list | add <dominio> | dns <dominio> | delete <dominio> | catch-all <dominio> <email|none>
rustmail-cli admin users list | add <email> --name N [--admin] (contraseña por prompt o stdin) | disable <email> | enable <email> | delete <email> --yes | reset-password <email>
rustmail-cli admin aliases list | add <dirección> --to a@x,b@x | set <dirección> --to … | delete <dirección>
rustmail-cli admin relay show | set --host H --port P --security tls|starttls|none --user U (contraseña por prompt/stdin) | test <to> | remove
rustmail-cli admin queue [--retry <job-id>]
```
