# RustMail — guía de despliegue

RustMail es un servidor autoalojado de correo, calendario y videollamadas: un único binario (`rustmail`) que
sirve la interfaz web, la API y un servidor SMTP de recepción, con los datos en SQLite y los mensajes en disco.

Esta guía cubre la puesta en producción. Archivos del kit:

| Ruta | Qué es |
|---|---|
| `Dockerfile` | Imagen multi-etapa: interfaz web (Node 20) + binario (Rust 1.94) + Debian slim. |
| `deploy/docker-compose.yml` | RustMail + Caddy (HTTPS). Perfiles opcionales `turn` (coturn) y `tunnel` (Cloudflare Tunnel). |
| `deploy/.env.example` | Todas las variables, comentadas. Se copia a `deploy/.env`. |
| `deploy/Caddyfile` | Proxy inverso con certificados automáticos. |
| `deploy/install.sh` | Instalador para un VPS Ubuntu 22.04+ / Debian 12+. |
| `deploy/turnserver.conf` | Configuración base de coturn. |
| `deploy/systemd/rustmail.service` | Servicio systemd para usar el binario sin Docker. |
| `deploy/cloudflare/` | Email Worker, `wrangler.toml`, ejemplo de `cloudflared` y su guía. |

> RustMail es un proyecto independiente. Esta guía explica cómo usar servicios de terceros (Amazon SES,
> Cloudflare, etc.), pero RustMail no está afiliado a ninguno de ellos.

---

## 1. Antes de empezar

**Necesitas:**

- Un dominio propio en el que puedas editar el DNS (p. ej. `empresa.com`).
- Un servidor Linux con almacenamiento persistente: VPS, máquina en la oficina o en casa. 1 vCPU y 1 GiB de
  RAM bastan para funcionar; para **compilar** la imagen hacen falta ~2 GiB (o swap) y 5 GiB de disco libres.
- Una cuenta en un **proveedor de envío SMTP** (Amazon SES, Resend, Postmark, Mailgun, Brevo, SendGrid…).
  RustMail no entrega directamente a los servidores de destino: todo el correo hacia Internet sale por ese
  relay, que además firma con DKIM y cuida la reputación de la IP.
- Elegir cómo **entra** el correo de Internet (sección 2).

**Nombres que usaremos en los ejemplos:**

| Nombre | Para qué |
|---|---|
| `empresa.com` | Dominio de las direcciones de correo (`ana@empresa.com`). |
| `correo.empresa.com` | Interfaz web (`RUSTMAIL_DOMAIN`, `RUSTMAIL_BASE_URL`). |
| `mail.empresa.com` | Servidor de correo: destino del MX y nombre SMTP (`RUSTMAIL_HOSTNAME`). |
| `turn.empresa.com` | Servidor TURN opcional para las reuniones. |

---

## 2. ¿Qué modo elijo?

| | **A. VPS + SMTP directo** | **B. Cloudflare (Email Routing + Worker)** |
|---|---|---|
| Entrada de correo | Los remitentes conectan al puerto 25 de tu servidor | Cloudflare recibe el correo y el Worker lo envía a `POST /api/inbound` por HTTPS |
| Puerto 25 entrante | Imprescindible | No hace falta |
| IP pública | Imprescindible | Opcional (con Cloudflare Tunnel) |
| Cifrado en la entrada | Sí: STARTTLS con certificado automático de Let's Encrypt (o tus PEM), MTA-STS y TLS-RPT; ver [Cifrado de la entrada](recepcion-de-correo.md#cifrado-de-la-entrada) | Sí (TLS hasta Cloudflare y HTTPS hasta RustMail) |
| DNS | Cualquier proveedor | El dominio debe usar los DNS de Cloudflare |
| Dependencias externas | Solo el relay de envío | Relay de envío + Cloudflare |

**Elige A** si tu proveedor permite el puerto 25 entrante, quieres el mínimo de dependencias y aceptas por ahora
la recepción sin cifrar. **Elige B** si tu proveedor bloquea el puerto 25 (AWS, Azure, DigitalOcean y otras nubes
y la mayoría de conexiones domésticas lo hacen), si el servidor no tiene IP pública, o si quieres que el correo
entrante viaje cifrado.

