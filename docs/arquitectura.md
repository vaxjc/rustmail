---
title: Arquitectura
description: Cómo está construido RustMail por dentro, con sus componentes, el recorrido de un correo entrante y saliente, la cola, el almacenamiento, el tiempo real, las reuniones y el esquema de la base de datos.
section: referencia
order: 2
---

# Arquitectura

RustMail es **un solo proceso** (`rustmail`, escrito en Rust) que contiene el servidor SMTP de entrada, la API HTTP y la web, los trabajadores de la cola y los canales de tiempo real, más una aplicación web en React que se compila a archivos estáticos. Guarda todo en **una base de datos SQLite** y **un directorio de archivos**. Esta página explica cómo encajan las piezas, por dónde pasa un correo, cómo funciona la cola, qué se guarda dónde y qué hay en cada tabla. Para contribuir, ver [Desarrollo](desarrollo.md).

## Vista general

```mermaid
flowchart LR
  subgraph Internet
    MTA[Servidores de correo]
    CF[Cloudflare Email Routing + Worker]
    NAV[Navegadores]
    CLI[CLI / scripts / asistentes MCP]
    RELAY[Proveedor de envío<br/>SES, Cloudflare Email Service…]
  end

  subgraph rustmail["rustmail (un proceso)"]
    SMTP[SMTP de entrada<br/>:2525]
    HTTP[API + web<br/>axum :8080]
    MCP[/mcp]
    WS[WebSocket<br/>/api/ws, /api/meet/ws]
    Q[(Cola jobs)]
    W[Trabajadores<br/>ingest / outbound]
    BUS[Bus de eventos]
  end

  DB[(SQLite WAL)]
  BLOB[(blobs/AAAA/MM/DD)]

  MTA -->|SMTP| SMTP
  CF -->|POST /api/inbound| HTTP
  NAV --> HTTP
  NAV <--> WS
  CLI -->|Bearer obk_| HTTP
  CLI -->|Bearer obk_| MCP
  MCP --> HTTP
  SMTP --> BLOB
  SMTP --> Q
  HTTP --> BLOB
  HTTP --> Q
  HTTP --> DB
  Q --> W
  W --> DB
  W --> BLOB
  W -->|SMTP TLS| RELAY
  W --> BUS
  HTTP --> BUS
  BUS --> WS
```

Delante suele haber Caddy (HTTPS, HTTP/3) o Cloudflare Tunnel; el SMTP se publica directamente en el puerto 25. Opcionalmente, coturn para TURN.

## Componentes

| Módulo | Archivo | Responsabilidad |
| --- | --- | --- |
| SMTP | `src/smtp/` | Servidor SMTP de entrada propio sobre tokio: comprueba destinatarios en `RCPT TO`, aplica límites, guarda el mensaje y lo encola. STARTTLS y TLS implícito con `tokio-rustls`; no hace AUTH. |
| Cifrado de la entrada | `src/mail_tls/` | Certificado del MX (PEM recargables o ACME con `instant-acme`), política MTA-STS por dominio, informes TLS-RPT y TLSA para DANE. |
| Directorio | `src/directory.rs` | Dominios, buzones, alias y catch-all; decide si una dirección se acepta y en qué buzones. |
| Almacén | `src/blob.rs` | `BlobStore` con un adaptador de disco: el MIME original, escrito con `fsync`, en `blobs/AAAA/MM/DD/<id>`. |
| Cola | `src/queue.rs` | Cola persistente en la base de datos, con reclamación por *lease*, reintentos y estado `dead`. |
| Ingesta | `src/ingest.rs` | Analiza el MIME (`mail-parser`), calcula SPF/DKIM/DMARC (`mail-auth`), agrupa en conversaciones, clasifica y entrega en cada buzón. |
| Hilos | `src/threading.rs` | `In-Reply-To`/`References`, o asunto normalizado en 7 días si el remitente ya participa. |
| Clasificación | `src/category.rs` | Principal o Promociones por cabeceras (`List-Unsubscribe`, `Precedence`, `List-Id`, cabeceras de plataformas de envío). |
| Saneado | `src/sanitize.rs` | Limpieza del HTML con `ammonia`. |
| Búsqueda | `src/search.rs` | Traduce los operadores de búsqueda a SQL más FTS5. |
| Envío | `src/send.rs` | Construye el mensaje (`lettre`), lo guarda en Enviados, entrega en local a los buzones de la organización y encola lo externo para el relay. |
| Calendario | `src/calendar.rs` | Eventos, invitados e invitaciones por correo. |
| Reuniones | `src/meet.rs`, `src/api/meet.rs` | Salas, estado en vivo en memoria, sala de espera, subsalas y señalización WebRTC. |
| Usuarios y sesiones | `src/users.rs`, `src/auth.rs` | Argon2id, sesiones con token hasheado. |
| Claves de API | `src/apikeys.rs` | Creación, hash, alcances, caducidad y límite de peticiones. |
| DNS | `src/dns.rs` | Comprobación en vivo de MX, SPF, DKIM y DMARC. |
| Ajustes | `src/settings.rs` | Relay, modo de entrada, secreto de entrada, servidores ICE. |
| API | `src/api/` | Rutas axum: `auth`, `account`, `mail`, `calendar`, `meet`, `admin`, `inbound`, `ws`, `mcp`. |
| CLI | `src/bin/rustmail-cli/` | Cliente de línea de comandos sobre la API. |
| Web | `web/src/` | React 18 + TypeScript + Vite: `mail`, `calendar`, `meet`, `admin`, `account`, `setup`, `developers`. |

