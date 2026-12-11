---
title: Introducción
description: Qué es RustMail, para quién es, qué puede hacer, cómo está construida y bajo qué licencia se distribuye.
section: empezar
order: 1
---

# Introducción

RustMail es una suite autoalojada de correo, calendario, videollamadas, tareas y documentos para equipos: la instalas en un servidor tuyo, con tu propio dominio, y tu organización tiene direcciones `@tudominio`, una agenda compartida, salas de reunión con sala de espera, Drive y editores de documentos, todo en la misma web. No es un servicio alojado: no existen cuentas `@rustmail.co`; cada instalación es independiente. Esta página explica para quién es, resume sus capacidades, describe a alto nivel cómo está construida y aclara la licencia. Para ponerla en marcha, sigue con [Instalación](instalacion.md).

## Qué es RustMail

RustMail es un único programa (`rustmail`, escrito en Rust) que hace tres cosas a la vez:

- **Recibe y envía correo**: recibe de Internet por SMTP en el puerto 25 (con STARTTLS) o a través de Cloudflare Email Routing, y envía por entrega directa firmada con DKIM o por un proveedor SMTP.
- **Sirve la aplicación web** (React) con sus apps: **Correo**, **Calendario**, **Reuniones**, **Tareas**, **Drive**, **Documentos**, **Hojas de cálculo**, **Presentaciones** y la **Bóveda** (PGP), más la **Administración** (`/admin`).
- **Expone una API HTTP** con JSON, la misma que usa la web, para automatizar desde scripts, la [CLI `rustmail-cli`](cli.md) o un [asistente de IA por MCP](mcp.md).

Los datos viven en tu servidor: una base de datos SQLite y un directorio con los mensajes originales. Para **enviar** correo a Internet hay dos caminos: la **entrega directa** desde tu propio servidor (RustMail firma con DKIM y entrega a los servidores de destino; necesitas el puerto 25 abierto, PTR y una IP con buena reputación) o un proveedor SMTP externo (Cloudflare Email Service, Amazon SES, Resend, Postmark, Mailgun, Brevo, SendGrid…) que se encarga de la reputación de la IP. Ver [Envío de correo](envio-de-correo.md).

## Para quién es

- **Equipos comerciales y de atención al cliente.** Las salas de reunión tienen **sala de espera**: el cliente entra con un enlace, sin cuenta, y un comercial decide si le admite, le **deriva** a la sala de otro compañero o se lo **lleva a una subsala privada** para hablar a solas. Un alias como `ventas@` reparte el correo entrante a todo el equipo.
- **Organizaciones pequeñas y medianas** que quieren su correo y su agenda en infraestructura propia, sin cuentas en una plataforma de terceros.
- **Equipos técnicos** que quieren automatizar el correo y la agenda con una API sencilla, una CLI o un asistente de IA.

No es (todavía) un sustituto completo de un proveedor de correo comercial: no hay IMAP ni aplicaciones móviles, la interfaz solo está en español y la entrega directa todavía no procesa rebotes asíncronos ni quejas. La lista honesta está en [Hoja de ruta](hoja-de-ruta.md).

## Capacidades principales