En los dos casos el servidor de RustMail corre en **tu** máquina. Cloudflare Workers no puede ejecutar RustMail: solo
aporta DNS, la recepción del correo y el borde HTTPS.

El modo se puede cambiar más adelante en **Administración → Envío y recepción**.

---

## 3. Opción A: VPS con Docker

### 3.1 Instalación automática

En un VPS recién creado con Ubuntu 22.04+ o Debian 12+, como root:

```bash
apt-get update && apt-get install -y git
git clone <URL-del-repositorio-de-RustMail> /opt/rustmail
cd /opt/rustmail
bash deploy/install.sh
```

El instalador:

1. Comprueba el sistema, la arquitectura y la memoria.
2. Instala Docker Engine y el plugin Compose desde el repositorio oficial de Docker (si no están).
3. Pregunta el dominio web, el nombre del servidor de correo, el modo de recepción y si quieres TURN.
4. Crea `deploy/.env` a partir de `deploy/.env.example` (solo si no existe; nunca lo sobrescribe).
5. Abre los puertos en `ufw` si está instalado (22, 80, 443 y, según el caso, 25 y los de TURN).
6. Avisa si el puerto 25 parece bloqueado y si el DNS aún no apunta al servidor.
7. Compila la imagen y arranca los contenedores.
8. Muestra los registros DNS que debes crear y los siguientes pasos.

Se puede ejecutar sin preguntas:

```bash
RUSTMAIL_DOMAIN=correo.empresa.com RUSTMAIL_MAIL_HOSTNAME=mail.empresa.com \
RUSTMAIL_INBOUND=smtp RUSTMAIL_TURN=no RUSTMAIL_NONINTERACTIVE=1 bash deploy/install.sh
```

### 3.2 Instalación manual

```bash
# 1. Docker: https://docs.docker.com/engine/install/  (Engine + plugin compose)
git clone <URL-del-repositorio-de-RustMail> /opt/rustmail
cd /opt/rustmail/deploy
cp .env.example .env && chmod 600 .env
nano .env                       # RUSTMAIL_DOMAIN, RUSTMAIL_BASE_URL, RUSTMAIL_HOSTNAME como mínimo
docker compose up -d --build    # la primera compilación tarda varios minutos
docker compose ps
```

Qué arranca:

- **rustmail**: web y API en el puerto 8080 *interno* (no publicado) y SMTP en el 2525 del contenedor, publicado
  como **25** del servidor. Datos en el volumen `rustmail_rustmail-data` (`/data` dentro del contenedor). La clave maestra del cifrado en reposo, en el volumen
  `rustmail_rustmail-keys` (`/keys/rustmail-master.key`): **cópiala fuera del servidor**; sin ella no se pueden leer los datos.
- **caddy**: puertos 80 y 443, obtiene y renueva el certificado HTTPS de `RUSTMAIL_DOMAIN` y reenvía todo a RustMail,
  WebSockets incluidos.

### 3.3 Primer acceso

1. Crea el registro DNS `A correo.empresa.com → IP del servidor` (y `AAAA` si tienes IPv6). Caddy pedirá el
   certificado en cuanto resuelva; míralo con `docker compose logs -f caddy`.
2. Abre `https://correo.empresa.com/setup`. El asistente aparece solo mientras no haya ningún usuario: crea el
   dominio de correo (`empresa.com`) y la cuenta de administrador. Hazlo enseguida después de arrancar: hasta
   entonces, cualquiera que llegue a esa URL podría completar el asistente.
3. Ve a **Administración → Envío y recepción** y configura el servidor de envío (sección 6).
4. Ve a **Administración → Dominios → DNS** y crea los registros que falten (sección 5).

También existe la vía de línea de órdenes (opcional):

```bash
docker compose exec rustmail rustmail add-user ana@empresa.com "Ana Pérez" 'una-contraseña-larga'
```

---

