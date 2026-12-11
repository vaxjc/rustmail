---
title: Envío de correo
description: Cómo sale el correo de RustMail — por un proveedor (Amazon SES, Cloudflare Email Service, ZeptoMail…), directamente desde tu servidor o por un servidor de envío dedicado —, cómo probarlo y cómo funcionan la cola y los reintentos.
section: administrar
order: 3
---

# Envío de correo

Para que tus correos lleguen a direcciones de otros dominios hay tres caminos:

| Método | Pros | Contras |
| --- | --- | --- |
| **Proveedor de envío** (relay SMTP): Amazon SES (recomendado), Cloudflare Email Service, ZeptoMail u otro | La reputación, los reintentos con cada destino y (normalmente) el DKIM son cosa del proveedor. Funciona aunque tu nube bloquee el puerto 25. | Un tercero ve tus correos; cuotas y verificaciones. |
| **Entrega directa** desde este servidor | Sin terceros ni cuotas. RustMail firma DKIM, consulta los MX, reintenta durante días y avisa de los rebotes. | Exige puerto 25 de salida abierto, PTR, IP limpia y **calentarla** poco a poco. |
| **Servidor RustMail propio** (servidor de envío dedicado) | Una máquina con buena IP entrega el correo de varias RustMail, que le envían con usuario y contraseña. | Tienes que mantener esa máquina y su reputación. |

