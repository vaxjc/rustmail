# RustMail con Cloudflare (Email Routing + Worker + Tunnel/proxy)

Esta carpeta contiene lo necesario para recibir correo a través de **Cloudflare Email Routing** en lugar
de abrir el puerto 25 de tu servidor.

> **Qué hace Cloudflare y qué no.** El servidor de RustMail (Rust, SQLite, archivos adjuntos en disco)
> **no se ejecuta en Cloudflare Workers**. Necesita una máquina propia: un VPS, un servidor en casa o en
> la oficina, o cualquier plataforma de contenedores con almacenamiento persistente. Cloudflare aporta
> el DNS, la recepción del correo (Email Routing + este Worker) y el borde HTTPS (proxy o Tunnel).
> RustMail es un proyecto independiente y no está afiliado a Cloudflare.

| Archivo | Para qué |
|---|---|
| `worker.js` | Email Worker: recibe cada mensaje y lo envía a `POST /api/inbound` de tu servidor. |
| `wrangler.toml` | Configuración del Worker para `wrangler deploy`. |
| `cloudflared-config.yml` | Ejemplo de túnel gestionado localmente (servidor sin IP pública, sin Docker). |

## Cuándo elegir este modo

- Tu proveedor bloquea el puerto 25 (muy habitual en AWS, Google Cloud, Azure, DigitalOcean y redes domésticas).
- Tu servidor no tiene IP pública (Cloudflare Tunnel).
- Quieres que el correo entrante llegue cifrado: Cloudflare acepta TLS de los remitentes y el Worker entrega a
  RustMail por HTTPS. RustMail, por ahora, **no ofrece STARTTLS** en su SMTP directo.

Requisitos: el dominio de correo debe usar los DNS de Cloudflare (plan gratuito suficiente) y no puede tener
otro servicio de correo entrante activo a la vez (Email Routing sustituye los registros MX).

## 1. Expón RustMail por HTTPS

El Worker necesita alcanzar `https://TU_DOMINIO/api/inbound`. Dos maneras:

### a) VPS con IP pública detrás del proxy de Cloudflare (nube naranja)

1. Despliega RustMail con Docker Compose (`deploy/install.sh` o `docs/DEPLOY.md`, opción A).
2. En Cloudflare → DNS, crea `A correo.empresa.com → IP_DEL_SERVIDOR`. Déjalo primero en **DNS only**
   (nube gris) hasta que Caddy haya obtenido el certificado (`docker compose logs caddy`).
3. Activa el proxy (nube naranja) y en **SSL/TLS → Overview** elige **Full (strict)**.
   Cloudflare deja pasar `/.well-known/acme-challenge/` por HTTP, así que Caddy puede renovar.
4. Los WebSockets (correo en tiempo real y señalización de reuniones) funcionan a través del proxy.

### b) Servidor sin IP pública: Cloudflare Tunnel

`cloudflared` abre una conexión saliente hacia Cloudflare; no hace falta abrir puertos ni Caddy.

Con Docker Compose (recomendado):

1. Cloudflare Zero Trust → **Networks → Tunnels → Create a tunnel** (tipo *Cloudflared*), ponle nombre `rustmail`.
2. Copia el token que aparece y guárdalo en `deploy/.env` como `CLOUDFLARE_TUNNEL_TOKEN=...`.
3. En **Public hostnames** añade `correo.empresa.com` → servicio `HTTP` → `rustmail:8080`.
4. Arranca solo RustMail y el túnel:
   ```bash
   cd deploy
   docker compose --profile tunnel up -d --build rustmail cloudflared
   ```

Sin Docker (binario + systemd): usa `cloudflared-config.yml` de esta carpeta, que apunta a `http://127.0.0.1:8080`.

> Con Tunnel, las reuniones funcionan (la señalización va por WebSocket), pero **no puedes alojar TURN
> en esa misma máquina** porque no recibe tráfico UDP entrante. Si lo necesitas, usa un TURN en otra
> máquina con IP pública o un servicio TURN gestionado y ponlo en `RUSTMAIL_ICE_SERVERS`.

