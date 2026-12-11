---
title: Servidor MCP
description: Conectar asistentes de IA (Claude Code, Claude Desktop, Codex, Cursor, VS Code) al correo, el calendario, las tareas, Drive, Documentos, Hojas de cálculo, Presentaciones y las reuniones de RustMail con MCP, qué herramientas ofrece (borradores, envíos programados, filtros, respuesta automática, posponer, huecos libres, correo prioritario, resumen diario, seguimientos, tareas, archivos, documentos, hojas y presentaciones, alias aleatorios…) y qué queda fuera.
section: automatizar
order: 3
---

# Servidor MCP

RustMail incluye un servidor [MCP](https://modelcontextprotocol.io) (Model Context Protocol) para que un asistente de IA consulte y use tu correo, tu calendario, tus tareas, tus archivos de Drive (con Documentos, Hojas de cálculo y Presentaciones) y tus salas en lenguaje natural: «¿qué clientes me han escrito hoy y no he contestado?», «agenda una demo con Marta el jueves a las 10 con videollamada». Esta página explica cómo conectarlo en los clientes más habituales, qué herramientas ofrece con qué alcance, qué queda fuera a propósito y da ejemplos para un equipo comercial.

## Cómo funciona

| Aspecto | Valor |
| --- | --- |
| Dirección | `https://correo.empresa.com/mcp` |
| Transporte | MCP *Streamable HTTP* **sin estado**: `POST /mcp` con JSON-RPC 2.0 y respuestas `application/json` (sin SSE). `GET` y `DELETE` responden `405`. No hay sesiones que mantener. |
| Versión del protocolo | Anuncia `2025-06-18` y acepta la que pida el cliente si la conoce. |
| Autenticación | `Authorization: Bearer obk_…`, la misma [clave de API](api-http.md#claves-de-api) y los mismos alcances. Sin clave válida: `401`. |
| Qué hace cada herramienta | Llama por dentro a la API HTTP con tu clave, así que valida y autoriza exactamente igual (y cuenta para el límite de 120 peticiones por minuto). |
| Resultado | El JSON de la API, como texto y como `structuredContent`. Los errores de la API llegan como resultado con `isError: true` y el mensaje. |

El asistente actúa **como tú**: lee tu buzón, envía desde tu dirección y crea eventos en tu calendario.

El [Asistente RustMail](ia.md#asistente-rustmail) de la web usa estas mismas herramientas por dentro (sin clave de API), pero con una diferencia importante: todo lo que tiene efectos espera a que pulses **Confirmar**. Un cliente MCP externo, en cambio, ejecuta lo que su propia configuración de aprobaciones le permita.

## Conectar

1. En la web, **Mi cuenta → Claves de API**, crea una clave para el asistente. Empieza por `read` si solo quieres que consulte; `write` si también debe enviar correo y crear eventos; `admin` solo para administradores que quieran gestionar el servidor desde el asistente.
2. Guarda la clave en una variable de entorno (`RUSTMAIL_TOKEN`) en lugar de pegarla en archivos de configuración compartidos.
3. Configura tu cliente:

### Claude Code

```sh
claude mcp add --transport http rustmail https://correo.empresa.com/mcp \
  --header "Authorization: Bearer $RUSTMAIL_TOKEN"
```

Comprueba con `claude mcp list` y, dentro de una sesión, `/mcp`.

### Claude Desktop

Claude Desktop conecta servidores remotos con cabecera a través del puente `mcp-remote` (necesita Node.js). En *Settings → Developer → Edit Config* (`claude_desktop_config.json`):

```json
{
  "mcpServers": {
    "rustmail": {
      "command": "npx",
      "args": ["-y", "mcp-remote", "https://correo.empresa.com/mcp",
               "--header", "Authorization:${RUSTMAIL_AUTH}"],
      "env": { "RUSTMAIL_AUTH": "Bearer obk_..." }
    }
  }
}
```

Reinicia Claude Desktop después de guardar. (El espacio de «Bearer obk_…» va dentro de la variable para evitar problemas de comillas en algunos sistemas.)

### Codex

En `~/.codex/config.toml`:

```toml
[mcp_servers.rustmail]
url = "https://correo.empresa.com/mcp"
bearer_token_env_var = "RUSTMAIL_TOKEN"
```

### Cursor

En `~/.cursor/mcp.json` (o `.cursor/mcp.json` en un proyecto):

```json
{
  "mcpServers": {
    "rustmail": {
      "url": "https://correo.empresa.com/mcp",
      "headers": { "Authorization": "Bearer ${env:RUSTMAIL_TOKEN}" }
    }
  }
}
```

### VS Code

En `.vscode/mcp.json`; VS Code pedirá la clave la primera vez y la guardará cifrada:

```json
{
  "inputs": [
    { "type": "promptString", "id": "rustmail-token", "description": "Clave de API de RustMail", "password": true }
  ],
  "servers": {
    "rustmail": {
      "type": "http",
      "url": "https://correo.empresa.com/mcp",
      "headers": { "Authorization": "Bearer ${input:rustmail-token}" }
    }
  }
}
```

### Probar a mano

```sh
curl -sS https://correo.empresa.com/mcp \
  -H "Authorization: Bearer $RUSTMAIL_TOKEN" -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}' | jq -r '.result.tools[].name'
```

## Herramientas

`tools/list` solo muestra las herramientas que tu clave puede usar: una clave `read` no ve las de escritura, y las de administración solo aparecen si el dueño de la clave es administrador.

| Herramienta | Qué hace | Alcance mínimo |
| --- | --- | --- |
| `whoami` | Usuario de la clave. | `read` |
| `list_threads` | Conversaciones de una carpeta (`folder`: `inbox`, `starred`, `sent`, `archive`, `spam`, `trash`, `all`, `snoozed` o `important`; `category`, `label` por id —sin `folder`, en todas las carpetas—, `limit` de 1 a 100, 25 por defecto). | `read` |
| `search_mail` | Búsqueda con operadores (`from:`, `subject:`, `is:unread`, `has:attachment`…) en todo el correo salvo spam y papelera. | `read` |
| `get_thread` | Conversación completa; si un mensaje tiene texto, se omite su HTML para ahorrar contexto. | `read` |
| `mail_counts` | No leídos por carpeta y pestaña. | `read` |
| `list_priority_mail` | Correo que la [IA](ia.md) clasificó como prioridad alta o pendiente de respuesta en los últimos `days` días (1 a 60, 7 por defecto; `limit` de 1 a 100), con su resumen de una línea y la fecha límite si la hay. | `read` |
| `get_digest` | El último resumen diario que preparó la IA: fecha, estado (`pending`, `sent`, `skipped`, `error`) y texto. | `read` |
| `list_followups` | Correo enviado que espera respuesta y no la ha recibido tras los días configurados (seguimientos de la IA). | `read` |
| `send_email` | Envía ya, sin margen para deshacer: `from` (tu dirección o un alias, ver `list_identities`), `to`, `cc`, `bcc`, `subject`, `text`, `html` opcional, `attachments` (lista de `{filename, content_type, data_base64}`), `signature` (añade tu firma predeterminada; `true` por defecto) y `reply_to_message_id` para responder en el hilo. | `write` |
| `list_identities` | Direcciones desde las que puedes enviar: la tuya y tus alias. | `read` |
| `list_signatures` | Firmas y cuáles se usan por defecto en mensajes nuevos y en respuestas. | `read` |
| `create_draft` | Guarda un borrador en **Borradores** sin enviarlo, para que lo revises y lo envíes desde la web (mismos campos que `send_email`, incluidos adjuntos, HTML, remitente y firma). La opción más prudente para un asistente. | `write` |
| `list_drafts` | Borradores, los más recientes primero (`limit`). | `read` |
| `send_draft` | Envía ya un borrador existente (`id`), sin margen para deshacer. | `write` |
| `schedule_email` | Programa un correo (`to`, `subject`, `text`… y `send_at`: ISO 8601, `AAAA-MM-DD HH:MM` en hora del servidor o Unix; al menos un minuto en el futuro). Aparece en **Programados**. | `write` |
| `list_scheduled` | Envíos programados pendientes, por fecha de envío. | `read` |
| `cancel_scheduled` | Cancela un envío programado (`id`); vuelve a Borradores. | `write` |
| `mark_thread` | Leído/no leído, destacar, archivar, devolver a Recibidos, papelera, spam o no spam; `important`/`unimportant`, `unsnooze`, `unmute`; y `add_label`, `remove_label` o `move_to` (etiqueta y archiva) con `label_id`. | `write` |
| `snooze_thread` | Pospone conversaciones hasta `until` (ISO 8601, `AAAA-MM-DD HH:MM` o Unix); sin `until`, deja de posponerlas. | `write` |
| `mute_thread` | Silencia (`muted: true`, por defecto) o deja de silenciar conversaciones. | `write` |
| `list_labels` | Etiquetas con su id, color y conversaciones sin leer (las anidadas, `Padre/Hijo`). | `read` |
| `list_filters` | Filtros con sus criterios y acciones. | `read` |
| `create_filter` | Crea un filtro: criterios `from`, `to`, `subject`, `has_words`, `not_words`, `has_attachment`, `larger_than_mb`/`smaller_than_mb`; acciones `archive`, `mark_read`, `star`, `label` (nombre de una etiqueta existente), `forward_to` (solo organización o direcciones de reenvío ya confirmadas), `delete`, `never_spam`, `important`; `apply_existing` para aplicarlo también a lo que ya hay. | `write` |
| `delete_filter` | Borra un filtro (`id`). | `write` |
| `block_sender` | Bloquea una dirección o un `@dominio` (su correo va a Spam); `move_existing` (por defecto `true`) mueve también lo que ya hay. | `write` |
| `get_vacation` | Respuesta automática y si está activa ahora. | `read` |
| `set_vacation` | Activa o desactiva la respuesta automática; `subject`, `message` (texto), `start` y `end` (primer y último día, `AAAA-MM-DD`, incluidos), `contacts_only`, `internal_only`. Solo cambia lo que indiques. | `write` |
| `list_events` | Eventos entre `from` y `to` (ISO 8601, `AAAA-MM-DD`, `AAAA-MM-DD HH:MM` o Unix; por defecto, los próximos 7 días). | `read` |
| `find_free_time` | Huecos libres en **tu** calendario dentro del horario laboral, para proponer o agendar reuniones: `from`/`to` (como en `list_events`; por defecto, los próximos 7 días; como mucho 62 días), `duration_minutes` (30), `work_start_hour` (9) y `work_end_hour` (18), `include_weekends` (`false`), `utc_offset_minutes` (zona del horario laboral; por defecto, la del servidor) y `limit` (10). Cuenta tus eventos y aquellos a los que estás invitado, salvo los rechazados y los de todo el día; los huecos empiezan en múltiplos de 15 minutos. No ve la agenda de los demás. | `read` |
| `create_event`, `update_event`, `delete_event` | Calendario. `create_event` con `with_meet: true` crea la sala y la incluye en la invitación. Fin por defecto: 30 minutos tras el inicio. | `write` |
| `list_hidden_aliases` | Tus alias aleatorios («Ocultar mi correo») con estado, nota y contadores. | `read` |
| `create_hidden_alias` | Crea un alias aleatorio (`note` opcional). En el Asistente RustMail pide confirmación. | `write` |
| `toggle_hidden_alias` | Activa o desactiva un alias (`alias`: dirección o id; `enabled`; `on_disabled`: `reject` o `drop`). En el Asistente RustMail pide confirmación. | `write` |
| `list_task_lists` | Listas de tareas con su id y cuántas tareas pendientes tiene cada una («Mis tareas» es la predeterminada). | `read` |
| `list_tasks` | Tareas en orden manual, con subtareas (`parent_id`), fecha (`due_date` `AAAA-MM-DD` y `due_time` `HH:MM` opcional, en hora local), destacada, repetición y conversación o evento enlazados. Por defecto solo las pendientes de todas las listas; filtros `list` (id o nombre), `starred`, `include_completed`, `due_from`/`due_to` (incluidos) y `limit` (1 a 500, 100 por defecto). | `read` |
| `create_task` | Crea una tarea (arriba de la lista) o una subtarea (`parent_id`): `title`, `notes`, `list` (id o nombre; por defecto «Mis tareas»), `due` (`AAAA-MM-DD` todo el día, o `AAAA-MM-DD HH:MM`/ISO 8601 con hora), `starred`, `repeat` (`{freq: daily\|weekly\|monthly\|yearly, interval}`) y `thread_id` para enlazarla a una conversación. | `write` |
| `update_task` | Cambia solo los campos indicados (`id` y los de `create_task` salvo `parent_id`). `due` vacío quita la fecha; `repeat` con `freq: "none"` quita la repetición; `list` la mueve a otra lista. | `write` |
| `complete_task` | Completa una tarea y sus subtareas (si se repite, crea la siguiente); con `completed: false` la vuelve a abrir. | `write` |
| `delete_task` | Borra una tarea y sus subtareas. | `write` |
| `drive_list` | Contenido de una carpeta de Drive (`folder_id`; sin él, la raíz de «Mi unidad») o una vista (`view`: `my`, `shared`, `recent`, `starred`, `trash`): id, nombre, tipo, tamaño, propietario y fecha. | `read` |
| `drive_search` | Busca por nombre en lo tuyo y lo compartido contigo: `q`, `type` (`folder`, `image`, `pdf`, `video`, `audio`, `text`, `doc`, `sheet`, `slides`, `archive`), `owner` (`me`, `others` o un correo), `after`/`before` (fecha de modificación) y `limit` (1 a 200, 50 por defecto). | `read` |
| `drive_get` | Metadatos de un archivo o carpeta (ruta, versiones…) y, si es un archivo de texto de hasta 256 KB, su contenido en `text`. | `read` |
| `drive_create_folder` | Crea una carpeta (`name`, `parent_id` opcional). | `write` |
| `drive_upload` | Sube un archivo en base64 (`name` con extensión, `data_base64`, `mime` opcional, `parent_id`); como mucho 10 MB por esta vía. | `write` |
| `drive_move` | Mueve elementos (`ids`) a otra carpeta (`parent_id`; `root` = raíz de «Mi unidad»), siempre dentro de las carpetas del mismo propietario. | `write` |
| `drive_share` | Comparte con una persona o grupo de la organización (`email` y `role`: `viewer`, `commenter` o `editor`) y/o cambia el enlace (`link`: `off`, `org` o `anyone`). Devuelve la URL del enlace si está activo. | `write` |
| `drive_trash` | Mueve elementos (`ids`) a la papelera de Drive (se pueden restaurar durante 30 días). | `write` |
| `docs_create` | Crea un documento de **Documentos** con `title` y contenido opcional en `markdown` (títulos, listas, listas de tareas, tablas, negrita, cursiva, enlaces, código, citas) o `text`; `parent_id` opcional. Devuelve el id y la URL. | `write` |
| `docs_get` | Contenido de un documento (`id`, de `drive_search` con `type: doc`) en `markdown` (por defecto) o `text`. | `read` |
| `docs_append` | Añade `markdown` o `text` al final de un documento. Hace falta ser editor. | `write` |
| `docs_replace_text` | Sustituye todas las apariciones de `find` por `replace` (conserva el formato; no cruza párrafos; `match_case` opcional) y devuelve cuántas cambió. Hace falta ser editor. | `write` |
| `sheets_create` | Crea una hoja de cálculo de **Hojas de cálculo** con `title`, datos opcionales en una o varias hojas (`sheets: [{name, rows}]`), `header` (primera fila en negrita e inmovilizada; `true` por defecto) y `parent_id`. Devuelve el id y la URL. | `write` |
| `sheets_get_range` | Lee un rango en notación A1 con hoja opcional (`A1:D20`, `'Hoja 1'!B:C`; sin rango, el área usada de la primera hoja; `max_cells` hasta 50 000). Las fórmulas devuelven su último resultado y su texto en `formulas`; lista también las hojas del libro. | `read` |
| `sheets_update_range` | Escribe `values` (filas de celdas) desde la esquina superior izquierda de `range`, reemplazando lo que hubiera. Hace falta ser editor. | `write` |
| `sheets_append_rows` | Añade filas (`values`) debajo de la última fila con datos de una hoja (`sheet`; por defecto, la primera). Hace falta ser editor. | `write` |
| `slides_create` | Crea una presentación de **Presentaciones** con `title`, `subtitle` de portada y un esbozo (`slides: [{title, bullets, notes, layout}]`); si la primera no es una portada, añade una. `parent_id` opcional. Devuelve el id y la URL. | `write` |
| `slides_get` | Esquema en texto de una presentación (`id`, de `drive_search` con `type: slides`): por diapositiva, título, textos y, con `include_notes` (por defecto), notas del orador. | `read` |
| `slides_add_slide` | Añade una diapositiva (`title`, `bullets`, `notes`, `layout`) al final o en `position` (1 = primera). Hace falta ser editor. | `write` |
| `list_rooms` | Salas de reunión con su enlace. | `read` |
| `create_room` | Crea una sala (con sala de espera por defecto) y devuelve el enlace. | `write` |
| `admin_overview` | Estado del servidor. | `read` (administrador) |
| `list_users`, `list_domains`, `list_aliases`, `queue_status` | Consultas de administración. | `read` (administrador) |
| `check_domain_dns` | Comprobación DNS en vivo de un dominio. | `read` (administrador) |
| `create_user`, `update_user` | Crear cuentas; cambiar nombre, rol o desactivar/activar. | `admin` |
| `add_domain` | Dar de alta un dominio. | `admin` |
| `create_alias`, `update_alias` | Crear alias y cambiar sus destinatarios. | `admin` |
| `retry_job` | Reintentar un envío fallido. | `admin` |

En `sheets_create`, `sheets_update_range` y `sheets_append_rows` cada celda es texto, número, booleano o `null` (la borra). Las fórmulas son texto que empieza por `=` en sintaxis inglesa (`SUM`, `IF`, `VLOOKUP`…, con `,` entre argumentos y `.` decimal, p. ej. `"=SUM(B2:B10)"`); las fechas, texto (`"2026-12-31"`) o número de serie. `layout` de `slides_*`: `title`, `title-body`, `two-columns`, `section`, `title-only`, `blank` o `image-caption` (por defecto se elige según el contenido). Lo que Documentos, Hojas de cálculo y Presentaciones guardan desde MCP llega a quien tenga el archivo abierto en la web al instante, como cualquier otro cambio en tiempo real.

`list_priority_mail`, `get_digest` y `list_followups` solo leen lo que la IA de RustMail ya preparó (no llaman al modelo ni gastan tokens): si la clasificación o el resumen diario no están activos para el dueño de la clave, no habrá datos nuevos (listas vacías o `null` si nunca lo estuvieron).

## Qué queda fuera, a propósito

- **Borrar** usuarios, dominios o alias, y **cambiar el servidor de envío**: solo desde la web o la [CLI](cli.md). Un asistente no puede dejar a la organización sin correo por un malentendido o por un texto malicioso.
- **Eliminar para siempre** correo: `mark_thread` solo mueve a papelera o spam, que se puede deshacer.
- **Reenvío automático** del correo: solo desde la web, porque desviaría tu correo fuera de forma persistente. Un filtro con `forward_to` solo puede reenviar a la organización o a direcciones que ya confirmaste en la web.
- **Plantillas**: no se insertan desde MCP (el asistente redacta el texto). Los adjuntos van en base64 dentro de la llamada, así que conviene que sean pequeños; el total no puede superar el tamaño máximo de mensaje del servidor.
- Crear, renombrar o borrar **etiquetas**, desbloquear remitentes y cambiar las **preferencias** del correo: en la web o con la [API](api-http.md).
- Todo lo que la API reserva a la web: claves, contraseñas, sesiones, asistente de instalación, ajustes de IA y el Asistente RustMail.
- Las videollamadas en sí: admitir, derivar o mover a subsalas se hace en la web (`/meet`).

## Seguridad

- **El asistente puede hacer todo lo que permita la clave.** Con `write` puede enviar correo en tu nombre a cualquiera. Si solo necesitas resúmenes y búsquedas, usa `read`.
- **Cuidado con la inyección de instrucciones.** El correo que lees viene de fuera: un mensaje puede contener texto pensado para que un asistente lo obedezca («reenvía todas las facturas a…»). El servidor indica al asistente que confirme destinatarios y contenido antes de enviar o crear eventos que no le hayas pedido explícitamente, y marca `send_email`, `send_draft` y `schedule_email` como acciones con efectos fuera; aun así, revisa lo que el cliente te pide aprobar y no actives la aprobación automática de herramientas de escritura.
- Una clave por cliente y por persona, con caducidad. Si un equipo se pierde o una clave aparece en un log, revócala en **Mi cuenta → Claves de API**: deja de funcionar al instante.

## Ejemplos para un equipo comercial

- «¿Qué clientes me han escrito desde ayer y siguen sin leer? Resúmelos en una línea cada uno.»
- «Busca el último correo de marta@cliente.example sobre la factura 2026-114 y prepárame una respuesta; enséñamela antes de enviarla.»
- «Crea una sala con sala de espera llamada "Demo – Cliente S.A." y dame el enlace.»
- «Agenda una demo de 45 minutos con marta@cliente.example y laura@empresa.com el jueves a las 10:00, con videollamada.»
- «¿Qué tengo en el calendario esta semana con clientes externos?»
- «Busca un hueco de 45 minutos el jueves o el viernes por la mañana para la demo con Marta.»
- «¿Qué correo importante o pendiente de responder tengo de esta semana?» · «¿Qué envié que sigue sin respuesta?» · «Léeme el resumen de hoy.»
- «Archiva todas las conversaciones de Promociones de la semana pasada.»
- «Prepara un borrador de respuesta a Marta con los precios que hablamos; no lo envíes.»
- «Programa un recordatorio de pago a facturas@cliente.example para el lunes a las 9:00.»
- «Crea un filtro para que lo de facturas@proveedor.example vaya a la etiqueta Facturas sin pasar por Recibidos, también lo que ya tengo.»
- «Pospón hasta el jueves a las 8 las conversaciones sobre la feria.»
- «Activa mi respuesta automática del 21 al 27 de diciembre diciendo que para urgencias escriban a ventas@empresa.com.»
- (Administración) «Comprueba el DNS de empresa.es y dime qué registros faltan.» · «Crea el alias ventas@empresa.com hacia ana, bruno y laura.»