## 4. Opción B: Cloudflare (Email Routing + Worker + Tunnel o proxy)

Resumen (los pasos detallados están en [`deploy/cloudflare/README.md`](../deploy/cloudflare/README.md)):

1. **Pon RustMail en marcha** en un servidor propio:
   - *Con IP pública*: igual que la opción A (instalador con `RUSTMAIL_INBOUND=cloudflare`). En el DNS de Cloudflare
     crea `A correo.empresa.com` primero sin proxy (nube gris) hasta que Caddy tenga el certificado, y luego
     actívalo (nube naranja) con SSL/TLS en **Full (strict)**.
   - *Sin IP pública*: Cloudflare Tunnel. Crea un túnel en Zero Trust → Networks → Tunnels, pon su token en
     `CLOUDFLARE_TUNNEL_TOKEN` de `deploy/.env`, publica `correo.empresa.com → http://rustmail:8080` y arranca:
     ```bash
     cd deploy && docker compose --profile tunnel up -d --build rustmail cloudflared
     ```
     En este modo Caddy no se usa (Cloudflare termina el HTTPS). Para una instalación sin Docker hay un ejemplo en
     `deploy/cloudflare/cloudflared-config.yml`.
2. **Activa Email Routing** en el dominio `empresa.com` (Cloudflare añade sus MX y su SPF).
3. **Despliega el Worker** (`deploy/cloudflare/worker.js`) con `npx wrangler deploy`, después de poner tu URL en
   `RUSTMAIL_INBOUND_URL` de `wrangler.toml`.
4. En RustMail, **Administración → Envío y recepción**: modo de recepción **Cloudflare**. Copia el secreto y guárdalo
   en el Worker con `npx wrangler secret put RUSTMAIL_INBOUND_SECRET`.
5. En Email Routing → Routing rules: **Catch-all → Send to a Worker → rustmail-email**.

En este modo no necesitas el puerto 25: puedes comentar la línea `"25:2525"` de `deploy/docker-compose.yml`.

---

## 5. Registros DNS

**Administración → Dominios → DNS** muestra, para cada dominio, los registros que RustMail espera y los compara en
vivo con lo publicado (`ok`, `missing`, `mismatch`; `manual` para lo que no se puede comprobar, como el DKIM del
proveedor). Úsalo como lista de verificación final.

### Modo A (SMTP directo)

| Tipo | Nombre | Valor | Notas |
|---|---|---|---|
| A / AAAA | `correo.empresa.com` | IP del servidor | Interfaz web. |
| A / AAAA | `mail.empresa.com` | IP del servidor | Destino del MX. |
| MX | `empresa.com` | `10 mail.empresa.com` | Correo entrante. |
| TXT (SPF) | `empresa.com` | `v=spf1 include:<proveedor> ~all` | Depende del relay (ver sección 6). Un solo registro `v=spf1` por nombre. |
| CNAME / TXT (DKIM) | los que indique el proveedor | | Firma DKIM: la hace el relay. |
| TXT (DMARC) | `_dmarc.empresa.com` | `v=DMARC1; p=none; rua=mailto:dmarc@empresa.com` | Empieza con `p=none`. |
| PTR (rDNS) | IP del servidor | `mail.empresa.com` | Se configura en el panel del proveedor del VPS, no en tu DNS. Debe coincidir con `RUSTMAIL_HOSTNAME`. |

### Modo B (Cloudflare)

| Tipo | Nombre | Valor | Notas |
|---|---|---|---|
| A / AAAA o túnel | `correo.empresa.com` | IP del servidor (proxy activado) o el CNAME que crea el túnel | Interfaz web y `/api/inbound`. |
| MX (x3) | `empresa.com` | `route1/2/3.mx.cloudflare.net` | Los crea Cloudflare al activar Email Routing. |
| TXT (SPF) | `empresa.com` | `v=spf1 include:_spf.mx.cloudflare.net include:<proveedor> ~all` | Fusiona el de Cloudflare con el de tu relay en **un solo** registro. |
| CNAME / TXT (DKIM) | los que indique el proveedor | | Firma DKIM del relay. |
| TXT (DMARC) | `_dmarc.empresa.com` | `v=DMARC1; p=none; rua=mailto:dmarc@empresa.com` | |