Esta página explica los tres: cómo configurarlos desde la web (o el instalador), la guía de Cloudflare Email Service y de Amazon SES, la [entrega directa](#entrega-directa-desde-tu-servidor), el [servidor de envío dedicado](#servidor-de-envío-dedicado), el envío de prueba y las colas con sus reintentos.

## ¿Necesito un proveedor de envío?

| Para… | ¿Hace falta proveedor? |
| --- | --- |
| **Recibir** correo de Internet | **No.** Por SMTP directo en el puerto 25 o por Cloudflare Email Routing (gratuito). Ver [Recepción de correo](recepcion-de-correo.md). |
| Correo **entre usuarios del mismo servidor** RustMail | **No.** Se entrega dentro del propio servidor. |
| **Enviar** a direcciones de otros dominios | **Recomendado**, pero no obligatorio: RustMail también puede [entregar directamente](#entrega-directa-desde-tu-servidor). |

La entrega directa tiene exigencias que muchas instalaciones no cumplen: puerto 25 **de salida** abierto (bloqueado por casi todas las nubes grandes), una IP con buena reputación, registro PTR y semanas de calentamiento. Por eso, si no sabes qué elegir, usa un relay: él se ocupa de la reputación y de los reintentos con cada destino.

Si usas Cloudflare en las dos direcciones, todo el camino del correo puede vivir en Cloudflare: **Email Routing + Worker** para la entrada y **Email Service** para la salida.

Sin proveedor configurado, el correo a direcciones externas se queda en la cola, falla tras unos minutos de reintentos y aparece como **Fallido** en **Administración → Cola** (ver [Cola y reintentos](#cola-y-reintentos)).

## Configurarlo en RustMail

El método se elige en el asistente de instalación (paso **Envío de correo**), en el instalador (`RUSTMAIL_SEND`) o en **Administración → Modo de envío**, que ofrece las mismas opciones con sus credenciales y un botón **Probar**. Los datos detallados del relay también se editan en **Administración → Envío y recepción → Servidor de envío (SMTP de salida)**:

| Campo | Qué poner |
| --- | --- |
| Proveedor | Una plantilla: Cloudflare Email Service, Amazon SES (con selector de región), Resend, Postmark, Mailgun, Brevo, SendGrid, ZeptoMail, **Servidor RustMail propio** u **Otro**. Rellena servidor, puerto, seguridad y, si es fijo, el usuario. |
| Servidor (host) | Por ejemplo `email-smtp.eu-west-1.amazonaws.com`. |
| Puerto | 465 con TLS o 587 con STARTTLS, normalmente. |
| Seguridad | **TLS** (TLS implícito, normalmente 465), **STARTTLS** (obligatorio, normalmente 587) o **Ninguna** (no recomendado; solo para un relay en la misma máquina o red privada). |
| Usuario y contraseña | Las credenciales **SMTP** del proveedor. La contraseña no se vuelve a mostrar; si dejas el campo vacío al guardar, se conserva la actual. |

**Quitar servidor de envío** borra la configuración guardada.

También se puede configurar con la variable `RUSTMAIL_RELAY_URL` (ver [Configuración](configuracion.md)). Si hay las dos, **manda la de la web**; al quitar la de la web, se vuelve a usar la variable. La página indica de dónde sale la configuración activa.

```sh
RUSTMAIL_RELAY_URL='smtps://USUARIO:CLAVE@host:465'              # TLS implícito
RUSTMAIL_RELAY_URL='smtp://USUARIO:CLAVE@host:587?tls=required'   # STARTTLS
```

En la URL, los caracteres especiales del usuario y la clave van codificados (`/` → `%2F`, `+` → `%2B`, `=` → `%3D`, `@` → `%40`). La web evita este problema; por eso es la opción recomendada.

En cualquier caso, el remitente de cada mensaje es la dirección del usuario que lo envía (`ana@empresa.com`): el dominio debe estar verificado en el proveedor.

## Cloudflare Email Service

> **Atajo:** con un token de API, RustMail hace estos pasos sola desde la página del dominio. Ver [Configuración automática con Cloudflare](recepcion-de-correo.md#configuración-automática-con-cloudflare).

Cloudflare **Email Service** envía correo a cualquier destinatario desde un dominio que tengas en Cloudflare. Ofrece un binding para Workers, una API REST y **SMTP autenticado**, que es lo que usa RustMail. Está en **beta pública** (el SMTP también), así que su comportamiento y sus condiciones pueden cambiar.

1. **Da de alta el dominio en Email Service** dentro de la misma cuenta de Cloudflare (panel de Cloudflare → *Email* → *Email Service*, o la guía oficial: <https://developers.cloudflare.com/email-service/get-started/send-emails/>). Cloudflare publica los registros SPF y DKIM necesarios en tu zona.
2. **Crea un token de API** en *My Profile → API Tokens* con el permiso **Email Sending: Edit**, limitado a esa cuenta. Guárdalo: solo se muestra una vez.
3. **En RustMail**, plantilla **Cloudflare Email Service**:

   | Campo | Valor |
   | --- | --- |
   | Servidor | `smtp.mx.cloudflare.net` |
   | Puerto | `465` |
   | Seguridad | TLS |
   | Usuario | `api_token` (literal) |
   | Contraseña | El token de API del paso 2 |

4. **SPF**: la comprobación DNS espera `include:_spf.mx.cloudflare.net` en el SPF del dominio. Si además recibes con Email Routing, es el mismo `include`: un único registro `v=spf1 include:_spf.mx.cloudflare.net ~all` cubre las dos cosas.
5. **Prueba** con **Enviar correo de prueba** y luego con un correo real a una cuenta externa.

**Precio y límites.** Según fuentes secundarias (diciembre de 2026), el envío está incluido en el plan **Workers Paid** (5 USD/mes) con 3.000 correos al mes y después cuesta unos 0,35 USD por cada 1.000; con el plan **Free** solo se puede enviar a direcciones verificadas de tu propia cuenta. **Confírmalo en la página de precios de Cloudflare** antes de decidir: puede cambiar, sobre todo mientras el servicio está en beta.

## Amazon SES paso a paso

1. **Elige región.** En la consola de AWS, abre *Amazon Simple Email Service* en la región desde la que quieras enviar (por ejemplo `eu-west-1`). Identidades, credenciales y cuota son **por región**.
2. **Crea la identidad del dominio.** *Configuration → Identities → Create identity → Domain*: `empresa.com`. Deja **Easy DKIM** activado (RSA 2048). SES te da **tres registros CNAME** `xxxx._domainkey.empresa.com → xxxx.dkim.amazonses.com`: créalos tal cual (en Cloudflare, sin proxy). En unos minutos la identidad pasa a *Verified*.
3. **(Recomendado) MAIL FROM personalizado.** En la identidad → *Custom MAIL FROM domain*, por ejemplo `bounce.empresa.com`, con los registros que indica SES:
   - `MX bounce.empresa.com → 10 feedback-smtp.<región>.amazonses.com`
   - `TXT bounce.empresa.com → "v=spf1 include:amazonses.com ~all"`

   Así el SPF queda alineado con tu dominio para DMARC. Sin él, DMARC se apoya solo en DKIM, que también basta.
4. **Crea credenciales SMTP.** *SMTP settings → Create SMTP credentials*. AWS crea un usuario IAM con permiso de envío y te muestra un **usuario SMTP** y una **contraseña SMTP** (solo una vez).

   | Credenciales SMTP de SES | Claves de acceso IAM |
   | --- | --- |
   | Las que necesita RustMail. | **No** sirven como usuario/contraseña SMTP. |
   | La contraseña se deriva de una clave IAM y es **específica de la región**. | Valen para la API de AWS en cualquier región. |
   | El servidor es `email-smtp.<región>.amazonaws.com`. | — |

5. **Sal del sandbox.** Las cuentas nuevas solo pueden enviar a direcciones verificadas y con un límite diario bajo. *Account dashboard → Request production access*: describe el uso (correo corporativo de tu organización, sin envíos masivos, cómo gestionas rebotes y quejas). Suele resolverse en uno o dos días. Mientras tanto, verifica tu propia dirección en *Identities* para probar.
6. **Configura RustMail** con la plantilla **Amazon SES**: elige la región (el servidor se rellena solo), puerto 465 con TLS (o 587 con STARTTLS) y las credenciales SMTP del paso 4.
7. **SPF del dominio.** Publica en `empresa.com` `v=spf1 include:amazonses.com ~all` (fusionado con `include:_spf.mx.cloudflare.net` si recibes por Cloudflare). Es lo que propone **Dominios → DNS**.
8. **Prueba**: envío de prueba y un correo real. En el recibido, «Mostrar original» debe indicar `SPF: PASS`, `DKIM: PASS` con `d=empresa.com` y `DMARC: PASS`.

> RustMail aún no procesa los avisos de rebote y queja de SES (notificaciones por SNS). Revísalos en la consola de SES: si la tasa de quejas o rebotes sube, AWS puede pausar el envío. Ver [Hoja de ruta](hoja-de-ruta.md).

## Otros proveedores

| Proveedor | Servidor y puerto | Usuario | Contraseña | Qué verificar en su panel |
| --- | --- | --- | --- | --- |
| **Resend** | `smtp.resend.com`, 465 TLS | `resend` | Una API key con permiso de envío | Dominio: registros DKIM y subdominio de rebote (MX + SPF). |
| **Postmark** | `smtp.postmarkapp.com`, 587 STARTTLS | *Server API token* | El mismo *Server API token* | *Sender Signature* de dominio: DKIM (TXT) y *Return-Path* (CNAME). Pensado para correo transaccional: revisa que tu uso encaje en sus condiciones. |
| **Mailgun** | `smtp.mailgun.org` (UE: `smtp.eu.mailgun.org`), 587 STARTTLS | Credenciales SMTP del dominio | — | Dominio o subdominio: SPF (TXT), DKIM (TXT) y opcionalmente MX. |
| **Brevo** | `smtp-relay.brevo.com`, 587 STARTTLS | Usuario SMTP de *SMTP & API* | Clave SMTP (no la API key) | Autenticación del dominio: DKIM y código de verificación. |
| **Zoho ZeptoMail** | `smtp.zeptomail.com` (UE: `smtp.zeptomail.eu`, India: `smtp.zeptomail.in`), 587 STARTTLS | `emailapikey` (literal) | El token SMTP de tu *Mail Agent* | Dominio en el Mail Agent: DKIM (TXT) y el CNAME de rebote que te indique; el SPF lo cubre ese dominio de rebote. Es el servicio de Zoho pensado para enviar desde aplicaciones. |
| **Zoho Mail** | `smtp.zoho.com` (UE: `smtp.zoho.eu`), 465 TLS | Tu dirección completa de Zoho | Una contraseña de aplicación | **No recomendado como relay**: Zoho Mail es un buzón y solo deja enviar como la cuenta autenticada y sus alias, con límites diarios bajos; con varios usuarios en RustMail, el correo de los demás se rechaza. Úsalo solo si eres un único usuario. |
| **SendGrid** | `smtp.sendgrid.net`, 465 TLS (o 587 STARTTLS) | `apikey` (literal) | Una API key con permiso *Mail Send* | *Sender Authentication*: tres CNAME que cubren DKIM y SPF. |

El DKIM lo firma normalmente el proveedor con una clave para tu dominio: publica los registros que te indique. Si el dominio tiene además una clave DKIM de RustMail (se crean al usar la entrega directa o desde **Modo de envío → Firma DKIM**), RustMail firma también antes de pasar el mensaje al relay; útil con relays que no firman. Ver [Dominios y DNS](dominios-y-dns.md).

## Entrega directa desde tu servidor

Con el método **Desde este servidor (entrega directa)** (`RUSTMAIL_SEND=direct`), RustMail hace el trabajo de un servidor de correo saliente:

1. Cada mensaje externo entra en la **cola de salida directa**, con una fila por dominio de destino.
2. Busca el **MX** del dominio (si no hay, usa su registro A/AAAA, como dice el estándar; un MX nulo o un dominio inexistente es un rebote inmediato) y prueba los servidores por orden de preferencia.
3. Se presenta con `EHLO <nombre del servidor de correo>` y usa **STARTTLS** siempre que el destino lo ofrezca. Si el dominio publica **MTA-STS** en modo `enforce`, solo entrega a los MX de la política y con un certificado válido; si no, el cifrado es oportunista.
4. Firma con **DKIM** (RSA-2048 y, cuando publicas su registro, también Ed25519; selector `rustmail<aaaamm>`).
5. Respuesta **2xx**: entregado. **4xx**: se reintenta con espera creciente (5, 10, 20, 40 min, 1 h, 2 h, 3 h y luego cada 4 h) durante **5 días**. **5xx**: fallo definitivo.
6. Si un destinatario falla de forma definitiva o se agotan los 5 días, el remitente recibe un **aviso de no entrega** en español (formato DSN estándar, con las cabeceras del original). Si a las 4 horas sigue sin entregarse, recibe un aviso de **retraso** (una vez).

Por defecto solo sale por **IPv4** (muchas IPv6 de VPS no tienen PTR y los grandes buzones las rechazan). Se puede cambiar, igual que la IP de origen (si el servidor tiene varias), en **Modo de envío → Límites y calentamiento → Red**.

### Antes de activarla

**Modo de envío → ¿Puede este servidor enviar correo?** (y el instalador, y `rustmail direct-check`) comprueba y explica cómo arreglar:

| Comprobación | Por qué importa |
| --- | --- |
| **Puerto 25 de salida** | Sin él no se puede entregar. La mayoría de nubes grandes lo bloquean: hay que pedir que lo abran (formulario de soporte) o usar un proveedor. |
| **DNS inverso (PTR)** | La IP debe resolver a tu nombre de servidor (p. ej. `mail.empresa.com`) y ese nombre a la IP. Se pide al proveedor del VPS, no en tu DNS. Sin PTR, los grandes buzones rechazan o mandan a spam. |
| **Listas negras** | Spamhaus ZEN, Barracuda, SpamCop y Mailspike. Una IP heredada puede venir «sucia»: pide la baja o cambia de IP. Spamhaus no responde a resolvers públicos: si el servidor usa uno, sale como «sin comprobar». |
| **SPF** | El TXT del dominio debe incluir `ip4:<tu IP>` (RustMail propone el registro completo, conservando lo que ya tenías). |
| **DKIM** | El TXT `rustmail<aaaamm>._domainkey.<dominio>` con la clave pública. Las claves se crean solas y la privada nunca sale del servidor (cifrada en reposo si está activado). |
| **DMARC** | `_dmarc.<dominio>`; empieza con `p=none` y súbelo cuando todo pase. |

Los registros exactos aparecen debajo para copiarlos, y también en **Administración → Dominios** (que en modo directo muestra tu DKIM y tu IP en el SPF en lugar de los del proveedor).

### Límites, calentamiento y pausa

Una IP nueva no tiene reputación: si envía mucho de golpe, los grandes buzones la bloquean. RustMail aplica, configurable en **Modo de envío → Límites y calentamiento**:

| Límite | Por defecto |
| --- | --- |
| Destinatarios por remitente | 100 por hora, 500 al día |
| Destinatarios por dominio remitente | 300 por hora, 2000 al día |
| Calentamiento (tope diario total) | 50, 100, 150, 250, 400, 600, 900, 1300, 1800, 2500, 3500, 5000, 7000, 10 000 (día 1 → 14); después, sin tope global |
| Conexiones simultáneas | 2 por dominio de destino, 10 en total |
| Pausa por pico | Si en 10 minutos se encolan más de 300 destinatarios, se **pausa todo** y se avisa por correo a los administradores |

Lo que supera un límite **espera en la cola** (no se pierde ni gasta intentos). La pausa se levanta con **Reanudar** y también se puede activar a mano.

### Cola de salida directa

En **Modo de envío → Cola de salida**: pendientes, reintentando (con el último error y el MX), rebotados y entregados. **Reintentar ahora** adelanta el siguiente intento (en un rebote, vuelve a intentar los destinatarios fallidos con un plazo nuevo); **Borrar** lo descarta sin avisar al remitente.

### IP propia frente a IP compartida

Con un proveedor compartes IP con miles de remitentes cuidados por él: buena reputación desde el primer día. Con la entrega directa **tu reputación es solo tuya**: un usuario que envía spam (o una cuenta robada) puede meter la IP en listas negras y afectar a todos. Vigila la cola de rebotados, no uses la entrega directa para envíos masivos y mantén las contraseñas con segundo factor.

## Servidor de envío dedicado

Si instalas RustMail con el papel **Servidor de envío dedicado** (`RUSTMAIL_ROLE=relay`), esa máquina no tiene buzones: solo acepta correo de **otras instalaciones de RustMail** por SMTP autenticado y lo entrega directamente.

- Puertos **587** (STARTTLS) y **465** (TLS), con el certificado del servidor de correo (**Administración → Cifrado**). Sin TLS, AUTH solo se acepta desde la propia máquina.
- **Nunca es un relay abierto**: sin usuario y contraseña válidos no se acepta ningún `MAIL`/`RCPT`, sea cual sea el destino. Cada credencial puede limitarse a sus dominios remitentes (sobre y cabecera `From`). Cinco contraseñas fallidas bloquean la IP 15 minutos.
- La administración se reduce a **Servidor de envío** (estado, comprobaciones, credenciales, cola, límites y DKIM), Usuarios y Cifrado.
- Las credenciales se crean en **Credenciales → Nueva** (la contraseña se muestra una sola vez) o con `RUSTMAIL_SUBMISSION_USER`/`RUSTMAIL_SUBMISSION_PASSWORD` en el primer arranque.
- Publica en el DNS de **cada dominio cliente** el SPF con la IP del servidor de envío y su DKIM (se ven en **Firma DKIM** y en las comprobaciones).

En cada RustMail que lo use: **Modo de envío → Servidor RustMail propio**, con servidor, puerto 587, usuario y contraseña.

## Envío de prueba

En **Envío y recepción → Probar el envío**, escribe una dirección y pulsa **Enviar correo de prueba**. RustMail envía en ese momento (sin pasar por la cola), desde tu dirección, un mensaje con el asunto «Prueba de envío de RustMail».

- Si funciona, verás la confirmación y el correo llegará en segundos.
- Si falla, se muestra la respuesta del servidor SMTP («El servidor de envío respondió: …»): credenciales incorrectas, región equivocada en SES, remitente no verificado, sandbox…
- Si has cambiado algo, **guarda antes de probar**: la prueba usa la configuración guardada.

## Cola y reintentos

Esta sección describe la cola con un **relay**. Con la entrega directa, los mensajes pasan a la [cola de salida directa](#cola-de-salida-directa), con reintentos de hasta 5 días y avisos de rebote.

Al enviar a direcciones externas, RustMail guarda tu copia en **Enviados** y encola la entrega:

| Paso | Detalle |
| --- | --- |
| Destinatarios internos | Se entregan en la cola de entrada, sin pasar por el relay. |
| Destinatarios externos | Un trabajo de salida por mensaje, con todos los destinatarios externos. |
| Fallo temporal (relay caído, sin relay, error de red, respuesta 4xx) | Se reintenta con espera exponencial: 2, 4, 8… segundos, hasta 8 intentos (unos 4 minutos en total). |
| Intentos agotados o error permanente | El trabajo queda **Fallido**. |

En **Administración → Cola** verás los trabajos sin terminar (los 100 más recientes, fallidos primero) con su número de intentos, el último error y el próximo intento. **Reintentar** vuelve a poner en cola un trabajo fallido, con los intentos a cero: úsalo después de arreglar la configuración del relay. El **Resumen** muestra cuántos trabajos están pendientes y cuántos han fallado.

Límites que conviene saber:

- Si el relay **rechaza** un destinatario (por ejemplo, porque no existe), el error se trata igual que un fallo temporal y el remitente **no recibe un aviso de rebote** en su bandeja: solo queda registrado en la cola.
- Los rebotes que el proveedor genera después de aceptar el mensaje llegan como correo normal a la dirección del remitente (o al subdominio de rebote del proveedor), y RustMail no los procesa.

Ver [Hoja de ruta](hoja-de-ruta.md).
