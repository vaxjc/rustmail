---
title: Configuración
description: Referencia de todas las variables de entorno de RustMail, los ajustes que se guardan desde la interfaz (incluida la IA), sus prioridades, las variables del despliegue y los subcomandos del binario rustmail.
section: referencia
order: 1
---

# Configuración

RustMail se configura con **variables de entorno** que se leen al arrancar, más unos pocos **ajustes guardados en la base de datos** que el administrador cambia desde la interfaz sin reiniciar. Esta página recoge todas las variables con su valor por defecto, qué ajustes de la interfaz tienen prioridad sobre ellas, las variables propias del instalador, de Docker Compose, del Worker de Cloudflare y de la CLI, y los subcomandos del binario `rustmail`.

## Dónde se configuran

| Instalación | Archivo | Aplicar cambios |
| --- | --- | --- |
| Docker Compose | `deploy/.env` (a partir de `deploy/.env.example`) | `docker compose up -d` |
| systemd | `/etc/rustmail/rustmail.env` | `sudo systemctl restart rustmail` |
| Desarrollo | Variables exportadas o `scripts/dev.sh` | Reiniciar el proceso |

Con Docker, las rutas y direcciones de escucha ya están fijadas en `docker-compose.yml` y en la imagen; en `.env` solo hace falta lo de tu instalación. En `.env`, los valores con `$`, comillas, espacios o JSON van entre comillas **simples**.

## Variables del servidor

