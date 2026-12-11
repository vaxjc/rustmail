---
title: Seguridad
description: Modelo de seguridad de RustMail (sesiones, cookies, CSRF, contraseñas, claves de API, secreto de entrada, correo entrante, reuniones) y recomendaciones para producción.
section: operar
order: 1
---

# Seguridad

Esta página describe cómo protege RustMail las cuentas, las sesiones, las claves de API, la entrada de correo y las reuniones; qué hace con el correo que llega de fuera; qué límites tiene hoy, y cómo endurecer una instalación en producción. La lista de comprobación de despliegue está también en [`docs/DEPLOY.md`](DEPLOY.md#12-lista-de-seguridad).

## Cuentas y contraseñas

| Medida | Detalle |
| --- | --- |
| Hash de contraseñas | **Argon2id** con los parámetros por defecto de la biblioteca `argon2`. Nunca se guarda la contraseña. |
| Longitud | Mínimo 8 caracteres (máximo 1024 bytes). No hay más reglas de complejidad: usa frases largas. |
| Inicio de sesión en dos pasos | La página `/login` pide primero el correo y después la contraseña. El primer paso no consulta al servidor (solo comprueba el formato), así que no revela qué cuentas existen; el navegador recuerda la última dirección usada. Solo se redirige a rutas internas tras entrar (`?next=`). |
| Respuestas indistinguibles | Si el correo no existe, RustMail calcula un hash igualmente para no revelar por el tiempo de respuesta qué cuentas existen. Una cuenta desactivada responde igual que una contraseña incorrecta. |
| Límite de intentos | 10 intentos fallidos por dirección en 15 minutos; después, `429` durante el resto de la ventana. El contador vive en memoria (se reinicia al reiniciar el servidor) y es por dirección, no por IP. |
| Primer administrador | Mientras no hay usuarios, `/setup` está abierto a cualquiera. Complétalo nada más arrancar. Una vez creado, responde `409`. |

Aún no hay segundo factor, passkeys, SSO ni recuperación de contraseña por correo. Ver [Hoja de ruta](hoja-de-ruta.md).

## Sesiones y cookies

| Medida | Detalle |
| --- | --- |
| Token | 32 bytes aleatorios. En la base de datos solo se guarda su **SHA-256**: una copia de la base de datos no permite suplantar sesiones. |
| Cookie `sid` | `HttpOnly`, `SameSite=Lax`, `Path=/`, y `Secure` cuando `RUSTMAIL_BASE_URL` empieza por `https://`. |
| Duración | 30 días. |
| Cierre | Cerrar sesión borra el token. Cambiar la contraseña cierra las demás sesiones; un administrador que restablece la contraseña de otro, o que le desactiva, cierra todas las suyas. Cada usuario puede cerrar sus otras sesiones en **Configuración de la cuenta**. |

## CSRF y cabeceras

- Cualquier petición a `/api` que modifique datos (todo salvo `GET`, `HEAD` y `OPTIONS`) se rechaza con `403 Origen no permitido` si trae una cabecera `Origin` cuyo host no coincide con `Host` ni con un nombre de confianza (`RUSTMAIL_TRUSTED_HOSTS`), si `Origin` es `null`, o si no trae `Origin` pero el navegador declara `Sec-Fetch-Site: cross-site` o `same-site`. Las peticiones con `Authorization: Bearer` (claves de API) no llevan cookies y no se ven afectadas. Junto con `SameSite=Lax` y los cuerpos JSON, impide que otra web actúe con tu sesión. `tests/route_audit.rs` recorre todas las rutas de la API y comprueba que ninguna cambia datos por `GET` y que todas las demás rechazan una petición entre sitios.
- Por eso el proxy de delante debe **conservar la cabecera `Host`** (Caddy y `cloudflared` lo hacen). Un `Host` que no es el de `RUSTMAIL_BASE_URL` ni está en `RUSTMAIL_TRUSTED_HOSTS` recibe `400` (salvo `/.well-known/` y `/healthz`): así un nombre ajeno que apunte a tu IP no sirve la web, y los enlaces que RustMail genera salen siempre de `RUSTMAIL_BASE_URL`.
- `X-Forwarded-For` solo se cree si la conexión llega de un proxy de confianza (`RUSTMAIL_TRUSTED_PROXIES`, por defecto solo el propio equipo), y se lee desde la derecha: un cliente no puede inventarse una IP para saltarse el límite de intentos de inicio de sesión.
- Las respuestas sin sesión de administrador no revelan la versión del servidor (en `/api/openapi.json` aparece `-`).
- Las respuestas de la API llevan `X-Content-Type-Options: nosniff` y `Referrer-Policy: same-origin`. Caddy añade `Strict-Transport-Security` (HSTS de un año) y quita la cabecera `Server`.
- Todas las respuestas llevan además `X-Content-Type-Options: nosniff`, `Permissions-Policy` (cámara, micrófono, compartir pantalla y pantalla completa solo para el propio origen; geolocalización, pagos, USB, MIDI y sensores desactivados), `Referrer-Policy: strict-origin-when-cross-origin` (salvo que la ruta fije otra, como `same-origin` en la API o `no-referrer` en el proxy de imágenes) y `X-Frame-Options: DENY` (`SAMEORIGIN` solo en las respuestas que se dejan enmarcar por el propio origen, como la vista previa de PDF de Drive).
- La aplicación web se sirve con una `Content-Security-Policy` estricta: scripts solo del propio origen (sin `eval` ni scripts en línea), conexiones y marcos solo del propio origen, `object-src 'none'`, `base-uri 'self'`, `form-action 'self'` y `frame-ancestors 'none'`. Se permiten estilos en línea porque los usa la interfaz y el HTML de los correos se pinta en un `iframe srcdoc`, que hereda la política. La API usa `default-src 'none'`.
- Con `RUSTMAIL_BASE_URL` en `https://`, RustMail envía `Strict-Transport-Security` (un año por defecto; `RUSTMAIL_HSTS_MAX_AGE` en segundos lo cambia y `0` lo desactiva).
- `/.well-known/security.txt` publica el contacto para avisos de seguridad (`Contact`, `Expires`, `Canonical`). Se configura en **Administración → Privacidad**, con `RUSTMAIL_SECURITY_CONTACT` o, por defecto, `security@` el primer dominio dado de alta.

## Claves de API

| Medida | Detalle |
| --- | --- |
| Formato | `obk_` + 32 bytes aleatorios en hexadecimal. Solo se muestran al crearlas. |
| Almacenamiento | Solo el **SHA-256** de la clave, más un prefijo visible para reconocerla. |
| Alcance | `read`, `write` o `admin`; una clave nunca supera los permisos de su dueño. `admin` solo la crea un administrador y pierde su efecto si el dueño deja de serlo. |
| Solo web | Crear o revocar claves, cambiar la contraseña, cerrar sesiones, el asistente de instalación, el reenvío automático, los ajustes de IA, el Asistente RustMail y los WebSocket no aceptan claves. Una clave robada no puede crear otras ni echar a su dueño. |
| Invalidación | Revocación inmediata, caducidad (90 días por defecto, máximo 365, o ninguna) y dueño desactivado. |
| Límite | 120 peticiones por minuto por clave. |

Ver [API](api-http.md#claves-de-api).

## Entrada de correo por HTTP (Cloudflare)

- `/api/inbound` solo acepta peticiones con el **secreto de entrada** en `Authorization: Bearer`. Es una cadena aleatoria de 32 bytes (64 hexadecimales) generada por RustMail y comparada en tiempo constante.
- Rótalo desde **Administración → Envío y recepción** si sospechas que se ha filtrado, y actualiza el Worker enseguida.
- Los mensajes que llegan por aquí siguen el mismo camino que los del SMTP: se comprueban los destinatarios, se verifica SPF/DKIM/DMARC y se aplican los mismos límites de tamaño. Ver [Recepción de correo](recepcion-de-correo.md#el-secreto-de-entrada).

## Correo entrante

| Medida | Detalle |
| --- | --- |
| Sin relay abierto | Solo se acepta correo para dominios dados de alta; el resto se rechaza en `RCPT TO` (`550`). |
| Autenticación propia | SPF, DKIM y DMARC se calculan consultando el DNS y se guardan en columnas propias. Las cabeceras `Authentication-Results` que traiga el mensaje se ignoran. DMARC usa alineación relajada con el dominio organizativo (lista de sufijos públicos). |
| Avisos sobre el remitente | Aviso rojo si el mensaje no pasa DMARC o si fallan a la vez SPF y DKIM; aviso de **posible suplantación** si dice venir de un dominio de la organización sin autenticarse; aviso si el dominio **se parece** a uno de la organización o a uno con el que sueles escribirte (caracteres que se confunden como `0rbita` u `оrbita` en cirílico, punycode `xn--`, una o dos letras de diferencia, otro sufijo o el dominio metido dentro de otro); nota si el *Reply-To* es de otro dominio y «Primera vez que recibes un correo de esta dirección» (salvo usuarios de la organización y personas a las que has escrito). El mensaje se entrega igualmente: no hay filtrado automático. |
| Hilos sin secuestro | Un mensaje solo se une a una conversación por asunto si su remitente ya participa en ella. |
| HTML saneado | El HTML se limpia en el servidor (biblioteca `ammonia`: sin scripts, formularios, manejadores de eventos ni enlaces `javascript:`) y además se pinta en un `<iframe sandbox>` sin permiso para ejecutar scripts, con una CSP que bloquea todo salvo estilos en línea e imágenes del propio origen o `data:`. Los enlaces se abren en pestaña nueva con `rel="noopener noreferrer"`. |
| Adjuntos | Se descargan siempre como archivo (`Content-Disposition: attachment`) con `Content-Security-Policy: sandbox`; los tipos HTML, SVG, XML y JavaScript se sirven como `application/octet-stream` para que nunca se ejecuten en el dominio de RustMail. Además se mira el **contenido real** (primeros bytes: ejecutables de Windows, Mach-O y ELF, PDF, ZIP y documentos de Office, OLE, imágenes, HTML, SVG, scripts, `winmail.dat`) y se compara con el tipo y la extensión declarados: si no coinciden («El contenido de este archivo no coincide con su tipo (dice PDF, es un ejecutable)») o el archivo puede ejecutar código, la web lo marca y pide confirmación antes de descargarlo. Solo se muestran en línea las imágenes PNG, JPEG, GIF y WebP cuyo contenido lo confirma; SVG siempre se descarga. |
| Cifrado (STARTTLS) | Con certificado, el SMTP ofrece STARTTLS (TLS 1.2 y 1.3, rustls) y, opcionalmente, un puerto con TLS implícito. Tras `STARTTLS` se olvida el estado de la sesión y se descarta lo que el cliente mandó en claro detrás del comando (inyección de comandos, CVE-2011-0411). La versión y la cifra quedan en la cabecera `Received` y en el mensaje. MTA-STS por dominio (*Probando* o *Exigir*; *Exigir* solo con un certificado público válido para el MX), informes TLS-RPT y TLSA para DANE: ver [Cifrado de la entrada](recepcion-de-correo.md#cifrado-de-la-entrada). |
| Certificados | La clave privada del certificado automático se guarda en `RUSTMAIL_TLS_DIR/acme/` con permisos `0600`; la cuenta ACME, en la base de datos. Los PEM configurados se recargan en caliente y, si los nuevos están mal, se sigue con los anteriores. Inclúyelos en las copias si usas DANE (la clave fija el TLSA). |
| Límites SMTP | Tamaño, destinatarios, conexiones totales y por IP, longitud de línea, inactividad y errores por sesión (ver [Recepción](recepcion-de-correo.md#cómo-responde-el-servidor-smtp)). |

Límites conocidos: el cifrado SMTP es **oportunista** salvo que actives MTA-STS en *Exigir* (o publiques DANE con DNSSEC), así que un remitente sin soporte puede seguir entregando en claro; no hay filtro antispam más allá de SPF/DKIM/DMARC, y una lista de rastreadores, por muy cuidada que esté, nunca está completa.

## Privacidad del correo

| Medida | Detalle |
| --- | --- |
| Proxy de imágenes | Las imágenes remotas (`src`, `srcset`, `background` y `url()` de CSS) se reescriben a `/api/mail/proxy?u=…&sig=…`. La firma es un HMAC-SHA256 del buzón y la URL, así que solo vale para quien puede leer el mensaje y exige sesión. RustMail descarga la imagen sin cookies ni `Referer`, con un agente genérico (`ImageProxy/1.0`): el remitente no ve la IP ni el navegador del usuario. |
| Límites del proxy | Solo `http`/`https`, sin usuario ni contraseña en la URL; 10 MB como máximo; tiempos de espera de 5 s (conexión), 10 s (respuesta) y 20 s (total); hasta 4 redirecciones, cada una revalidada; solo tipos de imagen (PNG, JPEG, GIF, WebP, AVIF, BMP, ICO; no SVG). La respuesta lleva `Cache-Control: private`, `nosniff`, `Content-Security-Policy: default-src 'none'; sandbox` y `Referrer-Policy: no-referrer`. Caché en memoria de 32 MB (2 MB por imagen, 6 h). |
| Anti-SSRF | Se rechazan direcciones privadas, de bucle local, enlace local (incluida la de metadatos `169.254.169.254`), CGNAT, documentación, multidifusión y reservadas, en IPv4 e IPv6 (también IPv4 embebida en IPv6). La comprobación se hace **después de resolver el DNS** y la conexión usa las mismas IP comprobadas, así que un nombre que resuelve a una IP interna (*DNS rebinding*) no pasa. Para pruebas, `RUSTMAIL_PROXY_ALLOW_PRIVATE` (IP o CIDR separadas por comas) abre una excepción; **no la uses en producción**: Administración → Privacidad avisa si está activa. |
| Rastreadores | Se eliminan los píxeles de seguimiento: imágenes de 1×1 o 0×0, ocultas, y las de una lista propia de servicios y rutas de seguimiento conocidos (`src/privacy/trackers.txt`). La web muestra «Se bloquearon N rastreadores» con los dominios. |
| Imágenes remotas | **Configuración → Privacidad**: *Siempre a través del proxy* (por defecto), *Preguntar* (bloqueadas hasta pulsar «Mostrar imágenes») o *Nunca*. «Mostrar siempre las imágenes de este remitente» guarda una lista por usuario; incluso entonces pasan por el proxy. |
| Enlaces | Se quitan los parámetros de seguimiento (`utm_*`, `fbclid`, `gclid`, `msclkid`, `mc_eid`, `_hsenc`… ver la lista). Si el texto visible parece otra dirección distinta del destino real, el dominio usa punycode o caracteres no latinos, es una IP o imita a un dominio de la organización, aparece «Vas a abrir: <dominio real>» antes de abrirlo. Hay una opción para confirmar siempre. |

## Registros e IP

RustMail guarda estas direcciones IP:

| Dónde | Para qué |
| --- | --- |
| Sesiones abiertas | Mostrar en **Configuración de la cuenta** desde dónde está abierta cada sesión. |
| Eventos de seguridad | Inicios de sesión, verificación en dos pasos, llaves de acceso y avisos de nuevo dispositivo. |
| Correo recibido | La IP del servidor que entregó el mensaje, para comprobar SPF. |
| Contadores de intentos fallidos | Solo durante la ventana de 15 minutos del límite de intentos. |

**Administración → Privacidad → Retención de IPs**: 7, 30 (por defecto) o 90 días; una tarea horaria borra las IP más antiguas de sesiones, eventos de seguridad, correos recibidos y trabajos de entrada ya terminados. **No registrar IPs** (0) hace que no se guarde ninguna (el SPF se sigue comprobando con la IP en memoria) y borra las ya guardadas. Con ese modo, el aviso de «nuevo dispositivo» solo distingue por navegador. El registro del servidor puede incluir la IP de una conexión SMTP en avisos excepcionales (p. ej. datos en claro tras `STARTTLS`) y, con `RUST_LOG=debug`, en el detalle de cada conexión; su retención depende de dónde se guarde ese registro (journald, Docker).

## Correo saliente

- RustMail solo envía como la dirección del usuario autenticado; no hay envío en nombre de otras direcciones.
- Las cabeceras que se construyen con datos del usuario o de un mensaje recibido (nombre visible, asunto, `In-Reply-To`, `References`, cabeceras de reglas y reenvíos) pasan por un filtro que quita saltos de línea, `NUL` y demás caracteres de control, y los identificadores de mensaje se validan (`<parte@dominio>`); uno que no lo es se descarta. Un asunto o un nombre con `\r\nBcc: …` no puede añadir destinatarios ni cabeceras (`tests/header_injection.rs`).
- **Límites de envío** por organización (destinatarios por mensaje, tiempo mínimo entre envíos y destinatarios en 24 horas) en **Administración → Usuarios**; se aplican en el servidor a la web, la API, el MCP y la CLI. Ver [Configuración](configuracion.md#límites-de-envío).
- La conexión al relay va cifrada con TLS o STARTTLS (rustls, certificados del sistema). La opción **Ninguna** solo debe usarse con un relay en la misma máquina o red privada.
- La contraseña del relay se guarda en la base de datos de RustMail (en claro, como cualquier credencial que el servidor necesite usar) y nunca se devuelve por la API. Protege la base de datos y sus copias en consecuencia, y usa credenciales exclusivas para RustMail con permiso solo de envío.

## Reuniones

- Los invitados necesitan el **código** de la sala (10 letras aleatorias). Con sala de espera, no reciben ninguna señalización ni ven quién está dentro hasta que un anfitrión les admite.
- Todos los usuarios con cuenta son anfitriones en todas las salas de la organización.
- El audio y el vídeo van cifrados de navegador a navegador (DTLS-SRTP); el servidor solo reparte la señalización y nunca ve el contenido. El chat no se guarda.
- Los invitados de una subsala no ven a quién hay en otras subsalas.
- Derivar a otra sala usa un permiso de un solo uso válido 2 minutos y limitado a esa sala.
- Las credenciales TURN se entregan a todos los participantes; la configuración incluida de coturn impide retransmitir hacia redes privadas.

Ver [Reuniones](reuniones.md#privacidad-quién-ve-qué).

## IA

Las funciones de IA vienen apagadas. Cuando se activan, RustMail envía al proveedor elegido solo lo necesario para cada función (por ejemplo, para clasificar: remitente, asunto y los primeros 4000 caracteres del texto, sin citas ni adjuntos), trata el texto de los correos como datos no confiables y el Asistente RustMail no ejecuta nada con efectos sin que el usuario pulse **Confirmar**. Con Ollama, el correo no sale del servidor. Las claves de los proveedores se guardan cifradas en la base de datos (ver [Datos en reposo](#datos-en-reposo)) y nunca se devuelven por la API. Detalles en [IA](ia.md#privacidad).

## Datos en reposo

RustMail cifra en reposo el correo, los adjuntos, los archivos de Drive, los documentos y los secretos guardados en la base de datos. Está activo siempre, sin configurar nada: en una instalación nueva se genera una clave maestra al primer arranque, y en una que ya existía todo lo anterior se cifra solo en segundo plano.

> **Si se pierde la clave maestra, no se pueden recuperar los datos.** Ni con la base de datos, ni con los blobs, ni con las copias de seguridad. Nadie (tampoco el equipo de RustMail) tiene otra copia. Guárdala **fuera del servidor** (gestor de contraseñas de la organización, caja fuerte, otra máquina) en cuanto se cree, y otra vez cada vez que la rotes.

### Jerarquía de claves

| Clave | Dónde está | Qué cifra |
| --- | --- | --- |
| **Clave maestra** (KEK, 32 bytes) | Fuera de la base de datos: variable `RUSTMAIL_MASTER_KEY` (base64), archivo `RUSTMAIL_MASTER_KEY_FILE` (permisos `0600` obligatorios) o, si no hay ninguna, el archivo `rustmail-master.key` junto al directorio de datos. Nunca se escribe en la base de datos ni en el registro. | Solo envuelve las claves de datos. |
| **Claves de datos** (DEK) | Tabla `enc_keys`, envueltas con la clave maestra (XChaCha20-Poly1305, nonce aleatorio, AAD con propósito, ámbito e id). Una activa para cifrar y una para el HMAC de deduplicación; las anteriores quedan retiradas, solo para leer. | Secretos y claves de cada blob. |
| **Clave de cada blob** | En la cabecera del propio blob, envuelta con la clave de datos. | El contenido de ese blob. |

Rotar la clave maestra solo reenvuelve las claves de datos (segundos); rotar la clave de datos solo reenvuelve las claves de cada blob (se lee y reescribe la cabecera de 128 bytes, no el contenido).

El proveedor de la clave maestra es intercambiable (`KekProvider`): hoy hay variable de entorno y archivo. Un proveedor KMS (`RUSTMAIL_KMS_KEY_ID`, para AWS KMS, Vault o similar, donde la clave nunca sale del servicio) está previsto pero **no implementado**: si se define, RustMail se niega a arrancar con un mensaje claro en lugar de seguir sin clave.

### Qué se cifra

- **Secretos** (formato `enc:v1:<id-de-clave>:<base64>`, XChaCha20-Poly1305 con el propósito como AAD, así que un valor copiado a otro sitio no se descifra): contraseña del relay, secreto de entrada de Cloudflare, token de la API de Cloudflare, claves de IA de la organización y de cada usuario (con sus ajustes), credenciales S3/R2 de Drive y de las copias, secreto del proxy de privacidad, cuentas ACME del certificado del correo, los secretos TOTP del segundo paso (activos y pendientes) y las claves privadas DKIM de la entrega directa. Las contraseñas de las credenciales del servidor de envío dedicado no se guardan: solo su hash Argon2id. Cualquier ajuste nuevo cuyo nombre contenga `secret`, `token`, `password`, `credential` o `api_key` se cifra también. Los valores antiguos en claro se leen igual y se cifran en el siguiente arranque (es idempotente). Ningún secreto se escribe en el registro.
- **Blobs** (correo original con adjuntos, archivos y versiones de Drive, documentos, subidas por partes, correo protegido): formato de flujo `ORBENC01` con segmentos de 64 KiB (construcción STREAM, XChaCha20-Poly1305 por segmento, el número de segmento y la marca de último van autenticados). Se puede leer cualquier rango (vídeo, descargas parciales, `Range`) descifrando solo los segmentos que lo cubren. Un byte alterado, segmentos intercambiados o un archivo truncado dan error, nunca datos falsos. Funciona igual en disco y en S3/R2: **el proveedor de almacenamiento solo ve texto cifrado**.
- **Deduplicación de Drive**: el hash que identifica contenidos iguales es un HMAC-SHA256 con una clave propia de la instalación, no el SHA-256 del contenido (que permitiría confirmar si alguien tiene un archivo conocido).
- **Correo protegido**: su contenido ya va cifrado con la contraseña del remitente; se deja como está y además se envuelve como cualquier otro blob.
- **Copias de seguridad** (`rustmail-cli backup create` y las programadas): cifradas enteras (ver [Copias y actualizaciones](copias-y-actualizaciones.md#copias-cifradas-de-rustmail)).

### Qué NO se cifra (sin SQLCipher)

La base de datos SQLite no se cifra entera por defecto. Quien lea el archivo `rustmail.db` (o sus `-wal`/`-shm`) puede ver:

- Metadatos del correo: remitentes, destinatarios, asuntos, fechas, carpetas y etiquetas, y el **índice de búsqueda** (texto y fragmentos de los mensajes para buscar y para la vista previa de la lista).
- Calendario, contactos, salas de reuniones, nombres y estructura de carpetas de Drive, tokens de enlaces compartidos de Drive, y el contenido de los documentos colaborativos mientras se editan (actualizaciones guardadas en la base de datos).
- Usuarios, hashes de contraseñas (Argon2id), hashes de claves de API y sesiones, registros de auditoría e IP.
- La clave privada del certificado TLS del correo, si está en archivos del disco (no en la base de datos).
- Restos en el sistema de archivos: los blobs antiguos se sobrescriben en su sitio al cifrarse y SQLite va con `secure_delete`, pero un SSD o un sistema de archivos con instantáneas puede conservar copias antiguas en claro. Si te importa, usa además cifrado de disco.
- La memoria del proceso y el `swap` (los datos se descifran en memoria para servirlos).

Si eso importa en tu caso, usa **SQLCipher** (abajo) o cifrado de disco (LUKS, el del proveedor) además del de RustMail.

### SQLCipher (opcional)

Un binario compilado con `cargo build --release --features sqlcipher` cifra también la base de datos entera (SQLCipher 4, AES-256, páginas autenticadas), con una clave derivada de la clave maestra (HMAC con una etiqueta propia; nunca se guarda). Para convertir una base de datos existente, con el servidor parado:

```sh
rustmail-cli db encrypt            # deja la copia en claro solo con --keep-plain
```

**No viene activado por defecto** porque compila SQLCipher con OpenSSL incluido (hace falta `perl`, `make` y un compilador de C, la compilación tarda bastante más y el binario crece), no está probado aún en todas las plataformas de la imagen, y la base de datos cifrada solo la puede abrir un binario con SQLCipher (herramientas como `sqlite3` o Litestream dejan de servir sin él). Con el cifrado de blobs y secretos de serie y cifrado de disco, la mayoría de instalaciones no lo necesitan. Un binario sin SQLCipher que encuentra una base de datos cifrada se niega a arrancar con un mensaje claro.

### Arranque seguro

- Si hay datos cifrados y **falta la clave maestra**, RustMail **no arranca** y explica dónde la buscó (nunca crea una nueva en ese caso: los datos quedarían ilegibles).
- Si la clave **no es la que cifró los datos** (se comprueba con una huella guardada y desenvolviendo las claves de datos), no arranca.
- Si el archivo de la clave tiene permisos más abiertos que `0600`, no arranca (`chmod 600 <archivo>`).
- En una instalación nueva sin clave, la genera (`0600`) junto al directorio de datos (con Docker, en el volumen `rustmail-keys`; con systemd, en `/var/lib/rustmail-keys/`) y muestra un aviso muy visible en el registro y en **Administración → Cifrado en reposo** para que la copies.

### Comandos

Se ejecutan en el servidor, con las mismas variables que el servicio (`rustmail-cli …` o `rustmail …`):

| Comando | Qué hace |
| --- | --- |
| `rustmail-cli keys init --out ARCHIVO` | Genera una clave maestra nueva en un archivo `0600` (sin `--out`, la imprime para ponerla en `RUSTMAIL_MASTER_KEY`). |
| `rustmail-cli keys status` | De dónde sale la clave, huella, claves de datos, rotaciones y progreso del cifrado de blobs. Nunca muestra claves. |
| `rustmail-cli keys rotate --new-key-file ARCHIVO` | **Con el servidor parado.** Reenvuelve las claves de datos con una clave maestra nueva (la genera si el archivo no existe) y comprueba que se pueden abrir. Después apunta `RUSTMAIL_MASTER_KEY_FILE` (o `RUSTMAIL_MASTER_KEY`) a la nueva y arranca. Guarda la anterior mientras tengas copias hechas con ella. |
| `rustmail-cli keys rotate --data` | Clave de datos nueva (también desde **Administración → Cifrado en reposo**, en caliente). Lo nuevo se cifra con ella, los secretos se recifran al momento y las claves de los blobs se reenvuelven en segundo plano. |
| `rustmail-cli db encrypt [--keep-plain]` | Convierte la base de datos a SQLCipher (binario con `--features sqlcipher`, servidor parado). |
| `rustmail-cli backup create --out ARCHIVO [--sin-blobs]` | Copia cifrada (base de datos consistente + blobs). |
| `rustmail-cli backup restore --in ARCHIVO [--key-file K] [--force]` | Restaura una copia (servidor parado). `--key-file` si se hizo con una clave maestra anterior. |

### Migración de una instalación existente

Al arrancar la primera vez con esta versión: se genera la clave (o se usa la configurada), se cifran los secretos en el momento y empieza en segundo plano una pasada que cifra cada blob en su sitio (misma ruta o misma clave de objeto en S3/R2, escritura a un temporal y renombrado atómico), actualiza el hash de deduplicación y guarda por dónde va: si el servidor se para, sigue donde lo dejó. Mientras dura, se leen los dos formatos. El progreso está en **Administración → Cifrado en reposo** y en `rustmail-cli keys status`.

### Rendimiento

XChaCha20-Poly1305 en software cifra a más de 1 GB/s por núcleo en un VPS normal: el coste en la entrega y la descarga de correo es despreciable frente a la red y el disco. Cada blob ocupa 128 bytes más de cabecera y 16 bytes por cada 64 KiB (un 0,02 %). Una lectura por rango descifra como mucho un segmento de más por cada extremo. La migración inicial lee y reescribe cada blob una vez (limitada por el disco o la red con S3/R2) y se hace sin bloquear el servicio.

- Con Docker, el contenedor se ejecuta como usuario sin privilegios (UID 10001). Con systemd, la unidad incluida aplica `NoNewPrivileges`, `ProtectSystem=strict`, filtros de llamadas al sistema y solo permite escribir en `/var/lib/rustmail` y `/var/lib/rustmail-keys`.

## Bóveda y PGP

Cifrado de extremo a extremo opcional para cada persona (Configuración → Cifrado), con OpenPGP. La organización puede permitir o no las claves OpenPGP y la Bóveda (Administración → Bóveda y PGP).

### Claves

- La clave se genera **en el navegador** con OpenPGP.js (Curve25519 «legacy»: EdDSA para firmar, ECDH para cifrar, formato v4; es la que leen GnuPG 2.2/2.4, Thunderbird y la mayoría de clientes). Caduca a los 2 años y se renueva sin cambiar de huella.
- La clave privada se cifra en el navegador con una clave aleatoria **K** (AES-256-GCM). K se guarda envuelta dos veces: con la contraseña (PBKDF2-HMAC-SHA256, 600 000 iteraciones, sal de 16 bytes) y con la **frase de recuperación** (24 palabras BIP39 de la lista española, 256 bits; HKDF-SHA256). El servidor guarda solo esos tres blobs y la clave pública. No hay Argon2id porque WebCrypto no lo ofrece y la CSP de la aplicación no permite WebAssembly.
- La frase se muestra una sola vez y se confirma escribiendo tres palabras al azar. Se puede regenerar con la clave desbloqueada (la anterior deja de servir).
- Al entrar, la contraseña que se acaba de escribir desbloquea la clave en el navegador (solo en memoria). «Recordar en este dispositivo» guarda K en IndexedDB envuelta con una clave AES no exportable de WebCrypto: el JavaScript de RustMail puede usarla, pero no se puede copiar fuera del navegador.
- **Cambiar la contraseña** vuelve a envolver K en el navegador; el servidor rechaza el cambio si falta el envoltorio nuevo.
- **Restablecimiento por un administrador**: el envoltorio con la contraseña queda marcado como obsoleto. La persona necesita su frase («Recuperar mi cuenta con la frase») y después asocia la contraseña nueva. Sin frase ni contraseña anterior, el correo de la Bóveda no se puede recuperar.
- Las rutas que entregan la clave cifrada o la cambian (`/api/vault/key*`) solo funcionan con sesión web, nunca con claves de API.

### Bóveda

Con la Bóveda activada, el correo que llega se cifra **al llegar** con la clave pública de la persona (rPGP en el servidor: SEIPD, AES-256) y el servidor guarda solo:

- El mensaje completo cifrado (que además va cifrado en reposo si está activado, ver [Datos en reposo](#datos-en-reposo)).
- Un sobre cifrado con el asunto, el fragmento, el comienzo del texto (para la búsqueda local) y la lista de adjuntos.
- Metadatos para entregar y ordenar: remitente, destinatarios, fecha, tamaño, carpeta, etiquetas, leído/destacado, conversación (por `In-Reply-To`/`References`; nunca por asunto), si tiene adjuntos, `Message-ID` y el resultado SPF/DKIM/DMARC.

El MIME en claro que deja el SMTP se borra en cuanto ningún otro destinatario sin Bóveda ni ningún envío pendiente lo usa (en la entrega o en un barrido cada minuto). La búsqueda del servidor solo indexa direcciones; la búsqueda del contenido usa un índice local en IndexedDB, cifrado con la clave del dispositivo. Los filtros solo aplican criterios de remitente, destinatario, adjuntos y tamaño; los de asunto o palabras se ignoran. La IA no ve ese correo (clasificación, resumen diario, redacción y las herramientas de correo del asistente se apagan; calendario y tareas siguen). Las notificaciones no muestran asunto ni texto. La API, la CLI y MCP solo ven los metadatos y el mensaje cifrado (`GET /api/vault/messages/{id}/raw`).

«Mover mi correo existente a la Bóveda» descarga cada mensaje, lo cifra en el navegador y lo sube por tandas (se puede pausar y reanudar); el servidor borra el original, lo quita del índice y, al terminar, compacta el índice de búsqueda (`optimize` de FTS5; con `secure_delete` las páginas liberadas se sobrescriben con ceros). «Salir de la Bóveda» hace lo contrario tras desactivarla. Las copias de seguridad hechas antes de migrar siguen teniendo el correo en claro.

### OpenPGP con otros

- **WKD**: con «Publicar mi clave pública», RustMail sirve la clave en `/.well-known/openpgpkey/<dominio>/hu/<hash>` (método avanzado, con un CNAME `openpgpkey.<dominio>` que muestra Administración → Dominios) y en `/.well-known/openpgpkey/hu/<hash>` (método directo). El hash es z-base32(SHA-1(parte local en minúsculas)).
- **Encontrar claves**: compañeros de la organización, contactos guardados, WKD de dominios externos (petición desde el servidor con las mismas protecciones SSRF que el proxy de imágenes: sin redirecciones, 64 KiB, 8 s) y la cabecera **Autocrypt** de correos que pasan DMARC. Lo descubierto se guarda sin verificar; una clave importada a mano o verificada no la sustituye nada descubierto. Verificar exige escribir la huella comprobada por otro canal.
- **Enviar cifrado**: el candado «Cifrado de extremo a extremo» aparece cuando todos los destinatarios tienen clave. El navegador construye el PGP/MIME (RFC 3156; firma y cifrado en un único mensaje OpenPGP; cabeceras protegidas: fuera el asunto es «...») y lo envía; la copia de Enviados va cifrada con la clave propia.
- **Recibir**: PGP/MIME cifrado o firmado y PGP en línea se descifran y verifican en el navegador, con insignias «Cifrado», «Firmado y verificado», «Firma no válida» o «Clave desconocida». El HTML descifrado pasa por DOMPurify y se muestra en el mismo iframe aislado sin scripts ni recursos remotos.

### Modelo de amenazas

Protege frente a:

- Quien obtenga la base de datos, los blobs o una copia de seguridad: el correo de la Bóveda y las claves privadas solo se abren con la contraseña o la frase de cada persona.
- Administradores de RustMail y del servidor que miran los datos guardados: no pueden leer el correo de la Bóveda ni restablecer el acceso a él.
- Proveedores de IA y búsqueda del servidor: no reciben contenido de la Bóveda.

No protege frente a:

- **Un servidor comprometido o un operador malicioso mientras se usa**: el servidor entrega el JavaScript que maneja las claves y ve la contraseña al iniciar sesión, así que podría robar K. Es el límite de todo cifrado de extremo a extremo en una web servida por el mismo proveedor.
- **El correo en tránsito por el servidor**: lo que llega de fuera está en claro en memoria y en disco unos instantes antes de cifrarse; lo que se envía sin el candado sale en claro (solo se cifra la copia de Enviados, que cifra el servidor).
- **Borradores**: se guardan en claro en el servidor mientras se redactan (al enviar con el candado se borran). Los adjuntos de un mensaje cifrado se suben al servidor antes de cifrarse y quedan como archivos subidos hasta su limpieza.
- **Metadatos**: quién escribe a quién, cuándo y cuánto, la conversación y las etiquetas siguen visibles.
- **Copia oculta en mensajes cifrados**: el mensaje cifrado lleva los identificadores de clave de todos los destinatarios, también los de CCO.
- **Equipo de la persona**: con «Recordar en este dispositivo», quien use ese navegador puede leer el correo; el índice local también vive ahí.
- Firmas: «Firmado y verificado» significa que la firma coincide con una clave conocida; solo una clave marcada como verificada garantiza a quién pertenece.

## Lecciones de otros clientes de correo

Los clientes web de correo con años de historia (de código abierto y comerciales) han sufrido, una y otra vez, los mismos tipos de fallo. RustMail se ha revisado contra cada uno; las pruebas citadas se ejecutan con `cargo test`.

| Tipo de fallo visto en otros clientes | Qué hace RustMail | Prueba |
| --- | --- | --- |
| **XSS por HTML del mensaje**: atributos con espacio de nombres, SVG animado (`<animate>`, `<set>`), `<math>`, `srcset`/`poster`/`background`, enlaces `javascript:` con entidades o saltos de línea | Saneado con lista blanca en el servidor (`ammonia`) + `iframe` con `sandbox` sin scripts + CSP estricta. SVG, MathML, formularios, `base` y `meta` se eliminan enteros. | `tests/message_rendering.rs` con el corpus `tests/fixtures/hostile/` |
| **XSS y fugas por CSS**: escapes (`\75 rl(`), comentarios dentro de palabras, `expression()`, `-moz-binding`, `behavior`, `@import`, `image-set()`, `var()` | El CSS en línea se normaliza (quita comentarios y decodifica escapes) antes de filtrarlo; se descartan las declaraciones con funciones peligrosas o barras invertidas, y toda `url()` remota pasa por el proxy de imágenes. | ídem |
| **Rastreo y fugas de IP** por imágenes remotas, fuentes o `url()` de CSS | Proxy de imágenes firmado y anti-SSRF; nunca se cargan recursos remotos directamente. | ídem |
| **Adjuntos disfrazados**: ejecutable llamado `factura.pdf`, SVG o HTML servidos en línea en el dominio del webmail | Detección por contenido, aviso y confirmación; HTML/SVG nunca en línea; `Content-Disposition: attachment` y `sandbox`. | `tests/message_rendering.rs`, `src/sniff.rs` |
| **Suplantación del remitente**: nombre visible con otra dirección (`"jefe@empresa" <x@otro>`), marcas conocidas, dominios parecidos (homógrafos, punycode, una letra cambiada) | Avisos en la cabecera del mensaje: nombre engañoso, dominio parecido, suplantación de la organización sin autenticar, `Reply-To` de otro dominio. | `spoofed_senders_are_flagged` |
| **Inyección de cabeceras** al responder o reenviar (asunto, nombre o `Message-ID` hostiles copiados a la respuesta) | Filtro de cabeceras y validación de identificadores en todos los caminos de salida. | `tests/header_injection.rs` |
| **CSRF** en acciones que cambian datos (incluidas las hechas por `GET`, como vaciar la papelera desde un enlace) | Ninguna ruta cambia datos por `GET`; comprobación de `Origin`/`Sec-Fetch-Site` en todas las demás. | `tests/route_audit.rs` |
| **Cabecera `Host` y `X-Forwarded-For` falsificadas** (enlaces de restablecimiento envenenados, límite de intentos esquivado) | Lista de nombres permitidos, enlaces solo desde `RUSTMAIL_BASE_URL`, proxies de confianza explícitos. | `tests/route_audit.rs`, `src/trust.rs` |
| **Envío masivo desde una cuenta comprometida** | Límites de envío por organización y aviso en el redactor cuando muchas direcciones quedan a la vista. | `tests/send_limits.rs` |
| **Versión expuesta** que facilita buscar fallos conocidos | La versión solo se muestra a administradores. | `tests/route_audit.rs` |

Lo que **no** cubre: un adjunto de Office con macros o un PDF malicioso siguen siendo del tipo que dicen ser, así que no se marcan; la protección final es no abrir lo que no se espera.

## Recomendaciones para producción

- [ ] Completa `/setup` justo después del primer arranque, con una contraseña larga y única.
- [ ] Sirve la web solo por HTTPS y con `RUSTMAIL_BASE_URL` en `https://`.
- [ ] Cortafuegos: solo 22, 80, 443, y 25 si recibes por SMTP directo (3478 y 49160-49200/udp con TURN). Docker publica sus puertos saltándose `ufw`: usa también el cortafuegos del proveedor.
- [ ] SSH solo con clave pública.
- [ ] `deploy/.env` con permisos `600`, fuera de cualquier repositorio.
- [ ] Credenciales del relay exclusivas para RustMail; revócalas si se filtran.
- [ ] Secreto de entrada de Cloudflare solo en `wrangler secret`.
- [ ] Pocos administradores; claves de API con el alcance mínimo y caducidad.
- [ ] `RUSTMAIL_TRUSTED_PROXIES` acotado a tu proxy (Docker: la red de Compose) y, si sirves la web con varios nombres, todos en `RUSTMAIL_TRUSTED_HOSTS`.
- [ ] Límites de envío ajustados al uso real de la organización (**Administración → Usuarios**).
- [ ] Desactiva enseguida las cuentas de quien deja la organización.
- [ ] **Copia de la clave maestra fuera del servidor**, apuntada dónde está; sin ella no hay datos ni copias.
- [ ] Copias de seguridad automáticas, cifradas y fuera del servidor; prueba a restaurarlas.
- [ ] Actualiza el sistema operativo y RustMail con regularidad.
- [ ] DMARC en `p=quarantine` en cuanto los informes estén limpios.
- [ ] Revisa periódicamente **Administración → Cola** y el registro del servidor.
