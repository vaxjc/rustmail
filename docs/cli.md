---
title: CLI
description: Referencia de la línea de comandos rustmail-cli, con instalación, inicio de sesión, perfiles, variables de entorno, todos los comandos, salida JSON, códigos de salida y uso en CI.
section: automatizar
order: 2
---

# CLI de RustMail

`rustmail-cli` es la herramienta de línea de comandos para trabajar con un servidor RustMail desde la terminal o desde CI: listar y leer correo, enviar mensajes desde un script, crear eventos y salas de reunión, gestionar tareas, archivos de Drive y alias aleatorios, y administrar dominios, usuarios, alias, el servidor de envío y la cola. Es un cliente de la [API](api-http.md) y se autentica con una **clave de API** (`obk_…`). No confundir con `rustmail`, el binario del servidor, cuyos subcomandos se describen en [Configuración](configuracion.md#subcomandos-de-rustmail).

Las operaciones reservadas a la web (crear claves, cambiar la contraseña, cerrar sesiones) no se pueden hacer con la CLI. Si un comando choca con un límite de la clave, se muestra el mensaje del servidor:

```text
rustmail: La clave de API no tiene permiso para esto (alcance: read)
```

## Instalación

Necesitas un Rust reciente (edición 2024, es decir 1.85 o posterior; la imagen Docker usa 1.94). Desde la raíz del repositorio:

```sh
cargo install --path . --bin rustmail-cli
rustmail-cli version
```

El binario queda en `~/.cargo/bin/rustmail-cli`. Es independiente del servidor: puedes instalarlo en tu portátil o en la máquina de CI.

## Iniciar sesión

1. En la web, ve a **Mi cuenta → Claves de API** y crea una clave con el alcance que necesites (`read`, `write` o `admin`; ver [API](api-http.md#alcances)).
2. Guárdala:

```sh
rustmail-cli login --url https://correo.empresa.com
Crea una clave en https://correo.empresa.com → Mi cuenta → Claves de API y pégala aquí (no se mostrará).
Clave de API:
Sesión guardada para Ana Pérez <ana@empresa.com> en https://correo.empresa.com (perfil «default»).
```

- La clave se escribe **sin eco**. Si la entrada estándar no es una terminal, se lee de ella: `rustmail-cli login --url … < clave.txt`. **Nunca** se acepta como argumento, para que no quede en el historial de la shell.
- `login` comprueba la clave contra el servidor (`GET /api/auth/me`) antes de guardarla.
- Se guarda en `$XDG_CONFIG_HOME/rustmail/config.json` (o `~/.config/rustmail/config.json`) con permisos `0600`, en un directorio `0700`. Si el archivo es legible por otros usuarios, la CLI se niega a usarlo: ejecuta `chmod 600` y, si alguien pudo leerlo, revoca la clave en la web.
- Solo se admiten URLs `https://`; `http://` únicamente para `localhost`, `127.0.0.1` o `[::1]` (desarrollo).

`rustmail-cli logout` borra la clave del perfil **en este equipo**. La clave sigue siendo válida en el servidor hasta que la revoques en la web.

### Perfiles

Para varias instancias o varias cuentas, usa `--profile` (por defecto, `default`):

```sh
rustmail --profile pruebas login --url https://correo.pruebas.empresa.com
rustmail --profile pruebas mail counts
```

### Variables de entorno (CI)

| Variable | Uso |
| --- | --- |
| `RUSTMAIL_TOKEN` | Clave de API. Tiene prioridad sobre la del perfil. |
| `RUSTMAIL_URL` | URL del servidor. Con `RUSTMAIL_TOKEN`, no hace falta archivo de configuración. Sin `RUSTMAIL_TOKEN`, debe coincidir con la URL del perfil: así una variable no puede redirigir una clave guardada a otro servidor. |

```sh
export RUSTMAIL_URL=https://correo.empresa.com
export RUSTMAIL_TOKEN=obk_...
rustmail-cli whoami
```

## Opciones comunes

| Opción | Efecto |
| --- | --- |
| `--json` | Imprime la respuesta JSON de la API tal cual, para `jq`. Sin ella, tablas y texto legibles. |
| `--profile NOMBRE` | Perfil del archivo de configuración. |
| `-h`, `--help` | Ayuda (en cada nivel: `rustmail-cli mail send --help`), con ejemplos. |

Las fechas aceptan `AAAA-MM-DD`, `"AAAA-MM-DD HH:MM"` (hora local de tu equipo) o RFC 3339 (`2026-12-11T10:00:00+01:00`). Las duraciones, `30m`, `1h`, `1h30m`.

## Comandos

### Sesión

| Comando | Qué hace |
| --- | --- |
| `rustmail-cli login [--url URL]` | Guarda URL y clave en el perfil. |
| `rustmail-cli logout` | Borra la clave del perfil en este equipo. |
| `rustmail-cli whoami` | Usuario de la clave, servidor y si es administrador. |
| `rustmail-cli version` | Versión de la CLI. |

### Correo

| Comando | Qué hace | Alcance |
| --- | --- | --- |
| `rustmail-cli mail list [--folder CARPETA] [-q CONSULTA] [-n N]` | Conversaciones (por defecto `inbox`; también `starred`, `sent`, `archive`, `spam`, `trash`, `all`, `snoozed` —Pospuestos— e `important`). `-q` admite los [operadores de búsqueda](correo.md#búsqueda). `-n` de 1 a 100. | `read` |
| `rustmail-cli mail read ID` | Conversación completa en texto (`ID` de la columna ID de `mail list`). | `read` |
| `rustmail-cli mail send --to … [--cc …] [--bcc …] -s ASUNTO (--text T \| --file F \| --html F \| stdin) [opciones]` | Envía ya un correo. Destinatarios repetibles o separados por comas; `--file -` lee la entrada estándar. Opciones: `--from` (tu dirección o un alias), `--attach`/`-a ARCHIVO` (repetible), `--html ARCHIVO` (cuerpo HTML; el texto queda como alternativa), `--reply-to ID-MENSAJE` (responder en el hilo), `--no-signature` (sin tu firma predeterminada, que se añade por defecto como en la web), `--at CUÁNDO` (programar: `AAAA-MM-DD HH:MM`, RFC 3339 o `+2h`) y `--draft` (guardar en Borradores sin enviar). | `write` |
| `rustmail-cli mail drafts [-n N]` | Borradores, los más recientes primero. | `read` |
| `rustmail-cli mail scheduled [-n N]` | Envíos programados pendientes, por fecha de envío. | `read` |
| `rustmail-cli mail send-draft ID [--at CUÁNDO]` | Envía ya un borrador (o lo programa). | `write` |
| `rustmail-cli mail cancel ID` | Cancela un envío programado; vuelve a Borradores. | `write` |
| `rustmail-cli mail delete-draft ID` | Borra un borrador (si estaba programado, también lo cancela). | `write` |
| `rustmail-cli mail identities` | Direcciones desde las que puedes enviar (la tuya y tus alias). | `read` |
| `rustmail-cli mail counts` | No leídos por carpeta y pestaña. | `read` |

```sh
rustmail-cli mail list -q "is:unread from:cliente.example" -n 20
rustmail-cli mail read thr_01jf3k...
rustmail-cli mail send --to marta@cliente.example --cc laura@empresa.com \
  -s "Propuesta del plan anual" --file propuesta.txt
generar-informe | rustmail-cli mail send --to ventas@empresa.com -s "Informe diario"
rustmail-cli mail send --to marta@cliente.example -s "Contrato" --text "Te adjunto el contrato." \
  --from ventas@empresa.com -a contrato.pdf --at "2026-12-11 08:00"
rustmail-cli mail scheduled
rustmail-cli mail cancel drf_01jf3k...
```

### Calendario

| Comando | Qué hace | Alcance |
| --- | --- | --- |
| `rustmail-cli cal list [--from FECHA] [--to FECHA]` | Eventos del rango (por defecto, de hoy a 30 días; máximo 400 días). | `read` |
| `rustmail-cli cal create --title T --start INICIO [--end FIN \| --duration D] [--attendees a,b] [--meet]` | Crea un evento (1 h por defecto). Los invitados reciben la invitación por correo; `--meet` añade una sala con sala de espera. | `write` |
| `rustmail-cli cal delete ID` | Borra un evento (solo el organizador). | `write` |

```sh
rustmail-cli cal list --from 2026-12-01 --to 2026-12-31
rustmail-cli cal create --title "Demo con Marta" --start "2026-12-11 10:00" --duration 45m \
  --attendees marta@cliente.example,laura@empresa.com --meet
```

### Reuniones

| Comando | Qué hace | Alcance |
| --- | --- | --- |
| `rustmail-cli meet list` | Salas de la organización. | `read` |
| `rustmail-cli meet create --name N [--no-lobby]` | Crea una sala y muestra su enlace. Con `--no-lobby`, los invitados entran sin esperar. | `write` |
| `rustmail-cli meet delete CÓDIGO` | Elimina una sala (solo su propietario). | `write` |

### Tareas

| Comando | Qué hace | Alcance |
| --- | --- | --- |
| `rustmail-cli tasks list [--list LISTA] [--all] [--starred]` | Tareas pendientes de todas las listas (con `--all`, también las completadas; `--list` por nombre o id; `--starred`, solo las destacadas). | `read` |
| `rustmail-cli tasks add TÍTULO… [--list LISTA] [--due FECHA] [--notes TEXTO] [--starred] [--parent ID-TAREA]` | Añade una tarea arriba de la lista (por defecto, «Mis tareas»). `--due`: `AAAA-MM-DD`, `"AAAA-MM-DD HH:MM"` (hora local), `hoy` o `mañana`. Con `--parent`, crea una subtarea. El título puede ir sin comillas. | `write` |
| `rustmail-cli tasks done ID-TAREA [--undo]` | Completa una tarea (y sus subtareas; si se repite, crea la siguiente). Con `--undo`, la vuelve a abrir. | `write` |
| `rustmail-cli tasks rm ID-TAREA` | Borra una tarea y sus subtareas. | `write` |

```sh
rustmail-cli tasks add Enviar la propuesta --due "2026-12-11 10:00" --list Trabajo
rustmail-cli tasks add Comprar pan --due mañana --starred
rustmail-cli tasks list --list Trabajo --all
rustmail-cli tasks done tsk_01jf3k...
```

Las rutas de la API están en [API → Tareas](api-http.md#tareas).

### Drive

| Comando | Qué hace | Alcance |
| --- | --- | --- |
| `rustmail-cli drive ls [CARPETA] [--shared \| --recent \| --starred \| --trash]` | Contenido de una carpeta (sin id, la raíz de «Mi unidad») o una vista: compartido contigo, recientes, destacados o papelera. | `read` |
| `rustmail-cli drive upload ARCHIVO… [--to CARPETA]` | Sube uno o varios archivos (en trozos de 8 MiB con subida reanudable, sin límite de tamaño salvo tu cuota). | `write` |
| `rustmail-cli drive download ID [-o RUTA]` | Descarga un archivo (por defecto, con su nombre en el directorio actual; `-o -` = salida estándar). | `read` |
| `rustmail-cli drive mkdir NOMBRE [--in CARPETA]` | Crea una carpeta. | `write` |
| `rustmail-cli drive share ID [--with CORREO] [--role viewer\|commenter\|editor] [--link off\|org\|anyone]` | Comparte con una persona o grupo de la organización (lector por defecto) y/o cambia el enlace: desactivado, cualquiera de la organización o cualquiera con el enlace. | `write` |
| `rustmail-cli drive rm ID… [--forever --yes]` | Mueve a la papelera (se puede restaurar 30 días). Con `--forever --yes`, borra para siempre (irreversible; sin `--yes` no hace nada y sale con código 2). | `write` |

```sh
rustmail-cli drive mkdir "Facturas 2026"
rustmail-cli drive upload informe.pdf fotos/*.jpg --to drv_01jf3k...
rustmail-cli drive download drv_01jf3k... -o copia.pdf
rustmail-cli drive share drv_01jf3k... --with ana@empresa.com --role editor
rustmail-cli drive share drv_01jf3k... --link anyone
```

Documentos, Hojas de cálculo y Presentaciones son elementos de Drive (`rustmail-cli drive ls` los muestra), pero se editan en la web, con la [API](api-http.md#documentos-editores-de-rustmail) o con [MCP](mcp.md#herramientas). Las rutas de Drive están en [API → Drive](api-http.md#drive).

### Alias aleatorios

| Comando | Qué hace | Alcance |
| --- | --- | --- |
| `rustmail-cli alias ls` | Tus alias aleatorios con su estado, contadores y último uso. | `read` |
| `rustmail-cli alias new [--note TEXTO]` | Crea un alias aleatorio (p. ej. `nube.parque.42@tu-dominio`). | `write` |
| `rustmail-cli alias off ALIAS [--drop]` | Lo desactiva: el correo se rechaza o, con `--drop`, se descarta sin avisar. | `write` |
| `rustmail-cli alias on ALIAS` | Lo vuelve a activar. | `write` |

`ALIAS` es la dirección o el id (`hal_…`). Ver [Ocultar mi correo](correo.md#ocultar-mi-correo-alias-aleatorios).

### Administración

Requiere que el dueño de la clave sea administrador. Las consultas funcionan con `read`; los cambios, con `admin`.

| Comando | Qué hace |
| --- | --- |
| `rustmail-cli admin overview` | Estado del servidor. |
| `rustmail-cli admin domains list` | Dominios. |
| `rustmail-cli admin domains add DOMINIO` | Añade un dominio. |
| `rustmail-cli admin domains dns DOMINIO` | Comprobación DNS en vivo (ver [Dominios y DNS](dominios-y-dns.md#comprobación-en-vivo)). |
| `rustmail-cli admin domains delete DOMINIO` | Elimina un dominio sin usuarios ni alias. |
| `rustmail-cli admin domains catch-all DOMINIO EMAIL\|none` | Activa o desactiva el catch-all. |
| `rustmail-cli admin users list` | Usuarios. |
| `rustmail-cli admin users add EMAIL --name N [--admin]` | Crea un usuario. La contraseña se pide sin eco (dos veces) o se lee de la entrada estándar. |
| `rustmail-cli admin users disable EMAIL` / `enable EMAIL` | Desactiva (cierra sus sesiones; sigue recibiendo correo) o reactiva. |
| `rustmail-cli admin users reset-password EMAIL` | Nueva contraseña, por prompt o entrada estándar. |
| `rustmail-cli admin users delete EMAIL --yes` | Borra el usuario, su buzón y todo su correo. Sin `--yes` no hace nada y sale con código 2. |
| `rustmail-cli admin aliases list` | Alias. |
| `rustmail-cli admin aliases add DIRECCIÓN --to a,b` | Crea un alias hacia usuarios. |
| `rustmail-cli admin aliases set DIRECCIÓN --to a,b` | Sustituye los destinos. |
| `rustmail-cli admin aliases delete DIRECCIÓN` | Elimina un alias. |
| `rustmail-cli admin relay show` | Servidor de envío configurado. |
| `rustmail-cli admin relay set --host H --port P --security tls\|starttls\|none --user U` | Configura el servidor de envío. La contraseña se pide sin eco o se lee de la entrada estándar; vacía = conservar la actual. |
| `rustmail-cli admin relay test EMAIL` | Envío de prueba. |
| `rustmail-cli admin relay remove` | Quita el servidor de envío. |
| `rustmail-cli admin cloudflare connect [--worker NOMBRE]` | Guarda un token de API de Cloudflare (se pide sin eco o se lee de la entrada estándar) y muestra las zonas que ve. |
| `rustmail-cli admin cloudflare status` | Si hay token conectado y sus zonas. |
| `rustmail-cli admin cloudflare check DOMINIO` | Estado de recepción y envío del dominio en Cloudflare. |
| `rustmail-cli admin cloudflare receive DOMINIO [--url URL] [--replace-mx]` | Despliega el Worker, activa Email Routing y la regla catch-all. Sin `--replace-mx` no toca los MX de otro proveedor. |
| `rustmail-cli admin cloudflare send DOMINIO [--set-relay]` | Alta en Email Service, registros DNS de envío y, con `--set-relay`, Cloudflare como servidor de envío. |
| `rustmail-cli admin cloudflare disconnect` | Olvida el token. |
| `rustmail-cli admin queue [--retry ID]` | Trabajos pendientes y fallidos; con `--retry`, reintenta uno. |

```sh
rustmail-cli admin domains add empresa.es
rustmail-cli admin domains dns empresa.es
echo "$CLAVE_INICIAL" | rustmail-cli admin users add bruno@empresa.com --name "Bruno Díaz"
rustmail-cli admin aliases add ventas@empresa.com --to ana@empresa.com,bruno@empresa.com
printf '%s\n' "$CF_API_TOKEN" | rustmail-cli admin relay set --host smtp.mx.cloudflare.net \
  --port 465 --security tls --user api_token
rustmail-cli admin relay test ana@otra.example

# O todo con Cloudflare, sin tocar su panel:
printf '%s\n' "$CF_API_TOKEN" | rustmail-cli admin cloudflare connect
rustmail-cli admin cloudflare receive empresa.com --url https://correo.empresa.com/api/inbound --replace-mx
rustmail-cli admin cloudflare send empresa.com --set-relay
rustmail-cli admin cloudflare check empresa.com
```

### Cifrado en reposo y copias (en el servidor)

Estos comandos no usan la API ni una clave de API: trabajan directamente con la base de datos, los blobs y la clave maestra de la máquina donde se ejecutan, con las mismas variables que el servidor (`RUSTMAIL_DATABASE_URL`, `RUSTMAIL_BLOB_DIR`, `RUSTMAIL_MASTER_KEY`, `RUSTMAIL_MASTER_KEY_FILE`). También existen como `rustmail keys …`, `rustmail db …` y `rustmail backup …`. Con Docker: `docker compose exec rustmail rustmail keys status`.

| Comando | Qué hace |
| --- | --- |
| `rustmail-cli keys init [--out ARCHIVO]` | Genera una clave maestra (archivo `0600`, o la imprime en base64). |
| `rustmail-cli keys status` | Fuente y huella de la clave maestra, claves de datos, rotaciones y progreso del cifrado. |
| `rustmail-cli keys rotate --new-key-file ARCHIVO` | Rota la clave maestra (**servidor parado**). |
| `rustmail-cli keys rotate --data` | Nueva clave de datos; los blobs se reenvuelven en segundo plano. |
| `rustmail-cli db encrypt [--keep-plain]` | Cifra la base de datos con SQLCipher (binario con `--features sqlcipher`, servidor parado). |
| `rustmail-cli backup create --out ARCHIVO [--sin-blobs]` | Copia cifrada en caliente. |
| `rustmail-cli backup restore --in ARCHIVO [--key-file K] [--force]` | Restaura una copia (servidor parado). |

Detalles en [Seguridad → Datos en reposo](seguridad.md#datos-en-reposo) y [Copias cifradas](copias-y-actualizaciones.md#copias-cifradas-de-rustmail).

## Salida JSON y jq

Con `--json`, cada comando imprime la respuesta de la API, con los mismos campos que describe la [API](api-http.md):

```sh
# Direcciones de todos los usuarios desactivados
rustmail-cli admin users list --json | jq -r '.users[] | select(.disabled) | .email'

# Asuntos de los no leídos
rustmail-cli mail list -q is:unread --json | jq -r '.threads[].subject'

# Registros DNS que no están bien
rustmail-cli admin domains dns empresa.com --json | jq '.records[] | select(.status != "ok")'
```

## Códigos de salida

| Código | Significado |
| --- | --- |
| `0` | Todo bien. |
| `1` | Error de la API (4xx/5xx salvo autenticación), de red o local (archivo de configuración…). |
| `2` | Uso incorrecto: argumentos que faltan o no válidos, `--yes` olvidado, URL no admitida. |
| `3` | Sin autenticar: no hay clave, o el servidor la rechaza (no válida, caducada, revocada). |

Los mensajes de error van a la salida de error estándar, precedidos de `rustmail:`.

## Uso en CI

Ejemplo de GitHub Actions que avisa al equipo por correo tras un despliegue (clave de alcance `write`, guardada como secreto del repositorio):

```yaml
- name: Avisar por correo
  env:
    RUSTMAIL_URL: https://correo.empresa.com
    RUSTMAIL_TOKEN: ${{ secrets.RUSTMAIL_TOKEN }}
  run: |
    cargo install --git <URL-del-repositorio-de-RustMail> --bin rustmail-cli
    echo "Versión ${GITHUB_SHA::7} desplegada en producción." \
      | rustmail-cli mail send --to equipo@empresa.com -s "Despliegue completado"
```

Y un control periódico de la cola:

```sh
#!/bin/sh
set -e
dead=$(rustmail-cli admin overview --json | jq '.queue.dead')
if [ "$dead" -gt 0 ]; then
  echo "Hay $dead envíos fallidos en RustMail" >&2
  exit 1
fi
```

Buenas prácticas: una clave por uso, con el alcance mínimo y caducidad; nunca en el repositorio; revócala si se expone en un log.
