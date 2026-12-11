---
title: Desarrollo
description: Cómo arrancar RustMail en local, la estructura del repositorio, cómo probar el correo entrante, ejecutar las pruebas, compilar la web y la imagen, y las pautas para contribuir.
section: referencia
order: 3
---

# Desarrollo

Esta página es para quien quiere modificar RustMail: cómo arrancarlo en local con datos de ejemplo, cómo está organizado el repositorio, cómo enviarle correo de prueba, cómo ejecutar las pruebas y compilar la web y la imagen, y qué pautas seguir al contribuir. La arquitectura se explica en [Arquitectura](arquitectura.md).

## Requisitos

| Herramienta | Versión |
| --- | --- |
| Rust | Edición 2024 (1.85 o posterior; la imagen usa 1.94). |
| Node.js | 20 o posterior, con npm. |
| sqlite3 | Opcional, para inspeccionar la base de datos. |
| swaks o nc | Opcional, para enviar correo de prueba. |

## Arrancar en local

```sh
# 1. Compilar la web una vez (el servidor la sirve desde web/dist)
cd web && npm install && npm run build && cd ..

# 2. Servidor con datos de ejemplo
sh scripts/dev.sh
```

`scripts/dev.sh` compila en modo debug, carga los datos de ejemplo la primera vez (`rustmail seed-demo`) y arranca con:

| Variable | Valor en `dev.sh` |
| --- | --- |
| `RUSTMAIL_HTTP_ADDR` | `127.0.0.1:8090` |
| `RUSTMAIL_SMTP_ADDR` | `127.0.0.1:2525` |
| `RUSTMAIL_BASE_URL` | `http://localhost:8090` |
| `RUSTMAIL_VERIFY_AUTH` | `false` (sin consultas DNS) |

Cualquiera se puede cambiar exportándola antes. Los datos van a `./data` (base de datos y `blobs/`); bórralo para empezar de cero.

Abre **http://localhost:8090** y entra con `demo@rustmail.local` / `demo1234` o `laura@rustmail.local` / `demo1234`. La primera es administradora. Hay correos de ejemplo (uno de ellos en Promociones, con un `<script>` que el saneado elimina), eventos y una sala de reunión.

### Recarga en caliente de la web

Con el servidor de `dev.sh` en marcha, en otra terminal:

```sh
cd web
npm run dev
```

Abre **http://localhost:5173**. Vite redirige `/api` (incluidos los WebSocket) a `127.0.0.1:8090`.

### Probar las reuniones

Abre la sala en dos navegadores distintos (o una ventana normal y otra privada): en uno con sesión (anfitrión) y en otro sin sesión (invitado). `localhost` cuenta como contexto seguro, así que la cámara funciona sin HTTPS.

## Enviar correo de prueba

