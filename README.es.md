<div align="center">

<a href="https://rustmail.co">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/hero-es-dark.svg">
    <img alt="RustMail — Tu correo, tu servidor, tu dominio." src="assets/readme/hero-es-light.svg" width="100%">
  </picture>
</a>

<p>
  <a href="LICENSE"><img alt="Licencia: AGPL-3.0" src="https://img.shields.io/badge/licencia-AGPL--3.0-E8572A?style=flat-square"></a>
  <a href="https://github.com/vaxjc/rustmail/actions"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/vaxjc/rustmail/ci.yml?branch=main&style=flat-square&label=CI"></a>
  <img alt="Rust 2024" src="https://img.shields.io/badge/rust-2024-14161B?style=flat-square&logo=rust">
  <img alt="Autoalojado" src="https://img.shields.io/badge/autoalojado-sí-16A34A?style=flat-square">
  <img alt="Un solo binario" src="https://img.shields.io/badge/despliegue-un_binario-2563EB?style=flat-square">
  <img alt="PostgreSQL 16+" src="https://img.shields.io/badge/PostgreSQL-16%2B-336791?style=flat-square&logo=postgresql&logoColor=white">
  <img alt="Interfaz: 9 idiomas" src="https://img.shields.io/badge/interfaz-9_idiomas-6B7280?style=flat-square">
</p>

**Un espacio de trabajo de código abierto y autoalojado — correo, calendario, reuniones, Drive y editores de oficina — en un solo binario de Rust.**<br>
Instálalo en tu servidor, apunta tu dominio y sé dueño de cada byte.