## Recorrido de un correo entrante

1. **SMTP** (o `POST /api/inbound` desde el Worker de Cloudflare) recibe el mensaje. En `RCPT TO` consulta el directorio: buzón exacto → alias → catch-all → rechazo `550`.
2. Tras `DATA`, el mensaje completo se escribe en `blobs/` con `fsync` y se crea un trabajo `inbound` en la cola **antes** de responder `250`. Si el proceso cae después, el trabajo sigue en la base de datos.
3. Un **trabajador** reclama el trabajo y lo procesa: analiza el MIME, verifica SPF/DKIM/DMARC con el DNS (si `RUSTMAIL_VERIFY_AUTH=true`), y por cada buzón de destino busca o crea la conversación, inserta el mensaje (idempotente: un reintento no lo duplica), lo indexa en FTS5, lo clasifica y anota el cambio.
4. Publica `mail_changed` en el **bus de eventos**; los WebSocket de los usuarios afectados avisan al navegador, que vuelve a pedir los datos.

El HTML no se guarda saneado: se sanea cada vez que se sirve, así una mejora del saneado se aplica también al correo antiguo.

## Recorrido de un correo saliente

1. `POST /api/mail/send` valida destinatarios (máximo 100) y construye el mensaje.
2. Lo guarda en el `blobs/` y en **Enviados** del remitente.
3. Los destinatarios de **dominios propios** se entregan en local mediante un trabajo de ingesta, sin pasar por Internet. Si alguno no existe, el envío falla entero.
4. Los destinatarios **externos** se agrupan en un trabajo `outbound`. Un trabajador lo entrega al **relay** configurado por SMTP con TLS o STARTTLS. RustMail no entrega directamente a los MX de destino ni firma DKIM: eso lo hace el proveedor.

## La cola

| Aspecto | Valor |
| --- | --- |
| Garantía | Al menos una vez; los trabajos son idempotentes. |
| Reclamación | El trabajador marca `locked_until` (5 minutos). Si muere, otro lo retoma al caducar. |
| Reintentos | Hasta 8 intentos con espera `2^n` segundos (máximo 1 hora). Después, estado `dead`, visible en **Administración → Cola** y reintentable a mano. |
| Paralelismo | `RUSTMAIL_WORKERS` trabajadores (4 por defecto). |
| Limpieza | Los trabajos terminados (`done`) se quedan en la tabla. |

## Almacenamiento

- **SQLite** en modo WAL, con claves foráneas activadas y espera de 5 s si la base de datos está ocupada. Las migraciones de `migrations/` se aplican al arrancar (`sqlx migrate`).
- **Blobs**: un archivo por mensaje, con el MIME exacto recibido o enviado. Los adjuntos se extraen de ahí al descargarlos. Nunca se borran.
- **Memoria**: estado de las reuniones en curso (participantes, sala de espera, subsalas, permisos de derivación), contador de intentos de inicio de sesión y de peticiones por clave. Se pierde al reiniciar.

## Tiempo real

- `/api/ws` (con sesión): el servidor envía `mail_changed` y `calendar_changed`; la web vuelve a pedir los datos. No hay sincronización incremental: la tabla `changes` registra cada cambio por buzón, pensada para un futuro JMAP o IMAP.
- `/api/meet/ws/<código>`: señalización de las reuniones (ver [`docs/API.md`](API.md) para los mensajes).