No hace falta PTR en el modo B: tu servidor no habla SMTP con nadie.

### DMARC por etapas

1. `p=none` durante 2–4 semanas. Revisa los informes que llegan a la dirección de `rua` (crea un alias para ella).
2. Cuando todo tu correo legítimo pase SPF o DKIM alineado: `p=quarantine; pct=100`.
3. Opcionalmente, más adelante: `p=reject`.

### TURN (opcional)

| Tipo | Nombre | Valor | Notas |
|---|---|---|---|
| A | `turn.empresa.com` | IP del servidor | **Sin proxy** de Cloudflare (nube gris): el proxy no transporta UDP/TURN. |

---

## 6. Envío: configurar el relay SMTP

Sin relay, RustMail solo entrega correo entre usuarios del propio servidor; el correo a Internet se queda en la cola
(visible en **Administración → Cola**) hasta que configures uno.

Se configura en **Administración → Envío y recepción** (recomendado: la contraseña no queda en archivos) o con
`RUSTMAIL_RELAY_URL` en `deploy/.env`:

```
RUSTMAIL_RELAY_URL='smtps://USUARIO:CLAVE@host:465'              # TLS implícito
RUSTMAIL_RELAY_URL='smtp://USUARIO:CLAVE@host:587?tls=required'   # STARTTLS
```

En la URL, los caracteres especiales del usuario y la clave deben ir codificados (`/`→`%2F`, `+`→`%2B`,
`=`→`%3D`, `@`→`%40`). La interfaz evita este problema.

### 6.1 Amazon SES paso a paso

1. **Elige región.** En la consola de AWS abre *Amazon Simple Email Service* en la región donde quieras enviar
   (p. ej. `eu-west-1`). Todo lo siguiente (identidad, credenciales, cuota) es **por región**.
2. **Crea la identidad del dominio.** *Configuration → Identities → Create identity → Domain*: `empresa.com`.
   - Deja **Easy DKIM** activado, con RSA 2048 bits.
   - SES muestra **tres registros CNAME** del tipo
     `xxxxxxxx._domainkey.empresa.com → xxxxxxxx.dkim.amazonses.com`. Créalos tal cual en tu DNS (en Cloudflare,
     **sin proxy**). En unos minutos la identidad pasa a *Verified*.
3. **(Opcional, recomendado) MAIL FROM personalizado.** En la identidad → *Custom MAIL FROM domain* → por ejemplo
   `bounce.empresa.com`. Crea los registros que indica SES:
   - `MX bounce.empresa.com → 10 feedback-smtp.<región>.amazonses.com`
   - `TXT bounce.empresa.com → "v=spf1 include:amazonses.com ~all"`

   Así el SPF queda **alineado** con tu dominio para DMARC. Sin MAIL FROM personalizado, el remitente técnico es
   `amazonses.com` y DMARC se apoya solo en DKIM (que también basta). En ese caso no hace falta añadir
   `include:amazonses.com` al SPF de `empresa.com`.
4. **Crea credenciales SMTP.** *SMTP settings → Create SMTP credentials*. AWS crea un usuario IAM con permiso de
   envío y muestra un **nombre de usuario SMTP** y una **contraseña SMTP**. Guárdalas: la contraseña solo se ve
   una vez. Ojo:
   - **No** son tu *Access key ID / Secret access key* de IAM: la contraseña SMTP se deriva de ellas y es
     **específica de la región**.
   - El servidor es `email-smtp.<región>.amazonaws.com` (aparece en la misma página).
5. **Sal del sandbox.** Las cuentas nuevas solo pueden enviar a direcciones verificadas y con un límite diario bajo.
   *Account dashboard → Request production access*: describe tu uso (correo corporativo de tu organización, sin
   envíos masivos, cómo gestionas rebotes y quejas). Suele resolverse en uno o dos días. Mientras tanto puedes
   probar verificando tu propia dirección en *Identities*.
