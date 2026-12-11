---
title: Recepción de correo
description: Las dos formas de recibir correo de Internet en RustMail (SMTP directo en el puerto 25 o Cloudflare Email Routing con un Worker), el cifrado de la entrada (STARTTLS, certificados de Let's Encrypt, MTA-STS, TLS-RPT y DANE), el secreto de entrada, los límites y lo que aún falta.
section: administrar
order: 4
---

# Recepción de correo

RustMail recibe el correo de Internet de una de dos maneras: los servidores remitentes conectan directamente a su puerto 25 (**SMTP directo**), o Cloudflare lo recibe y un Worker se lo entrega por HTTPS (**Cloudflare Email Routing**). Ninguna de las dos necesita un proveedor de pago. Esta página compara los dos modos, explica cómo configurar cada uno, cómo cifrar la entrada (STARTTLS, MTA-STS, TLS-RPT y DANE), el secreto de entrada que protege el modo Cloudflare, qué comprueba RustMail al recibir y sus limitaciones actuales.

## Comparación

| | **SMTP directo** | **Cloudflare Email Routing** |
| --- | --- | --- |
| Puerto 25 de entrada | Imprescindible. | No hace falta. |
| IP pública | Imprescindible. | Opcional (Cloudflare Tunnel). |
| Cifrado de los remitentes hasta ti | Sí, con [STARTTLS](#cifrado-de-la-entrada) en cuanto hay certificado (Let's Encrypt automático o archivos PEM); obligatorio para los remitentes compatibles con MTA-STS en modo *Exigir*. | Sí: TLS hasta Cloudflare y HTTPS hasta RustMail. |
| DNS | Cualquier proveedor. | El dominio debe usar los DNS de Cloudflare. |
| PTR | Recomendable. | No hace falta. |
| Dependencias | Ninguna. | Cuenta de Cloudflare (Email Routing es gratuito). |
| IP del remitente para SPF | La de la conexión. | La que envía el Worker en `X-Remote-IP`, si la hay. |

El modo activo se elige en **Administración → Envío y recepción → Recepción** (**SMTP directo** o **Cloudflare Email Routing**) y cambia lo que espera la comprobación DNS. El servidor SMTP sigue escuchando en ambos modos; si no lo usas, cierra el puerto 25 (en Docker, comenta la línea `"25:2525"`).

## Opción A: SMTP directo

1. Abre el puerto 25 de entrada en el cortafuegos del proveedor y del servidor. Muchas nubes lo bloquean por defecto (AWS, Azure, DigitalOcean y otras): pide el desbloqueo o usa la opción B.
2. DNS: `A mail.empresa.com → IP` y `MX empresa.com → 10 mail.empresa.com`.
3. Pide al proveedor del servidor el **PTR** de la IP con el nombre `mail.empresa.com`, que debe coincidir con `RUSTMAIL_HOSTNAME`.
4. Comprueba desde **otra** máquina:

```sh
nc -v mail.empresa.com 25
# 220 mail.empresa.com ESMTP rustmail
```

5. Activa el cifrado: **Administración → Cifrado → Certificado automático** (ver [Cifrado de la entrada](#cifrado-de-la-entrada)).

### Cómo responde el servidor SMTP

| Situación | Respuesta |
| --- | --- |
| Mensaje guardado en disco y encolado | `250` |
| Dominio del destinatario no gestionado por RustMail (intento de relay) | `550` en `RCPT TO`, sin recibir el cuerpo |
| Dirección inexistente sin catch-all | `550` en `RCPT TO` |
| Mensaje mayor que el límite (declarado con `SIZE` o real) | `552` |
| Más destinatarios de los permitidos | `452` (el remitente envía el resto en otra transacción) |
| Demasiadas conexiones, inactividad o demasiados errores | `421` y se cierra la conexión |
| Error interno nuestro (disco, base de datos) | `451`: el remitente reintentará más tarde |
| `STARTTLS` con certificado | `220` y saludo TLS; después el cliente repite `EHLO` (todo lo anterior se olvida) |
| `STARTTLS` sin certificado | `454 4.7.0 TLS no disponible por ahora` (y no se anuncia en `EHLO`) |
| `STARTTLS` dentro de una sesión ya cifrada | `503 5.5.1 TLS ya está activo` |
| `AUTH` | `502`: el MX no acepta envío autenticado |

Límites por defecto:

| Límite | Valor | Configurable |
| --- | --- | --- |
| Tamaño de mensaje | 25 MiB | `RUSTMAIL_MAX_MESSAGE_BYTES` |
| Destinatarios por mensaje | 50 | No |
| Conexiones simultáneas | 500 | No |
| Conexiones por IP | 10 | No |
| Inactividad | 60 s | No |
| Comandos erróneos por sesión | 10 | No |

Garantía clave: RustMail solo responde `250` cuando el mensaje está escrito en disco (con `fsync`) y encolado. Si algo falla antes, responde `451` y el remitente lo reintenta: no se pierde correo.

## Cifrado de la entrada

Con el modo SMTP directo, RustMail ofrece **STARTTLS** (RFC 3207) en cuanto tiene un certificado para el nombre del servidor (`RUSTMAIL_HOSTNAME`). Es **cifrado oportunista**, como en cualquier MX de Internet: quien sabe cifrar, cifra; quien no, sigue pudiendo entregar en claro. Para que los remitentes *exijan* el cifrado con un certificado válido está **MTA-STS**; para que te cuenten cómo les va, **TLS-RPT**; y si tu DNS tiene DNSSEC, **DANE**. Todo se gestiona en **Administración → Cifrado** y en la ficha de cada dominio.

### El certificado del servidor de correo

Dos opciones; si configuras archivos, mandan sobre la automática:

1. **Automático con Let's Encrypt (ACME).** En **Administración → Cifrado → Certificado automático** marca *Pedir y renovar el certificado automáticamente* (al hacerlo aceptas las condiciones de uso de Let's Encrypt) y, si quieres, un correo de contacto. RustMail pide el certificado para `RUSTMAIL_HOSTNAME`, lo instala sin reiniciar y lo **renueva 30 días antes de caducar**. Si un intento falla, lo reintenta con esperas crecientes (1 h, 2 h, 4 h… hasta 24 h) y muestra el error. **Renovar ahora** fuerza un intento. Cómo demuestra que el nombre es suyo:
   - **HTTP (HTTP-01):** Let's Encrypt visita `http://<servidor>/.well-known/acme-challenge/<token>` y RustMail responde. El nombre del MX debe resolver a tu servidor y el **puerto 80** debe llegar a RustMail. Con el Caddy incluido, si el MX es el mismo nombre que la web no hay que hacer nada (Caddy redirige a HTTPS y le pasa la ruta a RustMail); si es otro nombre, añade al `Caddyfile`:

     ```caddy
     http://mail.empresa.com {
     	reverse_proxy rustmail:8080
     }
     ```

   - **DNS (DNS-01) por Cloudflare:** si conectaste Cloudflare (ver más abajo) y gestiona la zona del MX, RustMail publica un TXT temporal `_acme-challenge.<servidor>`, espera unos segundos y lo borra al acabar. No necesita el puerto 80. El token necesita *Zona · DNS · Editar*.
   - **Automático** (por defecto): DNS si Cloudflare está conectado y ve la zona del MX; si no, HTTP.

   Con *Usar el entorno de pruebas (staging)* se usa el directorio de pruebas de Let's Encrypt: sin límites de emisión, pero sus certificados no los acepta nadie (útil para probar el flujo). La cuenta ACME se guarda en la base de datos; el certificado y su clave, en `RUSTMAIL_TLS_DIR/acme/` (por defecto `data/tls/acme/`, la clave con permisos `0600`). El nombre del servidor debe ser público: con nombres como `mx.localhost` o `*.test` RustMail no lo intenta y lo explica.

2. **Archivos PEM** que ya tengas (de Caddy, certbot, tu CA…): `RUSTMAIL_TLS_CERT` (cadena completa) y `RUSTMAIL_TLS_KEY` (clave privada, PKCS#8, PKCS#1 o SEC1). RustMail comprueba que la clave corresponde al certificado, mira cada `RUSTMAIL_TLS_RELOAD_SECS` (30 s) si los archivos cambiaron y **los recarga en caliente**; si los nuevos están mal, sigue con los anteriores y muestra el error en Administración.

| Variable | Por defecto | Qué hace |
| --- | --- | --- |
| `RUSTMAIL_TLS_CERT`, `RUSTMAIL_TLS_KEY` | (vacías) | Certificado y clave en PEM. Van juntas. Si están, ACME no se usa. |
| `RUSTMAIL_TLS_RELOAD_SECS` | `30` | Cada cuánto se miran los PEM por si cambiaron. |
| `RUSTMAIL_TLS_DIR` | `data/tls` | Dónde guarda RustMail el certificado y las claves de ACME. |
| `RUSTMAIL_SMTPS_ADDR` | (vacía) | Escucha adicional con **TLS implícito** (estilo puerto 465), p. ej. `0.0.0.0:4650`. Sin certificado, corta las conexiones. |
| `RUSTMAIL_ACME` | `false` | Valor inicial de *Pedir el certificado automáticamente* (lo guardado en Administración manda). |
| `RUSTMAIL_ACME_EMAIL` | (vacía) | Valor inicial del correo de contacto. |
| `RUSTMAIL_ACME_STAGING` | `false` | Valor inicial de *entorno de pruebas*. |
| `RUSTMAIL_ACME_CHALLENGE` | `auto` | Valor inicial del desafío: `auto`, `http-01` o `dns-01`. |
| `RUSTMAIL_ACME_DIRECTORY` | (vacía) | Directorio ACME propio (p. ej. un Pebble de pruebas); manda sobre *staging*. |
| `RUSTMAIL_ACME_CA_ROOT` | (vacía) | Certificado raíz PEM para confiar en ese directorio propio. |

### STARTTLS en el SMTP

- `EHLO` anuncia `STARTTLS` solo si hay certificado y la sesión aún no va cifrada. Un certificado recién emitido se usa en la siguiente conexión (y en el siguiente `EHLO` de las abiertas), sin reiniciar.
- Tras `220 Listo para empezar TLS` y el saludo TLS (TLS 1.2 o 1.3), RustMail **olvida todo** lo anterior (dominio de `EHLO`, remitente, destinatarios), como pide el RFC 3207; el cliente debe volver a decir `EHLO`. Lo que el cliente hubiera mandado en claro detrás de `STARTTLS` se **descarta** (evita la inyección de comandos en la conexión cifrada).
- Un segundo `STARTTLS` dentro de TLS recibe `503`.
- Cada mensaje recibido por TLS lleva en nuestra cabecera `Received` `with ESMTPS` y la versión y cifra (`(using TLSv1.3 with cipher TLS13_AES_256_GCM_SHA384)`), y queda guardado con el mensaje (columnas `tls_version` y `tls_cipher`).
- **Exigir TLS para enviar con usuario y contraseña** no aplica: el MX no acepta `AUTH` (no hay envío autenticado por SMTP). El correo en claro de otros servidores se sigue aceptando; para pedir a los remitentes que cifren, usa MTA-STS.

Comprobarlo desde otra máquina:

```sh
openssl s_client -starttls smtp -connect mail.empresa.com:25 -servername mail.empresa.com -brief </dev/null
# Protocol version: TLSv1.3 … Verification: OK
```

### MTA-STS (por dominio)

En **Administración → Dominios → (dominio) → Cifrado de la entrada (MTA-STS)** elige:

| Modo | Qué hacen los remitentes compatibles |
| --- | --- |
| **Apagado** | Nada especial (cifran si pueden). |
| **Probando** (`testing`) | Comprueban TLS y el certificado del MX y te informan de los fallos por TLS-RPT, pero entregan igualmente. |
| **Exigir** (`enforce`) | Solo entregan por TLS con un certificado válido para el MX listado; si no, reintentan y acaban devolviendo el correo. |

**Exigir** solo se puede activar si el certificado del MX es válido para su nombre, está vigente y es de una CA pública (ni autofirmado ni de staging); si no, RustMail lo rechaza y dice por qué. Con la recepción por Cloudflare Email Routing la política lista `*.mx.cloudflare.net`, cuyos certificados son públicos, y *Exigir* no depende del certificado de RustMail. Recomendación: una o dos semanas en *Probando* sin fallos en los informes antes de pasar a *Exigir*.

RustMail sirve la política en `https://mta-sts.<dominio>/.well-known/mta-sts.txt` eligiendo el dominio por la cabecera `Host`; el HTTPS de ese nombre lo pone tu proxy o Cloudflare. Registros a publicar (la ficha del dominio los muestra con botón de copiar y la comprobación DNS dice si están bien):

| Tipo | Nombre | Valor |
| --- | --- | --- |
| `CNAME` | `mta-sts.empresa.com` | El nombre público de RustMail (el de `RUSTMAIL_BASE_URL`). |
| `TXT` | `_mta-sts.empresa.com` | `v=STSv1; id=<id>`. El `id` es un resumen de la política y **cambia cada vez que la cambias** (modo, `max_age`, MX): actualízalo para que los remitentes la vuelvan a leer. |
| `TXT` | `_smtp._tls.empresa.com` | `v=TLSRPTv1; rua=mailto:tlsrpt@empresa.com` |

Con el Caddy incluido, añade el nombre al sitio de RustMail para que Caddy obtenga su certificado (Caddy conserva `Host`):

```caddy
{$RUSTMAIL_DOMAIN}, mta-sts.empresa.com {
	reverse_proxy rustmail:8080
}
```

`max_age` (cuánto recuerdan la política los remitentes) se elige en la ficha: 1 día por defecto en *Probando* y 1 semana en *Exigir*. Al **apagar** MTA-STS, RustMail sigue sirviendo `mode: none` (con un `id` nuevo) durante el `max_age` anterior, como pide el RFC 8461, y te dice hasta cuándo mantener los registros; después, bórralos.

**Con Cloudflare conectado**, **Publicar en Cloudflare** crea el `CNAME mta-sts` con el proxy de Cloudflare (que pone el HTTPS), crea o actualiza el TXT `_mta-sts` con el `id` actual y el TXT `_smtp._tls`. Si `mta-sts.<dominio>` ya existe no lo toca. Si usas Cloudflare Tunnel, añade también `mta-sts.<dominio>` a la configuración del túnel.

### TLS-RPT: informes de los remitentes

Con el TXT `_smtp._tls` publicado, los remitentes que aplican MTA-STS o DANE envían cada día un informe JSON (normalmente comprimido con gzip) a `tlsrpt@<dominio>`. **No hace falta crear ese buzón**: RustMail acepta esa dirección en todos sus dominios (salvo que exista un usuario o alias con ese nombre), extrae los adjuntos `application/tlsrpt+gzip` o `+json`, guarda las políticas de tus dominios (ignora el resto y los informes repetidos) y los resume en **Administración → Cifrado → Informes de cifrado**: sesiones cifradas y fallidas por organización remitente y los tipos de fallo más comunes (`certificate-expired`, `starttls-not-supported`, `certificate-host-mismatch`…), de los últimos 30 días. Los informes no aparecen en ningún buzón.

### DANE (TLSA)

Si la zona de tu MX tiene **DNSSEC**, puedes publicar un registro TLSA para que los remitentes con DANE comprueben la clave del certificado:

```
_25._tcp.mail.empresa.com. TLSA 3 1 1 <SHA-256 de la clave pública>
```

**Administración → Cifrado → DANE** lo muestra listo para copiar. La comprobación DNS del dominio lo incluye cuando detecta DNSSEC (registro DS) o cuando ya hay TLSA publicado, y avisa si ninguno coincide con la clave actual. Sin DNSSEC, DANE no sirve: los remitentes lo ignoran.

Cuidados con las claves:

- Con el certificado automático, RustMail **conserva la misma clave** en cada renovación, así que el TLSA no cambia cada 60 días.
- Siempre tiene preparada una **clave siguiente** y muestra su TLSA: **publícalo ya, junto al actual**. Para cambiar de clave, espera al menos dos veces el TTL de esos registros y pulsa **Rotar a la clave siguiente**: RustMail pide un certificado con ella y prepara otra. Cuando la nueva esté en uso, borra el TLSA viejo y publica el de la nueva clave siguiente.
- Si rotas la clave (o cambias de certificado por archivos) **sin** haber publicado antes su TLSA, los remitentes con DANE dejarán de entregarte correo hasta que lo publiques.
- Con certificado por archivos, la rotación es cosa tuya: publica el TLSA de la clave nueva antes de cambiar los archivos.

RustMail no publica TLSA por su cuenta, salvo con **Publicar en Cloudflare** cuando Cloudflare tiene DNSSEC activo en la zona del MX (publica el de la clave actual y el de la siguiente).

### Por API

| Ruta | Qué hace |
| --- | --- |
| `GET /api/admin/mail-tls` | Certificado (nombres, emisor, caducidad), STARTTLS, estado de ACME y TLSA actual y siguiente. |
| `PUT /api/admin/mail-tls/acme` `{enabled, email, staging, challenge}` | Ajustes de ACME (`challenge`: `auto`, `http-01`, `dns-01`). |
| `POST /api/admin/mail-tls/acme/renew` | Pide el certificado ya. |
| `POST /api/admin/mail-tls/acme/rotate-key` | La próxima emisión (inmediata) usa la clave siguiente. |
| `GET /api/admin/mail-tls/reports` | Resumen de TLS-RPT de los últimos 30 días. |
| `GET /api/admin/domains/{id}/mail-tls` | MTA-STS del dominio: modo, política servida, `id` y registros. |
| `PUT /api/admin/domains/{id}/mail-tls` `{mode, max_age}` | `off`, `testing` o `enforce` (`409` si no se puede exigir). |
| `POST /api/admin/domains/{id}/mail-tls/cloudflare` | Publica los registros en Cloudflare (lista de pasos, como la configuración de Cloudflare). |
| `GET /.well-known/mta-sts.txt` | La política del dominio del `Host` (`mta-sts.<dominio>`), sin sesión. |
| `GET /.well-known/acme-challenge/{token}` | Respuesta al desafío HTTP-01, sin sesión. |

## Configuración automática con Cloudflare

Si el dominio usa los DNS de Cloudflare, RustMail puede hacer sola los pasos de las opciones B (recepción) y de [Cloudflare Email Service](envio-de-correo.md#cloudflare-email-service) (envío) con un **token de API de Cloudflare**. Está en **Administración → Dominios → (tu dominio) → Configurar con Cloudflare**, y también en la CLI (`rustmail-cli admin cloudflare …`) y la API.

**En tres pasos:** (1) pulsa **Crear el token en Cloudflare**: se abre el formulario de Cloudflare con los permisos ya marcados (plantilla de URL oficial de Cloudflare); pulsa *Continuar con el resumen* y *Crear token*; (2) pega el secreto en RustMail y pulsa **Conectar**; (3) pulsa **Configurar todo**, que hace la recepción y el envío seguidos.

Cloudflare no ofrece un inicio de sesión tipo «Conectar con Cloudflare» (OAuth) para aplicaciones de terceros que cada uno instala en su servidor, así que copiar y pegar el token una vez es el mínimo. El enlace preselecciona todas tus cuentas y zonas: si quieres, limítalo a tus dominios antes de crear el token. Si Cloudflare no reconociera alguno de los permisos del enlace, lo omite sin avisar; en ese caso RustMail te dirá cuál falta al configurar.

**1. El token** (si prefieres crearlo a mano: *Mi perfil → Tokens de API → Crear token → Token personalizado*) necesita estos permisos:

| Permiso | Acceso | Para qué |
| --- | --- | --- |
| Zona · DNS | Editar | Publicar registros y quitar los MX de otro proveedor (solo si lo confirmas). |
| Zona · Zona | Leer | Encontrar la zona del dominio. |
| Zona · Configuración de zona | Editar | Activar Email Routing. |
| Zona · Reglas de Email Routing | Editar | Dirigir el correo al Worker (regla catch-all). |
| Cuenta · Workers Scripts | Editar | Desplegar el Email Worker de RustMail. |
| Cuenta · Email Sending | Editar | Solo para enviar: alta del dominio en Email Service y SMTP. |

En *Recursos de zona* elige tus dominios y en *Recursos de cuenta* tu cuenta. Pega el **secreto** del token (no su ID) en RustMail; se comprueba antes de guardarlo, se guarda en la base de datos del servidor y **nunca se vuelve a mostrar**.

**2. Recibir.** Al pulsar **Configurar recepción**, RustMail:

1. Despliega el Worker `rustmail-email` con la **URL pública** de `/api/inbound` (debe ser HTTPS) y el **secreto de entrada** como secreto del Worker.
2. Si el dominio tiene MX de **otro proveedor**, se detiene y te los enseña; solo los borra si marcas *Reemplazar esos MX* (`--replace-mx` en la CLI). Ese servicio dejará de recibir el correo del dominio.
3. Activa Email Routing: Cloudflare publica sus MX y su SPF.
4. Pone la regla **catch-all** de la zona hacia el Worker. Todo el correo del dominio llega a RustMail y RustMail rechaza los buzones que no existen, así que no hay que crear una regla por cada usuario o alias. Las reglas personalizadas que ya tuvieras en Cloudflare siguen teniendo prioridad.
5. Cambia el modo de recepción de RustMail a **Cloudflare**.

**3. Enviar.** **Configurar envío** da de alta el dominio en Email Service, publica los registros que pida Cloudflare (DKIM, SPF, DMARC…) y, si lo marcas, pone Cloudflare como servidor de envío con el mismo token. Si el dominio ya tiene un SPF distinto, RustMail **no crea un segundo** (dos SPF invalidan ambos): te avisa para que lo fusiones a mano.

Cada paso queda en una lista (hecho, ya estaba, aviso o error); si algo falla a mitad, sabrás exactamente qué cambió. Repetirlo es seguro: lo que ya está bien se salta. **Desconectar** solo olvida el token; lo configurado en Cloudflare sigue funcionando.

**Por API o CLI.** Las mismas operaciones, para administradores:

| Ruta | CLI | Qué hace |
| --- | --- | --- |
| `GET /api/admin/cloudflare` | `rustmail-cli admin cloudflare status` | Si hay token y qué zonas ve. |
| `PUT /api/admin/cloudflare` `{token, worker_name?}` | `rustmail-cli admin cloudflare connect [--worker NOMBRE]` | Comprueba y guarda el token. |
| `DELETE /api/admin/cloudflare` | `rustmail-cli admin cloudflare disconnect` | Olvida el token. |
| `GET /api/admin/domains/{id}/cloudflare` | `rustmail-cli admin cloudflare check DOMINIO` | Estado de recepción y envío del dominio. |
| `POST /api/admin/domains/{id}/cloudflare/receive` `{inbound_url?, replace_mx?}` | `rustmail-cli admin cloudflare receive DOMINIO [--url URL] [--replace-mx]` | Paso 2 (recibir). Sin `replace_mx`, si hay MX de otro proveedor responde `409` y no cambia nada. |
| `POST /api/admin/domains/{id}/cloudflare/send` `{set_relay?}` | `rustmail-cli admin cloudflare send DOMINIO [--set-relay]` | Paso 3 (enviar). |

Los dos `POST` devuelven la lista de pasos (`steps`); si uno falla, la respuesta es `200` con `ok: false` y lo hecho hasta entonces (la CLI sale con error). Los errores de Cloudflare llegan como `502` con su mensaje. Ejemplos con `curl` en [API](api-http.md#configurar-cloudflare) y esquemas completos en `/api/openapi.json`.

**Avisos.** Las rutas de Email Service (envío) de la API de Cloudflare están en **beta** y pueden cambiar. De los permisos que preselecciona el enlace **Crear el token en Cloudflare**, dos (*Reglas de Email Routing* y *Email Sending*) usan identificadores que no hemos podido verificar contra la documentación de Cloudflare: si al crear el token no aparecen marcados, añádelos a mano según la tabla de arriba.

Diferencias con mailflare y otros instaladores: RustMail usa una única regla catch-all en vez de una regla por dirección, y no necesita D1, R2 ni colas en Cloudflare: el Worker solo reenvía el mensaje a tu servidor.

## Opción B: Cloudflare Email Routing (manual)

Si prefieres no dar un token a RustMail, estos son los mismos pasos hechos a mano. Cloudflare recibe el correo de tu dominio y un **Email Worker** lo reenvía a `POST /api/inbound` de tu servidor. Los archivos están en `deploy/cloudflare/` y la guía detallada en [`deploy/cloudflare/README.md`](../deploy/cloudflare/README.md).

1. **Expón RustMail por HTTPS**: con IP pública detrás del proxy de Cloudflare (SSL/TLS en **Full (strict)**) o con **Cloudflare Tunnel** si no tienes IP pública. Ver [Instalación](instalacion.md#con-cloudflare).
2. **Activa Email Routing** en el dominio (*Email → Email Routing*). Cloudflare añade sus registros MX y el SPF `include:_spf.mx.cloudflare.net`. Si ya tenías otro SPF, fusiónalos en uno solo.
3. **En RustMail**, **Administración → Envío y recepción → Recepción**: elige **Cloudflare Email Routing** y guarda. En **Datos para el Worker de Cloudflare** verás la **URL de entrada** (`https://correo.empresa.com/api/inbound`) y el **secreto compartido**.
4. **Despliega el Worker** (necesitas Node.js 20+):

```sh
cd deploy/cloudflare
# En wrangler.toml: RUSTMAIL_INBOUND_URL = "https://correo.empresa.com/api/inbound"
npx wrangler login
npx wrangler deploy
npx wrangler secret put RUSTMAIL_INBOUND_SECRET   # pega el secreto de RustMail
```

5. En *Email Routing → Routing rules*: **Catch-all → Send to a Worker → rustmail-email**.
6. Envía un correo de prueba desde fuera y mira *Email Routing → Activity* y `npx wrangler tail` si no llega.

El Worker rechaza en el propio Cloudflare los mensajes demasiado grandes (por defecto 25 MiB, `RUSTMAIL_MAX_BYTES`) y las direcciones que RustMail no conoce, así que el remitente recibe el rebote como con el SMTP directo.

Para que también la **salida** vaya por Cloudflare, configura **Cloudflare Email Service** como servidor de envío: ver [Envío de correo](envio-de-correo.md#cloudflare-email-service).

### El secreto de entrada

`/api/inbound` no usa sesión ni claves de API: lo protege un **secreto compartido** entre RustMail y el Worker.

- Es una cadena aleatoria de 64 caracteres hexadecimales que RustMail genera la primera vez que se necesita y guarda en su base de datos.
- El Worker lo envía en `Authorization: Bearer <secreto>`. RustMail lo compara en tiempo constante; si no coincide responde `401` y el mensaje no se acepta.
- **Generar nuevo secreto** lo rota al momento: el secreto anterior deja de valer, así que actualiza enseguida el del Worker (`npx wrangler secret put RUSTMAIL_INBOUND_SECRET`). Mientras no lo hagas, Cloudflare no podrá entregar.
- Guárdalo solo en `wrangler secret`, nunca en `wrangler.toml` ni en un repositorio.

La petición del Worker:

| Cabecera | Contenido |
| --- | --- |
| `Authorization` | `Bearer <secreto>` |
| `X-Envelope-From` | Remitente del sobre (vacío en rebotes). |
| `X-Envelope-To` | Destinatarios separados por comas (máximo 100). |
| `X-Remote-IP` | IP del servidor que envió, para SPF (opcional). |
| Cuerpo | Mensaje RFC 5322 crudo, `Content-Type: message/rfc822`. |

| Respuesta | Significado |
| --- | --- |
| `202 {"ok": true, "rejected": [...]}` | Aceptado para los destinatarios existentes; `rejected` lista los que no existen. |
| `401` | Secreto incorrecto. |
| `404` | Ningún destinatario existe. |
| `413` | Mayor que el tamaño máximo. |

## Qué hace RustMail con cada mensaje

Venga por donde venga, el camino es el mismo: comprobar destinatarios → guardar el mensaje original en disco → encolar → un worker lo procesa:

1. **SPF, DKIM y DMARC** calculados por RustMail consultando el DNS (con `RUSTMAIL_VERIFY_AUTH=true`). Lo que el remitente escriba en `Authentication-Results` se ignora.
2. Análisis del MIME: remitente, destinatarios, asunto, cuerpo de texto y HTML (hasta 2 MiB de cada uno se guardan para mostrar y buscar), adjuntos.
3. **Hilo**: se une a una conversación existente o abre una nueva (ver [Correo](correo.md#conversaciones)).
4. **Categoría**: Principal o Promociones.
5. Se guarda en **Recibidos** de cada buzón destinatario (para un alias, en el de cada usuario de destino) y se avisa en tiempo real a la web.

Si el mensaje no se puede analizar, el trabajo se marca como fallido sin reintentos; si el error es temporal (disco, base de datos), se reintenta. Reprocesar nunca duplica un mensaje.

## Limitaciones actuales

- **Cifrado oportunista**: sin MTA-STS en *Exigir* (o DANE), un remitente puede seguir entregando en claro y un atacante en la red podría forzarlo. MTA-STS solo lo respetan los remitentes que lo implementan.
- **MTA-STS necesita HTTPS en `mta-sts.<dominio>`**: RustMail sirve la política, pero el certificado de ese nombre lo pone tu proxy (Caddy) o Cloudflare.
- **Un solo certificado** para el nombre del MX (`RUSTMAIL_HOSTNAME`): no hay SNI con varios certificados ni MX distintos por dominio.
- **DANE** no se publica solo (salvo con Cloudflare y DNSSEC activo) y la rotación de clave es manual.
- **Sin filtro antispam** más allá de SPF/DKIM/DMARC: no hay listas negras (DNSBL), greylisting ni filtros bayesianos. Un mensaje que no pasa DMARC se entrega igualmente en Recibidos, con un aviso visible.
- **Sin envío autenticado (submission)** en los puertos 587/465: los clientes de escritorio y móvil no pueden enviar a través de RustMail, ni leer por IMAP o POP3.
- Con un único servidor, si está caído, los remitentes reintentan durante días (es el comportamiento estándar de SMTP); no hay MX secundario.

Todo esto está en la [Hoja de ruta](hoja-de-ruta.md).
