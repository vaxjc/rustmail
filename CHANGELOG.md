# Cambios

Formato basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/); el proyecto sigue
[Versionado Semántico](https://semver.org/lang/es/).

## [0.1.0] — sin publicar

Primera versión pública de **RustMail**: suite autoalojada de correo, calendario, reuniones, tareas,
Drive, Documentos, Hojas de cálculo, Presentaciones y Bóveda (PGP), que cada organización instala en
su propio servidor con su propio dominio.

### Cambiado

- **Nuevo nombre: RustMail** (antes «Órbita»; internamente, el crate `mailcore`). Sitio
  <https://rustmail.co>, código en <https://github.com/vaxjc/rustmail>.
  - Binarios: servidor `rustmail` (antes `mailcore`) y CLI `rustmail-cli` (antes `orbita`).
  - Variables de entorno `RUSTMAIL_*` (antes `ORBITA_*` y `MAILCORE_*`).
  - Archivos por defecto: `data/rustmail.db` (antes `data/mailcore.db`) y `rustmail-master.key`
    (antes `orbita-master.key`).
  - Despliegue: servicio systemd `rustmail.service`, servicio y volúmenes de Docker Compose
    `rustmail`, `rustmail-data`, `rustmail-keys`; rutas `/opt/rustmail`, `/etc/rustmail`,
    `/var/lib/rustmail`; Worker de Cloudflare `rustmail-email`.
  - Cabeceras propias `X-RustMail-*` (antes `X-Orbita-*`), extensión OpenAPI `x-rustmail-scope`,
    tipos MIME `application/vnd.rustmail.*` y formato de instantáneas `rustmail.office/1`.
  - Identidad visual: logotipo hexagonal y paleta óxido/ascua (antes índigo-violeta).
- Asistente e IA: «Asistente RustMail» y «RustMail IA».

### Añadido

- Licencia **AGPL-3.0-or-later** (`LICENSE`), `THIRD_PARTY_NOTICES.md` y enlace «Código fuente»
  en la web (configurable con `RUSTMAIL_SOURCE_URL`), como pide la AGPL §13.
- Migración `0024_rustmail_rename.sql`: pasa los tipos MIME de los documentos nativos de Drive a
  `application/vnd.rustmail.*`.
- CI de GitHub, plantillas de issues y pull requests, Dependabot, `CONTRIBUTING.md`,
  `CODE_OF_CONDUCT.md` y `SECURITY.md`.

### Compatibilidad con instalaciones de «Órbita»

Lo siguiente se sigue aceptando para que las instalaciones y entornos de desarrollo existentes
funcionen sin cambios (con un aviso en el registro):

- Variables `ORBITA_X` y `MAILCORE_X` cuando no está definida `RUSTMAIL_X` (servidor, CLI,
  instalador y Worker de Cloudflare).
- `mailcore.db` y `orbita-master.key` si no existen `rustmail.db` / `rustmail-master.key` en la misma
  carpeta. **Nunca se genera una clave maestra nueva si existe la antigua.**
- Configuración de la CLI en `~/.config/orbita/config.json` si no existe la de `rustmail`.
- Copias cifradas hechas con la versión anterior (entrada `db/mailcore.db`).
- Instantáneas `orbita.office/1`, presentaciones con la marca `orbita-slides`, tema `orbita`,
  marcadores `orbita:` en `.pptx` exportados, marcas `data-orbita-*` en borradores y la cabecera
  `X-Orbita-Forwarded-For` para cortar bucles de reenvío.
- Preferencias del navegador `orbita.*` (se copian a `rustmail.*` al abrir la web).
- **Formatos de cifrado sin cambios**: cabecera `ORBENC01`, valores `enc:v1` y etiquetas de
  derivación internas (`orbita-dek-v1`, `orbita-blob-v1`, `orbita-protegido-*-v1`,
  `orbita-boveda-*-v1`…) y el almacén local de la Bóveda (`orbita-boveda`) conservan su nombre: son
  parte del formato en disco y cambiarlos dejaría ilegibles los datos.

Para pasar una instalación de Docker Compose o systemd a los nombres nuevos, para el servicio y
renombra volúmenes/rutas (`orbita-data` → `rustmail-data`, `/var/lib/orbita` → `/var/lib/rustmail`,
etc.), o mantén las rutas antiguas en las variables `RUSTMAIL_DATABASE_URL`, `RUSTMAIL_BLOB_DIR` y
`RUSTMAIL_MASTER_KEY_FILE`.

[0.1.0]: https://github.com/vaxjc/rustmail/releases/tag/v0.1.0