6. **Configura RustMail.** *Administración → Envío y recepción → Servidor de envío*, plantilla Amazon SES:
   - Servidor: `email-smtp.<región>.amazonaws.com`
   - Puerto: `465`, seguridad **TLS** (o `587` con **STARTTLS**)
   - Usuario y contraseña: las credenciales SMTP del paso 4.
7. **Prueba.** Usa *Enviar prueba* en esa misma página y luego envía un correo real a una cuenta externa. En el
   correo recibido, «Mostrar original» debe indicar `SPF: PASS`, `DKIM: PASS` (con `d=empresa.com`) y `DMARC: PASS`.
8. **SPF del dominio.** Con MAIL FROM personalizado, el SPF que evalúan los destinatarios es el de
   `bounce.empresa.com` (paso 3). Aun así conviene publicar en `empresa.com` un SPF que autorice a SES
   (`v=spf1 include:amazonses.com ~all`, fusionado con `include:_spf.mx.cloudflare.net` en el modo B): no estorba y
   es lo que propone **Dominios → DNS**.

### 6.2 Otros proveedores

- **Resend**: verifica el dominio en su panel (registros DKIM y un subdominio de rebote con MX + SPF). SMTP
  `smtp.resend.com`, puerto 465 TLS, usuario `resend`, contraseña = una API key con permiso de envío.
- **Postmark**: añade un *Sender Signature* de dominio (DKIM por TXT y un *Return-Path* CNAME para alinear SPF).
  SMTP `smtp.postmarkapp.com`, 587 STARTTLS; usuario y contraseña = el *Server API token*. Postmark está pensado
  para correo transaccional: confirma que tu uso encaja en sus condiciones.
- **Mailgun**: añade el dominio (o un subdominio), publica sus registros SPF (TXT), DKIM (TXT) y opcionalmente MX
  de seguimiento. SMTP `smtp.mailgun.org` (o `smtp.eu.mailgun.org` en la región UE), 587 STARTTLS, con las
  credenciales SMTP del dominio.
- **Brevo**: autentica el dominio (registros DKIM y código de verificación). SMTP `smtp-relay.brevo.com`, 587
  STARTTLS, con el usuario y la clave SMTP que muestra la sección *SMTP & API* (no la API key).
- **SendGrid**: *Sender Authentication → Authenticate your domain* (tres CNAME que cubren DKIM y SPF). SMTP
  `smtp.sendgrid.net`, 465 TLS (o 587 STARTTLS), usuario literal `apikey`, contraseña = una API key con permiso
  *Mail Send*.

En todos los casos el DKIM lo firma el proveedor con su clave para tu dominio: solo tienes que publicar los
registros que te indique.

---

## 7. HTTPS y reuniones

- La interfaz debe servirse por **HTTPS**: los navegadores solo permiten usar cámara y micrófono en contextos
  seguros (`https://` o `localhost`). Con `http://` las reuniones no pueden acceder a los dispositivos.
- `RUSTMAIL_BASE_URL` debe empezar por `https://`: además de formar los enlaces de invitación, activa las cookies
  `Secure`.
- Caddy obtiene y renueva el certificado solo. Necesita los puertos 80 y 443 abiertos y que el DNS apunte al
  servidor. Los certificados se guardan en el volumen `rustmail_caddy-data`: no lo borres.
- RustMail comprueba que la cabecera `Origin` coincida con `Host` en cada petición que modifica datos. Caddy y
  `cloudflared` conservan `Host`; si pones otro proxy delante, asegúrate de que también lo haga.

### TURN con coturn

Las reuniones usan WebRTC. Con el STUN por defecto funcionan en la mayoría de redes domésticas, pero en redes
corporativas, móviles con CGNAT o detrás de cortafuegos estrictos hace falta un servidor **TURN** que retransmita
el audio y el vídeo.

