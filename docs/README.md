# Documentación de RustMail

RustMail es una suite autoalojada y de software libre (AGPL-3.0-or-later) de correo, calendario, reuniones, tareas, Drive, documentos, hojas de cálculo, presentaciones y bóveda PGP, que instalas en tu propio servidor con tu propio dominio. Código fuente: <https://github.com/vaxjc/rustmail> · Web: <https://rustmail.co>. Esta es su documentación para quien la usa, quien la administra y quien la desarrolla. Si es tu primera vez, empieza por la [Introducción](introduccion.md) y la [Instalación](instalacion.md).

## Empezar

- [Introducción](introduccion.md): qué es RustMail, para quién es, qué hace y qué no.
- [Instalación](instalacion.md): requisitos e instalación con el instalador, Docker Compose o systemd, con o sin Cloudflare.
- [Primeros pasos](primeros-pasos.md): asistente inicial, DNS, servidor de envío, usuarios y primera reunión.

## Usar

- [Correo](correo.md): carpetas, conversaciones, etiquetas, posponer, búsqueda, atajos, redacción con adjuntos, firmas, plantillas y envío programado, filtros, bloqueos, reenvío y respuesta automática.
- [Calendario](calendario.md): vistas, eventos, invitados e invitaciones con videollamada.
- [Reuniones](reuniones.md): salas, sala de espera, derivar, subsalas y requisitos.
- [IA](ia.md): ayuda para escribir, clasificación y avisos, resumen diario, seguimientos, búsqueda con IA, limpieza, Asistente RustMail, proveedores, privacidad y cupos.

## Administrar

- [Administración](administracion.md): panel, usuarios y roles, contraseñas y cola.
- [Dominios y DNS](dominios-y-dns.md): MX, SPF, DKIM, DMARC, comprobación en vivo, catch-all y alias.
- [Envío de correo](envio-de-correo.md): entrega directa con DKIM desde tu servidor o proveedores (Cloudflare Email Service, Amazon SES…), servidor de envío dedicado, prueba y reintentos.
- [Recepción de correo](recepcion-de-correo.md): SMTP directo (con STARTTLS, MTA-STS, TLS-RPT y DANE) o Cloudflare Email Routing, configuración automática con Cloudflare, límites y secreto de entrada.

## Automatizar

- [API](api-http.md): claves de API, alcances, errores, límites y ejemplos con curl.
- [CLI](cli.md): la herramienta `rustmail-cli` para la terminal y CI.
- [Servidor MCP](mcp.md): conectar asistentes de IA al correo, el calendario y las reuniones.

## Operar

- [Seguridad](seguridad.md): sesiones, contraseñas, claves, correo entrante y lista para producción.
- [Copias y actualizaciones](copias-y-actualizaciones.md): copias en caliente y en frío, restaurar y actualizar.
- [Solución de problemas](solucion-de-problemas.md): diagnóstico de los fallos más habituales.

## Referencia

- [Configuración](configuracion.md): variables de entorno, ajustes de la interfaz y subcomandos de `rustmail`.
- [Arquitectura](arquitectura.md): componentes, recorrido del correo, cola y esquema de la base de datos.
- [Desarrollo](desarrollo.md): arrancar en local, pruebas, compilación y pautas para contribuir.
- [Hoja de ruta](hoja-de-ruta.md): lo que RustMail todavía no hace.

## Contratos de trabajo

Documentos técnicos que usa el equipo como contrato entre el servidor, la web y las herramientas. Para leer, las páginas de arriba son más completas y están al día.

- [`API.md`](API.md): contrato de la API de correo, calendario, reuniones y WebSocket.
- [`ADMIN_API.md`](ADMIN_API.md): contrato de la API de administración.
- [`AUTOMATION_CONTRACT.md`](AUTOMATION_CONTRACT.md): claves de API, MCP y CLI.
- [`DEPLOY.md`](DEPLOY.md): guía de despliegue original, en un solo documento.
- [`openapi.json`](openapi.json): especificación OpenAPI 3.1, servida en `/api/openapi.json`.