En ambos casos `RUSTMAIL_BASE_URL` debe ser `https://correo.empresa.com`.

## 2. Activa Email Routing

1. Cloudflare → tu dominio (p. ej. `empresa.com`) → **Email → Email Routing → Get started / Enable**.
2. Acepta que Cloudflare añada sus registros **MX** y el **TXT SPF** (`include:_spf.mx.cloudflare.net`).
   Si ya tenías MX de otro proveedor, Cloudflare te pedirá eliminarlos.
3. Si envías con un relay (Amazon SES, Resend…), **fusiona** los SPF en un solo registro TXT. Un dominio
   solo puede tener un registro `v=spf1`, por ejemplo:
   `v=spf1 include:_spf.mx.cloudflare.net include:amazonses.com ~all`

## 3. Despliega el Worker

Necesitas Node.js 20+.

```bash
cd deploy/cloudflare
# Edita wrangler.toml: RUSTMAIL_INBOUND_URL = "https://correo.empresa.com/api/inbound"
npx wrangler login
npx wrangler deploy
```

## 4. Copia el secreto de RustMail al Worker

1. En RustMail: **Administración → Envío y recepción**, elige **Cloudflare** como modo de recepción.
   Ahí ves la URL de entrada y el **secreto** (puedes rotarlo cuando quieras).
2. Guárdalo en el Worker:
   ```bash
   npx wrangler secret put RUSTMAIL_INBOUND_SECRET
   # pega el secreto y pulsa Intro
   ```
   Si rotas el secreto en RustMail, repite este paso enseguida: mientras no coincidan, el correo se
   rechaza temporalmente (los remitentes reintentarán).

## 5. Envía todo el correo al Worker

Cloudflare → **Email → Email Routing → Routing rules**:

- **Catch-all address** → *Action:* **Send to a Worker** → *Destination:* `rustmail-email` → activar.

Así cualquier dirección `@empresa.com` llega a RustMail, y RustMail decide: si el buzón (o alias) no existe,
responde 404 y el Worker rechaza el mensaje con "Buzón inexistente".
Si prefieres, crea reglas por dirección en lugar del catch-all.

## 6. Prueba

1. Envía un correo desde una cuenta externa a un usuario de RustMail.
2. Observa el Worker en directo: `npx wrangler tail`.
3. En Cloudflare → Email Routing → **Activity** verás si se entregó, se rechazó o falló.
4. En el servidor: `docker compose logs -f rustmail`.

## Comportamiento ante errores

| RustMail responde | El Worker… | Resultado para el remitente |
|---|---|---|
| `202` | termina | entregado |
| `404` (no existe el buzón) | `setReject("Buzón inexistente")` | rebote definitivo |
| `413` (demasiado grande) | `setReject("Mensaje demasiado grande")` | rebote definitivo |
| `401` (secreto incorrecto) | lanza una excepción | fallo; el mensaje no se da por entregado |
| `5xx`, tiempo de espera o red caída | lanza una excepción | fallo; el mensaje no se da por entregado |

Cuando el Worker lanza una excepción, Cloudflare no acepta el mensaje y el servidor remitente recibe un error.
Los servidores de correo bien configurados tratan ese caso como temporal y reintentan durante horas o días,
pero el comportamiento exacto depende del remitente y de Cloudflare: si tu servidor va a estar caído mucho
tiempo, vigila la pestaña **Activity**.

Límites a tener en cuenta: Email Routing acepta mensajes de hasta 25 MiB, y el Worker lee el mensaje
completo en memoria (cabe holgadamente en el límite de memoria de un Worker).

## Seguridad

- El secreto es la única protección de `/api/inbound`: guárdalo solo con `wrangler secret`, nunca en `wrangler.toml`.
- Si usas el proxy de Cloudflare con reglas WAF o *Bot Fight Mode*, comprueba que no bloquean las peticiones
  del Worker a `/api/inbound` (mira los eventos de seguridad si los mensajes fallan con 403).