1. Crea `A turn.empresa.com → IP del servidor` (sin proxy).
2. En `deploy/.env`: `TURN_DOMAIN`, `TURN_PASSWORD` (`openssl rand -hex 24`) y, si el servidor está detrás de NAT
   (AWS EC2 y otras nubes…), `TURN_EXTERNAL_IP` con la IP pública. `install.sh` lo hace por ti si respondes «si».
3. Abre en el cortafuegos `3478/udp`, `3478/tcp` y `49160-49200/udp`.
4. Arranca con el perfil: `docker compose --profile turn up -d`.
5. Dale a RustMail los servidores ICE, en **Administración → Envío y recepción** o en `RUSTMAIL_ICE_SERVERS`
   (si alguna vez los guardaste en la interfaz, esa configuración tiene prioridad sobre la variable):
   ```json
   [{"urls":["stun:turn.empresa.com:3478"]},
    {"urls":["turn:turn.empresa.com:3478?transport=udp","turn:turn.empresa.com:3478?transport=tcp"],
     "username":"rustmail","credential":"TU_TURN_PASSWORD"}]
   ```
6. Prueba desde una red móvil. En Chrome, `chrome://webrtc-internals` muestra si se usan candidatos `relay`.

Las credenciales TURN se entregan al navegador de cada participante (también a invitados sin cuenta). Por eso
`deploy/turnserver.conf` prohíbe retransmitir hacia redes privadas y limita las sesiones. Cambia la contraseña si
sospechas abuso.

---

## 8. Sin Docker: binario + systemd

Para servidores donde prefieras no usar contenedores.

```bash
# Compilar (Rust 1.94+ y Node 20+ instalados)
cargo build --release
(cd web && npm ci && npm run build)

# Usuario y directorios
sudo useradd --system --home-dir /opt/rustmail --shell /usr/sbin/nologin rustmail
sudo install -D -m 755 target/release/rustmail /opt/rustmail/bin/rustmail
sudo mkdir -p /opt/rustmail/web && sudo cp -r web/dist /opt/rustmail/web/
sudo install -d -m 750 -o root -g rustmail /etc/rustmail
sudo install -m 640 -o root -g rustmail /dev/null /etc/rustmail/rustmail.env
sudoedit /etc/rustmail/rustmail.env
```

Contenido mínimo de `/etc/rustmail/rustmail.env`:

```
RUSTMAIL_HTTP_ADDR=127.0.0.1:8080
RUSTMAIL_SMTP_ADDR=0.0.0.0:25
RUSTMAIL_HOSTNAME=mail.empresa.com
RUSTMAIL_BASE_URL=https://correo.empresa.com
RUSTMAIL_VERIFY_AUTH=true
```

La unidad ya fija la base de datos y los adjuntos en `/var/lib/rustmail` y la interfaz en `/opt/rustmail/web/dist`.
Gracias a `AmbientCapabilities=CAP_NET_BIND_SERVICE`, RustMail puede escuchar directamente en el puerto 25 sin ser
root. El resto del sistema queda en solo lectura para el servicio (`ProtectSystem=strict`, con
`ReadWritePaths=/var/lib/rustmail`).

```bash
sudo cp deploy/systemd/rustmail.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now rustmail
journalctl -o rustmail -f
```

Delante necesitas un proxy HTTPS. Con Caddy instalado desde su paquete oficial, `/etc/caddy/Caddyfile`:

```
correo.empresa.com {
	reverse_proxy 127.0.0.1:8080
}
```

---

## 9. Copias de seguridad y restauración

Hay que guardar **dos cosas**: la base de datos SQLite (`rustmail.db`) y el directorio de adjuntos y mensajes
(`blobs/`). La base de datos usa modo WAL, así que **no copies el archivo `.db` en caliente**: usa
`sqlite3 .backup` o detén el servicio. Copia primero la base de datos y después `blobs/`: los mensajes se escriben
en disco antes de registrarse en la base de datos, así que todo lo referenciado en la copia estará en `blobs/`.

### Con Docker, en caliente

