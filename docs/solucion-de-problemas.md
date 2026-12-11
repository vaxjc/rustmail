---
title: Solución de problemas
description: Diagnóstico de los problemas más habituales de RustMail, como correo que no llega, correo en spam, cola de envío, acceso, claves de API, videollamadas, certificados y espacio en disco.
section: operar
order: 3
---

# Solución de problemas

Esta página reúne los problemas más habituales al instalar y usar RustMail, con la causa probable y cómo comprobarla. Antes de nada, mira el registro del servidor: casi todos los errores dejan ahí una línea con el motivo.

```sh
cd /opt/rustmail/deploy
docker compose logs -f rustmail          # RustMail
docker compose logs -f caddy           # certificados y HTTPS
journalctl -o rustmail -f                # sin Docker
```

Para más detalle, pon `RUST_LOG=info,rustmail=debug` en `deploy/.env` y ejecuta `docker compose up -d`.

## Correo entrante

### No llega correo de Internet (SMTP directo)

1. Desde **otra** máquina: `nc -vz mail.empresa.com 25`. Debe responder `220 mail.empresa.com ESMTP rustmail`. Si no conecta, el puerto 25 está bloqueado por el proveedor o el cortafuegos. AWS, Azure, DigitalOcean y otras nubes lo bloquean por defecto: pide el desbloqueo o pasa a [Cloudflare Email Routing](recepcion-de-correo.md#opción-b-cloudflare-email-routing-manual).
2. `dig +short MX empresa.com` debe devolver `mail.empresa.com.`, y `dig +short mail.empresa.com` la IP del servidor.
3. La dirección debe existir como cuenta o alias, o haber un catch-all. Si no, RustMail responde `550 5.1.1` y el remitente recibe un rebote.
4. Mira la comprobación en **Administración → Dominios → DNS**.

### No llega correo (Cloudflare)

Mira Email Routing → *Activity* en Cloudflare y `npx wrangler tail` en `deploy/cloudflare`:

| Síntoma en el Worker | Causa |
| --- | --- |
| `401` | El secreto del Worker no coincide con el de RustMail. Cópialo de nuevo desde **Administración → Envío y recepción** con `npx wrangler secret put RUSTMAIL_INBOUND_SECRET`. |
| `403` | Una regla WAF o *Bot Fight Mode* de Cloudflare bloquea al Worker antes de llegar a RustMail. |
| `413` | El mensaje supera el tamaño máximo. |
| Error de conexión o tiempo agotado | `RUSTMAIL_INBOUND_URL` no es accesible desde Internet (túnel caído, DNS). |
| `404` | Ninguna de las direcciones existe en RustMail: el Worker rechaza el mensaje y el remitente recibe un rebote. Si solo algunas no existen, RustMail entrega a las demás y responde `202`. |

El modo de entrada elegido en **Administración → Envío y recepción** solo cambia qué registros DNS espera la comprobación; `/api/inbound` acepta mensajes con el secreto correcto en cualquier modo.

### Un mensaje legítimo muestra el aviso de DMARC

RustMail no confía en las cabeceras del mensaje: calcula SPF, DKIM y DMARC con el DNS. Un reenvío automático desde otro servidor (por ejemplo, una regla de reenvío en otro proveedor) suele romper SPF y a veces DKIM. Si el aviso aparece en correo que llega por Cloudflare Email Routing, comprueba que el remitente tiene bien su propio DNS. Ver [Seguridad](seguridad.md#correo-entrante).

## Correo saliente

### El correo externo no sale o se queda en la cola

- Configura el servidor de envío en **Administración → Envío y recepción** y pulsa **Enviar prueba**. El error que muestra es el del proveedor.
- Mira **Administración → Cola**. Cada envío se reintenta automáticamente con esperas crecientes, pero tras 8 intentos (unos 4 minutos) pasa a **fallido** y **ya no se reintenta solo**, aunque después configures el relay. Corrige la causa y pulsa **Reintentar** en cada trabajo (o `rustmail-cli admin queue --retry job_…`).
- «No hay relay de salida configurado»: no hay relay ni en la interfaz ni en `RUSTMAIL_RELAY_URL`.

### Error de autenticación con el relay

- **Amazon SES**: usa las credenciales **SMTP** (no las claves IAM de acceso) de la **misma región** que `email-smtp.<región>.amazonaws.com`.
- **Cloudflare Email Service**: el usuario es literalmente `api_token` y la contraseña, un token de API con el permiso *Email Sending: Edit*; el dominio del remitente debe estar dado de alta en Email Service.
- En `RUSTMAIL_RELAY_URL`, codifica los caracteres especiales de la contraseña (`/`→`%2F`, `+`→`%2B`, `=`→`%3D`, `@`→`%40`). La interfaz no tiene este problema.

### Mis correos llegan a spam

- En **Dominios → DNS**, SPF, DKIM y DMARC deben estar en **Correcto**.
- En el correo recibido (con la opción «Mostrar original» o «Ver código fuente» de tu cliente de correo), `SPF`, `DKIM` y `DMARC` deben dar `PASS`, y DKIM debe firmar con `d=empresa.com`, no con el dominio del proveedor.
- Un solo registro `v=spf1` por nombre: con dos, ambos fallan.
- Las cuentas nuevas de SES están en *sandbox* hasta que pidas acceso de producción; en el plan gratuito de Cloudflare solo se puede enviar a direcciones verificadas.
- Un dominio nuevo necesita unos días de envíos moderados para ganar reputación.

Ver [Envío de correo](envio-de-correo.md) y [Dominios y DNS](dominios-y-dns.md).

### «La dirección … no existe en la organización» al enviar

Si escribes a una dirección de **tu propio dominio** que no existe como cuenta ni alias, el envío falla entero. Revisa la dirección o crea el alias.

## Acceso

### He perdido la contraseña del administrador

RustMail no tiene recuperación de contraseña por correo. Según el caso:

- **Hay otro administrador**: que restablezca la contraseña en **Administración → Usuarios**. Esto cierra todas las sesiones de esa cuenta.
- **Eres el único administrador, pero sigues teniendo una sesión abierta** (por ejemplo, en otro navegador): cambia la contraseña en **Configuración de la cuenta**.
- **Tienes una clave de API `admin` y la CLI**: puedes crear otra cuenta administradora con `rustmail-cli admin users add rescate@empresa.com --name "Rescate" --admin` y, desde ella, restablecer la contraseña de la tuya.
- **No tienes ninguna de las anteriores**: necesitas acceso al servidor. `rustmail add-user` **no** sirve por sí solo, porque solo el primer usuario de la instalación es administrador. Crea una cuenta y márcala como administradora directamente en la base de datos:

```sh
cd /opt/rustmail/deploy
docker compose exec rustmail rustmail add-user rescate@empresa.com "Rescate" 'una-contraseña-larga'
docker compose exec rustmail sqlite3 /data/rustmail.db \
  "UPDATE users SET is_admin = 1 WHERE email = 'rescate@empresa.com';"
```

Sin Docker:

```sh
sudo -o rustmail env RUSTMAIL_DATABASE_URL='sqlite:///var/lib/rustmail/rustmail.db?mode=rwc' \
  RUSTMAIL_BLOB_DIR=/var/lib/rustmail/blobs \
  /opt/rustmail/bin/rustmail add-user rescate@empresa.com "Rescate" 'una-contraseña-larga'
sudo -o rustmail sqlite3 /var/lib/rustmail/rustmail.db \
  "UPDATE users SET is_admin = 1 WHERE email = 'rescate@empresa.com';"
```

Entra con esa cuenta, restablece la contraseña de la tuya y desactiva o borra la de rescate. Haz una copia de seguridad antes de tocar la base de datos.

### «Demasiados intentos»

Tras 10 contraseñas incorrectas para la misma dirección en 15 minutos, RustMail responde `429`. Espera a que pase la ventana. El contador vive en memoria: reiniciar el servidor lo borra.

### «Origen no permitido» (403) al guardar cambios

Algún proxy delante de RustMail está cambiando la cabecera `Host`. Debe llegar a RustMail el mismo nombre que ve el navegador. También ocurre si abres la web por un nombre y `RUSTMAIL_BASE_URL` u otro proxy redirige a otro.

### La sesión se cierra sola o no se mantiene

- Si `RUSTMAIL_BASE_URL` empieza por `https://`, la cookie solo se envía por HTTPS: entrar por `http://` no mantiene la sesión.
- Las sesiones duran 30 días. Cambiar la contraseña cierra las demás sesiones; desactivar una cuenta o restablecer su contraseña cierra todas.

### `/setup` dice que ya está configurado

El asistente solo funciona mientras no hay ningún usuario. Si `seed-demo` o `rustmail add-user` ya crearon uno, inicia sesión con esa cuenta (el primer usuario creado es administrador).

## API, CLI y MCP

| Mensaje | Causa |
| --- | --- |
| `401 Clave de API no válida o caducada` | La clave no existe, se ha revocado, ha caducado o su dueño está desactivado. |
| `403 La clave de API no tiene permiso para esto (alcance: read)` | Necesitas una clave con más alcance (`write` o `admin`). |
| `403 Esto solo se puede hacer desde la web, no con una clave de API` | Claves, contraseña, sesiones y asistente solo desde la web. |
| `403 Origen no permitido` desde un script | El script envía una cabecera `Origin` de otro sitio. Quítala. |
| `429 Demasiadas peticiones con esta clave` | Más de 120 peticiones por minuto con la misma clave. |
| `rustmail: … permisos …` al usar la CLI | El archivo de configuración es legible por otros usuarios: `chmod 600 ~/.config/rustmail/config.json`. |
| `Solo se admite https://` | La CLI no envía claves por `http://` salvo a `localhost`. |
| El asistente no ve herramientas de administración | El dueño de la clave no es administrador, o la clave es `read` y solo ve las consultas. |

Ver [API](api-http.md), [CLI](cli.md) y [MCP](mcp.md).

## Reuniones

### La cámara o el micrófono no funcionan

- Abre la web por `https://`: con `http://` el navegador bloquea los dispositivos (salvo en `localhost`).
- Revisa los permisos del sitio en el navegador y que otra aplicación no esté usando la cámara.

### Conecta, pero no hay audio ni vídeo entre algunos participantes

Suele ser NAT o un cortafuegos corporativo que bloquea la conexión directa. Configura TURN (ver [Reuniones](reuniones.md#configurar-turn)) y comprueba que `3478` y `49160-49200/udp` están abiertos y que `TURN_EXTERNAL_IP` es correcta si el servidor está detrás de NAT.

### La llamada va mal con muchas personas

Las llamadas son en malla: cada navegador envía su vídeo a cada participante. A partir de unas 6 a 8 personas con cámara el ancho de banda y la CPU de cada equipo se resienten. Pide que apaguen la cámara quienes no hablan, o divide la reunión en subsalas.

### Un invitado se queda «esperando» para siempre

La sala tiene sala de espera y ningún anfitrión está dentro para admitirle. Un anfitrión debe entrar en la sala, o crear las salas de demo sin sala de espera.

## Servidor

### Caddy no obtiene el certificado

El DNS de `RUSTMAIL_DOMAIN` debe apuntar al servidor y los puertos 80 y 443 estar abiertos. Con Cloudflare en modo proxy, deja el registro en nube gris hasta que exista el certificado. `docker compose logs caddy` muestra el motivo.

### La compilación de la imagen se interrumpe (killed)

Falta memoria. Añade 2 GiB de swap o compila la imagen en otra máquina y súbela a un registro.

### El disco se llena

RustMail no borra nunca los mensajes originales de `blobs/` (ni al eliminar para siempre ni al borrar una cuenta) ni purga los trabajos terminados. Comprueba el uso con `du -sh` sobre el volumen de datos y amplía el disco. Ver [Copias y actualizaciones](copias-y-actualizaciones.md#espacio-en-disco).

### «database is locked» en el registro

SQLite admite un solo escritor a la vez. RustMail espera hasta 5 segundos; si ves este error con frecuencia, revisa que no haya otro proceso (una herramienta externa, una copia con `cp` en caliente) bloqueando la base de datos.

## Si nada de esto ayuda

Recoge la versión (`rustmail-cli version` o la del repositorio), el modo de instalación, el registro del servidor alrededor del error con `RUST_LOG=info,rustmail=debug` (sin contraseñas ni claves) y los pasos para reproducirlo, y abre una incidencia en el repositorio del proyecto.