## Reuniones

Las llamadas son **WebRTC en malla**: cada navegador abre una conexión con cada uno de los demás participantes de su espacio (sala principal o subsala). El servidor solo hace de **señalización**: reenvía ofertas, respuestas y candidatos ICE, decide quién está en qué espacio y quién espera en la sala de espera. Audio y vídeo nunca pasan por él (salvo, cifrados, por el TURN si hace falta). Por eso la calidad depende de los equipos y conexiones de los participantes, y el tamaño práctico de una llamada es de unas 6 a 8 personas con cámara.

## Autenticación de peticiones

```mermaid
flowchart TD
  R[Petición a /api] --> O{¿Modifica y trae Origin<br/>distinto de Host?}
  O -->|sí| F403[403 Origen no permitido]
  O -->|no| B{¿Authorization: Bearer obk_?}
  B -->|sí| K[Clave: válida, no caducada,<br/>dueño activo, límite 120/min]
  K --> S{¿Ruta solo web?}
  S -->|sí| W403[403 solo desde la web]
  S -->|no| A{¿Alcance suficiente?}
  A -->|no| A403[403 alcance]
  A -->|sí| H[Manejador como el dueño]
  B -->|no| C{¿Cookie sid válida?}
  C -->|sí| H
  C -->|no| U401[401]
```

## Esquema de la base de datos

| Tabla | Migración | Contenido |
| --- | --- | --- |
| `domains` | 0001 (catch-all en 0003) | Dominios aceptados, con catch-all opcional. |
| `mailboxes` | 0001 | Direcciones que reciben correo, una por usuario (o sueltas con `add-mailbox`). |
| `threads` | 0001 | Conversaciones por buzón, desnormalizadas (asunto normalizado, resumen, contadores, última fecha) para listar sin recorrer mensajes. |
| `messages` | 0001 | Metadatos de cada mensaje: cabeceras principales, cuerpo de texto y HTML, carpeta, categoría, leído, destacado, resultados SPF/DKIM/DMARC y `blob_key`. El MIME vive en `blobs/`. |
| `thread_participants` | 0001 | Direcciones que participan en cada conversación (para el agrupado por asunto). |
| `changes` | 0001 | Registro de cambios por buzón (`modseq`), base para una futura sincronización. |
| `jobs` | 0001 | Cola persistente. |
| `users` | 0002 (`is_admin`, `disabled` y `last_login_at` en 0003) | Cuentas: correo, nombre, hash Argon2id, buzón, rol, estado y último acceso. |
| `sessions` | 0002 | SHA-256 del token, usuario, caducidad. |
| `labels`, `thread_labels` | 0002 | Etiquetas por usuario y su asignación a conversaciones. |
| `messages_fts` | 0002 | Índice de texto completo FTS5 (asunto, remitente, destinatarios, cuerpo). |
| `events`, `event_attendees` | 0002 | Eventos y sus invitados con estado. |
| `meet_rooms` | 0002 | Salas: código, nombre, propietario, sala de espera. |
| `aliases`, `alias_targets` | 0003 | Alias y listas con sus destinatarios. |
| `settings` | 0003 | Ajustes clave-valor de la interfaz (relay, modo de entrada, secreto, ICE). |
| `api_keys` | 0004 | Claves de API: usuario, nombre, prefijo visible, SHA-256 de la clave, alcance, creación, último uso y caducidad. |

Borrar un usuario borra en cascada su buzón, sus conversaciones y mensajes, sesiones, claves, etiquetas, eventos y salas; los archivos de `blobs/` se quedan.

## Decisiones y límites de diseño

- **Un proceso y SQLite**: instalación y copias triviales y un solo servidor pequeño basta para una organización de decenas de personas. No hay escalado horizontal: dos procesos `rustmail` sobre la misma base de datos no están soportados.
- **Sin IMAP, POP ni SMTP de envío para clientes**: el acceso es por la web, la API, la CLI y MCP.
- **Envío siempre por relay**: entregar directamente desde una IP de VPS da mala entregabilidad; un proveedor resuelve reputación, DKIM y rebotes.
- **El `BlobStore` es una interfaz**: el adaptador de disco es el único implementado; un adaptador S3 encajaría detrás de la misma interfaz.