```bash
cd /opt/rustmail/deploy
mkdir -p backups
# 1) Instantánea consistente de la base de datos (dentro del volumen)
docker compose exec -T rustmail sqlite3 /data/rustmail.db ".backup '/data/backup.db'"
# 2) Empaquetar instantánea + blobs
docker run --rm -v rustmail_rustmail-data:/data:ro -v "$PWD/backups:/backup" debian:bookworm-slim \
  tar czf "/backup/rustmail-$(date +%F).tar.gz" -C /data backup.db blobs
# 3) Cifrar antes de sacarla del servidor (pide una frase de paso)
gpg --symmetric --cipher-algo AES256 "backups/rustmail-$(date +%F).tar.gz"
```

Programa estos comandos con `cron` o un temporizador systemd y copia los `.gpg` fuera del servidor (otro proveedor,
almacenamiento de objetos…). Comprueba de vez en cuando que se pueden restaurar.

### Con Docker, en frío (más sencillo)

```bash
cd /opt/rustmail/deploy
docker compose stop rustmail
docker run --rm -v rustmail_rustmail-data:/data:ro -v "$PWD/backups:/backup" debian:bookworm-slim \
  tar czf "/backup/rustmail-$(date +%F).tar.gz" -C /data .
docker compose start rustmail
```

### Restaurar

```bash
cd /opt/rustmail/deploy
gpg -o rustmail.tar.gz -d backups/rustmail-AAAA-MM-DD.tar.gz.gpg
docker compose stop rustmail
mkdir -p restore && tar xzf rustmail.tar.gz -C restore
# Si la copia es «en caliente», la base de datos se llama backup.db:
[ -f restore/backup.db ] && mv restore/backup.db restore/rustmail.db
# Copiar al volumen. Los archivos rustmail.db-wal / -shm que hubiera en el volumen deben
# retirarse antes (muévelos a otra carpeta) para que SQLite no los mezcle con la copia restaurada.
docker run --rm -v rustmail_rustmail-data:/data -v "$PWD/restore:/restore:ro" debian:bookworm-slim \
  sh -c 'mkdir -p /data/old && mv /data/rustmail.db* /data/old/ 2>/dev/null; cp -a /restore/. /data/ && chown -R 10001:10001 /data'
docker compose start rustmail
```

Tras comprobar que todo está bien puedes eliminar `/data/old` del volumen.

### Sin Docker

```bash
sudo -o rustmail sqlite3 /var/lib/rustmail/rustmail.db ".backup '/var/lib/rustmail/backup.db'"
sudo tar czf "/root/rustmail-$(date +%F).tar.gz" -C /var/lib/rustmail-cli backup.db blobs
```

---

## 10. Actualizaciones

```bash
cd /opt/rustmail
# (haz antes una copia de seguridad)
git pull
cd deploy
docker compose up -d --build
docker image prune -f     # opcional: libera imágenes antiguas
```

Las migraciones de la base de datos se aplican solas al arrancar. Si usas perfiles, inclúyelos
(`docker compose --profile turn up -d --build`). Revisa las notas de la versión antes de actualizar.

---

## 11. Registros (logs)

```bash
cd /opt/rustmail/deploy
docker compose logs -f rustmail          # RustMail
docker compose logs -f caddy           # certificados y peticiones HTTPS
docker compose logs -f coturn          # TURN (si lo usas)
```

El nivel de detalle se controla con `RUST_LOG` en `deploy/.env` (`info` por defecto; `debug` para investigar,
o `info,rustmail=debug` para ver solo el detalle de RustMail). Después: `docker compose up -d`.
Sin Docker: `journalctl -o rustmail -f`.

---

## 12. Lista de seguridad

- [ ] Completa `/setup` justo después del primer arranque y usa una **contraseña larga y única** para el administrador.
- [ ] Cortafuegos: solo 22, 80, 443 (y 25 en el modo A; 3478 y 49160-49200/udp con TURN). Ten en cuenta que Docker
      publica sus puertos saltándose `ufw`: usa también el cortafuegos del proveedor.