| Área | Qué ofrece | Más información |
| --- | --- | --- |
| Correo | Bandeja con conversaciones (hilos), pestañas **Principal** y **Promociones**, etiquetas con color, destacados, archivo, spam y papelera; búsqueda con operadores (`from:`, `is:unread`, `has:attachment`…); atajos de teclado; redacción en varias ventanas, respuesta, reenvío. | [Correo](correo.md) |
| Autenticidad | SPF, DKIM y DMARC del correo entrante calculados por RustMail (nunca se confía en las cabeceras del remitente). Aviso visible si un mensaje no pasa DMARC. | [Seguridad](seguridad.md) |
| Calendario | Vistas de día, semana y mes; eventos con invitados, ubicación, color y videollamada; invitaciones por correo. | [Calendario](calendario.md) |
| Reuniones | Videollamadas WebRTC en el navegador con sala de espera, admitir o rechazar, derivar a otra sala, subsalas (llevarse a un cliente a una subsala privada, enviar sin ti, avisos a todas), chat y compartir pantalla. | [Reuniones](reuniones.md) |
| IA (opcional) | Ayuda para escribir, clasificación del correo y avisos de lo importante, resumen diario, seguimientos, búsqueda en lenguaje natural y el Asistente RustMail, que pide confirmación antes de cualquier acción. Con Anthropic, OpenAI, OpenRouter o un modelo local con Ollama. | [IA](ia.md) |
| Dominios y DNS | Varios dominios, comprobación en vivo de MX, SPF, DKIM y DMARC, catch-all por dominio. | [Dominios y DNS](dominios-y-dns.md) |
| Usuarios y alias | Cuentas con rol de administrador, desactivar, restablecer contraseña; alias y listas de distribución (`ventas@` → varios usuarios). | [Administración](administracion.md) |
| Envío y recepción | Entrega directa con DKIM (con calentamiento de IP, MTA-STS de salida y avisos de rebote) o relay SMTP configurable desde la web con plantillas de proveedores; servidor de envío dedicado; recepción por SMTP directo (STARTTLS, MTA-STS, TLS-RPT, DANE) o por Cloudflare; cola persistente con reintentos. | [Envío](envio-de-correo.md), [Recepción](recepcion-de-correo.md) |
| Automatización | API HTTP con claves de API y alcances, especificación OpenAPI, CLI `rustmail-cli` y servidor MCP. | [API](api-http.md), [CLI](cli.md), [MCP](mcp.md) |
| Tareas, Drive y documentos | Listas de tareas, Drive con uso compartido y versiones, y editores en tiempo real de Documentos, Hojas de cálculo y Presentaciones. | [Arquitectura](arquitectura.md) |
| Despliegue | Instalador para VPS, Docker Compose con HTTPS automático (Caddy), TURN opcional (coturn), Cloudflare Tunnel, binario con systemd. | [Instalación](instalacion.md) |

## Cómo está construida

| Pieza | Qué hace |
| --- | --- |
| **Servidor SMTP** | Escucha en el puerto 25 (2525 dentro del contenedor). Decide rápido: rechaza en `RCPT TO` los dominios ajenos y los buzones inexistentes, guarda el mensaje en disco y lo encola. Solo responde `250` cuando el mensaje está escrito y encolado. |
| **Almacén de mensajes** | Directorio en disco (`blobs/`) con el MIME original de cada mensaje, escrito con `fsync`. |
| **Cola y workers** | Cola persistente en la base de datos. Los workers verifican SPF/DKIM/DMARC, analizan el mensaje, lo asignan a un hilo, lo clasifican y lo guardan; también entregan el correo saliente (directamente a los servidores de destino o al relay), con reintentos. |
| **API HTTP y web** | Servidor HTTP (axum) que sirve la aplicación web, la API JSON bajo `/api` y los WebSocket de tiempo real y de reuniones. |
| **Reuniones** | El servidor solo hace de señalización; el audio y el vídeo van directos entre navegadores (malla WebRTC), con STUN/TURN para atravesar NAT. |
| **SQLite** | Usuarios, buzones, hilos, mensajes, calendario, salas, ajustes y cola. Modo WAL. |

Todo corre en un solo proceso. Delante va un proxy HTTPS (Caddy en la instalación estándar, o Cloudflare). El detalle está en [Arquitectura](arquitectura.md).

## Licencia

RustMail es software libre con licencia **GNU Affero General Public License v3.0 o posterior** (`AGPL-3.0-or-later`); el texto completo está en el archivo [`LICENSE`](../LICENSE) del repositorio. Si modificas RustMail y lo ofreces a otras personas a través de la red, la AGPL (§13) te obliga a ofrecerles el código fuente de tu versión: la web muestra un enlace «Código fuente» (configurable con `RUSTMAIL_SOURCE_URL`, por defecto <https://github.com/vaxjc/rustmail>). Las dependencias de terceros (crates de Rust y paquetes de npm) mantienen sus propias licencias; las más relevantes están en [`THIRD_PARTY_NOTICES.md`](../THIRD_PARTY_NOTICES.md).

RustMail es un proyecto independiente. Las guías explican cómo usar servicios de terceros (Amazon SES, Cloudflare y otros), pero RustMail no está afiliada a ninguno de ellos.

## Por dónde seguir

1. [Instalación](instalacion.md): pon RustMail en marcha en un VPS con Docker, con Cloudflare o con systemd.
2. [Primeros pasos](primeros-pasos.md): asistente inicial, DNS, servidor de envío, usuarios y tu primera reunión.
3. [Correo](correo.md), [Calendario](calendario.md) y [Reuniones](reuniones.md): uso diario.
4. [API](api-http.md), [CLI](cli.md) y [MCP](mcp.md): automatización.
