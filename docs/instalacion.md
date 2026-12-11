---
title: Instalación
description: Requisitos y las tres formas de instalar RustMail en producción (instalador para VPS, Docker Compose a mano, binario con systemd), con o sin Cloudflare.
section: empezar
order: 2
---

# Instalación

RustMail se instala en un servidor Linux propio. Esta página resume los requisitos, te ayuda a elegir cómo recibirá el correo (SMTP directo o Cloudflare) y describe las tres vías de instalación: el instalador automático para un VPS, Docker Compose a mano y el binario con systemd. La guía larga, con todos los detalles y casos especiales, es [`docs/DEPLOY.md`](DEPLOY.md); esta página es el resumen para empezar. Para probar RustMail en tu ordenador sin instalar nada en un servidor, ve a [Desarrollo](desarrollo.md#arrancar-en-local).

## Requisitos

| Requisito | Detalle |
| --- | --- |
| Dominio | Uno propio en el que puedas editar el DNS, por ejemplo `empresa.com`. |
| Servidor | Linux con almacenamiento persistente (VPS, máquina en la oficina…). Para funcionar bastan 1 vCPU y 1 GiB de RAM; para **compilar** la imagen hacen falta unos 2 GiB (o swap) y 5 GiB de disco libres. El instalador está pensado para Ubuntu 22.04+ y Debian 12+. |
| Puertos | 80 y 443 (web y certificados). 25 de entrada si recibes por SMTP directo. 3478 y 49160-49200/udp si alojas TURN. |
| Envío a Internet | Dos opciones: **entrega directa** desde tu servidor (RustMail firma con DKIM y entrega a los servidores de destino; exige el puerto 25 de salida abierto, DNS inverso (PTR) y calentar la IP, ver [Entrega directa](envio-de-correo.md#entrega-directa-desde-tu-servidor)) o una cuenta en un proveedor SMTP (Cloudflare Email Service, Amazon SES, Resend, Postmark, Mailgun, Brevo, SendGrid…), más cómodo para empezar. Para **recibir** no hace falta ninguno, y el correo entre usuarios del mismo servidor tampoco lo necesita. Ver [¿Necesito un proveedor de envío?](envio-de-correo.md#necesito-un-proveedor-de-envío). |
| HTTPS | Obligatorio en producción: los navegadores solo dan acceso a cámara y micrófono en páginas seguras. La instalación estándar lo resuelve con Caddy. |

En los ejemplos usamos estos nombres:

| Nombre | Para qué |
| --- | --- |
| `empresa.com` | Dominio de las direcciones (`ana@empresa.com`). |
| `correo.empresa.com` | Interfaz web (`RUSTMAIL_DOMAIN`, `RUSTMAIL_BASE_URL`). |
| `mail.empresa.com` | Servidor de correo: destino del MX y nombre SMTP (`RUSTMAIL_HOSTNAME`). |
| `turn.empresa.com` | Servidor TURN opcional para las reuniones. |

## Elige cómo entra el correo

| | **A. SMTP directo** | **B. Cloudflare Email Routing** |
| --- | --- | --- |
| Cómo llega | Los servidores remitentes conectan al puerto 25 de tu máquina. | Cloudflare recibe el correo y un Worker lo envía a RustMail por HTTPS. |
| Puerto 25 de entrada | Imprescindible. | No hace falta. |
| IP pública | Imprescindible. | Opcional (con Cloudflare Tunnel). |
| Cifrado en la entrada | Sí: STARTTLS con certificado automático (Let's Encrypt) o propio, más MTA-STS. Ver [Cifrado de la entrada](recepcion-de-correo.md#cifrado-de-la-entrada). | Sí: TLS hasta Cloudflare y HTTPS hasta RustMail. |
| DNS | Cualquier proveedor. | El dominio debe usar los DNS de Cloudflare. |

Muchos proveedores (AWS, Azure, DigitalOcean, otras nubes y casi todas las conexiones domésticas) bloquean el puerto 25: en ese caso, elige B. Se puede cambiar después en **Administración → Envío y recepción**. Los detalles de cada modo están en [Recepción de correo](recepcion-de-correo.md).

## Opción 1: instalador para VPS (recomendada)

En un VPS recién creado con Ubuntu 22.04+ o Debian 12+, como root:

```sh
apt-get update && apt-get install -y git
git clone <URL-del-repositorio-de-RustMail> /opt/rustmail
cd /opt/rustmail
bash deploy/install.sh
```

O en una sola línea, si publicas el script en una URL propia (por ejemplo, la URL «raw» de `deploy/install.sh` en tu repositorio): el script clona el repositorio en `/opt/rustmail` (desde `RUSTMAIL_REPO_URL`) y sigue desde allí:

```sh
curl -fsSL "$RUSTMAIL_INSTALL_URL" | sudo RUSTMAIL_REPO_URL=<URL-git-del-repositorio> bash
```

El instalador comprueba el sistema, instala Docker Engine y el plugin Compose si faltan, te pregunta el dominio web, el nombre del servidor de correo, el modo de recepción, **qué vas a instalar** y **cómo se enviará el correo**, y si quieres TURN, crea `deploy/.env` (nunca sobrescribe uno existente), abre los puertos en `ufw` si está instalado, avisa si el puerto 25 parece bloqueado o si el DNS aún no apunta al servidor, compila la imagen, arranca los contenedores y te muestra los registros DNS que debes crear. Es idempotente: puedes volver a ejecutarlo.

Las dos preguntas de envío:

```text
¿Qué vas a instalar?
  1) RustMail completa — correo, calendario, documentos y reuniones para tu equipo
  2) Servidor de envío dedicado — solo entrega el correo saliente de otras instalaciones de RustMail

¿Cómo enviará el correo a Internet?
  1) Amazon SES (recomendado) — la mejor entregabilidad por muy poco dinero; hay que verificar el dominio y pedir salir del «sandbox».
  2) Cloudflare Email Service — cómodo si tu DNS ya está en Cloudflare; servicio reciente y con límites de volumen.
  3) ZeptoMail — buena entregabilidad para correo transaccional; prepago por créditos.
  4) Otro servidor SMTP — cualquier proveedor o tu propio «Servidor RustMail» de envío; tú pones host y credenciales.
  5) Desde este servidor (entrega directa) — sin terceros ni cuotas; exige puerto 25 abierto, DNS inverso (PTR) y calentar la IP.
```

Para un proveedor pide las credenciales (puedes dejarlas vacías y ponerlas luego en la web) y las guarda en `RUSTMAIL_RELAY_URL`, ya codificadas. Con la **entrega directa** (y siempre en el papel de servidor de envío dedicado) avisa si el puerto 25 de salida está bloqueado y, al arrancar, ejecuta las comprobaciones de [Envío de correo](envio-de-correo.md#antes-de-activarla) e imprime los registros exactos: A, MX, SPF con `ip4:`, DKIM, DMARC y el PTR que debes pedir a tu proveedor. En el papel de servidor de envío dedicado crea además la primera credencial para las otras RustMail, abre 587 y 465 y te muestra cómo usarla.

Para probar el camino sin preguntas sin instalar nada, `RUSTMAIL_DRY_RUN=1` valida las respuestas y escribe el `.env` resultante en un directorio temporal (o en `RUSTMAIL_DRY_RUN_DIR`) sin tocar paquetes, cortafuegos ni Docker.

Sin preguntas (por ejemplo, desde cloud-init):

```sh
RUSTMAIL_DOMAIN=correo.empresa.com \
RUSTMAIL_MAIL_HOSTNAME=mail.empresa.com \
RUSTMAIL_INBOUND=smtp \
RUSTMAIL_TURN=no \
RUSTMAIL_NONINTERACTIVE=1 \
bash deploy/install.sh
```

| Variable | Valores | Para qué |
| --- | --- | --- |
| `RUSTMAIL_DOMAIN` | p. ej. `correo.empresa.com` | Nombre de la interfaz web. Obligatoria sin preguntas. |
| `RUSTMAIL_MAIL_HOSTNAME` | p. ej. `mail.empresa.com` | Nombre del servidor de correo (MX y saludo SMTP). |
| `RUSTMAIL_INBOUND` | `smtp` (por defecto) o `cloudflare` | Cómo llega el correo de Internet. |
| `RUSTMAIL_TURN` | `si` o `no` (por defecto) | Arrancar coturn para las reuniones. |
| `RUSTMAIL_ROLE` | `full` (por defecto) o `relay` | RustMail completa o servidor de envío dedicado. |
| `RUSTMAIL_SEND` | `ses` (por defecto), `cloudflare`, `zeptomail`, `smtp` o `direct` | Cómo sale el correo. En el papel `relay` siempre es `direct`. |
| `RUSTMAIL_SES_REGION` | p. ej. `eu-west-1` | Región de Amazon SES. |
| `RUSTMAIL_SMTP_HOST`, `RUSTMAIL_SMTP_PORT` | p. ej. `envio.empresa.com`, `587` | Servidor y puerto (465 = TLS, 587 = STARTTLS) para `smtp`. |
| `RUSTMAIL_SMTP_USER`, `RUSTMAIL_SMTP_PASSWORD` | | Credenciales SMTP (en Cloudflare y ZeptoMail basta el token en `RUSTMAIL_SMTP_PASSWORD`). Sin ellas, se configuran luego en la web. |
| `RUSTMAIL_RELAY_USER`, `RUSTMAIL_RELAY_PASSWORD`, `RUSTMAIL_RELAY_DOMAINS` | | Papel `relay`: primera credencial para las otras RustMail y sus dominios remitentes (la contraseña se genera si no la das). |
| `RUSTMAIL_NONINTERACTIVE` | `1` | No preguntar nada. |
| `RUSTMAIL_SKIP_OS_CHECK` | `1` | Intentarlo en una distribución no soportada. |
| `RUSTMAIL_DRY_RUN`, `RUSTMAIL_DRY_RUN_DIR` | `1`, ruta | Ensayo: no instala ni arranca nada. |
| `RUSTMAIL_REPO_URL`, `RUSTMAIL_DIR` | URL git, ruta | Instalación en una línea: de dónde clonar y dónde (por defecto `/opt/rustmail`). |

## Opción 2: Docker Compose a mano

```sh
# Docker Engine + plugin compose: https://docs.docker.com/engine/install/
git clone <URL-del-repositorio-de-RustMail> /opt/rustmail
cd /opt/rustmail/deploy
cp .env.example .env && chmod 600 .env
nano .env                       # RUSTMAIL_DOMAIN, RUSTMAIL_BASE_URL y RUSTMAIL_HOSTNAME como mínimo
docker compose up -d --build    # la primera compilación tarda varios minutos
docker compose ps
```

Qué arranca:

| Servicio | Puertos | Notas |
| --- | --- | --- |
| `rustmail` | 25 del servidor → 2525 del contenedor (SMTP). La web (8080) **no** se publica. | Datos en el volumen `rustmail_rustmail-data` (`/data`). Se ejecuta como usuario sin privilegios (UID 10001). |
| `caddy` | 80, 443 y 443/udp | Obtiene y renueva el certificado de `RUSTMAIL_DOMAIN` y reenvía todo a RustMail, WebSockets incluidos. Certificados en el volumen `rustmail_caddy-data`: no lo borres. |
| `coturn` | Red del host (3478, 49160-49200/udp) | Solo con el perfil `turn`: `docker compose --profile turn up -d`. |
| `cloudflared` | Ninguno (conexión saliente) | Solo con el perfil `tunnel`. |

Todas las variables de `deploy/.env` están en [Configuración](configuracion.md).

## Con Cloudflare

Si eliges recibir por Cloudflare:

1. Pon RustMail en marcha con la opción 1 o 2 (`RUSTMAIL_INBOUND=cloudflare`). Sin IP pública, usa Cloudflare Tunnel: guarda el token del túnel en `CLOUDFLARE_TUNNEL_TOKEN`, publica `correo.empresa.com → http://rustmail:8080` en el panel de Cloudflare y arranca solo RustMail y el túnel (Caddy no hace falta):

   ```sh
   cd /opt/rustmail/deploy
   docker compose --profile tunnel up -d --build rustmail cloudflared
   ```

2. Con IP pública y proxy de Cloudflare (nube naranja), crea primero el registro `A` en **DNS only** (nube gris) hasta que Caddy tenga el certificado, y después activa el proxy con SSL/TLS en **Full (strict)**.
3. Activa Email Routing y despliega el Worker de `deploy/cloudflare/`. Los pasos están en [Recepción de correo](recepcion-de-correo.md#opción-b-cloudflare-email-routing-manual) y en [`deploy/cloudflare/README.md`](../deploy/cloudflare/README.md).

4. Si quieres que **todo** el camino del correo pase por Cloudflare, usa también **Cloudflare Email Service** como servidor de envío (en beta): ver [Envío de correo](envio-de-correo.md#cloudflare-email-service).

En este modo puedes comentar la línea `"25:2525"` de `deploy/docker-compose.yml`. Cloudflare Workers no ejecuta RustMail: el servidor sigue siendo tuyo; Cloudflare aporta DNS, la recepción del correo y el borde HTTPS.

## Opción 3: binario con systemd (sin Docker)

Necesitas Rust 1.94+ y Node.js 20+ para compilar.

```sh
cargo build --release
(cd web && npm ci && npm run build)

sudo useradd --system --home-dir /opt/rustmail --shell /usr/sbin/nologin rustmail
sudo install -D -m 755 target/release/rustmail /opt/rustmail/bin/rustmail
sudo mkdir -p /opt/rustmail/web && sudo cp -r web/dist /opt/rustmail/web/
sudo install -d -m 750 -o root -g rustmail /etc/rustmail
sudo install -m 640 -o root -g rustmail /dev/null /etc/rustmail/rustmail.env
sudoedit /etc/rustmail/rustmail.env
```

Contenido mínimo de `/etc/rustmail/rustmail.env`:

```sh
RUSTMAIL_HTTP_ADDR=127.0.0.1:8080
RUSTMAIL_SMTP_ADDR=0.0.0.0:25
RUSTMAIL_HOSTNAME=mail.empresa.com
RUSTMAIL_BASE_URL=https://correo.empresa.com
RUSTMAIL_VERIFY_AUTH=true
```

```sh
sudo cp deploy/systemd/rustmail.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now rustmail
journalctl -o rustmail -f
```

La unidad guarda los datos en `/var/lib/rustmail` y la clave maestra del cifrado en reposo en `/var/lib/rustmail-keys/rustmail-master.key`, permite escuchar en el puerto 25 sin ser root (`CAP_NET_BIND_SERVICE`) y deja el resto del sistema en solo lectura. Delante necesitas un proxy HTTPS que conserve la cabecera `Host`; con Caddy, `/etc/caddy/Caddyfile`:

```text
correo.empresa.com {
	reverse_proxy 127.0.0.1:8080
}
```

## La clave maestra (todas las opciones)

RustMail cifra en reposo el correo, los archivos y los secretos ([Datos en reposo](seguridad.md#datos-en-reposo)). En el primer arranque genera una **clave maestra** y lo avisa en el registro con un recuadro `ATENCIÓN`:

| Instalación | Dónde queda |
| --- | --- |
| Instalador y Docker Compose | Volumen `rustmail-keys`, archivo `/keys/rustmail-master.key` dentro del contenedor |
| systemd | `/var/lib/rustmail-keys/rustmail-master.key` |
| Desarrollo | `rustmail-master.key` junto al directorio `data/` |

**Cópiala ahora fuera del servidor** (gestor de contraseñas de la organización, otra máquina): si se pierde el servidor o el volumen, sin ella las copias de seguridad no sirven de nada.

```sh
# Docker: mostrarla para guardarla en lugar seguro
docker compose exec rustmail cat /keys/rustmail-master.key
# systemd
sudo cat /var/lib/rustmail-keys/rustmail-master.key
```

Si prefieres crearla tú antes del primer arranque (por ejemplo, en un gestor de secretos), genera una con `rustmail keys init` y pásala en `RUSTMAIL_MASTER_KEY` (base64) o como archivo `0600` en `RUSTMAIL_MASTER_KEY_FILE`. Si en algún arranque falta la clave o no es la correcta, RustMail no arranca y lo explica: no crea otra encima de datos ya cifrados.

## Comprobar que funciona

```sh
# La web responde (desde el propio servidor, con Docker)
docker compose exec rustmail curl -fsS http://127.0.0.1:8080/api/setup
# {"needed":true,"hostname":"mail.empresa.com"}

# El SMTP responde (desde OTRA máquina, en el modo A)
nc -v mail.empresa.com 25
# 220 mail.empresa.com ...
```

La imagen de Docker incluye un `HEALTHCHECK` que consulta `/api/setup` cada 30 segundos; `docker compose ps` muestra `healthy` cuando el servidor está listo.

## Siguiente paso

Abre `https://correo.empresa.com/setup` **en cuanto arranque**: mientras no exista ningún usuario, cualquiera que llegue a esa URL puede completar el asistente y quedarse como administrador. Continúa en [Primeros pasos](primeros-pasos.md).