- [ ] SSH solo con clave pública; desactiva el acceso por contraseña.
- [ ] `deploy/.env` con permisos `600`; nunca en un repositorio.
- [ ] Credenciales del relay SMTP: guárdalas solo en RustMail (o en `.env`); crea credenciales exclusivas para RustMail y
      revócalas si se filtran. En SES, el usuario IAM creado para SMTP solo debe tener permiso de envío.
- [ ] Secreto de entrada de Cloudflare: solo en `wrangler secret`. Rótalo desde RustMail si sospechas que se ha
      filtrado (y actualiza el Worker enseguida).
- [ ] Copias de seguridad automáticas, **cifradas** y guardadas fuera del servidor; prueba la restauración.
- [ ] Actualiza el sistema (`unattended-upgrades`) y RustMail con regularidad.
- [ ] DMARC en `p=quarantine` en cuanto los informes estén limpios.

---

## 13. Solución de problemas

**No llega correo de Internet (modo A).**
- Desde *otra* máquina: `nc -vz mail.empresa.com 25`. Si no conecta, el puerto 25 está bloqueado por el proveedor
  o el cortafuegos. AWS, Azure, DigitalOcean y otras nubes lo bloquean por defecto: solicita el desbloqueo o pasa
  al modo B.
- `dig MX empresa.com` debe devolver `mail.empresa.com`, y este, la IP del servidor.
- El buzón debe existir: RustMail rechaza en `RCPT TO` las direcciones desconocidas (`550`).

**No llega correo (modo B).** Mira Email Routing → *Activity* y `npx wrangler tail`. Un `401` indica que el
secreto del Worker no coincide con el de RustMail; un `403` suele ser una regla WAF o *Bot Fight Mode* de Cloudflare
bloqueando al Worker; errores de conexión indican que `RUSTMAIL_INBOUND_URL` no es accesible.

**Mis correos llegan a spam.**
- Comprueba en **Dominios → DNS** que SPF, DKIM y DMARC están `ok`.
- En el correo recibido, «Mostrar original»: `SPF`, `DKIM` y `DMARC` deben dar `PASS`. DKIM debe firmar con
  `d=empresa.com`, no con el dominio del proveedor.
- Un solo registro `v=spf1` por nombre. Dos registros SPF hacen que ambos fallen.
- Cuentas nuevas en SES siguen en sandbox hasta que pidas acceso de producción.
- Un dominio recién creado necesita unos días de envíos moderados para ganar reputación.

**«No hay relay de salida configurado» / el correo externo se queda en la cola.**
Configura el servidor de envío en **Administración → Envío y recepción** y usa *Enviar prueba*. Los mensajes
pendientes se reintentan solos; los que agotaron reintentos aparecen como «muertos» en **Administración → Cola**
y se pueden reintentar a mano.

**Error de autenticación con el relay.** En SES, usa las credenciales **SMTP** (no las claves IAM) de la **misma
región** que el servidor `email-smtp.<región>`. En `RUSTMAIL_RELAY_URL`, codifica `/` y `+` de la contraseña.

**La cámara o el micrófono no funcionan.**
- Abre la web por `https://`. Con `http://` el navegador bloquea los dispositivos.
- Revisa los permisos del sitio en el navegador y que otra aplicación no esté usando la cámara.

**La videollamada conecta pero no hay audio ni vídeo entre algunos participantes.** Suele ser NAT o un cortafuegos
corporativo: configura TURN (sección 7) y comprueba que `3478` y `49160-49200/udp` están abiertos y que
`TURN_EXTERNAL_IP` es correcta si el servidor está detrás de NAT.

**Caddy no obtiene el certificado.** El DNS de `RUSTMAIL_DOMAIN` debe apuntar al servidor y los puertos 80/443 estar
abiertos. Con Cloudflare, deja el registro en nube gris hasta que exista el certificado. `docker compose logs caddy`.

**«Origen no permitido» (403) al guardar cambios.** Algún proxy delante de RustMail está cambiando la cabecera
`Host`. Debe llegar el mismo nombre que ve el navegador.

**La compilación de la imagen se interrumpe (killed).** Falta memoria: añade 2 GiB de swap o compila la imagen en
otra máquina y súbela a un registro.