[**Web**](https://rustmail.co) · [**Instalar**](#-instalar-en-5-minutos) · [**Documentación** (en inglés)](docs/README.md) · [**API**](docs/api-http.md) · [**Seguridad**](docs/security.md) · [**English**](README.md)

</div>

<br>

> [!NOTE]
> **RustMail es software, no un proveedor de correo.** No existen buzones `@rustmail.co`. Lo instalas en tu servidor, con tu dominio (`tu@tuempresa.com`), y tus datos nunca salen de tu infraestructura. La interfaz web está en **nueve idiomas** (español, inglés, alemán, francés, portugués, italiano, neerlandés, polaco y chino) y cada usuario elige el suyo.

<br>

<p align="center">
  <img alt="Bandeja de entrada de RustMail" src="assets/readme/screenshots/mail.png" width="100%">
</p>

## ✦ Por qué RustMail

<table>
<tr>
<td width="33%" valign="top">

### 🦀 Un binario, cero piezas sueltas
Un único proceso en Rust habla SMTP, HTTP, WebSocket y la señalización WebRTC. PostgreSQL para los datos; disco local o S3/R2/MinIO para los archivos. Sin una pila de servidores separados de correo, archivos y ofimática que cuidar a mano.

</td>
<td width="33%" valign="top">

### 🔐 Privado por diseño
Cifrado en reposo con una clave que tú guardas, Bóveda PGP opcional sin acceso del servidor, proxy de imágenes que bloquea rastreadores, MTA-STS y DANE, llaves de acceso y doble factor. Blindado frente a los fallos típicos de los correos web veteranos.

</td>
<td width="33%" valign="top">

### 🧩 Todo un espacio de trabajo
Correo, calendario, reuniones, tareas, Drive y documentos, hojas de cálculo y presentaciones colaborativos — en tiempo real, con comentarios e historial de versiones, y compatibles con los formatos de Office.

</td>
</tr>
</table>

## ✦ Qué incluye

<table>
<tr>
<td width="72" align="center"><img src="assets/readme/icons/mail.svg" width="48" alt=""></td>
<td><b>Correo</b> — conversaciones, pestañas Principal, Promociones y Notificaciones, etiquetas anidadas, posponer, búsqueda con operadores (<code>from:</code> <code>has:attachment</code> <code>after:</code>), atajos de teclado, plantillas, envío programado y «Deshacer», filtros, respuesta automática, verificación SPF/DKIM/DMARC, correos con contraseña y caducidad, alias ocultos.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/calendar.svg" width="48" alt=""></td>
<td><b>Calendario</b> — vistas de día, semana y mes, invitados internos y externos, invitaciones por correo con enlace a la reunión, tareas junto a los eventos.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/meet.svg" width="48" alt=""></td>
<td><b>Reuniones</b> — WebRTC en el navegador, sala de espera, subsalas, mover invitados entre salas y avisos a todas. Con tu propio servidor TURN.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/tasks.svg" width="48" alt=""></td>
<td><b>Tareas</b> — listas, fechas y recordatorios; convierte cualquier correo en tarea con un clic.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/drive.svg" width="48" alt=""></td>
<td><b>Drive</b> — carpetas, compartir con roles y enlaces públicos, versiones, cuotas y vistas previas; en disco o en cualquier almacenamiento compatible con S3.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/documents.svg" width="48" alt=""></td>
<td><b>Documentos</b> — editor paginado con edición simultánea, cursores, comentarios con @menciones, modo sugerencia, índice y notas al pie. Importa y exporta <code>.docx</code>, Markdown, HTML y PDF.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/sheets.svg" width="48" alt=""></td>
<td><b>Hojas de cálculo</b> — cuadrícula probada con más de un millón de filas, 213 funciones (en español o inglés), gráficos, formato condicional, validación y filtros. Importa y exporta <code>.xlsx</code> y CSV.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/slides.svg" width="48" alt=""></td>
<td><b>Presentaciones</b> — temas, diseños, formas, tablas, gráficos, transiciones y vista del presentador con notas y cronómetro. Importa y exporta <code>.pptx</code>.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/vault.svg" width="48" alt=""></td>
<td><b>Bóveda PGP</b> — buzones opcionales sin acceso del servidor: el correo se cifra con tu clave al llegar y solo se descifra en tu navegador. Frase de recuperación de 24 palabras, publicación de claves por WKD y PGP/MIME compatible con otras apps de OpenPGP.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/ai.svg" width="48" alt=""></td>
<td><b>IA opcional</b> — ayuda para escribir, clasificación y avisos de lo importante, resumen diario, seguimientos, búsqueda en lenguaje natural y un asistente que pide confirmación antes de actuar. Claude, OpenAI, OpenRouter o modelos locales con Ollama — apagada hasta que pongas una clave.</td>
</tr>
<tr>
<td align="center"><img src="assets/readme/icons/api.svg" width="48" alt=""></td>
<td><b>Automatización</b> — 343 endpoints REST documentados (<a href="docs/openapi.json">OpenAPI 3.1</a>), claves de API con permisos, la línea de comandos <code>rustmail-cli</code> y un <a href="docs/mcp.md">servidor MCP</a> con 74 herramientas para agentes de IA.</td>
</tr>
</table>

## ✦ Capturas

<table>
<tr>
<td width="50%"><img alt="Calendario" src="assets/readme/screenshots/calendar.png"><p align="center"><sub><b>Calendario</b></sub></p></td>
<td width="50%"><img alt="Documentos" src="assets/readme/screenshots/documents.png"><p align="center"><sub><b>Documentos</b></sub></p></td>
</tr>
<tr>
<td width="50%"><img alt="Hojas de cálculo" src="assets/readme/screenshots/sheets.png"><p align="center"><sub><b>Hojas de cálculo</b></sub></p></td>
<td width="50%"><img alt="Presentaciones" src="assets/readme/screenshots/slides.png"><p align="center"><sub><b>Presentaciones</b></sub></p></td>
</tr>
<tr>
<td width="50%"><img alt="Drive" src="assets/readme/screenshots/drive.png"><p align="center"><sub><b>Drive</b></sub></p></td>
<td width="50%"><img alt="Administración" src="assets/readme/screenshots/admin.png"><p align="center"><sub><b>Administración</b></sub></p></td>
</tr>
</table>

## ✦ Instalar en 5 minutos

**Necesitas:** un servidor Linux con 1 GiB de RAM (un VPS pequeño o una máquina en casa) y un dominio cuyo DNS controles. Nada más: PostgreSQL, los certificados HTTPS y todo lo demás se configuran solos.

```sh
# Ubuntu 22.04+ / Debian 12+
curl -fsSL https://raw.githubusercontent.com/vaxjc/rustmail/main/deploy/install.sh | sudo bash
```

El instalador instala Docker si falta, te hace unas pocas preguntas (tu dominio, cómo llega el correo al servidor y cómo sale), descarga RustMail y su propio PostgreSQL, obtiene los certificados y te muestra exactamente los registros DNS que debes crear. Después abre `https://tu-dominio/setup`. Vuelve a ejecutar el mismo comando cuando quieras actualizar: se conservan tus respuestas y tus datos.

**¿Qué opción elijo?** RustMail siempre se ejecuta en tu servidor; lo que eliges es cómo le llegan el correo y las visitas:

| Tu servidor | Recepción | Web |
| --- | --- | --- |
| Un VPS con IP pública y el puerto 25 abierto | **Directa**, con cualquier proveedor de DNS | IP pública (por defecto) |
| Una nube que bloquea el puerto 25 (habitual en las grandes nubes) | **Cloudflare Email Routing**, con el DNS en Cloudflare | IP pública |
| Una máquina en casa o detrás de NAT, sin IP pública | **Cloudflare Email Routing** | **Cloudflare Tunnel**, sin abrir puertos |

<details>
<summary><b>Otras formas de instalarlo</b></summary>

<br>

| Método | Cuándo | Guía |
| --- | --- | --- |
| **Instalador** (arriba) | Un servidor recién creado | [Instalación](docs/installation.md) |
| **Docker Compose** a mano | Ya usas Docker | [Instalación → Docker Compose](docs/installation.md) |
| **Binario + systemd** | Sin contenedores; con tu propio PostgreSQL 16+ | [Guía de despliegue](docs/DEPLOY.md) |
| **Cloudflare** | Puerto 25 bloqueado o sin IP pública (Email Routing + Tunnel; el instalador lo pregunta) | [Recepción de correo](docs/receiving-mail.md) |
| **En local** | Probarlo en tu ordenador | [Desarrollo](docs/development.md) |

</details>

<details>
<summary><b>Cómo se envía el correo</b></summary>

<br>

Elige una opción al instalar y cámbiala cuando quieras en **Administración → Envío y recepción**:

- **Entrega directa** desde tu servidor, con firma DKIM y una comprobación previa (puerto 25, PTR, SPF, DMARC).
- **Amazon SES**, **Cloudflare Email Service**, **ZeptoMail** o **cualquier relé SMTP**.
- Un **servidor de envío RustMail dedicado** compartido por varias instalaciones.

Más en [Envío de correo](docs/sending-mail.md).

</details>

## ✦ Arquitectura

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/architecture-es-dark.svg">
  <img alt="Arquitectura de RustMail" src="assets/readme/architecture-es-light.svg" width="100%">
</picture>

| Capa | Tecnología |
| --- | --- |
| Servidor | Rust 2024 · axum · tokio · sqlx · rustls · lettre · mail-auth · yrs |
| Base de datos | PostgreSQL 16+ (recomendado 18) · migraciones al arrancar · búsqueda de texto completo con `tsvector` + `unaccent` |
| Web | React 18 · TypeScript · Vite · TipTap · Yjs · openpgp.js · interfaz en 9 idiomas |
| Archivos | Disco local o S3 / Cloudflare R2 / MinIO (cliente SigV4 propio), por streaming y cifrados |
| Tiempo real | WebSocket (y-sync para los editores) y WebRTC para las reuniones |
| Copias | Archivos `.obk` cifrados (`pg_dump` + archivos), a demanda o programados en S3/R2 |

Más en [Arquitectura](docs/architecture.md).

## ✦ Seguridad

<img align="right" src="assets/readme/icons/shield.svg" width="56" alt="">

La seguridad es una función de primera clase, no un añadido:

- **Cifrado en reposo** — archivos y secretos sellados con XChaCha20-Poly1305 bajo una clave maestra que tú guardas (variable de entorno o archivo), con rotación de claves; copias cifradas. El texto de los mensajes está en PostgreSQL para poder buscarlo: pon la base de datos en un volumen cifrado.
- **Bóveda PGP sin acceso** — para quien la activa, el servidor solo guarda texto cifrado; las claves se abren en el navegador.
- **Transporte** — STARTTLS con certificados ACME automáticos, MTA-STS, TLS-RPT y DANE en el correo entrante.
- **Cuentas** — llaves de acceso (WebAuthn), doble factor TOTP, códigos de recuperación, dispositivos de confianza, política de 2FA para toda la organización, sesiones y registro de seguridad.
- **Correo limpio** — HTML saneado en un marco aislado con CSP estricta, proxy de imágenes firmado con protección SSRF, eliminación de rastreadores y parámetros de seguimiento, avisos de dominios parecidos y nombres engañosos, y comprobación del tipo real de los adjuntos.
- **Blindaje** — comprobación de origen contra CSRF, listas de proxies y dominios de confianza, protección contra inyección de cabeceras, límites de envío por usuario, un corpus de 18 correos maliciosos y una auditoría de rutas en la integración continua.

Lee el modelo completo, incluido lo que **no** protege, en [Seguridad](docs/security.md). ¿Encontraste una vulnerabilidad? Sigue [SECURITY.md](SECURITY.md).

## ✦ Para desarrolladores

```sh
git clone https://github.com/vaxjc/rustmail && cd rustmail
cd web && npm ci && npm run build && cd ..
# necesita un PostgreSQL local (ver la guía de desarrollo)
./scripts/dev.sh            # http://localhost:8090 · demo@rustmail.local / demo1234
cargo test                  # más de 300 pruebas (RUSTMAIL_TEST_DATABASE_URL)
```

- [Guía de desarrollo](docs/development.md) · [API HTTP](docs/api-http.md) · [OpenAPI](docs/openapi.json) · [CLI](docs/cli.md) · [MCP](docs/mcp.md)
- Por dentro: [Drive](docs/drive-internals.md) · [Editores colaborativos](docs/office-internals.md)

## ✦ Hoja de ruta

Acceso IMAP/JMAP para clientes de escritorio · cálculo de fórmulas en el servidor · `.odt/.ods/.odp` · apps móviles. Consulta la [hoja de ruta](docs/roadmap.md) completa.

## ✦ Contribuir

Las incidencias y los pull requests son bienvenidos: empieza por [CONTRIBUTING.md](CONTRIBUTING.md) y el [Código de conducta](CODE_OF_CONDUCT.md).

## ✦ Licencia

RustMail es software libre bajo la [GNU Affero General Public License v3.0 o posterior](LICENSE). Si ofreces una versión modificada como servicio en red, debes ofrecer su código fuente a tus usuarios; la aplicación web incluye un enlace «Código fuente» para ello. Las licencias de terceros están en [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

<br>

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/wordmark-dark.svg">
    <img alt="RustMail" src="assets/brand/wordmark-light.svg" width="220">
  </picture>
  <br>
  <sub>Hecho en Rust. Tuyo de verdad. · <a href="https://rustmail.co">rustmail.co</a></sub>
  <br><br>
  <sub>RustMail es un proyecto independiente, sin relación con la Rust Foundation ni respaldado por ella.</sub>
</div>