El SMTP de desarrollo escucha en `127.0.0.1:2525`. Con [swaks](https://jetmore.org/john/code/swaks/):

```sh
swaks --server 127.0.0.1:2525 \
  --from cliente@ejemplo.test --to demo@rustmail.local \
  --header "Subject: Hola desde swaks" --body "Mensaje de prueba"
```

O a mano con `nc`:

```sh
printf 'EHLO prueba\r\nMAIL FROM:<cliente@ejemplo.test>\r\nRCPT TO:<demo@rustmail.local>\r\nDATA\r\nSubject: Prueba\r\n\r\nHola\r\n.\r\nQUIT\r\n' \
  | nc 127.0.0.1 2525
```

El mensaje aparece en la bandeja de Daniela al momento. Para simular el Worker de Cloudflare, envía el MIME a `/api/inbound` con el secreto de **Administración → Envío y recepción**:

```sh
curl -sS http://localhost:8090/api/inbound \
  -H "Authorization: Bearer $SECRETO" -H "X-Envelope-To: demo@rustmail.local" \
  --data-binary @mensaje.eml
```

En local, el correo a direcciones externas se queda en la cola salvo que configures un relay (por ejemplo, un servidor SMTP de pruebas como Mailpit en `127.0.0.1:1025` con seguridad **Ninguna**).

## Estructura del repositorio

| Ruta | Contenido |
| --- | --- |
| `src/main.rs` | Binario `rustmail`: subcomandos y arranque. |
| `src/lib.rs` y `src/*.rs` | Núcleo: SMTP, cola, ingesta, envío, calendario, reuniones, usuarios, claves, DNS… |
| `src/smtp/` | Servidor SMTP (`server.rs`) y protocolo (`protocol.rs`). |
| `src/api/` | API HTTP axum, una ruta por archivo, y el servidor MCP (`mcp.rs`). |
| `src/bin/rustmail-cli/` | CLI `rustmail-cli`. |
| `migrations/` | Migraciones SQL, numeradas, solo hacia delante. |
| `tests/` | Pruebas de punta a punta: `e2e.rs` (SMTP → cola → base de datos), `api.rs` (HTTP, cookies, WebSocket), `cli.rs` (el binario `rustmail-cli` contra un servidor real). |
| `web/` | Aplicación React + TypeScript + Vite. |
| `deploy/` | Docker Compose, Caddy, coturn, instalador, systemd y Worker de Cloudflare. |
| `docs/` | Esta documentación, los contratos de trabajo (`API.md`, `ADMIN_API.md`, `AUTOMATION_CONTRACT.md`, `DEPLOY.md`) y `openapi.json`. |
| `scripts/dev.sh` | Arranque local. |

## Pruebas

```sh
cargo test                     # todo: unitarias + tests/
cargo test --test e2e          # solo SMTP de punta a punta
cargo test --test api          # solo la API
cargo test --test cli          # solo la CLI
cargo test category            # las que contienen «category» en el nombre
```

Las pruebas de punta a punta levantan el servidor real en un puerto libre con una base de datos temporal y no necesitan red (la verificación SPF/DKIM se sustituye por una de prueba). Las unitarias viven junto al código, en módulos `#[cfg(test)]`.

La web no tiene pruebas automáticas; `npm run build` ejecuta `tsc -b`, así que al menos comprueba los tipos.

## Compilar

```sh
cargo build --release                       # target/release/rustmail y target/release/rustmail
(cd web && npm ci && npm run build)         # web/dist
docker build -t rustmail .                    # imagen: compila Rust y la web en etapas
```

La imagen final es `debian:bookworm-slim` con `rustmail`, `web/dist`, `tini`, `curl` y `sqlite3`, ejecutándose como el usuario `rustmail` (UID 10001).

## Cambiar la API

1. Implementa la ruta en `src/api/` y regístrala en `src/api/mod.rs`.
2. Respeta las convenciones: JSON, errores `{"error": "…"}` en español legible, fechas en segundos Unix, identificadores con prefijo.
3. Decide su alcance para claves de API: las lecturas son `read`; las escrituras, `write`; lo de `/api/admin`, `admin`. Si una operación no debe poder hacerse con una clave, añádela a las rutas solo web.
4. Actualiza el contrato correspondiente (`docs/API.md`, `docs/ADMIN_API.md` o `docs/AUTOMATION_CONTRACT.md`) y `docs/openapi.json`, que es lo que sirven `/api/openapi.json` y `/developers`.
5. Si tiene sentido para un asistente, añade la herramienta en `src/api/mcp.rs`, y el comando en la CLI.
6. Añade una prueba en `tests/api.rs`.

## Cambiar la base de datos

Añade un archivo nuevo en `migrations/` con el siguiente número (`0005_…sql`). **Nunca** edites una migración ya publicada: `sqlx` guarda su suma de comprobación y una instalación existente se negaría a arrancar.

## Pautas

- La interfaz y los mensajes de error, en español neutro, con frases cortas y sin jerga.
- No se usan marcas, logotipos ni nombres de terceros en la interfaz.
- Ningún cambio debe poder perder correo: solo se responde `250` cuando el mensaje está en disco y en la cola.
- Los trabajos de la cola deben ser idempotentes.
- Formatea con `cargo fmt` y revisa con `cargo clippy` antes de proponer cambios.
- Si cambias el comportamiento visible, actualiza la página correspondiente de `docs/`.
