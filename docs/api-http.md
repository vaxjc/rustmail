---
title: API
description: Cómo usar la API HTTP de RustMail con una clave de API, con alcances, operaciones solo web, errores, límites, paginación y flujos completos con curl para leer, enviar con adjuntos, programar, filtrar, posponer, configurar Cloudflare, usar la IA, tareas, Drive, Documentos, Hojas de cálculo, Presentaciones, la Bóveda y PGP, la seguridad de la cuenta, la privacidad, el correo protegido, el envío directo y el cifrado.
section: automatizar
order: 1
---

# API

RustMail expone toda su funcionalidad con una API HTTP con JSON bajo `/api`: la misma que usa la web, la [CLI](cli.md) y el [servidor MCP](mcp.md). Esta página explica cómo autenticarse con una clave de API, qué permite cada alcance, qué solo se puede hacer desde la web, cómo son los errores, los límites y la paginación, y resuelve con `curl` los flujos habituales: leer los no leídos, enviar un correo (con adjuntos, como alias, con «Deshacer» o programado), organizar el buzón (etiquetas, posponer, filtros, bloqueos, respuesta automática), crear una reunión con su evento, configurar Cloudflare y usar las funciones de IA. Después, una sección por área con sus rutas: [Tareas](#tareas), [Drive](#drive), [Documentos](#documentos-editores-de-rustmail), [Hojas de cálculo](#hojas-de-cálculo), [Presentaciones](#presentaciones), [Bóveda y PGP](#bóveda-y-pgp), [Seguridad de cuenta](#seguridad-de-cuenta) (verificación en dos pasos, llaves de acceso y sesiones), [Límites de envío](#límites-de-envío), [Privacidad](#privacidad), [Correo protegido y alias](#correo-protegido-y-alias), [Envío directo](#envío-directo), [Cifrado TLS](#cifrado-tls-del-correo-entrante) y [Cifrado en reposo](#cifrado-en-reposo). La referencia completa de rutas y esquemas está en la página **`/developers`** de tu servidor y en la especificación **OpenAPI 3.1** de `/api/openapi.json`.

## Conceptos básicos

| Aspecto | Valor |
| --- | --- |
| URL base | La de tu servidor más `/api`, por ejemplo `https://correo.empresa.com/api`. |
| Formato | JSON (`Content-Type: application/json`) en peticiones y respuestas. Las descargas de adjuntos devuelven el archivo. |
| Autenticación | `Authorization: Bearer obk_…` (clave de API). La web usa en su lugar la cookie de sesión `sid`. |
| Fechas | Segundos Unix (enteros), en UTC. |
| Identificadores | Cadenas con prefijo: `thr_…` (conversación), `msg_…` (mensaje), `drf_…` (borrador), `upl_…` (archivo subido), `sig_…` (firma), `tpl_…` (plantilla), `lbl_…` (etiqueta), `flt_…` (filtro), `blk_…` (bloqueo), `fwd_…` (dirección de reenvío), `evt_…` (evento), `usr_…` (usuario), `dom_…` (dominio), `job_…` (trabajo), `air_…` (regla con IA), `conv_…` (conversación del asistente), `act_…` (acción pendiente del asistente), `tl_…` (lista de tareas), `tsk_…` (tarea), `drv_…` (elemento de Drive: carpeta, archivo, documento, hoja o presentación), `drvu_…` (subida reanudable), `shr_…` (permiso compartido), `cmt_…` (comentario), `pk_…` (llave de acceso), `hal_…` (alias aleatorio), `pm_…` (envío protegido). Las salas se identifican por su código `abc-defg-hij`. |
| Errores | `{"error": "mensaje legible en español"}` con un código 4xx o 5xx. |
| Especificación | `GET /api/openapi.json` (pública), generada desde `docs/openapi.json`. Documenta todas las rutas, también las públicas fuera de `/api` (`/.well-known/…`). |
| Referencia navegable | `https://correo.empresa.com/developers` (pública), con ejemplos `curl` y enlaces a la CLI y a MCP. |

## Claves de API

1. Inicia sesión en la web y ve a **Mi cuenta → Claves de API** (`/settings`). Crea una clave con un nombre, un **alcance** y una caducidad (1 a 365 días; 90 por defecto; o sin caducidad).
2. La clave tiene la forma `obk_` + 64 caracteres hexadecimales y **solo se muestra al crearla**. Después se reconoce por su prefijo visible (`obk_` + 8 caracteres), con la fecha de creación, el último uso y la caducidad.
3. Envíala en cada petición:

```sh
export RUSTMAIL_URL=https://correo.empresa.com
export RUSTMAIL_TOKEN=obk_...

curl -sS "$RUSTMAIL_URL/api/auth/me" -H "Authorization: Bearer $RUSTMAIL_TOKEN"
# {"user":{"id":"usr_…","email":"ana@empresa.com","name":"Ana Pérez","is_admin":false}}
```

Reglas:

- Una clave **actúa como su dueño**, limitada por su alcance: ve el buzón, el calendario y las salas de esa persona, nada más.
- Cada usuario puede tener hasta 50 claves. **Revocar** una clave la invalida al instante.
- Una clave deja de funcionar si caduca, si se revoca o si su dueño está desactivado.
- En la base de datos solo se guarda el SHA-256 de la clave: una copia de la base de datos no permite usarla.

### Alcances

| Alcance | Permite |
| --- | --- |
| `read` | Solo lecturas (`GET`): correo, calendario, salas. Si el dueño es administrador, también `GET /api/admin/*` (estado, usuarios, dominios, DNS, alias, cola, ajustes). |
| `write` | Lo de `read` más cualquier otro método fuera de `/api/admin/*`: enviar correo, borradores y adjuntos, cambiar mensajes, etiquetas, filtros, bloqueos, respuesta automática y preferencias, crear, editar y borrar eventos y salas, y cambiar el nombre de la cuenta. Ojo: algunas consultas son `POST` (como `POST /api/mail/filters/preview`) y piden `write`. |
| `admin` | Lo de `write` más todo `/api/admin/*`. Solo la puede crear un administrador; si el dueño deja de serlo, la clave pierde lo de administración. |

Para un script que solo lee el correo, o un asistente que solo debe consultar, usa `read`.

### Solo desde la web

Estas operaciones **nunca** se pueden hacer con una clave; la respuesta es `403 {"error":"Esto solo se puede hacer desde la web, no con una clave de API"}`:

| Operación | Rutas |
| --- | --- |
| Crear, listar y revocar claves | `/api/account/api-keys*` |
| Cambiar la contraseña | `/api/account/password` |
| Cerrar sesiones | `/api/account/sessions/*` |
| Asistente de instalación | `/api/setup` |
| Iniciar y cerrar sesión | `/api/auth/login`, `/api/auth/logout` |
| Tiempo real y reuniones (WebSocket) | `/api/ws`, `/api/meet/ws/*` |
| Reenvío automático del correo (ver, activar, añadir y confirmar direcciones) | `/api/mail/forwarding*` |
| Ajustes de IA del usuario (pueden llevar una clave propia del proveedor) | `/api/ai/settings*` |
| Ajustes de IA de la organización | `/api/admin/ai*` |
| Verificación en dos pasos, llaves de acceso, dispositivos de confianza y política de la organización | `/api/auth/mfa/*`, `/api/auth/passkey/*`, `/api/account/security*`, `/api/admin/security*` (incluido cambiar los límites de envío, `PUT /api/admin/security/send-limits`; leerlos con `GET` sí admite clave, ver [Límites de envío](#límites-de-envío)) |
| Almacenamiento de Drive (credenciales S3) | `/api/admin/drive/storage*` |
| Cifrado en reposo (rotación de la clave de datos y copias) | `/api/admin/encryption*` |
| Clave de la Bóveda (guardar, leer la parte secreta, renovar, recuperación, publicar en WKD y Autocrypt, activar y desactivar) | `/api/vault/key`, `/api/vault/key/secret`, `/api/vault/key/public`, `/api/vault/key/recovery`, `/api/vault/key/password-wrap`, `/api/vault/key/options`, `/api/vault/enable`, `/api/vault/disable` |
| Edición en tiempo real de Documentos, Hojas de cálculo y Presentaciones (WebSocket) | `/api/office/{id}/ws` |
| Asistente RustMail | `/api/ai/assistant/*` (responde `403 {"error":"El asistente solo se puede usar desde la web"}`) |

Estas rutas se rechazan con `403 {"error":"Esto solo se puede hacer desde la web, no con una clave de API"}` antes de llegar a la ruta y **sin contar** para el límite de 120 peticiones por minuto de la clave.

Así, una clave filtrada no permite crear más claves, cambiar la contraseña de su dueño, echarle de sus sesiones, desviar su correo a otra dirección, leer o cambiar las claves de los proveedores de IA, hablar con el asistente en su nombre, quitarle la verificación en dos pasos, leer la clave privada de su Bóveda ni cambiar el almacenamiento o el cifrado del servidor. (Un filtro con `forward_to` sí se puede crear con clave, pero solo hacia direcciones de la organización o de reenvío ya confirmadas desde la web.)

## Rutas principales

| Área | Método y ruta | Qué hace | Alcance |
| --- | --- | --- | --- |
| Cuenta | `GET /api/auth/me` | Usuario de la clave. | `read` |
| | `PATCH /api/account` | Cambiar el nombre visible: `{name}`. | `write` |
| | `PUT`/`DELETE /api/account/avatar` | Poner o quitar tu foto de perfil (ver [Fotos de perfil](#fotos-de-perfil)). | `write` |
| | `GET /api/users/{id}/avatar` | Foto de un usuario de la organización (`404` si no tiene). | `read` |
| | `GET /api/users/avatars` | Quién tiene foto: `[{user_id, email, avatar_url}]`. | `read` |
| Correo | `GET /api/mail/threads` | Conversaciones: `folder`, `category`, `label`, `q`, `cursor`, `limit`, `sort`, `view`. | `read` |
| | `GET /api/mail/threads/{id}` | Conversación con sus mensajes. | `read` |
| | `POST /api/mail/threads/actions` | `{thread_ids, action, label_id?}` (ver abajo). | `write` |
| | `PATCH /api/mail/messages/{id}` | `{is_read?, is_starred?}`. | `write` |
| | `GET /api/mail/messages/{id}/attachments/{index}` | Descargar un adjunto. | `read` |
| | `GET /api/mail/messages/{id}/inline/{cid}` | Imagen incrustada (`Content-ID`) de un mensaje, p. ej. la de una firma. Solo PNG/JPEG/GIF/WebP. | `read` |
| | `POST /api/mail/send` | Enviar ya: `{to, cc?, bcc?, subject, text, html?, reply_to_message_id?, from?, attachments?}`. | `write` |
| | `GET /api/mail/counts` | No leídos: `inbox_unread`, `primary_unread`, `promotions_unread`, `spam_unread`. | `read` |
| Etiquetas y estado | `GET`/`POST /api/mail/labels`, `PATCH`/`DELETE /api/mail/labels/{id}` | Etiquetas anidadas (`Padre/Hijo`), color y visibilidad. | `read` / `write` |
| | `POST /api/mail/threads/state` | `{thread_ids, action, until?, label_id?}`: posponer, silenciar, importante, mover a. | `write` |
| Redactar | `GET`/`POST /api/mail/drafts`, `GET`/`PUT`/`DELETE /api/mail/drafts/{id}`, `GET /api/mail/drafts/counts` | Borradores y programados. | `read` / `write` |
| | `POST /api/mail/drafts/{id}/send`, `POST /api/mail/drafts/{id}/cancel` | Enviar con «Deshacer» o a una hora; cancelar. | `write` |
| | `POST /api/mail/uploads`, `POST /api/mail/uploads/from-message`, `GET`/`DELETE /api/mail/uploads/{id}` | Archivos para adjuntar. | `write` / `read` |
| | `GET`/`POST /api/mail/signatures`, `PATCH`/`DELETE /api/mail/signatures/{id}` | Firmas (HTML saneado con el perfil de firmas; `warnings` con avisos). | `read` / `write` |
| | `GET`/`POST /api/mail/signature-images`, `GET`/`DELETE /api/mail/signature-images/{id}` | Imágenes de las firmas (solo las ve su dueño). | `read` / `write` |
| | `GET`/`POST /api/mail/templates`, `PATCH`/`DELETE /api/mail/templates/{id}` | Plantillas. | `read` / `write` |
| | `GET`/`PUT /api/mail/compose/settings` | `undo_seconds` y firmas predeterminadas. | `read` / `write` |
| | `GET /api/mail/identities`, `GET /api/mail/contacts?q=` | Direcciones desde las que puedes enviar; autocompletar destinatarios. | `read` |
| Protegido y caducidad | `GET`/`PUT /api/mail/drafts/{id}/security` | `{expires_in?, protection?: {salt, iterations, iv, verifier, hint?, expires_in?, ciphertext}}`: caducidad y copia protegida (cifrada en el cliente) que se aplican al enviar el borrador. Ver [Correo protegido](correo.md#correo-protegido-con-contraseña). | `read` / `write` |
| | `GET /api/mail/threads/{id}/security` | Por mensaje: alias que lo recibió, caducidad y estado del envío protegido (abierto, intentos, respuestas). | `read` |
| | `POST /api/mail/protected/{id}/revoke`, `GET /api/mail/protected/{id}/replies` | Revocar el enlace (borra la copia cifrada); respuestas seguras cifradas. | `write` / `read` |
| | `GET /api/protected/{token}`, `POST /api/protected/{token}/unlock`, `POST /api/protected/{token}/reply` | Página pública `/p/{token}` (sin sesión): datos para pedir la contraseña, abrir con `{auth}` y responder. | pública |
| Alias aleatorios | `GET`/`POST /api/mail/hidden-aliases`, `PATCH`/`DELETE /api/mail/hidden-aliases/{id}`, `GET /api/mail/hidden-aliases/for-message/{id}` | «Ocultar mi correo»: crear (`{note}`), activar/desactivar (`{enabled, on_disabled: reject\|drop, note}`), borrar. | `read` / `write` |
| | `GET`/`PUT /api/admin/hidden-aliases` | `{enabled?, max_per_user?, domain?}` de la organización (cambio parcial). | `admin` |
| Configuración del correo | `GET`/`PUT /api/mail/prefs` | Preferencias (página, densidad, panel de lectura, tipo de bandeja…). | `read` / `write` |
| | `GET`/`POST /api/mail/filters`, `PATCH`/`DELETE /api/mail/filters/{id}`, `POST /api/mail/filters/preview` | Filtros. | `read` / `write` |
| | `GET`/`POST /api/mail/blocked`, `DELETE /api/mail/blocked/{id}` | Remitentes bloqueados. | `read` / `write` |
| | `GET`/`PUT /api/mail/vacation` | Respuesta automática. | `read` / `write` |
| | `/api/mail/forwarding*` | Reenvío automático y direcciones confirmadas. | solo web |
| Calendario | `GET /api/calendar/events?from=&to=` | Eventos propios y a los que estás invitado (rango máximo 400 días; `from` y `to` obligatorios). | `read` |
| | `POST /api/calendar/events` | `{title, start_at, end_at, all_day?, description?, location?, color?, attendees?, with_meet?}`. | `write` |
| | `PATCH`/`DELETE /api/calendar/events/{id}` | Solo el organizador. | `write` |
| Reuniones | `GET /api/meet/rooms` | Salas de toda la organización (hasta 500). | `read` |
| | `POST /api/meet/rooms` | `{name, lobby_enabled?}` (sala de espera activada por defecto). | `write` |
| | `GET /api/meet/rooms/{code}` | Datos públicos de una sala (no requiere autenticación). | — |
| | `DELETE /api/meet/rooms/{code}` | Solo el propietario. | `write` |
| Tareas | `GET`/`POST /api/tasks/lists`, `GET`/`POST /api/tasks`, `GET`/`PATCH`/`DELETE /api/tasks/{id}`, `POST /api/tasks/{id}/move`, `…/complete`, `…/uncomplete` | Listas y tareas con subtareas, fechas, repetición y enlace a correo o evento. Ver [Tareas](#tareas). | `read` / `write` |
| Drive | `GET /api/drive/items?parent_id=`, `GET`/`PATCH`/`DELETE /api/drive/items/{id}`, `GET`/`PUT …/content`, `POST /api/drive/files`, `/api/drive/uploads*`, `…/shares`, `…/link` | Archivos y carpetas, subidas reanudables, versiones, compartir y enlaces públicos. Ver [Drive](#drive). | `read` / `write` |
| Documentos, Hojas de cálculo y Presentaciones | `/api/office/items*`, `/api/sheets/*`, `/api/slides/*` | Crear, leer y escribir en Markdown, rangos de celdas, esbozos de diapositivas, comentarios, versiones e IA. Ver [Documentos](#documentos-editores-de-rustmail). | `read` / `write` |
| Bóveda y PGP | `GET /api/vault/status`, `/api/vault/contacts*`, `POST /api/vault/lookup`, `POST /api/vault/send` | Claves OpenPGP, cifrado de extremo a extremo y claves de contactos. Ver [Bóveda y PGP](#bóveda-y-pgp). | `read` / `write` (la clave, solo web) |
| Seguridad de cuenta | `/api/account/security*`, `/api/account/sessions*`, `/api/auth/mfa/*`, `/api/auth/passkey/*` | Verificación en dos pasos, llaves de acceso y sesiones. Ver [Seguridad de cuenta](#seguridad-de-cuenta). | solo web |
| Privacidad | `GET`/`PUT /api/mail/privacy`, `/api/mail/privacy/senders*`, `GET /api/mail/messages/{id}/body` | Imágenes remotas, rastreadores y remitentes de confianza. Ver [Privacidad](#privacidad). | `read` / `write` |
| Límites de envío | `GET /api/mail/send-limits` | Límites de tu organización (destinatarios por mensaje, intervalo, cupo de 24 h) y lo que llevas en 24 horas. | `read` |
| Administración | `GET /api/admin/overview`, `/users`, `/domains`, `/domains/{id}/dns`, `/aliases`, `/settings`, `/queue` | Consultas (dueño administrador). | `read` |
| | `POST`/`PATCH`/`PUT`/`DELETE` en `/api/admin/*` | Usuarios, dominios, alias, servidor de envío, prueba de envío, secreto de entrada, reintentar trabajos. | `admin` |
| | `/api/admin/mail-tls*`, `/api/admin/domains/{id}/mail-tls*` | Certificado del MX, ACME, MTA-STS, TLS-RPT y DANE. Ver [Cifrado TLS](#cifrado-tls-del-correo-entrante). | `read` / `admin` |
| | `/api/admin/privacy*`, `/api/admin/hidden-aliases`, `/api/admin/vault*`, `/api/admin/drive/usage`, `/api/admin/drive/quotas/{user_id}` | Privacidad y retención de IP, alias aleatorios, política de la Bóveda, uso y cuotas de Drive. | `read` / `admin` |
| | `/api/admin/security*`, `/api/admin/drive/storage*`, `/api/admin/encryption*` | Política de seguridad y límites de envío, almacenamiento de Drive, cifrado en reposo. | solo web (salvo `GET /api/admin/security/send-limits`: `read`, administradores) |
| Envío directo | `GET /api/admin/sending`, `GET /api/admin/sending/readiness?probe=&domain=`, `GET /api/admin/sending/queue?filter=pending\|deferred\|bounced\|sent`, `GET /api/admin/sending/dkim`, `GET /api/admin/sending/credentials` | Modo y ajustes de envío, «¿Puede este servidor enviar correo?», cola de entrega directa, claves DKIM y credenciales del servidor de envío dedicado. Ver [Envío de correo](envio-de-correo.md#entrega-directa-desde-tu-servidor). | `read` |
| | `PUT /api/admin/sending` (`{mode?, settings?}`), `POST …/pause`, `POST …/resume`, `POST …/test` (`{to}`), `POST …/queue/{id}/retry`, `DELETE …/queue/{id}`, `POST`/`PATCH`/`DELETE …/dkim[/{id}]`, `POST`/`PATCH`/`DELETE …/credentials[/{id}]` | Cambiar el modo, pausar, probar, reintentar o borrar, generar y activar claves DKIM, crear credenciales (la contraseña se devuelve solo al crearla). | `admin` |
| | `GET /api/admin/cloudflare`, `GET /api/admin/domains/{id}/cloudflare` | Conexión con Cloudflare y estado de un dominio (dueño administrador). | `read` |
| | `PUT`/`DELETE /api/admin/cloudflare`, `POST /api/admin/domains/{id}/cloudflare/receive`, `…/send` | Conectar el token y configurar recepción y envío. Ver [Cloudflare](#configurar-cloudflare). | `admin` |
| IA | `GET /api/ai/status` | Si puedes usar la IA, con qué y cuánto llevas gastado. | `read` |
| | `POST /api/ai/write/*` | Redactar, reescribir, respuestas rápidas, resumen, traducción y acciones. Ver [IA](#ia). | `write` (el `GET` del resumen, `read`) |
| | `/api/ai/organize/*` | Clasificación, prioridad, avisos, reglas con IA, resumen diario, seguimientos, búsqueda con IA y limpieza. | `read` / `write` |
| | `/api/ai/settings*`, `/api/admin/ai*`, `/api/ai/assistant/*` | Ajustes de IA y asistente. | solo web |

Acciones de `POST /api/mail/threads/actions`: `read`, `unread`, `star`, `unstar`, `archive`, `inbox`, `trash`, `spam`, `not_spam`, `delete_forever` (solo desde papelera o spam), `add_label` y `remove_label` (con `label_id`). Hasta 500 conversaciones por llamada.

La búsqueda `q` admite los mismos operadores que la web (`from:`, `to:`, `subject:`, `is:unread`, `has:attachment`, `in:`, `label:`, `after:`, `before:`, `"frase"`, `-excluir`); ver [Correo](correo.md#búsqueda). Con `q`, la búsqueda abarca todo el correo salvo spam y papelera, sea cual sea `folder`, a menos que uses `in:`.

Carpetas (`folder`): `inbox`, `starred`, `snoozed` (Pospuestos, por hora de vuelta), `important`, `sent`, `archive`, `spam`, `trash`, `all`. Borradores y Programados no son carpetas: están en `/api/mail/drafts`. Con `folder=inbox` y sin `q`, `sort=important_first|unread_first|starred_first` cambia el orden (como el tipo de bandeja de entrada de la web). `view=messages` devuelve un elemento por mensaje, con `message_id`. Cada conversación trae además `important`, `muted` y `snoozed_until`.

Las preferencias de `/api/mail/prefs` (tamaño de página, densidad, panel de lectura…) las aplica la web; la API no las usa para responder: pide `limit` y `sort` explícitamente.

Los contratos de trabajo con los tipos de cada respuesta están en [`docs/API.md`](API.md), [`docs/ADMIN_API.md`](ADMIN_API.md) y [`docs/AUTOMATION_CONTRACT.md`](AUTOMATION_CONTRACT.md); `/developers` y `/api/openapi.json` son la referencia para el público.

### Fotos de perfil

`PUT /api/account/avatar` acepta la imagen tal cual (`Content-Type: image/png`, `image/jpeg`, `image/webp` u `application/octet-stream`) o un formulario `multipart/form-data` con el campo `file`:

```bash
curl -sS -X PUT "$RUSTMAIL_URL/api/account/avatar" -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  -H "Content-Type: image/jpeg" --data-binary @foto.jpg
# {"avatar_url":"/api/users/usr_…/avatar?v=3f9a1c0b7d2e4a61"}
```

- Solo PNG, JPEG o WebP, de hasta 2 MiB y 2048×2048 px. El tipo se decide por el contenido (números mágicos), no por la cabecera: SVG, GIF, HTML o cualquier otra cosa → `415`; imagen dañada o demasiado grande en píxeles → `400`; más de 2 MiB → `413`.
- El servidor la vuelve a codificar: recorte cuadrado centrado, como mucho 512×512, JPEG (PNG si tiene transparencia). Así desaparecen los metadatos (EXIF, GPS). Se guarda en el almacén de blobs, cifrada en reposo si el cifrado está activado.
- `avatar_url` (o `null`) aparece en `GET /api/auth/me`, la lista de usuarios de administración, `GET /api/mail/contacts`, `GET /api/drive/people`, los permisos de Drive, los comentarios y la presencia de los documentos, los participantes de las reuniones (solo para quien tiene sesión) y el remitente de cada mensaje si es alguien de la organización y el mensaje pasa DMARC. El `?v=` cambia con cada foto.
- Ver la imagen exige sesión o clave de esta instalación. Las páginas públicas (correo protegido, enlaces de Drive) y los invitados de las reuniones ven iniciales.
- Alcance: la propia, `write` (no es solo web); la de otro usuario, `PUT`/`DELETE /api/admin/users/{id}/avatar` con `admin`.

## Paginación

`GET /api/mail/threads` pagina con cursor:

| Parámetro | Valor |
| --- | --- |
| `limit` | 1 a 100; 50 por defecto. |
| `cursor` | El `next_cursor` de la respuesta anterior (es un desplazamiento numérico). |
| `next_cursor` | `null` cuando no hay más. |

```sh
cursor=0
while [ "$cursor" != "null" ]; do
  page=$(curl -sS "$RUSTMAIL_URL/api/mail/threads?folder=archive&limit=100&cursor=$cursor" \
    -H "Authorization: Bearer $RUSTMAIL_TOKEN")
  echo "$page" | jq -r '.threads[] | "\(.id)\t\(.subject)"'
  cursor=$(echo "$page" | jq '.next_cursor')
done
```

El resto de listados devuelve todo de una vez: borradores (`limit` de 1 a 500, 100 por defecto, sin cursor), salas (hasta 500), cola (los 100 trabajos sin terminar más recientes), eventos (dentro del rango pedido), y etiquetas, filtros, bloqueos, firmas y plantillas (todos, limitados por sus máximos).

## Errores

| Código | Cuándo | Ejemplo de `error` |
| --- | --- | --- |
| `400` | Datos no válidos. | «Añade al menos un destinatario» |
| `401` | Sin clave, o clave no válida, caducada o revocada, o dueño desactivado. | «Clave de API no válida o caducada» |
| `403` | Alcance insuficiente, operación solo web, no eres administrador, no eres el propietario o la política de la organización no lo permite (p. ej. máximo de alias aleatorios alcanzado). | «La clave de API no tiene permiso para esto (alcance: read)» |
| `404` | No existe o no es tuyo. | «Conversación no encontrada» |
| `409` | Conflicto con el estado actual: ya existe, el dominio aún tiene usuarios, el borrador ya está en camino o es demasiado tarde para deshacer; la IA o esa función de IA está apagada o sin configurar; una precondición del servidor (rotar la clave del certificado sin ACME). | «ana@empresa.com ya existe (como cuenta o como alias)» |
| `410` | El enlace del correo protegido caducó o se revocó. | «Este mensaje ha caducado» |
| `413` | Archivo demasiado grande al subirlo, o cuota de Drive agotada. | «El archivo supera el máximo de 25 MB por mensaje» |
| `416` | Rango (`Range`) no válido al descargar de Drive. | — |
| `415` | El cuerpo no es JSON (`Content-Type` distinto de `application/json`). | «Envía el cuerpo en JSON, con la cabecera «Content-Type: application/json»» |
| `422` | El JSON se entiende pero no encaja (falta un campo o tiene otro tipo), o el modelo de IA se negó a responder. | «Datos no válidos: falta el campo «name»» |
| `429` | Límite de peticiones (o de intentos del código de reenvío), cupo mensual de IA agotado, o límite de ritmo de envío de la organización (con `Retry-After`). | «Demasiadas peticiones con esta clave. Espera un minuto.» |
| `502` | Cloudflare rechazó la petición (rutas de Cloudflare; el mensaje es el de Cloudflare) o falló el proveedor de IA. | «Authentication error» |
| `500` | Error interno; los detalles quedan en el registro del servidor. | «Error interno del servidor» |

Los errores de formato que detecta el propio servidor HTTP antes de llegar a la ruta (JSON mal formado → `400`, falta `Content-Type: application/json` → `415`, campos que faltan o con otro tipo → `422`, parámetros de consulta no válidos → `400`, método no permitido → `405`, cuerpo demasiado grande → `413`) responden también con `{"error": "…"}` y el mensaje en español.

### Cambios parciales

Los `PUT`/`PATCH` de administración son **cambios parciales**: un campo que no se envía conserva su valor actual (`{}` no cambia nada). Un `null` explícito tiene el significado que indica cada ruta: por ejemplo, `default_quota_bytes: null` o `quota_bytes: null` = sin límite, `domain: null` = sin dominio fijo, `catch_all: null` = sin catch-all. Afecta a `PUT /api/admin/hidden-aliases`, `/api/admin/vault/policy`, `/api/admin/drive/storage`, `/api/admin/drive/quotas/{user_id}`, `/api/admin/security/send-limits`, `/api/admin/security/policy`, `/api/admin/encryption/backups`, `/api/admin/mail-tls/acme`, `/api/admin/domains/{id}/mail-tls`, `/api/admin/sending` (`settings`) y `PATCH /api/admin/domains/{id}`; `/api/admin/ai`, `/api/admin/settings` y `/api/admin/privacy` ya lo eran.

## Límites

| Límite | Valor |
| --- | --- |
| Peticiones por clave | 120 por minuto (ventana fija). Después, `429` hasta el minuto siguiente. |
| Cuerpo JSON | 2 MB, salvo `POST /api/mail/uploads` (el tamaño máximo de mensaje más lo que ocupa el base64) y las firmas (`POST`/`PATCH /api/mail/signatures…`, 6 MiB). |
| Destinatarios por correo | Los que fije la organización: 100 por defecto (Para + CC + CCO), hasta 1000, con un cupo de 1000 en 24 horas por defecto. Ver [Límites de envío](#límites-de-envío). |
| Adjuntos por correo | 50; el mensaje completo, como mucho el tamaño máximo de mensaje (25 MiB por defecto). |
| Envío programado / posponer | De 1 minuto (30 s al posponer) a 366 días. |
| Firmas, plantillas, etiquetas | 20, 100, 500 por usuario. |
| Imágenes de firma | 1 MiB cada una (PNG, JPEG, GIF o WebP; se guardan con 600 px de ancho como mucho), 10 y 2 MiB en total por firma, 100 por usuario. HTML de una firma: 6 MiB tal como llega, 100 000 bytes ya saneado. |
| Filtros, bloqueos, direcciones de reenvío | 200, 1000, 20 por usuario. |
| Conversaciones por acción | 500. |
| Rango de `GET /api/calendar/events` | 400 días. |
| Drive | `POST /api/drive/files` y `PUT …/content` sin límite de cuerpo (solo la cuota); `POST /api/drive/files/base64`, 10 MB; trozos de subida reanudable, 64 MiB (se recomiendan 8 MiB); una subida sin terminar caduca a las 24 h. |

## Leer los no leídos

```sh
# 1. Cuántos hay
curl -sS "$RUSTMAIL_URL/api/mail/counts" -H "Authorization: Bearer $RUSTMAIL_TOKEN"
# {"inbox_unread":3,"primary_unread":2,"promotions_unread":1,"spam_unread":0}

# 2. Las conversaciones sin leer de Principal
curl -sS "$RUSTMAIL_URL/api/mail/threads?folder=inbox&category=primary&q=is:unread&limit=20" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  | jq -r '.threads[] | "\(.id)  \(.participants[-1].email)  \(.subject)"'
# thr_01jf3k…  marta@cliente.example  Duda sobre la factura

# 3. Leer una conversación entera
curl -sS "$RUSTMAIL_URL/api/mail/threads/thr_01jf3k..." -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  | jq -r '.messages[] | "De: \(.from.email)\n\(.text_body)\n---"'

# 4. Marcarla como leída (alcance write)
curl -sS -X POST "$RUSTMAIL_URL/api/mail/threads/actions" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{"thread_ids":["thr_01jf3k..."],"action":"read"}'
# {"ok":true}
```

Cada mensaje incluye `spf`, `dkim` y `dmarc` calculados por RustMail, y `html_body` ya saneado. Para mostrarlo en una página tuya, hazlo dentro de un `<iframe sandbox>`.

## Enviar un correo

```sh
curl -sS -X POST "$RUSTMAIL_URL/api/mail/send" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{
    "to": ["marta@cliente.example"],
    "cc": ["laura@empresa.com"],
    "subject": "Propuesta del plan anual",
    "text": "Hola Marta,\n\nTe resumo la propuesta que comentamos...\n\nAna"
  }'
# {"message_id":"msg_…","thread_id":"thr_…","external":1}
```

- El remitente es el dueño de la clave, o un alias que le entrega correo si pasas `"from": "ventas@empresa.com"` (lista en `GET /api/mail/identities`).
- `external` cuenta los destinatarios externos que han ido a la cola de salida. Que la API responda bien significa que el mensaje está guardado en Enviados y encolado, no que ya se haya entregado: revisa la cola si no llega (ver [Envío de correo](envio-de-correo.md#cola-y-reintentos)).
- Para **responder en el mismo hilo**, pasa `"reply_to_message_id": "msg_…"` (un mensaje de tu buzón) y RustMail pone `In-Reply-To` y `References`.
- `html` es opcional: si lo envías, el mensaje lleva texto y HTML.
- `POST /api/mail/send` envía **ya**, sin margen para deshacer. Para adjuntos, «Deshacer» y envío programado, ver la sección siguiente.

## Adjuntos, borradores, deshacer y programar

Los adjuntos se **suben primero** y luego se citan por id. Un archivo, en `multipart/form-data` (o en JSON con `{"filename", "content_type", "data"}` en base64):

```sh
curl -sS -X POST "$RUSTMAIL_URL/api/mail/uploads" -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  -F "file=@propuesta.pdf;type=application/pdf"
# {"uploads":[{"id":"upl_…","filename":"propuesta.pdf","content_type":"application/pdf","size":182344,"created_at":…}]}
```

Con esos ids puedes enviar directamente (`POST /api/mail/send` con `"attachments": ["upl_…"]`) o pasar por un **borrador**, que es lo que hace la web y permite deshacer y programar:

```sh
# 1. Crear el borrador (desde un alias, con el adjunto)
draft=$(curl -sS -X POST "$RUSTMAIL_URL/api/mail/drafts" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{"from":"ventas@empresa.com","to":["marta@cliente.example"],"subject":"Propuesta",
       "text":"Hola Marta,\n\nTe adjunto la propuesta.","html":"<p>Hola Marta,</p><p>Te adjunto la propuesta.</p>",
       "attachments":["upl_…"]}' | jq -r .draft.id)

# 2a. Programarlo para mañana a las 9:00 (hora UTC en este ejemplo)
curl -sS -X POST "$RUSTMAIL_URL/api/mail/drafts/$draft/send" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d "{\"send_at\": $(date -u -d 'tomorrow 09:00' +%s)}"
# {"status":"scheduled","draft_id":"drf_…","schedule_kind":"later","send_at":…}

# 2b. …o enviarlo con 10 s para deshacer (sin cuerpo: tu preferencia; {"delay_seconds":0}: ya)
curl -sS -X POST "$RUSTMAIL_URL/api/mail/drafts/$draft/send" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" -d '{"delay_seconds":10}'

# 3. Deshacer o cancelar el programado: vuelve a Borradores
curl -sS -X POST "$RUSTMAIL_URL/api/mail/drafts/$draft/cancel" -H "Authorization: Bearer $RUSTMAIL_TOKEN"
```

- `PUT /api/mail/drafts/{id}` **sustituye** el borrador entero (manda siempre todos los campos). Un borrador en camino (`status: "scheduled"`) no se puede editar ni enviar otra vez: `409`. Cancélalo antes.
- Cuando sale, el borrador y sus archivos subidos se borran. Si a la hora programada no se puede enviar, vuelve a Borradores con `last_error`.
- `GET /api/mail/drafts?status=scheduled` lista los programados por hora; `GET /api/mail/drafts/counts` da `{drafts, scheduled}`.
- Para **reenviar** un adjunto recibido: `POST /api/mail/uploads/from-message` con `{"message_id":"msg_…","index":0}` devuelve un `upl_…`.
- `GET /api/mail/contacts?q=mar` sugiere destinatarios; `GET /api/mail/identities`, las direcciones válidas para `from`.
- Firmas (`/api/mail/signatures`) y plantillas (`/api/mail/templates`) guardan HTML saneado y su texto; la API no las añade sola a un mensaje: inserta tú su `html` o `text` en el cuerpo.
- **Firmas con imágenes y HTML.** Sube la imagen con `POST /api/mail/signature-images` (la imagen tal cual o `multipart/form-data` con `file`; el tipo se decide por el contenido: SVG, HTML o números mágicos falsos → `415`, más de 1 MiB → `413`) y usa su `url` (`/api/mail/signature-images/sgi_…`) en el `<img>` de la firma. PNG, JPEG y WebP se vuelven a codificar (sin EXIF) y se reducen a 600 px de ancho; el GIF se guarda tal cual. Al guardar la firma, su HTML se sanea con un perfil propio: tablas y estilos en línea filtrados (colores, fuentes, texto, márgenes, bordes, tamaños, alineación; sin `url()`, `expression()` ni escapes), sin script, style, link, iframe, form ni manejadores de eventos; enlaces solo http, https, mailto y tel; imágenes solo propias, `cid:` o externas http(s). Una imagen `data:image/…;base64` pegada en el HTML se convierte en imagen de firma; las externas se conservan, pero la respuesta trae en `warnings` el aviso «Las imágenes externas pueden no mostrarse y avisan al remitente cuando se abren; súbela mejor» (RustMail nunca las descarga).
- **Al enviar** (`POST /api/mail/send`, borradores, «Deshacer» y envíos programados) las imágenes de firma propias del HTML se incrustan en el mensaje como partes inline de un `multipart/related` con `Content-ID`, y el `src` pasa a `cid:…`: no sale ninguna URL de RustMail ni remota, y la firma DKIM cubre el mensaje entero. En `GET /api/mail/threads/{id}` los `cid:` llegan reescritos a `/api/mail/messages/{id}/inline/{cid}`, y esas partes no se listan en `attachments`.
- Al editar o borrar una firma se borran las imágenes que deja de usar si ninguna otra firma, borrador ni plantilla las usa; una subida que nada usa se borra pasada una hora. `DELETE /api/mail/signature-images/{id}` da `409` si una firma la usa.

Enviar o descartar un **borrador** borra sus archivos subidos. Los que adjuntas con `POST /api/mail/send` y los que nunca llegas a usar se quedan en el servidor hasta que los borres con `DELETE /api/mail/uploads/{id}`.

## Organizar el buzón

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json")

# Etiqueta anidada (crea también «Clientes» si no existe), visible solo con no leídos
curl -sS -X POST "$RUSTMAIL_URL/api/mail/labels" "${H[@]}" \
  -d '{"name":"Clientes/Activos","color":"#0d9488","visibility":"unread"}'

# Posponer hasta mañana a las 8:00 UTC; silenciar; marcar como importante; mover a una etiqueta
curl -sS -X POST "$RUSTMAIL_URL/api/mail/threads/state" "${H[@]}" \
  -d "{\"thread_ids\":[\"thr_…\"],\"action\":\"snooze\",\"until\":$(date -u -d 'tomorrow 08:00' +%s)}"
curl -sS -X POST "$RUSTMAIL_URL/api/mail/threads/state" "${H[@]}" -d '{"thread_ids":["thr_…"],"action":"mute"}'
curl -sS -X POST "$RUSTMAIL_URL/api/mail/threads/state" "${H[@]}" -d '{"thread_ids":["thr_…"],"action":"move_to","label_id":"lbl_…"}'
# {"ok":true,"updated":1}

# Filtro: facturas del proveedor → etiqueta y fuera de Recibidos, también lo ya recibido
curl -sS -X POST "$RUSTMAIL_URL/api/mail/filters/preview" "${H[@]}" \
  -d '{"criteria":{"from":"facturas@proveedor.example","has_attachment":true}}'
# {"count":12,"threads":[{"id":"thr_…","subject":"Factura 2026-114"},…]}
curl -sS -X POST "$RUSTMAIL_URL/api/mail/filters" "${H[@]}" \
  -d '{"criteria":{"from":"facturas@proveedor.example","has_attachment":true},
       "actions":{"label_id":"lbl_…","archive":true},"apply_existing":true}'
# {"filter":{"id":"flt_…",…},"applied":12}

# Bloquear un dominio y mover a Spam lo que ya hay
curl -sS -X POST "$RUSTMAIL_URL/api/mail/blocked" "${H[@]}" -d '{"address":"@spam.example","move_existing":true}'
# {"blocked":{"id":"blk_…","address":"@spam.example","created_at":…},"moved":3}

# Respuesta automática del 21 al 27 de diciembre (ends_at = 0:00 del día siguiente al último)
curl -sS -X PUT "$RUSTMAIL_URL/api/mail/vacation" "${H[@]}" \
  -d "{\"enabled\":true,\"starts_at\":$(date -u -d 2026-12-21 +%s),\"ends_at\":$(date -u -d 2026-12-28 +%s),
       \"subject\":\"Fuera de la oficina\",\"text\":\"Vuelvo el 28. Para urgencias: ventas@empresa.com\"}"
# {"vacation":{…},"active":false}
```

- **Filtros**: criterios `from`, `to`, `subject`, `has_words`, `not_words` (texto; `OR` y comas para alternativas, comillas para frases), `has_attachment`, `size_op` (`larger`/`smaller`) con `size_bytes`. Acciones `archive`, `mark_read`, `star`, `label_id`, `forward_to`, `delete`, `never_spam`, `important`. `PATCH /api/mail/filters/{id}` sustituye criterios y acciones.
- `PUT /api/mail/vacation` **sustituye** toda la configuración; `PUT /api/mail/prefs` y `PUT /api/mail/compose/settings` son cambios parciales.
- El **reenvío automático** (`/api/mail/forwarding*`) no se puede usar con clave: se configura en la web. Ver [Correo](correo.md#reenvío).

## Crear una reunión y un evento

Una sala con sala de espera, para una demo:

```sh
curl -sS -X POST "$RUSTMAIL_URL/api/meet/rooms" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{"name":"Demo con Cliente S.A.","lobby_enabled":true}' \
  | jq -r '"\(env.RUSTMAIL_URL)/meet/\(.room.code)"'
# https://correo.empresa.com/meet/kmp-wqrt-zhe
```

O, directamente, un evento con videollamada: con `with_meet: true` RustMail crea la sala (con sala de espera) y envía la invitación con el enlace a cada invitado.

```sh
start=$(date -u -d '2026-12-11 09:00' +%s)     # en macOS: date -u -j -f '%Y-%m-%d %H:%M' '2026-12-11 09:00' +%s
end=$((start + 45*60))

curl -sS -X POST "$RUSTMAIL_URL/api/calendar/events" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d "{
    \"title\": \"Demo con Marta (Cliente S.A.)\",
    \"start_at\": $start, \"end_at\": $end,
    \"attendees\": [\"marta@cliente.example\", \"laura@empresa.com\"],
    \"with_meet\": true
  }" | jq '{id: .event.id, sala: .event.meet_code}'
# {"id":"evt_…","sala":"abc-defg-hij"}
```

El enlace de la reunión es `https://correo.empresa.com/meet/<meet_code>`. Lo mismo, en una línea, con la CLI: `rustmail-cli cal create --title … --start "2026-12-11 10:00" --duration 45m --attendees … --meet`.

## Configurar Cloudflare

Solo administradores (clave `admin`; las consultas, `read` con dueño administrador). Es lo mismo que hacen **Administración → Dominios → Configurar con Cloudflare** y `rustmail-cli admin cloudflare`; qué hace cada paso y qué permisos necesita el token está en [Recepción de correo](recepcion-de-correo.md#configuración-automática-con-cloudflare).

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json")

# 1. Conectar el token (se comprueba y no se vuelve a mostrar)
jq -n --arg t "$CF_API_TOKEN" '{token: $t}' \
  | curl -sS -X PUT "$RUSTMAIL_URL/api/admin/cloudflare" "${H[@]}" -d @-
# {"connected":true,"token_hint":"…x9Qa","worker_name":"rustmail-email","zones":[{"id":"…","name":"empresa.com",…}],"error":null}

# 2. Estado del dominio (dom_… de GET /api/admin/domains)
curl -sS "$RUSTMAIL_URL/api/admin/domains/dom_…/cloudflare" "${H[@]}" | jq '{receive: .receive.ready, send: .send.ready}'

# 3. Recepción: Worker, Email Routing, catch-all y modo «cloudflare»
curl -sS -X POST "$RUSTMAIL_URL/api/admin/domains/dom_…/cloudflare/receive" "${H[@]}" \
  -d '{"inbound_url":"https://correo.empresa.com/api/inbound","replace_mx":false}'
# {"ok":true,"steps":[{"step":"worker","status":"ok","detail":"Worker «rustmail-email» desplegado; …"},…]}

# 4. Envío: alta en Email Service, DNS y Cloudflare como servidor de envío
curl -sS -X POST "$RUSTMAIL_URL/api/admin/domains/dom_…/cloudflare/send" "${H[@]}" -d '{"set_relay":true}'
```

| Ruta | Qué hace |
| --- | --- |
| `GET /api/admin/cloudflare` | `{connected, token_hint, worker_name, zones, error}`; sin conexión, `{connected: false}`. |
| `PUT /api/admin/cloudflare` | `{token, worker_name?}`. `400` si el token no ve ninguna zona; `502` si Cloudflare lo rechaza. |
| `DELETE /api/admin/cloudflare` | Olvida el token; lo ya configurado en Cloudflare sigue funcionando. |
| `GET /api/admin/domains/{id}/cloudflare` | Estado en vivo: `receive` (Email Routing, DNS, MX ajenos, catch-all, Worker, modo) y `send` (subdominio, registros, relay). Cada comprobación lleva su `ok` o su `error`. `zone: null` si el token no ve la zona. |
| `POST /api/admin/domains/{id}/cloudflare/receive` | `{inbound_url?, replace_mx?}`. Si hay MX de otro proveedor y no pasas `replace_mx: true`, responde `409` sin tocar nada. |
| `POST /api/admin/domains/{id}/cloudflare/send` | `{set_relay?}`. Si ya hay un SPF distinto, no crea otro: lo avisa con `status: "warn"`. |

Los dos `POST` responden siempre la lista `steps` (`ok`, `skip` = ya estaba, `warn`, `error`). Si un paso falla, la respuesta es `200` con `ok: false`, el `error` y los pasos ya aplicados: comprueba `ok`, no solo el código HTTP. Repetirlos es seguro. La parte de envío usa la API de Cloudflare Email Service, que está en beta.

## IA

Las funciones de IA (ver [IA](ia.md)) tienen sus rutas bajo `/api/ai` y `/api/admin/ai`. Las de escribir y organizar se pueden usar con una clave de API (`GET` con `read`; el resto, `write`) y gastan el cupo del dueño de la clave; los ajustes y el asistente son **solo web**. Errores propios: `409` si la IA o la función está apagada o mal configurada, `429` si se agotó el cupo mensual, `502` si falla el proveedor y `422` si el modelo se niega a responder.

### Estado y ajustes

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `GET /api/ai/status` | `{available: true, features: {writing, triage, digest, assistant}, provider, model, own_key, month_tokens, monthly_limit}` o `{available: false, reason, month_tokens, features}` (todo a `false`). | `read` |
| `GET /api/ai/settings` | `{disabled, own, triage, digest, digest_hour, instructions, allow_user_keys, org_enabled, org_features, providers}`. `own` es el proveedor propio (`{kind, base_url, default_base_url, model, fast_model, effective_model, effective_fast_model, has_key, key_hint, problem}`) o `null`. | solo web |
| `PUT /api/ai/settings` | Cambios parciales: `{disabled?, own?, triage?, digest?, digest_hour? (0–23), instructions? (≤ 2000)}`. `own: {kind?, base_url?, api_key?, clear_key?, model?, fast_model?}` cambia el proveedor propio (`403` si la organización no lo permite); `own: null` lo borra. La clave solo se sustituye si llega una nueva. | solo web |
| `POST /api/ai/settings/test` | Prueba el proveedor propio guardado, o el del cuerpo (mismos campos que `own`) sin guardarlo → `{ok, reply?, model?, models, usage?, error?}`. | solo web |
| `POST /api/ai/settings/models` | Modelos del proveedor propio guardado o del cuerpo (mismos campos que `own`, sin guardarlo) → `{models: [{id, name?}]}` (`name`, si el proveedor da un nombre legible). La clave guardada solo se usa si no llega otra y no cambian ni el proveedor ni la URL. Anthropic: todas las páginas de `/v1/models`, más nuevos primero; OpenAI: solo modelos de chat (sin embeddings, voz, imágenes ni moderación); OpenRouter: con nombre; Ollama: `/v1/models` si la URL acaba en `/v1`, si no `/api/tags`; compatible: `/models` tal cual. `400` sin clave o con una URL que no es `http(s)://`, `403` si la organización no permite claves propias, `502` si el proveedor falla (clave no válida, servidor inalcanzable). | solo web |
| `GET /api/ai/organize/settings` | `{auto_label, notify_only_important, followup_days, triage_bulk}`. | `read` |
| `PUT /api/ai/organize/settings` | Cambios parciales de esos cuatro campos (`followup_days` de 1 a 30). Un campo desconocido es `400`. | `write` |

### Administración (solo web, administradores)

| Ruta | Cuerpo → respuesta |
| --- | --- |
| `GET /api/admin/ai` | `{enabled, provider, features, allow_user_keys, monthly_tokens_per_user, org_instructions, providers, usage}`. `providers` es el catálogo (`kind`, `label`, `default_base_url`, `needs_key`, `default_model`, `default_fast_model`); `usage` = `{since, users: [{email, name, input_tokens, output_tokens, requests}], features: [{feature, tokens, requests}]}` del mes en curso. |
| `PUT /api/admin/ai` | Cambios parciales: `{enabled?, provider?: {kind?, base_url?, api_key?, clear_key?, model?, fast_model?}, features?: {writing?, triage?, digest?, assistant?}, allow_user_keys?, monthly_tokens_per_user? (0 = sin límite), org_instructions? (≤ 4000)}`. `enabled: true` con un proveedor incompleto es `400`. Cambiar `kind` borra la clave y los modelos. Responde como el `GET`. |
| `POST /api/admin/ai/test` | Prueba el proveedor guardado, o el del cuerpo sin guardarlo → `{ok, reply?, model?, models, usage?, error?}`. |
| `POST /api/admin/ai/models` | `{models: [{id, name?}]}` del proveedor guardado o del cuerpo, como `POST /api/ai/settings/models`. |

`kind`: `anthropic` (por defecto), `openai`, `openrouter`, `ollama` o `compatible`. La clave nunca se devuelve: solo `has_key` y `key_hint` (`…abcd`).

### Escribir

| Ruta | Cuerpo → respuesta |
| --- | --- |
| `POST /api/ai/write/compose` | `{instruction, draft?, to?, cc?, subject?, thread_id?, reply_to_message_id?}` → **SSE**. Sin `instruction` pero con conversación, escribe una respuesta al último mensaje. Sin asunto ni conversación, sugiere uno (evento `subject`). Instrucción ≤ 2000 caracteres. |
| `POST /api/ai/write/rewrite` | `{text, mode, language?, instruction?}` → **SSE**. `mode`: `formal`, `friendly`, `shorter`, `longer`, `proofread`, `bullets`, `translate` (con `language`, por defecto español) o `custom` (con `instruction`). Texto ≤ 20 000 caracteres. |
| `POST /api/ai/write/threads/{id}/quick-replies` | `{force?}` → `{suggestions: ["…", "…", "…"], message_id, cached}`. Se guardan por conversación hasta que llega otro mensaje. |
| `GET /api/ai/write/threads/{id}/summary` | El resumen guardado, sin gastar tokens: `{summary \| null, fresh, message_id, created_at}`. `fresh: false` si hay mensajes nuevos desde entonces. |
| `POST /api/ai/write/threads/{id}/summary` | `{force?}` → `{summary: {overview, key_points, decisions, open_questions: [{question, asked_by}]}, fresh, cached, message_id, created_at}`. |
| `POST /api/ai/write/messages/{id}/translate` | `{language?, force?}` → `{language, detected_language, same_language, text, truncated, cached}`. |
| `POST /api/ai/write/messages/{id}/actions` | `{now?: "2026-12-10T15:30", timezone?: "Europe/Madrid", force?}` → `{tasks: [{text, due}], meetings: [{title, start, end, location, attendees}], deadlines: [{text, date}], cached}`. Fechas `AAAA-MM-DD` o `AAAA-MM-DDTHH:MM` en hora local, o vacías. No crea nada. |

Las rutas **SSE** (`text/event-stream`) emiten `delta` (`{text}`, cada trozo), `subject` (`{subject}`), al final `done` (`{text, subject, model}`) o `error` (`{error}`). Los errores anteriores al primer trozo (IA apagada, cupo, proveedor caído) llegan como respuesta HTTP normal con su código.

```sh
curl -sSN -X POST "$RUSTMAIL_URL/api/ai/write/rewrite" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{"text":"oye, mándame el presupuesto cuando puedas","mode":"formal"}'
# event: delta
# data: {"text":"Estimada Marta:"}
# …
# event: done
# data: {"text":"Estimada Marta: …","subject":null,"model":"claude-opus-5-5"}

curl -sS -X POST "$RUSTMAIL_URL/api/ai/write/threads/thr_…/summary" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" -d '{}' | jq .summary.overview
```

### Organizar

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `GET /api/ai/organize/threads?ids=thr_a,thr_b` | Clasificación de hasta 100 conversaciones: `{threads: {"thr_…": {priority, category, summary, needs_reply, deadline}}}`. | `read` |
| `GET /api/ai/organize/priority?days=7&limit=25` | Lo de prioridad alta o pendiente de respuesta (`days` 1–60, `limit` 1–100): `{items: [{message_id, thread_id, subject, from: {name, email}, summary, priority, needs_reply, deadline, received_at}]}`. | `read` |
| `GET /api/ai/organize/notify?since=` | Correo que merece aviso desde `since`: `{now, items: [{thread_id, subject, from, summary, priority}]}`. Sin `since`, solo `now` para empezar a contar. | `read` |
| `POST /api/ai/organize/triage/backfill` | `{limit?}` (1–50, 25 por defecto) → `{queued}`. Encola la clasificación de lo de Recibidos de los últimos 7 días sin clasificar. | `write` |
| `GET /api/ai/organize/rules` | `{rules: [{id, condition, actions, enabled, created_at}]}`. | `read` |
| `POST /api/ai/organize/rules` | `{condition, actions, enabled?}` → `{rule}`. `actions`: `{label_id?, archive?, mark_read?, star?, important?, notify?}`; cualquier otro campo es `400`. Hasta 50 reglas. | `write` |
| `PATCH`/`DELETE /api/ai/organize/rules/{id}` | Cambiar (`{condition?, actions?, enabled?}`) o borrar. | `write` |
| `POST /api/ai/organize/rules/preview` | `{condition}` → `{results: [{message_id, thread_id, from, subject, matches}]}` con los 15 correos más recientes de Recibidos. No aplica nada. | `write` |
| `GET /api/ai/organize/digest` | `{digest: {day, status, reason, content, created_at} \| null, hour}`. `status`: `pending`, `sent`, `skipped` o `error`. | `read` |
| `POST /api/ai/organize/digest/now` | `{deliver?}` → `{content, data, delivered}`. Resumen de las últimas 24 h; con `deliver: true` lo deja además en Recibidos y cuenta como el del día. | `write` |
| `GET /api/ai/organize/followups` | `{followups: [{message_id, thread_id, subject, to, sent_at, days, reason}], days}`. | `read` |
| `POST /api/ai/organize/followups/scan` | Revisa ahora lo enviado sin respuesta → `{checked, found, followups}`. | `write` |
| `POST /api/ai/organize/followups/{message_id}/dismiss` | Descarta un seguimiento. | `write` |
| `POST /api/ai/organize/search` | `{q}` (≤ 500 caracteres) → `{query, explanation}`: la consulta con operadores, lista para `GET /api/mail/threads?q=`. | `write` |
| `GET /api/ai/organize/cleanup` | `{senders: [{address, name, count, unread, last_at}]}` (los 20 remitentes masivos con más correo en Recibidos; sin modelo). | `read` |
| `POST /api/ai/organize/cleanup/archive` | `{address}` → `{archived, threads}`: archiva todo lo de ese remitente en Recibidos. | `write` |

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json")

# Búsqueda en lenguaje natural → operadores → resultados
q=$(curl -sS -X POST "$RUSTMAIL_URL/api/ai/organize/search" "${H[@]}" \
  -d '{"q":"facturas de proveedores del mes pasado con adjunto"}' | jq -r .query)
curl -sS -G "$RUSTMAIL_URL/api/mail/threads" --data-urlencode "q=$q" -H "Authorization: Bearer $RUSTMAIL_TOKEN"

# Regla con IA: etiquetar y archivar
curl -sS -X POST "$RUSTMAIL_URL/api/ai/organize/rules" "${H[@]}" \
  -d '{"condition":"facturas o recibos de proveedores","actions":{"label_id":"lbl_…","archive":true}}'
```

### Asistente (solo web)

| Ruta | Cuerpo → respuesta |
| --- | --- |
| `GET /api/ai/assistant/conversations` | `{conversations: [{id, title, created_at, updated_at, context, pending_actions}]}` (hasta 200, la más reciente primero). |
| `POST /api/ai/assistant/conversations` | `{title?, context?: {kind: "thread" \| "event", id}}` → `{conversation}`. |
| `GET /api/ai/assistant/conversations/{id}` | `{conversation, messages: [{id, role, text, tools?}], actions: [{id, tool_use_id, tool, status, preview, result}]}`. |
| `PATCH`/`DELETE /api/ai/assistant/conversations/{id}` | Renombrar (`{title}`) o borrar con sus mensajes y acciones (`409` si está respondiendo). |
| `POST /api/ai/assistant/conversations/{id}/messages` | `{text (≤ 8000), context? (null lo quita), timezone?, utc_offset? (minutos)}` → **SSE**. `409` si ya está respondiendo en esa conversación. |
| `POST /api/ai/assistant/actions/{id}` | `{decision: "confirm" \| "cancel" \| "edit"}` → **SSE** con el resultado y la continuación. `edit` solo para `send_email`, `schedule_email` y `send_draft`: crea un borrador y no envía nada. `409` si la acción ya estaba resuelta. |

Eventos SSE del asistente: `start` (`{conversation_id}`), `text` (`{delta}`), `tool` (`{id, name, label, title}`) y `tool_done` (`{id, name, ok, summary}`) para las herramientas que se ejecutan solas, `pending` (`{action: {id, tool_use_id, tool, status, preview}}`) para lo que espera confirmación, `action` (`{id, tool_use_id, status, message}`), `draft` (`{draft_id}`), `notice` (`{kind, text}`), `error` (`{message}`) y al final `done` con `status`: `complete`, `paused` (espera una decisión), `refused`, `round_limit` (12 pasos por petición) o `error`. `preview` = `{title, fields: [{label, value}], body, notes, danger, can_edit}`.

## Tareas

Listas y tareas de cada usuario (ver `/api/tasks*`). La lista predeterminada, «Mis tareas», se crea sola y no se puede borrar. Las fechas de las tareas son «flotantes»: `due_date` es `AAAA-MM-DD` y `due_time` es `HH:MM`, sin zona horaria (una tarea del día 18 es del 18 en cualquier zona). Las subtareas tienen un solo nivel. Una tarea o lista ajena responde `404`. Ids: `tl_…` (lista) y `tsk_…` (tarea).

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `GET /api/tasks/lists` | `{lists: [{id, name, position, is_default, count, completed_count, created_at, updated_at}]}`. `count` = principales pendientes. | `read` |
| `POST /api/tasks/lists` | `{name}` (≤ 100) → `{list}`. Hasta 100 listas. | `write` |
| `PATCH`/`DELETE /api/tasks/lists/{id}` | Renombrar (`{name}`) → `{list}`, o borrar con todas sus tareas (`400` con «Mis tareas»). | `write` |
| `POST /api/tasks/lists/{id}/clear-completed` | Borra las completadas (y sus subtareas) → `{ok, deleted}`. | `write` |
| `GET /api/tasks?list_id=&starred=&completed=&due_from=&due_to=&thread_id=&limit=` | `{tasks: [{id, list_id, parent_id, title, notes, due_date, due_time, starred, completed, completed_at, position, repeat, thread_id, thread_subject, event_id, event_title, event_start_at, created_at, updated_at}]}`. `due_from`/`due_to` incluidos; `limit` 1–10 000. | `read` |
| `POST /api/tasks` | `{title, notes?, list_id?, parent_id?, due_date?, due_time?, starred?, repeat?: {freq, interval?}, thread_id?, event_id?, after_id?}` → `{task}`. `freq`: `daily`, `weekly`, `monthly`, `yearly`; `interval` 1–999. La hora exige fecha. | `write` |
| `GET /api/tasks/{id}` | `{task}`. | `read` |
| `PATCH /api/tasks/{id}` | Cambio parcial; en `due_date`, `due_time`, `repeat`, `thread_id` y `event_id`, `null` borra. Atajos: `completed` y `list_id`. → `{task}`. | `write` |
| `DELETE /api/tasks/{id}` | Borra la tarea y sus subtareas. | `write` |
| `POST /api/tasks/{id}/move` | `{list_id?, parent_id? (null = principal), after_id? (null = la primera)}` → `{task}`. | `write` |
| `POST /api/tasks/{id}/complete` | → `{task, next}`. Completa también las subtareas; si se repite, `next` es la siguiente. | `write` |
| `POST /api/tasks/{id}/uncomplete` | → `{task}`. Reabre también la madre si estaba completada. | `write` |

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json")

# Tarea semanal enlazada a una conversación
curl -sS -X POST "$RUSTMAIL_URL/api/tasks" "${H[@]}" \
  -d '{"title":"Revisar pedidos de Marta","due_date":"2026-12-18","due_time":"09:30","repeat":{"freq":"weekly"},"thread_id":"thr_…"}'
# {"task":{"id":"tsk_…","list_id":"tl_…","title":"Revisar pedidos de Marta",…}}

# Pendientes de esta semana y completar una
curl -sS "$RUSTMAIL_URL/api/tasks?completed=false&due_from=2026-12-14&due_to=2026-12-20" -H "Authorization: Bearer $RUSTMAIL_TOKEN" | jq -r '.tasks[] | "\(.due_date)\t\(.title)"'
curl -sS -X POST "$RUSTMAIL_URL/api/tasks/tsk_…/complete" -H "Authorization: Bearer $RUSTMAIL_TOKEN"
# {"task":{…,"completed":true},"next":{…,"due_date":"2026-12-25"}}
```

## Drive

RustMail Drive guarda archivos, carpetas y los Documentos, Hojas de cálculo y Presentaciones de RustMail. Cada elemento tiene un id `drv_…` y un `kind`: `folder`, `file`, `doc`, `sheet` o `slides`. Lo que ocupa cuenta para la cuota del propietario (`GET /api/drive/usage`); al superarla, las subidas responden `413`. Lo borrado pasa 30 días en la papelera. Un enlace (`/d/{token}`) comparte un elemento con la organización o con cualquiera, con contraseña, caducidad y descarga opcionales. Para archivos grandes, la **subida reanudable** (`/api/drive/uploads`) envía el archivo por trozos y sigue tras un corte.

Permisos: tu rol sobre cada elemento (`viewer`, `commenter`, `editor`, `owner`) se suma al alcance de la clave. Lo que no puedes ver responde `404`; lo que ves pero no puedes cambiar, `403`.

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `GET /api/drive/items?parent=` | `{folder, path, items}`. Sin `parent`, la raíz de «Mi unidad». | `read` |
| `GET /api/drive/shared`, `/recent`, `/starred`, `/trash` | `{items}`: compartido contigo, recientes (100), destacados y papelera. | `read` |
| `GET /api/drive/search?q=&type=&owner=&after=&before=&limit=` | `{items}`. `type`: `folder`, `image`, `pdf`, `video`, `audio`, `text`, `doc`, `sheet`, `slides`, `archive`; `owner`: `me`, `others` o una dirección; `limit` de 1 a 500 (100 por defecto). | `read` |
| `GET /api/drive/usage` | `{usage: {used, quota, trash, files}}` (`quota: null` = sin límite). | `read` |
| `GET /api/drive/people?q=` | `{people: [{kind: "user" \| "group", name, email}]}` para autocompletar al compartir. | `read` |
| `GET /api/drive/items/{id}?text=1` | `{item, path, text?, text_truncated?, link?}`. `text` solo en archivos de texto de hasta 256 KB; `link` solo si puedes editar. | `read` |
| `PATCH /api/drive/items/{id}` | `{name?, parent_id? ("root" = raíz), starred?, description?}` → `{item}`. | `write` |
| `POST /api/drive/items/{id}/trash`, `…/restore` | A la papelera; restaurar (solo el propietario) → `{item}`. | `write` |
| `DELETE /api/drive/items/{id}` | Borrar para siempre (solo el propietario). | `write` |
| `POST /api/drive/trash/empty` | Vaciar la papelera → `{ok, deleted}`. | `write` |
| `POST /api/drive/items/{id}/copy` | `{parent_id?, name?}` (cuerpo opcional: sin cuerpo, vacío o `{}` usa las opciones por defecto) → `{item}`. | `write` |
| `POST /api/drive/items/actions` | `{ids (1–500), action, parent_id?}` → `{ok, done, errors: [{id, error}]}`. `action`: `star`, `unstar`, `trash`, `restore`, `delete_forever`, `move`, `copy`. | `write` |
| `POST /api/drive/folders` | `{name, parent_id?}` → `{item}`. | `write` |
| `GET /api/drive/items/{id}/versions`, `…/activity` | `{versions: [{version, size, mime, created_at, created_by_name}]}`; `{activity: [{action, detail, at, user_name, user_email}]}` (las 50 últimas). | `read` |
| `GET /api/drive/items/{id}/content?download=1&version=` | El archivo. Admite `Range` (`206`, `416`) e `If-None-Match` (`304`). Sin `download`, vista previa de los tipos seguros. | `read` |
| `PUT /api/drive/items/{id}/content?expected_version=` | Cuerpo = bytes del archivo, `Content-Type` = su tipo → `{item}` con versión nueva. `409` si `expected_version` ya no es la actual. | `write` |
| `POST /api/drive/files?parent_id=` | `multipart/form-data` con uno o varios archivos → `{items}`. | `write` |
| `POST /api/drive/files/base64` | `{name, data, mime?, parent_id?}` (como mucho 10 MB) → `{item}`. | `write` |
| `POST /api/drive/uploads` | `{name, size, mime?, parent_id?}` → `{upload: {id, received, …}, chunk_size}`. | `write` |
| `PUT /api/drive/uploads/{id}?offset=N` | Bytes del trozo (≤ 64 MiB); `offset` = `received` (si no, `409`) → `{upload}`. | `write` |
| `GET /api/drive/uploads/{id}`, `DELETE …`, `POST …/complete` | Progreso; cancelar; terminar → `{item}` (`409` si faltan bytes). Caduca a las 24 h. | `read` / `write` |
| `GET /api/drive/items/{id}/shares` | `{item, owner, shares, link, link_url, can_manage}`. | `read` |
| `POST /api/drive/items/{id}/shares` | `{email, role}` (`viewer`, `commenter`, `editor`; persona o alias/lista) → `{share}`. | `write` |
| `PATCH`/`DELETE /api/drive/items/{id}/shares/{share_id}` | Cambiar el rol (`{role}`) o quitar el acceso. | `write` |
| `PUT /api/drive/items/{id}/link` | `{audience?: off \| org \| anyone, role?, password? ("" la quita), expires_at? (null la quita), allow_download?}` → `{link, link_url}`. | `write` |
| `POST /api/drive/items/{id}/mail-upload` | Lo copia como adjunto de Redactar → `{upload: {id: "upl_…", …}}` (`413` si supera el máximo por mensaje). | `write` |
| `POST /api/drive/from-mail` | `{message_id, index, parent_id?}`: guarda un adjunto recibido → `{item}`. | `write` |
| `GET /api/drive/public/{token}?item=`, `…/content`, `POST …/unlock` | Lo que usa la página `/d/{token}`: datos, contenido y contraseña (`{password}`, deja una cookie). Errores con `code`: `need_login`, `need_password`, `not_found`, `forbidden`. | pública |
| `GET /api/admin/drive/usage`, `PUT /api/admin/drive/quotas/{user_id}` | Uso por usuario; cuota propia (`{quota_bytes}`, `null` = sin límite) o la de por defecto (`{default: true}`; no se combina con `quota_bytes`). `{}` no cambia nada. | `read` / `admin` |
| `GET`/`PUT /api/admin/drive/storage`, `POST …/storage/test` | Dónde se guarda (`local` o S3), cuota por defecto, versiones y deduplicación; probar la conexión S3. El `PUT` es parcial: `default_quota_bytes` ausente conserva la cuota por defecto; `null` = sin límite. | solo web |

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN")

# Subir un archivo a una carpeta
curl -sS -X POST "$RUSTMAIL_URL/api/drive/files?parent_id=drv_…" "${H[@]}" -F "file=@propuesta.pdf"
# {"items":[{"id":"drv_…","kind":"file","name":"propuesta.pdf","size":182344,…}]}

# Subida reanudable en trozos de 8 MiB
up=$(curl -sS -X POST "$RUSTMAIL_URL/api/drive/uploads" "${H[@]}" -H "Content-Type: application/json" \
  -d "{\"name\":\"demo.mp4\",\"size\":$(stat -f%z demo.mp4),\"mime\":\"video/mp4\"}" | jq -r .upload.id)
split -b 8m demo.mp4 trozo_
offset=0
for f in trozo_*; do
  curl -sS -X PUT "$RUSTMAIL_URL/api/drive/uploads/$up?offset=$offset" "${H[@]}" \
    -H "Content-Type: application/octet-stream" --data-binary "@$f" > /dev/null
  offset=$((offset + $(stat -f%z "$f")))
done
curl -sS -X POST "$RUSTMAIL_URL/api/drive/uploads/$up/complete" "${H[@]}" | jq .item.id
# Tras un corte: GET /api/drive/uploads/$up → upload.received es el offset desde el que seguir.

# Compartir con una persona y crear un enlace de solo lectura, con contraseña y sin descarga
curl -sS -X POST "$RUSTMAIL_URL/api/drive/items/drv_…/shares" "${H[@]}" -H "Content-Type: application/json" \
  -d '{"email":"marta@empresa.com","role":"editor"}'
curl -sS -X PUT "$RUSTMAIL_URL/api/drive/items/drv_…/link" "${H[@]}" -H "Content-Type: application/json" \
  -d '{"audience":"anyone","role":"viewer","password":"naranja-42","allow_download":false}' | jq -r .link_url
# https://correo.empresa.com/d/9f2c4e7a…
```

## Documentos (editores de RustMail)

Los editores de RustMail (Documentos, Hojas de cálculo y Presentaciones) guardan cada archivo como un elemento de Drive (`drv_…`) y comparten una capa común bajo `/api/office`: crear, información, vistas previas, versiones, comentarios y, solo para Documentos, leer y editar el texto en Markdown. Los permisos son los de Drive sobre el archivo: **lector** para leer, **comentarista** para comentar, **editor** para cambiar contenido o versiones. Si no tienes ningún acceso, la respuesta es `404` (no se distingue de «no existe»); si tu rol no basta, `403`. Los cambios hechos por la API se ven al momento en quien tenga el archivo abierto y crean una versión nueva en Drive.

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `POST /api/office/items` | `{kind: "doc" \| "sheet" \| "slides", name?, parent_id?, ydoc?, markdown?, text?, preview?}` → `{item, url}`. `markdown`/`text` (contenido inicial) solo valen para `doc`; `ydoc` es un estado Yjs inicial en base64. Hasta 30 MB. | `write` |
| `GET /api/office/items/{id}/info` | `{item, path: [{id, name}], present: [{id, name, email}], url}`. Lo marca como visto. | `read` |
| `GET /api/office/previews?ids=a,b` | `{previews: {"drv_…": "texto"}}` (hasta 60 ids y 400 caracteres; los que no puedes ver se omiten). | `read` |
| `POST /api/office/items/{id}/flush` | Guarda ya lo pendiente → `{version, item}`. Editor. | `write` |
| `GET /api/office/items/{id}/versions` | `{versions: [{version, size, mime, created_at, created_by_name, name, current}], current, pending}`. | `read` |
| `POST /api/office/items/{id}/versions/name` | `{version?, name}` → `{ok, version}`. Sin `version`, guarda y nombra la actual; `name` vacío quita el nombre (≤ 120). Editor. | `write` |
| `POST /api/office/items/{id}/restore` | `{version}` → `{item, version}`. Restaura como versión nueva; quien lo tenga abierto recarga. Editor. | `write` |
| `GET /api/office/items/{id}/comments` | `{comments: [{id, item_id, parent_id, author_id, author_name, author_email, body, anchor, quote, resolved_at, resolved_by_name, created_at, updated_at}]}`. | `read` |
| `POST /api/office/items/{id}/comments` | `{body (≤ 10 000), anchor?, quote?, parent_id?}` → `{comment, notified, mentioned_without_access}`. Comentarista. | `write` |
| `PATCH`/`DELETE /api/office/items/{id}/comments/{cid}` | `{body?, resolved?, anchor?}` → `{comment}`. El texto solo lo cambia su autor; borrar, su autor o un editor (el comentario raíz borra el hilo). | `write` |
| `GET /api/office/items/{id}/doc?format=markdown\|text` | Solo Documentos: `{item, format, content}`. | `read` |
| `POST /api/office/items/{id}/doc/append` | Solo Documentos: `{markdown}` o `{text}` → `{ok, blocks, version}`. Editor. | `write` |
| `POST /api/office/items/{id}/doc/replace` | Solo Documentos: `{find, replace?, match_case?}` → `{ok, replaced, version}`. Editor. | `write` |
| `GET /api/office/{id}/ws?epoch=` | WebSocket de colaboración (ver abajo). | solo web |

Con sesión web, las menciones `@correo@dominio` en un comentario avisan **por correo, enviado en nombre de quien comenta**, a las personas con acceso al documento (`mention_emails: "sent"`, `notified: [...]`); las que no lo tienen vuelven en `mentioned_without_access`. **Con una clave de API el comentario se guarda pero las menciones no envían ningún correo** (`mention_emails: "skipped"`, `notified: []`), para que una automatización o una clave filtrada no pueda mandar correo en nombre de su dueño; `mentioned_without_access` se calcula igual.

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json")

# Crear un documento desde Markdown y añadirle un apartado
id=$(curl -sS -X POST "$RUSTMAIL_URL/api/office/items" "${H[@]}" \
  -d '{"kind":"doc","name":"Acta de la reunión","markdown":"# Acta\n\n- Asistentes: Marta, Luis"}' | jq -r .item.id)
curl -sS -X POST "$RUSTMAIL_URL/api/office/items/$id/doc/append" "${H[@]}" \
  -d '{"markdown":"## Acuerdos\n\n1. Enviar el presupuesto el lunes"}'
# {"ok":true,"blocks":2,"version":3}

# Leerlo como Markdown
curl -sS "$RUSTMAIL_URL/api/office/items/$id/doc?format=markdown" -H "Authorization: Bearer $RUSTMAIL_TOKEN" | jq -r .content
```

### Tiempo real (WebSocket)

`GET /api/office/{id}/ws?epoch=…` abre la edición en vivo de un documento, una hoja o una presentación. Es **solo web**: con una clave de API el servidor responde `403 {"error":"Esto solo se puede hacer desde la web, no con una clave de API"}` antes de abrir nada. Basta con ser lector; los cambios que envíe un lector se descartan y se le avisa una vez.

- **Formato**: mensajes binarios lib0 compatibles con `y-protocols`: `0` sync (`0` paso 1, `1` paso 2, `2` actualización), `1` awareness (cursores y presencia), `2` permiso denegado, `3` pedir awareness y `100` control (una cadena JSON). Hasta 16 MB por mensaje.
- **Al conectar**, el servidor envía el control `hello` (`{t, epoch, version, role, user: {id, name, email}}`), su paso 1 de sync y el awareness de los demás.
- **Controles del servidor**: `saved {at}` (tu cambio ya está en el diario), `version {version}` (se guardó una versión), `reset {epoch, version}` (se restauró una versión: descarta tu copia y recarga), `comments` (cambiaron los comentarios), `meta` (cambió el nombre, la estrella…), `role {role}` (cambió tu permiso), `pong`.
- **Controles del cliente**: `preview {text}` (texto de la miniatura, editores), `meta` y `ping`.
- **`epoch`**: pasa la época de tu copia local. Si no coincide (se restauró una versión mientras estabas fuera), el servidor envía `reset` y cierra.
- El acceso se revisa cada 20 s: si te quitan el permiso, recibes un mensaje de permiso denegado y se cierra la conexión.

## Hojas de cálculo

Libros de Hojas de cálculo (`kind: "sheet"`). Los rangos usan notación A1 con hoja opcional (`A1:C10`, `'Hoja 1'!B2:D5`, `A:C`). Una celda que empieza por `=` es una fórmula en sintaxis inglesa (`=SUM(B2:B9)`); `null` o `""` borran la celda. Hasta 50 000 celdas por lectura o escritura. Las rutas de IA no escriben en el libro: devuelven la propuesta y gastan el cupo de IA (errores `409`, `422`, `429`, `502` como en [IA](#ia)).

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `POST /api/sheets/items` | `{title, sheets?: [{name, rows}], rows?, parent_id?, header? (true)}` → `{item, url, sheets: [{id, name, rows, cols}]}`. `rows` es un atajo para una sola hoja; hasta 50 hojas. | `write` |
| `GET /api/sheets/items/{id}` | `{item, url, sheets}`. | `read` |
| `GET /api/sheets/items/{id}/range?range=&max_cells=` | `{sheet, range, values, formulas?, truncated, item: {id, name, version}, url, sheets}`. Sin `range`, el área usada de la primera hoja; `max_cells` 1–50 000 (5000). `formulas` solo si hay alguna. | `read` |
| `PUT /api/sheets/items/{id}/range` | `{range, values: [[…]]}` → `{ok, updated: {sheet, range, cells}, url}`. Escribe desde la esquina del rango. Editor. | `write` |
| `POST /api/sheets/items/{id}/append` | `{sheet?, values}` → `{ok, appended: {sheet, range, rows}, url}`. Tras la última fila con datos. Editor. | `write` |
| `POST /api/sheets/ai/formula` | `{request, table?, cell?, sheet?}` → `{formula, explanation}`. | `write` |
| `POST /api/sheets/ai/analyze` | `{table, request?, sheet?}` → `{summary}`. | `write` |
| `POST /api/sheets/ai/fill` | `{table, column, rows: [3, 4…] (≤ 200), instructions?}` → `{values: [{row, value}]}`. `502` si no propone nada. | `write` |

```sh
# Crear un libro con datos y añadir una fila
id=$(curl -sS -X POST "$RUSTMAIL_URL/api/sheets/items" "${H[@]}" \
  -d '{"title":"Ventas diciembre","rows":[["Producto","Importe"],["Lápiz",1.5],["Total","=SUM(B2:B2)"]]}' | jq -r .item.id)
curl -sS -X POST "$RUSTMAIL_URL/api/sheets/items/$id/append" "${H[@]}" -d '{"values":[["Goma",0.8]]}'
# {"ok":true,"appended":{"sheet":"Hoja 1","range":"'Hoja 1'!A4:B4","rows":1},"url":"/sheets/drv_…"}

curl -sS -G "$RUSTMAIL_URL/api/sheets/items/$id/range" --data-urlencode "range=A1:B10" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" | jq .values
```

## Presentaciones

Presentaciones (`kind: "slides"`): crear desde un esbozo, leer el esquema, añadir diapositivas, usar imágenes de Drive y ayudas de IA. Diseños (`layout`): `title`, `title-body`, `two-columns`, `section`, `title-only`, `blank`, `image-caption`.

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `POST /api/slides/items` | `{title, subtitle?, slides?: [{title?, bullets?, notes?, layout?, subtitle?}], parent_id?, size?: "16:9" \| "4:3"}` → `{item, url, slides}` (número de diapositivas, con la portada). Hasta 100 diapositivas. | `write` |
| `GET /api/slides/items/{id}/outline?notes=0` | `{item, url, outline: {size, theme, slides: [{index, id, layout, section, skipped, title, text, notes}]}, text}`. `notes=0` quita las notas del texto. | `read` |
| `POST /api/slides/items/{id}/slides` | Un punto del esbozo más `position?` (1 = primera; por defecto al final) → `{ok, index, slide_id, version, url}`. Editor. | `write` |
| `POST /api/slides/{deck}/assets` | `{item_id}` (imagen de Drive que puedas ver) → `{src: "asset:drv_…", item}`. Editor de la presentación. | `write` |
| `GET /api/slides/{deck}/assets/{item}` | La imagen (binario, con `ETag`; `304` con `If-None-Match`), para quien pueda ver la presentación. | `read` |
| `POST /api/slides/ai/outline` | `{topic?, document_id?, text?, slides? (3–20, 8), audience?}` → `{outline: {title, subtitle, slides: [{title, bullets, notes, layout}]}}`. Con `document_id` usa un documento, una presentación o un archivo de texto de Drive. No crea nada. | `write` |
| `POST /api/slides/ai/improve` | `{blocks: [{role?, text}] (1–20), instruction?, deck_title?}` → `{blocks: ["…"]}` (mismos bloques, mismo orden). | `write` |
| `POST /api/slides/ai/notes` | `{slide_text, deck_title?, context?}` → `{notes}`. | `write` |

```sh
# Esbozo con IA → presentación
outline=$(curl -sS -X POST "$RUSTMAIL_URL/api/slides/ai/outline" "${H[@]}" \
  -d '{"topic":"Plan comercial 2027","slides":6,"audience":"Dirección"}' | jq .outline)
curl -sS -X POST "$RUSTMAIL_URL/api/slides/items" "${H[@]}" -d "$outline" | jq -r .url
# /slides/drv_…
```

## Bóveda y PGP

La **Bóveda** guarda tu correo cifrado con tu propia clave OpenPGP. La clave se genera y se desbloquea **en el navegador**: el servidor solo recibe la clave pública y material ya cifrado (la privada cifrada con una clave aleatoria K, y K envuelta con tu contraseña y con la frase de recuperación). Nunca ve la clave privada, K ni la frase. Con la Bóveda activa, el correo nuevo se guarda cifrado; el antiguo se **migra** por tandas (el navegador lo descarga, lo cifra y lo sube). Con la misma clave puedes enviar correo cifrado de extremo a extremo (PGP/MIME) a quien tenga clave, y publicar la tuya en el **directorio de claves web** (WKD) de tu dominio.

Las rutas que crean, leen o cambian la clave (incluidas las opciones de publicación en WKD y Autocrypt), y las de activar o desactivar la Bóveda, son **solo web**: el servidor las rechaza con una clave de API (`403`) antes de llegar a la ruta. Las de migrar, enviar y gestionar las claves de contactos sí admiten claves de API, aunque en la práctica necesitan la clave privada desbloqueada, así que las usa la web.

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `GET /api/vault/status` | `{policy: {allow_vault, allow_pgp}, key: {fingerprint, public_key, created_at, expires_at, has_recovery, password_stale, publish_wkd, attach_key} \| null, vault: {enabled, since}, counts: {plain, vault}, wkd: {hash, domain}}`. | `read` |
| `PUT /api/vault/key` | `{public_key, secret_blob, password_wrap, recovery_wrap?, current_password}` → `{fingerprint, expires_at}`. La pública debe incluir tu dirección. Cambiar a otra huella con correo ya cifrado es `409`. | solo web |
| `DELETE /api/vault/key` | `{current_password}`. `409` si la Bóveda está activa o queda correo cifrado. | solo web |
| `GET /api/vault/key/secret` | `{secret_blob, password_wrap, recovery_wrap, password_stale}` (opacos), para desbloquear en el navegador. | solo web |
| `PUT /api/vault/key/public` | `{public_key, secret_blob}` → `{fingerprint, expires_at}`: renovar la caducidad (misma huella). | solo web |
| `PUT /api/vault/key/recovery` | `{recovery_wrap}`: nueva frase de recuperación. | solo web |
| `PUT /api/vault/key/password-wrap` | `{password_wrap, current_password}`: tras recuperar con la frase (p. ej. si un administrador restableció tu contraseña). | solo web |
| `PATCH /api/vault/key/options` | `{publish_wkd?, attach_key?}`: publicar en WKD y adjuntar la clave (Autocrypt) al enviar. | solo web |
| `POST /api/vault/enable`, `POST /api/vault/disable` | Activar (exige clave y frase guardada; borra lo que la IA dedujo del correo) o desactivar la Bóveda. | solo web |
| `GET /api/vault/migration?direction=to\|from&limit=20` | `{messages: [{id, size, thread_id, folder}], remaining}`: siguiente tanda por cifrar (`to`) o descifrar (`from`), 1–100. | `read` |
| `GET /api/vault/messages/{id}/raw` | El MIME guardado: `application/pgp-encrypted` (cifrado) o `message/rfc822` (en claro); cabecera `X-RustMail-Vault: 1\|0`. | `read` |
| `POST /api/vault/messages/{id}/encrypt` | `{data, meta}` (base64 del mensaje OpenPGP y del sobre cifrado) → `{ok, already?}`. Borra el texto en claro, el índice y lo deducido. Exige la Bóveda activa. | `write` |
| `POST /api/vault/messages/{id}/decrypt` | `{raw}` (base64 del MIME en claro) → `{ok, already?}`. Exige la Bóveda desactivada. | `write` |
| `POST /api/vault/migration/finish` | Compacta el índice de búsqueda cuando ya no queda nada en claro (`409` si queda). | `write` |
| `POST /api/vault/send` | `{raw, bcc?, sent_copy, sent_meta, reply_to_message_id?}` (base64; MIME PGP/MIME ya cifrado, sin cabecera `Bcc`, con `Message-ID`; copia de Enviados cifrada con tu clave) → `{message_id, thread_id, external}`. | `write` |
| `GET /api/vault/contacts` | `{contacts: [{email, fingerprint, public_key, source, verified, expires_at, updated_at}]}`. `source`: `manual`, `wkd` o `autocrypt`. | `read` |
| `PUT /api/vault/contacts` | `{email, public_key, verified?}` → `{email, fingerprint, expires_at}`. La clave debe incluir la dirección. | `write` |
| `PATCH`/`DELETE /api/vault/contacts/{email}` | Verificar (`{verified, fingerprint?}`: la huella comprobada debe coincidir) u olvidar una clave. | `write` |
| `POST /api/vault/lookup` | `{emails (≤ 100), wkd?}` → `{keys: {"<dirección>": {fingerprint, public_key, source, verified, expires_at}}}`: contactos, usuarios de la organización (`org`) y, con `wkd: true`, el WKD de dominios externos. | `write` |
| `GET /api/admin/vault` | `{policy, users: [{id, email, name, disabled, has_key, fingerprint, expires_at, vault_enabled, vault_since, password_stale, has_recovery, publish_wkd}], dns: [{domain, records, check_url}]}`. | `read` (administrador) |
| `PUT /api/admin/vault/policy` | `{allow_vault?, allow_pgp?}` → `{policy}`. Cambio parcial: un campo ausente conserva su valor. | `admin` |

Errores propios: `403` si la organización no permite la Bóveda u OpenPGP, `404 {"error":"No tienes clave de cifrado"}` si aún no tienes clave, `400` si la contraseña no es correcta o el contenido no es OpenPGP válido. Los cuerpos de `encrypt`, `decrypt` y `send` admiten hasta dos veces el tamaño máximo de mensaje en base64.

```sh
# Estado de tu clave y de la Bóveda
curl -sS "$RUSTMAIL_URL/api/vault/status" -H "Authorization: Bearer $RUSTMAIL_TOKEN" | jq '{key: .key.fingerprint, vault: .vault, counts: .counts}'

# ¿Quién de estos destinatarios tiene clave? (también busca por WKD fuera de la organización)
curl -sS -X POST "$RUSTMAIL_URL/api/vault/lookup" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{"emails":["marta@cliente.example","luis@empresa.com"],"wkd":true}' | jq '.keys | keys'
```

### Directorio de claves web (WKD)

RustMail publica las claves de los usuarios que activan `publish_wkd` (si no han caducado y la organización permite OpenPGP) para que cualquier cliente OpenPGP las encuentre a partir de la dirección. Son rutas **públicas**, fuera de `/api`, con `Access-Control-Allow-Origin: *` y caché de una hora. `<hash>` es el z-base-32 del SHA-1 de la parte local en minúsculas (lo devuelve `GET /api/vault/status` en `wkd.hash`); `?l=` (parte local) es opcional y, si llega, debe corresponder al hash.

| Ruta | Respuesta |
| --- | --- |
| `GET /.well-known/openpgpkey/hu/{hash}?l=` | Método directo (el dominio sale de `Host`; `X-Forwarded-Host` solo cuenta si llega de un proxy de confianza, `RUSTMAIL_TRUSTED_PROXIES`): la clave en binario (`application/octet-stream`) o `404` en texto plano. |
| `GET /.well-known/openpgpkey/policy` | Archivo de política del dominio de `Host` (`404` si no es un dominio de este servidor). |
| `GET /.well-known/openpgpkey/{domain}/hu/{hash}?l=` | Método avanzado, servido en `https://openpgpkey.<dominio>/…`. Necesita el CNAME `openpgpkey.<dominio>` que lista `GET /api/admin/vault`. |
| `GET /.well-known/openpgpkey/{domain}/policy` | Política del método avanzado. |

```sh
# Comprobar que la clave de ana@empresa.com se publica (método avanzado)
curl -sS -o ana.pgp -w '%{http_code}\n' \
  "https://openpgpkey.empresa.com/.well-known/openpgpkey/empresa.com/hu/$(curl -sS "$RUSTMAIL_URL/api/vault/status" -H "Authorization: Bearer $RUSTMAIL_TOKEN" | jq -r .wkd.hash)?l=ana"
gpg --show-keys ana.pgp
```

## Seguridad de cuenta

La verificación en dos pasos (app de autenticación, llaves de acceso y códigos de recuperación), las sesiones abiertas y la política de la organización están bajo `/api/auth/mfa/*`, `/api/auth/passkey/*`, `/api/account/security*`, `/api/account/sessions*` y `/api/admin/security*`. Todo es **solo web**: con una clave de API la respuesta es `403 {"error":"Esto solo se puede hacer desde la web, no con una clave de API"}`. Así, una clave filtrada no puede quitar el segundo factor de su dueño, registrar una llave de acceso propia, cerrarle las sesiones ni relajar la política de la organización. Ver [Seguridad](seguridad.md).

Si la organización exige la verificación en dos pasos y a un usuario se le acabó el periodo de gracia, su sesión solo puede usar `/api/auth/*`, `/api/account/security*` y `/api/account/sessions*`; el resto responde `403 {"error":"Tu organización exige la verificación en dos pasos. Actívala en Configuración de la cuenta → Seguridad para continuar."}`. Las claves de API no se ven afectadas.

### Iniciar sesión con segundo paso

Con la verificación activada (y desde un navegador que no es de confianza), `POST /api/auth/login` no abre la sesión: responde `200` con `{"mfa_required": true, "methods": ["totp", "passkey", "recovery"], "expires_in": 300}` y deja la cookie `opl` (HttpOnly, ruta `/api/auth`) que identifica el inicio de sesión pendiente. Cuando la sesión se abre, la respuesta es `{"user": {…}, "security": {"mfa_enabled", "enrolment": {"required", "deadline", "blocked"}}}` con `Set-Cookie: sid=…`.

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `POST /api/auth/mfa/totp` | `{code, remember?}` → `{user, security}` y cookie `sid`. `remember: true` = «No volver a preguntar en este dispositivo» 30 días (cookie `otd`). | pública (cookie `opl`) |
| `POST /api/auth/mfa/recovery` | `{code, remember?}` → `{user, security, recovery_remaining}`. Gasta el código. | pública (cookie `opl`) |
| `POST /api/auth/mfa/passkey/start` | → `{options}` para `navigator.credentials.get()`. | pública (cookie `opl`) |
| `POST /api/auth/mfa/passkey/finish` | `{credential, remember?}` → `{user, security}`. | pública (cookie `opl`) |
| `POST /api/auth/passkey/start` | Entrar solo con llave de acceso: → `{token, options}` (el navegador descubre la llave). | pública |
| `POST /api/auth/passkey/finish` | `{token, credential}` → `{user, security}`. Sin segundo paso: la llave ya lo es. | pública |

El inicio de sesión pendiente caduca a los 5 minutos o tras 5 intentos (`401 {"error":"La verificación ha caducado. Vuelve a introducir tu contraseña."}`); un código erróneo es `401`, y 10 fallos por cuenta o 50 por IP en 15 minutos dan `429`. `credential` y `options` son los objetos WebAuthn del navegador serializados en JSON (binarios en base64url). Las llaves de acceso necesitan que la URL pública del servidor tenga nombre de dominio; si no, `400`.

```sh
# Contraseña y segundo paso con la app de autenticación, guardando las cookies
curl -sS -c cookies.txt -b cookies.txt -X POST "$RUSTMAIL_URL/api/auth/login" \
  -H "Content-Type: application/json" -d '{"email":"ana@empresa.com","password":"…"}'
# {"mfa_required":true,"methods":["totp","recovery"],"expires_in":300}
curl -sS -c cookies.txt -b cookies.txt -X POST "$RUSTMAIL_URL/api/auth/mfa/totp" \
  -H "Content-Type: application/json" -d '{"code":"492871"}'
# {"user":{"id":"usr_…","email":"ana@empresa.com",…},"security":{"mfa_enabled":true,"enrolment":{…}}}
```

Para scripts, mejor una clave de API: no pasa por la contraseña ni por el segundo paso.

### Mi cuenta → Seguridad

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `GET /api/account/security` | `{mfa_enabled, totp: {enabled, enabled_at}, recovery: {remaining, generated_at}, passkeys: [{id, name, created_at, last_used_at}], trusted_devices, enrolment, passkeys_supported, events}`. `events`: los 15 últimos `{kind, ip, user_agent, created_at, by_admin}`. | solo web |
| `POST /api/account/security/totp/start` | → `{secret, uri, qr_svg}` (secreto pendiente 15 minutos). `409` si ya está activada. | solo web |
| `POST /api/account/security/totp/confirm` | `{code}` → `{ok, recovery_codes}`. Los 10 códigos llegan solo si es el primer factor (si no, `null`). Código erróneo: `400`. | solo web |
| `POST /api/account/security/totp/disable` | `{password}` → `{ok}`. Si no queda otro factor, se desactiva la verificación y se avisa por correo. | solo web |
| `POST /api/account/security/recovery-codes` | `{password}` → `{recovery_codes}`: 10 nuevos (`xxxxx-xxxxx`), invalidan los anteriores y solo se muestran esta vez. | solo web |
| `POST /api/account/security/passkeys/register/start` | → `{token, options}` para `navigator.credentials.create()`. Hasta 20 llaves. | solo web |
| `POST /api/account/security/passkeys/register/finish` | `{token, name (1–60), credential}` → `{passkey, recovery_codes}`. `409` si la llave ya estaba. | solo web |
| `PATCH`/`DELETE /api/account/security/passkeys/{id}` | Renombrar (`{name}`) o quitar (`pk_…`). | solo web |
| `DELETE /api/account/security/trusted-devices` | → `{ok, revoked}`: todos los navegadores vuelven a pedir el segundo paso. | solo web |
| `GET /api/account/sessions` | `{sessions: [{id, current, created_at, last_seen_at, ip, browser, os, method}]}`. `method`: `password`, `password+trusted`, `totp`, `recovery`, `password+passkey` o `passkey`. | solo web |
| `DELETE /api/account/sessions/{id}` | Cierra una sesión (`id` de 16 caracteres hexadecimales). Para cerrar todas menos la actual, `POST /api/account/sessions/revoke-others`. | solo web |

### Administración (solo web, administradores)

| Ruta | Cuerpo → respuesta |
| --- | --- |
| `GET /api/admin/security` | `{policy: {require_mfa, grace_days, enabled_at}, users: [{id, mfa_enabled, totp, passkeys, recovery_remaining}]}`. |
| `PUT /api/admin/security/policy` | `{require_mfa?, grace_days? (0–90)}` → `{policy}`. Cambio parcial: un campo ausente conserva su valor. |
| `POST /api/admin/security/users/{id}/reset` | Quita todos los factores de un usuario (p. ej. ha perdido el móvil) y se le avisa por correo. `404` si no existe o está desactivado. |

```sh
# Con una clave de API, nada de esto funciona:
curl -sS "$RUSTMAIL_URL/api/account/security" -H "Authorization: Bearer $RUSTMAIL_TOKEN"
# {"error":"Esto solo se puede hacer desde la web, no con una clave de API"}
```

## Límites de envío

La organización limita los destinatarios por mensaje (Para + CC + CCO), el tiempo mínimo entre dos envíos del mismo usuario y los destinatarios por usuario en 24 horas (ventana deslizante). Se aplican a todo lo que sale de una cuenta: web, API, MCP, CLI, invitaciones del calendario y envíos programados. Más destinatarios que el máximo por mensaje es `400` (hay que cambiar el mensaje). El tiempo mínimo entre envíos y el cupo diario son límites de ritmo: `429 Too Many Requests` con la cabecera `Retry-After` (segundos hasta poder enviar) y un mensaje que dice cuándo se podrá volver a enviar, por ejemplo «Has alcanzado el límite diario de envío de tu organización (1000 destinatarios en 24 horas; llevas 998). Podrás enviar de nuevo dentro de 3 h 5 min.». Si un solo mensaje tiene más destinatarios que todo el cupo diario, el `429` llega sin `Retry-After` (esperar no basta). Pasa igual en `POST /api/mail/send` y en `POST /api/mail/drafts/{id}/send` con retraso 0; un envío con retraso o programado que choca con el límite al salir vuelve a Borradores con `last_error`.

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `GET /api/mail/send-limits` | `{limits: {max_recipients, min_interval_secs, daily_recipients}, used_24h}`. | `read` |
| `GET /api/admin/security/send-limits` | `{limits, defaults, caps}`. Por defecto 100 por mensaje, sin intervalo y 1000 al día; topes 1000, 3600 s y 100 000. Es la única ruta de `/api/admin/security` que admite clave de API (solo lectura; los límites no son secretos y cada usuario ve los suyos en `/api/mail/send-limits`). | `read` (administradores) |
| `PUT /api/admin/security/send-limits` | `{max_recipients? (1–1000), min_interval_secs? (0–3600; 0 = sin límite), daily_recipients? (0–100 000; 0 = sin límite)}` → `{limits}`. Cambio parcial: un campo ausente conserva su valor; el cupo diario no puede ser menor que los destinatarios por mensaje (`400`). Solo web, como el resto de la política de seguridad: una clave filtrada no debe poder relajar las defensas contra el abuso. | solo web (administradores) |

```sh
# ¿Cuánto me queda hoy antes de lanzar un envío masivo?
curl -sS "$RUSTMAIL_URL/api/mail/send-limits" -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  | jq '.limits.daily_recipients - .used_24h'
```

## Privacidad

RustMail quita los rastreadores del correo, limpia los enlaces y carga las imágenes remotas a través de su propio proxy, para que el remitente no vea tu IP ni cuándo abres el mensaje. Las URL del proxy (`/api/mail/proxy?u=…&sig=…`) las genera RustMail dentro del HTML de cada mensaje y van firmadas para tu buzón: no se pueden fabricar ni sirven a otro usuario.

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `GET /api/mail/messages/{id}/body?images=show` | `{html_body, privacy: {trackers, tracker_domains, remote_images, images_blocked, links_cleaned, mode, sender_allowed, can_show}}`. `images=show` carga las imágenes en modo `ask`. `html_body` y `privacy` son `null` si el mensaje solo tiene texto. | `read` |
| `GET /api/mail/proxy?u=&sig=` | La imagen (solo http/https a IP públicas, hasta 10 MB, sin SVG). `400` si faltan `u` o `sig`, `403` con firma no válida, `413` demasiado grande, `415` no es una imagen, `502` no se pudo descargar. | `read` |
| `GET /api/mail/privacy` | `{remote_images, confirm_links, allowed_senders}`. `remote_images`: `proxy` (por defecto), `ask` o `never`. | `read` |
| `PUT /api/mail/privacy` | Cambio parcial `{remote_images?, confirm_links?}` → lo mismo que el `GET`. | `write` |
| `POST /api/mail/privacy/senders` | `{address}`: sus imágenes se cargan siempre → preferencias. | `write` |
| `DELETE /api/mail/privacy/senders/{address}` | Quitar un remitente de confianza (`404` si no estaba) → preferencias. | `write` |
| `GET /api/admin/privacy` | `{ip_retention_days, allowed_days, security_contact, security_contact_default, hsts, proxy_private_allowed}`. | `read` (administradores) |
| `PUT /api/admin/privacy` | `{ip_retention_days? (0, 7, 30 o 90), security_contact? ("" = el predeterminado)}`. Un plazo nuevo se aplica al momento. | `admin` |
| `POST /api/admin/privacy/cleanup` | Borra ya las IP más antiguas que el plazo → `{cleaned: {messages, sessions, security_events, jobs}}`. | `admin` |
| `GET /.well-known/security.txt` | Texto plano (RFC 9116) con `Contact`, `Expires`, `Preferred-Languages` y `Canonical`. | pública |

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json")

# Bloquear las imágenes remotas hasta pulsar «Mostrar imágenes», salvo un remitente de confianza
curl -sS -X PUT "$RUSTMAIL_URL/api/mail/privacy" "${H[@]}" -d '{"remote_images":"ask"}'
curl -sS -X POST "$RUSTMAIL_URL/api/mail/privacy/senders" "${H[@]}" -d '{"address":"boletin@tienda.example"}'
# {"remote_images":"ask","confirm_links":false,"allowed_senders":["boletin@tienda.example"]}

# Cuántos rastreadores llevaba un mensaje
curl -sS "$RUSTMAIL_URL/api/mail/messages/msg_…/body" -H "Authorization: Bearer $RUSTMAIL_TOKEN" | jq .privacy
```

## Correo protegido y alias

**Correo protegido.** Un borrador puede llevar caducidad (todas las copias dentro de RustMail se vacían al vencer) y una copia protegida con contraseña para los destinatarios externos, que reciben un aviso con un enlace `/p/{token}`. El cifrado ocurre en el navegador (PBKDF2-HMAC-SHA256 con al menos 600 000 iteraciones, HKDF y AES-256-GCM): el servidor nunca ve la contraseña ni el contenido. Las tres rutas `/api/protected/{token}*` son las que usa esa página pública: no llevan sesión ni clave, responden con `Cache-Control: no-store` y limitan los intentos (5 fallos seguidos bloquean el enlace 15 minutos, 20 lo bloquean para siempre y una IP no puede fallar más de 30 veces por hora). Ver [Correo protegido](correo.md#correo-protegido-con-contraseña).

**Alias aleatorios** («Ocultar mi correo»): direcciones del tipo `nube.parque.42@empresa.com` que entregan en tu buzón, con nota, contadores y la opción de desactivarlas (`reject` responde «no existe»; `drop` acepta y descarta). Se puede responder y escribir desde ellas. En las rutas `{id}` vale el id (`hal_…`) o la dirección.

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `GET /api/mail/drafts/{id}/security` | `{expires_in, protected, hint, link_expires_in, external}`. `external` = destinatarios que recibirían el aviso. | `read` |
| `PUT /api/mail/drafts/{id}/security` | `{expires_in? (300 s – 366 días), protection?: {salt, iterations, iv, verifier, hint?, expires_in? (1 h – 28 días; 7 días por defecto), ciphertext}}` → lo mismo que el `GET`. Sustituye lo anterior; sin ninguno de los dos, lo quita. `400` si el borrador ya está en camino. | `write` |
| `GET /api/mail/threads/{id}/security` | `{messages: {"msg_…": {alias?, expires_at?, expired?, protected?: {id, status, expires_at, hint, created_at, recipients: [{address, opened_at, open_count, failures, locked}], replies}, protected_reply?}}}`. | `read` |
| `POST /api/mail/protected/{id}/revoke` | Borra la copia cifrada y las respuestas → `{ok, status: "revoked"}`. | `write` |
| `GET /api/mail/protected/{id}/replies` | `{salt, iterations, replies: [{id, from, iv, ciphertext, created_at}]}` para descifrarlas con la contraseña. | `read` |
| `GET /api/protected/{token}` | `{status, locked_until, sender: {name, email}, recipient, hint, expires_at, salt, iterations}`. `status`: `active`, `locked`, `expired` o `revoked`. | pública |
| `POST /api/protected/{token}/unlock` | `{auth}` (clave de acceso, base64 de 32 bytes) → `{iv, ciphertext, expires_at, sender, recipient, owner, replies}`. `403 {error, remaining}` contraseña incorrecta, `410 {error, status}` caducado o revocado, `429 {error, locked_until}` bloqueado. | pública |
| `POST /api/protected/{token}/reply` | `{auth, iv, ciphertext}` (≤ 1 MB, 20 por enlace) → `{id, created_at}`. | pública |
| `GET /api/mail/hidden-aliases` | `{aliases: [{id, address, note, enabled, on_disabled, received, blocked, last_used_at, created_at}], settings: {enabled, max_per_user, domain}}`. | `read` |
| `POST /api/mail/hidden-aliases` | `{note?}` (cuerpo opcional) → `{alias}`. `403` si la organización no lo permite o llegaste al máximo; `400`/`422` si el cuerpo no es válido. | `write` |
| `PATCH`/`DELETE /api/mail/hidden-aliases/{id}` | `{note?, enabled?, on_disabled?: "reject" \| "drop"}` → `{alias}`, o borrar. | `write` |
| `GET /api/mail/hidden-aliases/for-message/{id}` | `{alias: {id, address, note, enabled, deleted} \| null}`: el alias por el que llegó un mensaje. | `read` |
| `GET /api/admin/hidden-aliases` | `{settings: {enabled, max_per_user, domain}, domains, total}`. | `read` (administradores) |
| `PUT /api/admin/hidden-aliases` | `{enabled?, max_per_user? (0–1000), domain?}`: cambio parcial (lo que falte se conserva); `domain: null` vuelve al dominio de cada usuario. | `admin` |

```sh
H=(-H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json")

# Alias para una tienda y, más tarde, desactivarlo descartando lo que llegue
curl -sS -X POST "$RUSTMAIL_URL/api/mail/hidden-aliases" "${H[@]}" -d '{"note":"tienda de muebles"}' | jq -r .alias.address
# nube.parque.42@empresa.com
curl -sS -X PATCH "$RUSTMAIL_URL/api/mail/hidden-aliases/nube.parque.42@empresa.com" "${H[@]}" \
  -d '{"enabled":false,"on_disabled":"drop"}'

# ¿Abrió Marta el mensaje protegido? Y revocarlo
curl -sS "$RUSTMAIL_URL/api/mail/threads/thr_…/security" -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  | jq '.messages[] | .protected? | select(.) | {id, status, recipients}'
curl -sS -X POST "$RUSTMAIL_URL/api/mail/protected/pm_…/revoke" -H "Authorization: Bearer $RUSTMAIL_TOKEN"
# {"ok":true,"status":"revoked"}
```

## Envío directo

Con el envío directo, RustMail entrega el correo saliente desde tu propio servidor (puerto 25, con sus propias claves DKIM), en lugar de pasarlo a un servidor de envío externo. Todo está bajo `/api/admin/sending` y es **solo para administradores**: las consultas (`GET`) aceptan una clave `read` cuyo dueño sea administrador; los cambios, una clave `admin`. Ver [Envío de correo](envio-de-correo.md#entrega-directa-desde-tu-servidor).

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `GET /api/admin/sending` | `{role, mode, settings, pause, counts: {pending, deferred, sent_24h, bounced_7d}, hostname, warmup, submission}`. `mode`: `relay` (servidor de envío externo) o `direct`. | `read` |
| `PUT /api/admin/sending` | `{mode?, settings?}` → el mismo estado. `settings` es parcial: solo cambian los campos enviados. Pasar a `direct` crea las claves DKIM que falten y empieza el calentamiento. `settings`: `ehlo_name`, `ip_family`, `bind_ipv4`, `bind_ipv6`, `public_ip`, `per_destination`, `concurrency`, límites por remitente y dominio (`sender_hour`, `sender_day`, `domain_hour`, `domain_day`), `warmup`, `spike_10min`, `max_age_hours`, `delay_notice_hours`. | `admin` |
| `POST /api/admin/sending/pause`, `POST /api/admin/sending/resume` | `{reason?}` → pausa o reanuda la entrega directa (lo nuevo espera en la cola). | `admin` |
| `GET /api/admin/sending/readiness?probe=0&domain=` | «¿Puede este servidor enviar correo?»: puerto 25 de salida, IP, A, PTR, listas negras, SPF, DKIM y DMARC por dominio, con los registros DNS exactos → `{ip, hostname, ready, checked_at, checks, records}`. Tarda unos segundos; `probe=0` omite la prueba del puerto 25. | `read` |
| `POST /api/admin/sending/test` | `{to}` → `{id}`: encola un correo de prueba desde tu dirección. | `admin` |
| `GET /api/admin/sending/queue?filter=pending\|deferred\|bounced\|sent` | Cola de entrega directa. | `read` |
| `POST /api/admin/sending/queue/{id}/retry`, `DELETE /api/admin/sending/queue/{id}` | Reintentar ya o quitar de la cola. | `admin` |
| `GET`/`POST /api/admin/sending/dkim`, `PATCH`/`DELETE /api/admin/sending/dkim/{id}` | Claves DKIM (`{domain}` para generar; `{active}` para activar). Cada clave trae `dns_host` y `dns_value` para publicarla. | `read` / `admin` |
| `GET`/`POST /api/admin/sending/credentials`, `PATCH`/`DELETE /api/admin/sending/credentials/{id}` | Credenciales SMTP del servidor de envío dedicado: `{username, password?, allowed_domains?, note?}`; sin `password` se genera una y se devuelve **solo** al crearla. `{disabled}` para desactivarla. | `read` / `admin` |

```sh
# ¿Está listo el servidor para enviar directamente? Solo los registros DNS que faltan
curl -sS "$RUSTMAIL_URL/api/admin/sending/readiness?domain=empresa.com" -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  | jq '.records[] | select(.status != "ok")'

# Pasar a envío directo y mandar una prueba
curl -sS -X PUT "$RUSTMAIL_URL/api/admin/sending" -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  -H "Content-Type: application/json" -d '{"mode":"direct"}' | jq '{mode, warmup}'
curl -sS -X POST "$RUSTMAIL_URL/api/admin/sending/test" -H "Authorization: Bearer $RUSTMAIL_TOKEN" \
  -H "Content-Type: application/json" -d '{"to":"pruebas@ejemplo.com"}'
```

## Cifrado TLS del correo entrante

Cuando RustMail recibe el correo con su propio servidor SMTP, estas rutas gestionan el certificado del MX (por archivos con `RUSTMAIL_TLS_CERT`/`RUSTMAIL_TLS_KEY`, o automático con ACME/Let's Encrypt), STARTTLS, DANE (registros TLSA), MTA-STS por dominio y los informes TLS-RPT. Son de administración: los `GET` piden `read` (con dueño administrador) y el resto `admin`. Ver [Recepción de correo](recepcion-de-correo.md).

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `GET /api/admin/mail-tls` | `{hostname, starttls, implicit_tls_addr, smtp_addr, files, cert, acme: {settings, directory, available, name_problem, status, rotation_pending, renew_before_days}, dane: {name, current, next}, cloudflare_connected, inbound_mode}`. `cert` = `{source: "files" \| "acme", subject, names, issuer, not_before, not_after, days_left, covers_hostname, self_signed, staging, trusted_problem}` o `null`. | `read` |
| `PUT /api/admin/mail-tls/acme` | `{enabled?, email?, staging?, challenge?: "auto" \| "http-01" \| "dns-01"}` → el estado completo. Cambio parcial (`email: ""` quita el contacto). `400` si se pide activarlo con un certificado por archivos o el correo no es válido. | `admin` |
| `POST /api/admin/mail-tls/acme/renew` | Pide el certificado ya → el estado. `400` si ACME está apagado; `409` si ya hay una solicitud en curso. | `admin` |
| `POST /api/admin/mail-tls/acme/rotate-key` | La próxima emisión usa la clave siguiente (`dane.next`) y se pide ya → el estado. Publica antes el TLSA siguiente. `409` (precondición) si el certificado automático (ACME) no está activado y en uso. | `admin` |
| `GET /api/admin/mail-tls/reports` | Informes TLS-RPT de los últimos 30 días: `{since, orgs: [{org, reports, success, failure, last_end, failure_types: [["tipo", n]]}], recent: [{id, domain, org, policy_type, start, end, success, failure, failures}]}`. | `read` |
| `GET /api/admin/domains/{id}/mail-tls` | `{domain, mode, max_age, served, policy_url, records: [{kind, host, value}], tlsa, enforce_problem, tlsrpt_address, cloudflare_connected, inbound_mode}`. | `read` |
| `PUT /api/admin/domains/{id}/mail-tls` | `{mode?: "off" \| "testing" \| "enforce", max_age?}` (segundos, de 1 hora a 1 año) → como el `GET`. Cambio parcial: sin `mode` se conserva; sin `max_age` se conserva si el modo no cambia y, si cambia, se usa el del modo nuevo (1 día probando, 1 semana exigiendo). `409` si se pide `enforce` y el MX no tiene un certificado de confianza pública. | `admin` |
| `POST /api/admin/domains/{id}/mail-tls/cloudflare` | Publica en Cloudflare el CNAME `mta-sts.`, los TXT `_mta-sts.` y `_smtp._tls.` y, si la zona del MX tiene DNSSEC, los TLSA → `{ok, error?, steps: [{step, status, detail}]}`. Como en [Configurar Cloudflare](#configurar-cloudflare), comprueba `ok`: un paso fallido responde `200` con `ok: false`. | `admin` |
| `GET /.well-known/mta-sts.txt` | Política MTA-STS en texto plano (RFC 8461, líneas con CRLF). El dominio sale de la cabecera `Host`: se pide como `https://mta-sts.<dominio>/.well-known/mta-sts.txt`. `X-Forwarded-Host` solo cuenta si la conexión llega de un proxy de confianza (`RUSTMAIL_TRUSTED_PROXIES`); el nombre tiene que ser `mta-sts.<dominio de correo dado de alta>`. `404` si no lo es o si el dominio no tiene política. | pública |
| `GET /.well-known/acme-challenge/{token}` | Respuesta al desafío HTTP-01 de la CA durante la emisión (texto plano). | pública |

Al apagar MTA-STS (`mode: "off"`) RustMail sigue sirviendo `mode: none` durante `max_age`, como pide el RFC; `served.retire_until` dice hasta cuándo mantener los registros.

```sh
# Certificado automático con Let's Encrypt y estado de la emisión
curl -sS -X PUT "$RUSTMAIL_URL/api/admin/mail-tls/acme" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{"enabled":true,"email":"admin@empresa.com","challenge":"auto"}' | jq '.acme.status, .cert.days_left'

# MTA-STS en modo prueba para un dominio y publicarlo en Cloudflare
curl -sS -X PUT "$RUSTMAIL_URL/api/admin/domains/dom_…/mail-tls" \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" -d '{"mode":"testing"}' | jq .records
curl -sS -X POST "$RUSTMAIL_URL/api/admin/domains/dom_…/mail-tls/cloudflare" -H "Authorization: Bearer $RUSTMAIL_TOKEN"

# La política tal como la ven los remitentes
curl -sS https://mta-sts.empresa.com/.well-known/mta-sts.txt
# version: STSv1
# mode: testing
# mx: mx.empresa.com
# max_age: 86400
```

## Cifrado en reposo

Estado y operaciones del cifrado en reposo (Administración → Cifrado). **Solo con sesión web de administrador**: con una clave de API responden `403`. Nunca devuelven ninguna clave, solo su origen y su huella. Ver [Seguridad](seguridad.md).

| Ruta | Cuerpo → respuesta | Alcance |
| --- | --- | --- |
| `GET /api/admin/encryption` | `{enabled: false}` si no está activo; si no, `{enabled: true, master_key: {source: "env" \| "file" \| "generated" \| "kms", description, fingerprint, generated_path}, algorithm, blob_format, data_key: {id, created_at}, retired_data_keys, created_at, last_kek_rotation, last_dek_rotation, blobs: {state, reason, phase, total, processed, encrypted, rewrapped, current, missing, errors, last_error, started_at, finished_at, percent}, secrets: {plaintext}, database: {sqlcipher_available, encrypted}, backups: {schedule, last, s3_configured, items: [{key, size, created_at}]}}`. | solo web |
| `POST /api/admin/encryption/rotate-data-key` | Clave de datos nueva; los secretos se recifran al momento y los blobs se reenvuelven en segundo plano → `{ok: true, secrets}`. | solo web |
| `POST /api/admin/encryption/blobs/resume` | Vuelve a recorrer los blobs (tras arreglar un error de almacenamiento) → `{ok: true}`. | solo web |
| `PUT /api/admin/encryption/backups` | `{enabled?, interval_hours? (1–168), retention? (1–365), include_blobs?}` → `{schedule}`. Cambio parcial: un campo ausente conserva su valor. Activarlas exige un almacenamiento S3/R2. | solo web |
| `POST /api/admin/encryption/backups/run` | Pide una copia cifrada ahora → `{ok: true}`; el resultado aparece después en `backups.last` (`{at, ok, detail?: {key, size, blobs}, error?}`). | solo web |

Todas responden `400 {"error":"El cifrado en reposo no está activo en este servidor"}` si no lo está. Rotar la **clave maestra**, cifrar la base de datos con SQLCipher o restaurar una copia no se hace por la API: son comandos de la [CLI](cli.md#cifrado-en-reposo-y-copias-en-el-servidor) en el propio servidor (`rustmail-cli keys rotate --new-key-file …`, `rustmail-cli db encrypt`, `rustmail-cli backup restore …`); `rustmail-cli keys status` y `rustmail-cli keys rotate --data` equivalen al estado y a la rotación de la clave de datos.

```sh
# Desde la consola del navegador o un script con la cookie de sesión (no con clave de API)
curl -sS "$RUSTMAIL_URL/api/admin/encryption" -b "sid=$RUSTMAIL_SID" | jq '.blobs.percent, .backups.last'
curl -sS -X PUT "$RUSTMAIL_URL/api/admin/encryption/backups" -b "sid=$RUSTMAIL_SID" \
  -H "Content-Type: application/json" -H "Origin: $RUSTMAIL_URL" \
  -d '{"enabled":true,"interval_hours":24,"retention":14}'
```

## Seguridad

- Trata una clave como una contraseña: guárdala en un gestor de secretos o en las variables protegidas de tu CI, nunca en un repositorio. Si se filtra, revócala en **Mi cuenta → Claves de API**.
- Da a cada script su propia clave con el alcance mínimo y una caducidad, para poder revocarla sin afectar al resto.
- Usa siempre `https://`. Con `http://` la clave viaja en claro.
- No envíes desde un navegador peticiones con clave a un RustMail de otro origen: la protección CSRF rechaza (`403 Origen no permitido`) las peticiones que modifican datos cuando la cabecera `Origin` no coincide con el servidor.

Más en [Seguridad](seguridad.md).