| Variable | Por defecto | Docker | Descripción |
| --- | --- | --- | --- |
| `RUSTMAIL_BASE_URL` | `http://localhost:8080` | — (obligatorio en `.env`) | URL pública completa. Se usa en los enlaces de invitaciones y reuniones. Si empieza por `https://`, la cookie de sesión lleva `Secure`. |
| `RUSTMAIL_HOSTNAME` | `mx.localhost` | — (en `.env`) | Nombre con el que se presenta el SMTP (`220 <nombre> ESMTP rustmail`). Debe ser el destino del MX y, con SMTP directo, coincidir con el DNS inverso de la IP. |
| `RUSTMAIL_HTTP_ADDR` | `127.0.0.1:8080` | `0.0.0.0:8080` | Dirección de la web y la API. Detrás de un proxy, deja `127.0.0.1`. |
| `RUSTMAIL_SMTP_ADDR` | `0.0.0.0:2525` | `0.0.0.0:2525` (publicado como `25`) | Dirección del SMTP de entrada. |
| `RUSTMAIL_DATABASE_URL` | `sqlite://data/rustmail.db?mode=rwc` | `sqlite:///data/rustmail.db?mode=rwc` | Base de datos SQLite (`mode=rwc` la crea si no existe). Solo se admite SQLite. |
| `RUSTMAIL_BLOB_DIR` | `data/blobs` | `/data/blobs` | Directorio de los mensajes originales. |
| `RUSTMAIL_WEB_DIR` | `web/dist` | `/app/web/dist` | Interfaz web compilada. Si no existe, la API funciona igual pero `/` no sirve la web. |
| `RUSTMAIL_RELAY_URL` | (vacío) | (en `.env`) | Servidor de envío como URL: `smtps://USUARIO:CLAVE@host:465` (TLS) o `smtp://USUARIO:CLAVE@host:587?tls=required` (STARTTLS). Usuario y clave codificados para URL. **El relay configurado en la interfaz tiene prioridad.** |
| `RUSTMAIL_ROLE` | `full` | (en `.env`) | `full`: RustMail completa. `relay`: servidor de envío dedicado (envío autenticado en 587/465, entrega directa siempre, administración mínima). Se lee en cada arranque. Ver [Envío de correo](envio-de-correo.md#servidor-de-envío-dedicado). |
| `RUSTMAIL_SEND` (o `RUSTMAIL_SEND_MODE`) | (vacío) | (en `.env`) | Con `direct`, el **primer** arranque activa la entrega directa. Después manda lo elegido en **Administración → Modo de envío** (ajuste `send_mode`). Los demás valores (`ses`, `cloudflare`, `zeptomail`, `smtp`) solo los usa el instalador. |
| `RUSTMAIL_DIRECT_IP_FAMILY` | `ipv4` | (en `.env`) | Entrega directa: `ipv4`, `ipv6` o `both`. |
| `RUSTMAIL_DIRECT_BIND_IPV4`, `RUSTMAIL_DIRECT_BIND_IPV6` | (vacío) | (en `.env`; requiere `network_mode: host`) | IP de origen de la entrega directa, si el servidor tiene varias. |
| `RUSTMAIL_PUBLIC_IP` | (detectada) | (en `.env`) | IP pública con la que sale el correo, si el servidor está detrás de NAT (Docker, nubes con IP privada). La usan las comprobaciones y el SPF propuesto. |
| `RUSTMAIL_SUBMISSION_ADDR` | `0.0.0.0:5587` con `RUSTMAIL_ROLE=relay`; si no, desactivado | `0.0.0.0:5587` (publicado como `587` en `RUSTMAIL_SUBMISSION_BIND`) | Envío autenticado con STARTTLS. `off` lo desactiva. |
| `RUSTMAIL_SUBMISSIONS_ADDR` | `0.0.0.0:5465` con `RUSTMAIL_ROLE=relay` | `0.0.0.0:5465` (publicado como `465`) | Envío autenticado con TLS implícito. Ambos usan el certificado del correo (**Administración → Cifrado**). |
| `RUSTMAIL_SUBMISSION_USER`, `RUSTMAIL_SUBMISSION_PASSWORD`, `RUSTMAIL_SUBMISSION_DOMAINS` | (vacío) | (en `.env`) | Primera credencial del servidor de envío (se crea al arrancar si no existe; contraseña de 16 caracteres o más) y sus dominios remitentes, separados por comas. |
| `RUSTMAIL_VERIFY_AUTH` | `true` | (en `.env`) | Comprobar SPF, DKIM y DMARC del correo entrante. Cualquier valor distinto de `true` lo desactiva (solo para pruebas sin red). |
| `RUSTMAIL_MAX_MESSAGE_BYTES` | `26214400` (25 MiB) | (en `.env`) | Tamaño máximo de un mensaje entrante, por SMTP y por `/api/inbound`, y de un mensaje enviado con sus adjuntos (y de cada archivo subido para adjuntar). |
| `RUSTMAIL_WORKERS` | `4` | (en `.env`) | Trabajos de la cola (análisis y entrega del correo recibido, envíos) en paralelo. |
| `RUSTMAIL_ICE_SERVERS` | `[{"urls":["stun:stun.cloudflare.com:3478"]}]` | (en `.env`) | Servidores STUN/TURN que se entregan a los navegadores, en JSON. **Lo configurado en la interfaz tiene prioridad.** |
| `RUSTMAIL_CLOUDFLARE_API` | `https://api.cloudflare.com/client/v4` | — | Dirección de la API de Cloudflare para la configuración automática. Solo para pruebas (un servidor simulado); no la cambies en producción. |
| `RUSTMAIL_MASTER_KEY` | (vacío) | (opcional, en `.env`) | Clave maestra del cifrado en reposo: 32 bytes en base64 (`rustmail-cli keys init` genera una). Tiene prioridad sobre el archivo. Ver [Datos en reposo](seguridad.md#datos-en-reposo). |
| `RUSTMAIL_MASTER_KEY_FILE` | `rustmail-master.key` junto al directorio de datos (con `data/rustmail.db`, `./rustmail-master.key`) | `/keys/rustmail-master.key` (volumen `rustmail-keys`); systemd: `/var/lib/rustmail-keys/rustmail-master.key` | Archivo con la clave maestra, permisos `0600` obligatorios. Si no existe y no hay datos cifrados, se genera en el primer arranque con un aviso. **Si se pierde, no se pueden recuperar los datos**: cópialo fuera del servidor. |
| `RUSTMAIL_KMS_KEY_ID` | (vacío) | — | Reservada para un proveedor KMS de la clave maestra. Aún no implementado: si se define, el servidor no arranca. |
| `RUSTMAIL_TRUSTED_PROXIES` | `loopback` (solo `127.0.0.1` y `::1`) | `private` (fijado en `docker-compose.yml`) | Proxies inversos cuyo `X-Forwarded-For` se cree, separados por comas: IP (`203.0.113.5`), redes CIDR (`172.18.0.0/16`, `2001:db8::/32`) o las palabras `loopback`, `private` (añade 10/8, 172.16/12, 192.168/16 y fc00::/7) y `none`. Si la conexión llega de uno de ellos, la IP del cliente es la primera de `X-Forwarded-For` **empezando por la derecha** que no sea otro proxy de confianza; si llega de cualquier otra IP, la cabecera se ignora. Esa IP se usa en los límites de intentos de inicio de sesión y en la lista de sesiones. Solo a esos proxies se les cree también `X-Forwarded-Host` (el nombre con el que se sirven la política MTA-STS de `mta-sts.<dominio>` y el WKD directo de `openpgpkey.<dominio>`); de cualquier otra conexión manda la cabecera `Host`. Un valor que no se entiende impide arrancar. |
| `RUSTMAIL_TRUSTED_HOSTS` | el nombre de `RUSTMAIL_BASE_URL` | (en `.env`) | Nombres aceptados en la cabecera `Host`, separados por comas (`correo.empresa.com,webmail.empresa.com`; con `:puerto` solo vale ese puerto; `*` acepta cualquiera, no recomendado). `localhost`, `127.0.0.1` y `[::1]` se aceptan siempre. Una petición con otro `Host` recibe **400**, salvo las rutas `/.well-known/` (MTA-STS, ACME, WKD y `security.txt` se sirven para cada dominio). Los mismos nombres valen como `Origin` de confianza en la protección CSRF. Los enlaces que genera RustMail (invitaciones, enlaces de Drive, correo protegido, `security.txt`) salen siempre de `RUSTMAIL_BASE_URL`, nunca de `Host`. |
| `RUSTMAIL_SOURCE_URL` | `https://github.com/vaxjc/rustmail` | (en `.env`) | Enlace «Código fuente» que muestra la web (inicio de sesión y menú de la cuenta) y que devuelve `GET /api/setup`. RustMail tiene licencia AGPL-3.0-or-later: si ejecutas una versión **modificada** para otras personas, apunta aquí al código fuente de tu versión (AGPL §13). |
| `RUSTMAIL_SECURITY_CONTACT` | (vacío) | (en `.env`) | Contacto de `/.well-known/security.txt` (correo o URL). |
| `RUST_LOG` | `info` | (en `.env`) | Nivel de registro: `error`, `warn`, `info`, `debug`, `trace`, o por módulo: `info,rustmail=debug`. |

Un valor no válido (una dirección mal escrita, JSON incorrecto en `RUSTMAIL_ICE_SERVERS`, un número que no lo es) impide arrancar y el error aparece en el registro.

**Nombres antiguos.** Antes de llamarse RustMail, el proyecto se llamaba «Órbita» (internamente, `mailcore`). Para que las instalaciones existentes sigan funcionando, cada `RUSTMAIL_X` que no esté definida se lee también como `ORBITA_X` y, después, `MAILCORE_X`; el registro avisa una vez por variable («variable obsoleta …, usa RUSTMAIL_X»). Del mismo modo, si `rustmail.db` o `rustmail-master.key` no existen pero sí `mailcore.db` u `orbita-master.key` **en la misma carpeta**, se usan esos (con aviso) y nunca se genera una clave nueva. Renombra variables y archivos cuando puedas; ver [`CHANGELOG.md`](../CHANGELOG.md).

## Ajustes guardados desde la interfaz

En **Administración → Envío y recepción** se guardan en la tabla `settings` de la base de datos. Se aplican al momento, sin reiniciar, y tienen prioridad sobre las variables de entorno:

| Ajuste | Clave | Prioridad |
| --- | --- | --- |
| Servidor de envío (host, puerto, seguridad, usuario, contraseña) | `relay` | Sobre `RUSTMAIL_RELAY_URL`. Si lo quitas en la interfaz, vuelve a usarse la variable si existe. |
| Modo de envío (`relay` o `direct`; **Administración → Modo de envío**) | `send_mode` | Sobre `RUSTMAIL_SEND=direct`, que solo cuenta en el primer arranque. |
| Entrega directa: EHLO, familia e IP de origen, IP pública, límites por remitente y dominio, calentamiento, pausa por pico, concurrencia, plazo de reintentos y aviso de retraso | `direct_send` | Sobre `RUSTMAIL_DIRECT_*` y `RUSTMAIL_PUBLIC_IP` (que solo se aplican si no hay nada guardado o, la familia, en cada arranque). |
| Pausa del envío directo | `direct_pause` | Solo en la base de datos. |
| Papel del servidor | `server_role` | Copia de `RUSTMAIL_ROLE` en cada arranque (solo lectura). |
| Modo de recepción (`smtp` o `cloudflare`) | `inbound_mode` | Solo en la base de datos. Cambia qué registros DNS espera la comprobación de dominios. |
| Secreto de entrada para Cloudflare | `inbound_secret` | Solo en la base de datos. Se genera solo la primera vez que hace falta; se puede rotar. |
| Servidores STUN/TURN | `ice_servers` | Sobre `RUSTMAIL_ICE_SERVERS`. |
| Token de la API de Cloudflare y nombre del Worker (**Administración → Dominios → Configurar con Cloudflare**) | `cloudflare` | Solo en la base de datos. |
| URL de entrada usada al configurar Cloudflare | `cloudflare_inbound_url` | Solo en la base de datos; por defecto, `RUSTMAIL_BASE_URL` + `/api/inbound`. |
| IA: proveedor, clave, modelos, funciones, cupo e instrucciones (**Administración → IA**) | `ai` | Solo en la base de datos. Ver [IA](#ia). |
| Copias cifradas programadas: activas, cada cuántas horas, cuántas se conservan y si incluyen los blobs (**Administración → Cifrado en reposo**) | `backup_schedule` | Solo en la base de datos. Se suben al S3/R2 de Drive. |

La contraseña del relay, el token de Cloudflare y las claves de los proveedores de IA nunca se devuelven por la API: la interfaz solo indica si hay uno guardado (del token y de las claves de IA, sus cuatro últimos caracteres). Todos se guardan cifrados en la base de datos con la clave maestra (formato `enc:v1:…`; ver [Datos en reposo](seguridad.md#datos-en-reposo)), igual que las credenciales S3/R2, el secreto de entrada y los secretos del segundo paso.

Las preferencias de cada usuario (las de **Correo → Configuración**: página, densidad, panel de lectura, firmas, plantillas, filtros, bloqueos, reenvío, respuesta automática, IA) se guardan en sus propias tablas, no en `settings`, y solo las cambia su dueño.

## IA

Las funciones de IA (ver [IA](ia.md)) no usan variables de entorno: todo se configura desde la interfaz y se guarda en la base de datos.

### Organización (Administración → IA)

Se guarda en `settings` con la clave `ai`. Solo administradores y solo con sesión web (`/api/admin/ai`).

| Campo | Por defecto | Descripción |
| --- | --- | --- |
| `enabled` | `false` | Activar la IA con la clave de la organización. No se puede activar con un proveedor incompleto. |
| `provider.kind` | `anthropic` | `anthropic`, `openai`, `openrouter`, `ollama` o `compatible`. |
| `provider.base_url` | (vacío = la del proveedor) | `https://api.anthropic.com`, `https://api.openai.com/v1`, `https://openrouter.ai/api/v1`, `http://localhost:11434/v1`; obligatoria con `compatible`. |
| `provider.api_key` | (vacío) | Obligatoria salvo con `ollama` y `compatible`. Se guarda cifrada y nunca se devuelve (solo sus 4 últimos caracteres). Una suscripción de Claude.ai o ChatGPT no sirve: hace falta una clave de API. |
| `provider.model`, `provider.fast_model` | (vacíos) | Modelo principal y rápido. Con Anthropic, vacíos = `claude-opus-5-5` y `claude-haiku-5-5`; con el resto hay que escribir el principal. Rápido vacío = el principal. |
| `features` | todas `true` | `writing`, `triage`, `digest`, `assistant`. |
| `allow_user_keys` | `true` | Cada usuario puede usar su propio proveedor y clave. |
| `monthly_tokens_per_user` | `0` | Cupo mensual de tokens (entrada + salida) por usuario con la clave de la organización; `0` = sin límite. |
| `org_instructions` | (vacío) | Instrucciones que se añaden a todas las peticiones; hasta 4000 caracteres. |

### Cada usuario (Correo → Configuración → IA)

Se guarda por usuario en las tablas `ai_user_settings` y `ai_organize_prefs`; solo lo cambia su dueño. Los ajustes con proveedor propio (`/api/ai/settings*`) son solo web.

| Ajuste | Por defecto | Descripción |
| --- | --- | --- |
| Apagar la IA para mi cuenta (`disabled`) | No | Ninguna función de IA usa su correo. |
| Clasificación (`triage`) | Sí | Si la organización la tiene activa. |
| Clasificar boletines y correo masivo (`triage_bulk`) | Sí | Desactivarlo ahorra tokens. |
| Aplicar etiquetas sugeridas (`auto_label`) | No | Solo etiquetas que ya existen. |
| Notificaciones inteligentes (`notify_only_important`) | No | Avisos de escritorio solo de lo importante. |
| Resumen diario (`digest`) y hora (`digest_hour`) | Sí, a las 8 | Hora local **del servidor**, de 0 a 23. |
| Días para el seguimiento (`followup_days`) | 3 | De 1 a 30. |
| Instrucciones personales (`instructions`) | (vacío) | Hasta 2000 caracteres. |
| Proveedor propio (`own`) | Ninguno | Si `allow_user_keys`; mismo formato que el de la organización. Con él, el usuario puede usar la IA aunque `enabled` sea `false`, y no cuenta para el cupo. |

### Límites fijos de la IA

| Límite | Valor |
| --- | --- |
| Clasificaciones con el modelo | 60 por usuario y hora |
| Texto del correo para clasificar | 4000 caracteres (sin citas) |
| Texto de una conversación o mensaje para escribir, resumir, traducir o extraer acciones | Unos 30 000 caracteres (12 000 por mensaje) |
| Texto para reescribir | 20 000 caracteres |
| Reglas con IA | 50 por usuario; condición de hasta 300 caracteres |
| Búsqueda con IA | 500 caracteres |
| Asistente | Mensajes de hasta 8000 caracteres; 12 pasos con herramientas por petición; historial resumido a partir de 40 mensajes |
| Planificador | Resúmenes diarios: comprobación cada minuto; seguimientos: cada 30 minutos (hasta 10 enviados por usuario y pasada, de los últimos 30 días) |

## Límites fijos

No se pueden cambiar sin modificar el código:

| Límite | Valor |
| --- | --- |
| Destinatarios por mensaje entrante (SMTP) | 50 |
| Conexiones SMTP simultáneas | 500 en total, 10 por IP |
| Inactividad SMTP | 60 s |
| Destinatarios por envío | 100 por defecto; configurable (ver [Límites de envío](#límites-de-envío)) |
| Adjuntos por mensaje enviado | 50 (dentro de `RUSTMAIL_MAX_MESSAGE_BYTES`) |
| Deshacer envío | 0, 5, 10, 20 o 30 s en la web (por defecto 5); por API, de 0 a 60 s |
| Envío programado y posponer | Hasta 366 días |
| Por usuario: firmas, plantillas, etiquetas | 20, 100, 500 (etiquetas hasta 5 niveles y 80 caracteres) |
| Por usuario: filtros, remitentes bloqueados, direcciones de reenvío | 200, 1000, 20 |
| Respuesta automática | Una por remitente cada 4 días |
| Reenvío automático | Como mucho 3 saltos por mensaje; código de confirmación de 6 cifras, válido 7 días, 5 intentos |
| Duración de una sesión web | 30 días |
| Intentos de inicio de sesión | 10 por dirección cada 15 minutos (la página `/login` pide el correo y la contraseña en dos pasos) |
| Peticiones por clave de API | 120 por minuto |
| Claves de API por usuario | 50 |
| Reintentos de un envío | 8 (esperas de 2, 4, 8… segundos, como mucho 1 hora) |
| Subsalas por reunión | 50 |

## Límites de envío

En **Administración → Usuarios**, tarjeta **Límites de envío** (ajuste `send_limits`, solo con sesión web de administrador; `GET`/`PUT /api/admin/security/send-limits`). Valen para toda la organización y se aplican en el servidor a la web, la API con clave, el MCP, la CLI, las invitaciones del calendario y los envíos programados:

| Límite | Por defecto | Rango | Qué pasa al superarlo |
| --- | --- | --- | --- |
| Destinatarios por mensaje (Para + Cc + Cco) | 100 | 1–1000 | «Demasiados destinatarios: has puesto N y el máximo por mensaje es M…». Un envío programado se rechaza al programarlo. |
| Segundos mínimos entre envíos de un mismo usuario | 0 (sin límite) | 0–3600 | «Espera N segundos antes de enviar otro mensaje…». |
| Destinatarios por usuario en 24 horas (ventana deslizante) | 1000 | 0 (sin límite)–100000 | «Has alcanzado el límite diario de envío… Podrás enviar de nuevo dentro de…». |

Un envío programado que vence cuando el usuario ya no tiene cupo vuelve a **Borradores** con el motivo. Cada usuario ve su consumo en `GET /api/mail/send-limits`. En la web, el redactor sugiere pasar a **Cco** cuando hay más de 5 direcciones visibles en Para y Cc.

## Variables del despliegue

### Docker Compose (`deploy/.env`)

| Variable | Uso |
| --- | --- |
| `RUSTMAIL_DOMAIN` | Nombre de la web; Caddy pide el certificado para él. |
| `TURN_DOMAIN`, `TURN_USER`, `TURN_PASSWORD`, `TURN_EXTERNAL_IP` | coturn, con el perfil `turn`. `TURN_EXTERNAL_IP` solo si el servidor está detrás de NAT (`IP_PUBLICA` o `IP_PUBLICA/IP_PRIVADA`). |
| `CLOUDFLARE_TUNNEL_TOKEN` | Cloudflare Tunnel, con el perfil `tunnel`. |
| `RUSTMAIL_TRUSTED_PROXIES` | `private` por defecto en `docker-compose.yml`: Caddy y cloudflared llegan desde la red de Docker. Puedes acotarlo a la red de Compose (`172.18.0.0/16`). |
| `RUSTMAIL_TRUSTED_HOSTS` | Opcional: más nombres para la web además del de `RUSTMAIL_BASE_URL`. |
| `RUSTMAIL_SUBMISSION_BIND` | Interfaz en la que se publican 587 y 465 (`127.0.0.1` por defecto = no expuestos; el instalador pone `0.0.0.0` en el papel `relay`). |

### Instalador (`deploy/install.sh`)

Se pueden pasar como variables para una instalación sin preguntas:

| Variable | Valores |
| --- | --- |
| `RUSTMAIL_DOMAIN` | Nombre de la web, p. ej. `correo.empresa.com`. |
| `RUSTMAIL_MAIL_HOSTNAME` | Nombre del servidor de correo, p. ej. `mail.empresa.com`. |
| `RUSTMAIL_INBOUND` | `smtp` (por defecto) o `cloudflare`. |
| `RUSTMAIL_TURN` | `si` o `no` (por defecto). |
| `RUSTMAIL_ROLE` | `full` (por defecto) o `relay` (servidor de envío dedicado). |
| `RUSTMAIL_SEND` | `ses` (por defecto), `cloudflare`, `zeptomail`, `smtp` o `direct`. |
| `RUSTMAIL_SES_REGION`, `RUSTMAIL_SMTP_HOST`, `RUSTMAIL_SMTP_PORT`, `RUSTMAIL_SMTP_USER`, `RUSTMAIL_SMTP_PASSWORD` | Credenciales del proveedor; se guardan codificadas en `RUSTMAIL_RELAY_URL`. |
| `RUSTMAIL_RELAY_USER`, `RUSTMAIL_RELAY_PASSWORD`, `RUSTMAIL_RELAY_DOMAINS` | Papel `relay`: primera credencial (pasa a `RUSTMAIL_SUBMISSION_*`). |
| `RUSTMAIL_DRY_RUN`, `RUSTMAIL_DRY_RUN_DIR` | Ensayo sin instalar ni arrancar nada. |
| `RUSTMAIL_REPO_URL`, `RUSTMAIL_DIR` | Instalación en una línea (`curl -fsSL "$RUSTMAIL_INSTALL_URL" \| sudo bash`). |
| `RUSTMAIL_NONINTERACTIVE` | `1` para no preguntar nada (también ocurre si la entrada no es una terminal). |
| `RUSTMAIL_SKIP_OS_CHECK` | `1` para intentar instalar en un sistema distinto de Ubuntu 22.04+ o Debian 12+ (sin probar). |

### Worker de Cloudflare (`deploy/cloudflare/wrangler.toml`)

| Variable | Uso |
| --- | --- |
| `RUSTMAIL_INBOUND_URL` | `https://correo.empresa.com/api/inbound`. |
| `RUSTMAIL_INBOUND_SECRET` | El secreto de entrada; **solo** con `npx wrangler secret put`. |
| `RUSTMAIL_MAX_BYTES` | Opcional; tamaño máximo que el Worker acepta (25 MiB por defecto). |

### CLI

| Variable | Uso |
| --- | --- |
| `RUSTMAIL_URL` | Servidor. |
| `RUSTMAIL_TOKEN` | Clave de API; tiene prioridad sobre el perfil guardado. |

Ver [CLI](cli.md#variables-de-entorno-ci).

## Subcomandos de rustmail

El binario del servidor tiene, además de `serve`, unos subcomandos de mantenimiento. Leen las mismas variables de entorno, así que trabajan sobre la misma base de datos:

| Subcomando | Qué hace |
| --- | --- |
| `rustmail` o `rustmail serve` | Arranca el servidor (SMTP, web, API y trabajos). Aplica las migraciones pendientes. |
| `rustmail add-user <email> <nombre> <contraseña>` | Crea un usuario con su buzón, y el dominio si no existía. Solo el **primer** usuario de la instalación es administrador. |
| `rustmail add-mailbox <email>` | Crea un buzón (y su dominio) sin usuario. Útil para pruebas: se le puede enviar correo, pero nadie puede entrar en él. |
| `rustmail inbox <email>` | Lista las 50 conversaciones más recientes de un buzón. |
| `rustmail direct-check [--domain D]… [--hostname H] [--mx] [--no-probe] [--json]` | «¿Puede este servidor enviar correo?»: puerto 25 de salida, PTR, listas negras, SPF, DKIM y DMARC, con los registros DNS exactos. Sin `--domain`, todos los dominios. Crea las claves DKIM que falten. El instalador lo ejecuta con la entrega directa. |
| `rustmail seed-demo` | Carga datos de ejemplo: `demo@rustmail.local` y `laura@rustmail.local`, ambas con contraseña `demo1234`, con correos, eventos y una sala. **Nunca en producción.** |

Con Docker, dentro del contenedor:

```sh
cd /opt/rustmail/deploy
docker compose exec rustmail rustmail add-user ana@empresa.com "Ana Pérez" 'contraseña-larga-y-única'
docker compose exec rustmail rustmail inbox ana@empresa.com
```

La contraseña queda en el historial de la shell: para crear usuarios en producción es preferible la web (**Administración → Usuarios**) o `rustmail-cli admin users add`, que la piden sin eco. Para el primer administrador, usa el asistente `/setup`.
