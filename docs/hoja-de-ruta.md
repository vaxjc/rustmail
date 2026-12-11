---
title: Hoja de ruta
description: Lo que RustMail todavía no hace, comprobado contra el código actual, agrupado por área, y lo que se contempla para versiones futuras.
section: referencia
order: 4
---

# Hoja de ruta

Esta página lista, con honestidad, lo que RustMail **no hace todavía**. Todo lo que aparece aquí se ha comprobado contra el código actual; ninguna de estas cosas debe darse por hecha al decidir si RustMail encaja en tu organización. No es un compromiso de fechas: es la lista de huecos conocidos, agrupada por área, para que puedas planificar alrededor de ellos y para orientar a quien quiera contribuir.

## Correo

| Falta | Situación actual |
| --- | --- |
| Libreta de contactos | No hay libreta editable: el autocompletado sugiere personas de la organización y gente con la que te escribes, pero no se pueden guardar, editar ni importar contactos. |
| Filtro antispam | Solo SPF, DKIM y DMARC con aviso visible, y remitentes bloqueados. Sin DNSBL, greylisting ni filtro bayesiano; nada más va a Spam automáticamente. |
| Imágenes dentro del texto | El editor no inserta imágenes en el cuerpo; las imágenes van como adjuntos. |
| Reenvío con SRS | El reenvío automático y los filtros con «Reenviar a» mandan el mensaje original con su remitente original, sin reescribirlo (SRS) ni volver a firmarlo. Si el remitente publica DMARC `p=reject`, un destino estricto puede rechazarlo. |
| Remitente de respuestas automáticas y reenvíos | El remitente del sobre (`MAIL FROM`) de la respuesta automática y del reenvío es la dirección del usuario, no una dirección de rebotes: los rebotes de esos envíos llegan a su buzón. |
| Reenvíos en la conversación | Un reenvío a medio escribir solo aparece en Borradores: no queda enlazado a la conversación de la que sale (las respuestas sí). |
| Panel de lectura en pantallas estrechas | Solo funciona con la ventana a 1100 píxeles de ancho o más; por debajo, la conversación ocupa la pantalla. |
| Pestañas y categorías a mano | No se puede mover un mensaje entre Principal y Promociones ni añadir pestañas (Social, Notificaciones…). |
| Reglas con más condiciones | Los filtros no admiten expresiones regulares, condiciones sobre cabeceras arbitrarias ni orden manual (se aplican en orden de creación). |
| Bloqueo de imágenes remotas | Las imágenes `https` de los correos se cargan solas. |
| IMAP, POP3, JMAP y SMTP de envío (submission) para usuarios | Solo web, API, CLI y MCP. Sin clientes de escritorio ni móviles (el envío autenticado del servidor de envío dedicado es solo para otras instalaciones de RustMail). La tabla `changes` ya registra los cambios pensando en JMAP o IMAP. |
| Cuotas por buzón | No hay límite de espacio por usuario. |

## Recepción y envío

| Falta | Situación actual |
| --- | --- |
| Cifrado de la entrada más allá de un MX | STARTTLS, certificado automático de Let's Encrypt, MTA-STS, TLS-RPT y TLSA para DANE ya existen ([Recepción](recepcion-de-correo.md#cifrado-de-la-entrada)). Falta: un certificado por dominio (SNI) para MX distintos, HTTPS propio en `mta-sts.<dominio>` (hoy lo pone el proxy o Cloudflare), publicar el TLSA en proveedores DNS que no sean Cloudflare y rotar la clave DANE de forma automática y escalonada. |
| Entrega directa: IP compartida y rotación | Una sola IP de salida por familia (no hay grupos de IP ni rotación por destino). La IP de origen configurable requiere `network_mode: host` en Docker. |
| Entrega directa: rebotes asíncronos y quejas | Los rebotes que llegan **después** de aceptar el mensaje (correo de rebote del destino) llegan como correo normal al remitente; no se analizan ni se suprimen direcciones. No hay bucles de quejas (FBL) ni lista de supresión. |
| Entrega directa: DANE y TLS-RPT de salida | Se aplica MTA-STS; DANE (TLSA) no se comprueba y no se envían informes TLS-RPT de los fallos de cifrado al entregar. |
| Entrega directa: comprobaciones | Spamhaus no responde a resolvers públicos: con uno, sale «sin comprobar». La prueba del puerto 25 solo abre la conexión y lee el saludo. |
| Servidor de envío dedicado | Solo AUTH PLAIN/LOGIN con usuario y contraseña (sin certificados de cliente ni OAuth); los límites se aplican por remitente y dominio, no por credencial. |
| Rebotes y quejas (con relay) | Un rechazo del relay no genera aviso al remitente, solo un error en la cola; las notificaciones de rebote y queja de los proveedores no se procesan. (Con la entrega directa sí hay avisos de rebote y de retraso.) |
| Reintentos largos (con relay) | Por un relay, un envío se da por fallido tras 8 intentos (unos 4 minutos) y hay que reintentarlo a mano. La entrega directa reintenta durante 5 días. |
| Comprobación de SPF para Resend | La comprobación de DNS no conoce el `include` de Resend. |

## Calendario

| Falta | Situación actual |
| --- | --- |
| Invitaciones `.ics` | La invitación es un correo de texto con la hora en UTC; los calendarios externos no la reconocen como evento. |
| Respuestas de asistencia (RSVP) | El estado de cada invitado se muestra pero no se puede cambiar: siempre queda en Pendiente. |
| Avisos de cambios y cancelaciones | Editar solo avisa a los invitados añadidos; borrar no avisa a nadie. |
| Eventos periódicos, recordatorios, calendarios compartidos o de recursos | No existen. |
| Zonas horarias por evento | Las fechas se guardan en UTC y se muestran en la hora del navegador. |
| CalDAV / suscripción ICS | No existe. |

## Reuniones

| Falta | Situación actual |
| --- | --- |
| Servidor de medios (SFU) | Las llamadas son en malla: buenas hasta unas 6 a 8 personas con cámara. |
| Grabación y transcripción | No existen. |
| Chat persistente | El chat se pierde al terminar la llamada. |
| Renombrar subsalas desde la web | El servidor admite `rename_breakout`, pero la interfaz no lo ofrece. |
| Bloquear a alguien expulsado | Expulsar no impide volver a entrar con el enlace (con sala de espera, vuelve a esperar). |
| Roles por sala | Todo usuario con cuenta es anfitrión en todas las salas. |
| Estado tras reiniciar | Las llamadas en curso se cortan al reiniciar el servidor. |

## Cuentas y seguridad

| Falta | Situación actual |
| --- | --- |
| Segundo factor, passkeys, SSO (OIDC/SAML) | Solo contraseña. |
| Recuperar la contraseña por correo | Un administrador debe restablecerla (ver [Solución de problemas](solucion-de-problemas.md#he-perdido-la-contraseña-del-administrador)). |
| Promover a administrador sin acceso web | `rustmail add-user` solo crea administrador si es el primer usuario. |
| Registro de auditoría | No se registra quién hizo qué cambio de administración. |
| Límite de intentos por IP y persistente | El límite de inicio de sesión es por dirección y en memoria. |
| Content-Security-Policy de la aplicación | Solo el HTML de los correos y los adjuntos tienen CSP. |
| Cifrado de datos en reposo | Blobs (correo, adjuntos, Drive, documentos), secretos y copias van cifrados ([Datos en reposo](seguridad.md#datos-en-reposo)). Falta: proveedor KMS real para la clave maestra (hoy solo variable o archivo), SQLCipher activado por defecto y probado en la imagen Docker, claves de datos por organización (hoy una por instalación), cifrar el índice de búsqueda y los metadatos sin SQLCipher, y purgar las claves de datos retiradas cuando ya nada las use. |

## Bóveda y PGP

Disponible (ver [Seguridad → Bóveda y PGP](seguridad.md#bóveda-y-pgp)). Pendiente:

| Falta | Situación actual |
| --- | --- |
| Borradores cifrados | Se guardan en claro en el servidor mientras se redactan. |
| Adjuntos de mensajes cifrados | Se suben al servidor antes de cifrarse (se borran con la limpieza de subidas). |
| Copia oculta (CCO) en mensajes cifrados | Todos los destinatarios ven los identificadores de clave de los demás; falta cifrar por separado para cada CCO. |
| Argon2id | Se usa PBKDF2 (600 000 iteraciones) porque la CSP no permite WebAssembly. |
| Hilos de respuestas cifradas | Las respuestas cifradas no llevan `In-Reply-To` hacia fuera; los clientes externos pueden no agruparlas. |
| Envío diferido cifrado | Con el candado no hay deshacer ni programar. |
| Revocación de claves | Se puede borrar la clave (sin correo en la Bóveda), pero no publicar un certificado de revocación. |
| Rotación de clave con Bóveda | Cambiar de clave exige salir de la Bóveda antes. |
| Búsqueda local | Solo asunto, remitente, nombres de adjuntos y los primeros 4 000 caracteres del texto; se indexa al desbloquear. |
| API, CLI y MCP | Solo ven metadatos y el mensaje cifrado; no descifran (la clave nunca sale del navegador). |

## Operación

| Falta | Situación actual |
| --- | --- |
| Liberar espacio | Los archivos de `blobs/` no se borran nunca (ni al eliminar para siempre ni al borrar una cuenta); los archivos subidos para adjuntar que nunca se envían ni se descartan con su borrador tampoco; los trabajos terminados y las sesiones caducadas no se purgan. |
| Cloudflare Email Service | La configuración automática del envío usa la API de Email Service de Cloudflare, que está en beta y puede cambiar. Dos de los permisos que preselecciona el enlace para crear el token (reglas de Email Routing y Email Sending) usan identificadores sin verificar: si no aparecen marcados, hay que añadirlos a mano. |
| Copias automáticas | Las copias cifradas programadas solo suben a S3/R2 (no a disco ni SFTP) y no incluyen los blobs que ya están en S3/R2 (siguen en el bucket); restaurar es solo por CLI, con el servidor parado (ver [Copias y actualizaciones](copias-y-actualizaciones.md#copias-cifradas-de-rustmail)). |
| Métricas y salud | Sin `/metrics` ni panel de monitorización; el contenedor usa `/api/setup` como comprobación de salud. |
| PostgreSQL y S3 | Solo SQLite y disco local; el almacén de mensajes está detrás de una interfaz pensada para añadir S3. |
| Varios servidores | Un solo proceso; sin alta disponibilidad ni MX secundario. |
| Importar desde otro proveedor | No hay importación de buzones (mbox, IMAP) ni de calendarios. |

## Interfaz

| Falta | Situación actual |
| --- | --- |
| Interfaz en inglés (i18n) | Aún no disponible: la interfaz solo está en español y los textos no están extraídos a catálogos de traducción. |
| Otros idiomas | Solo español. |
| Aplicaciones móviles | La web se adapta a pantallas pequeñas, pero no hay apps nativas ni notificaciones push. |

## IA

Las funciones de IA ya están disponibles (ver [IA](ia.md)). Lo que todavía no hacen o hacen con limitaciones:

| Falta | Situación actual |
| --- | --- |
| Textos largos | Al modelo se le envían como mucho unos 30 000 caracteres por conversación o mensaje (12 000 por mensaje; las conversaciones largas pierden los mensajes más antiguos) y 20 000 para reescribir. No hay troceado ni resumen por partes. |
| Formato en traducciones y resúmenes | Trabajan sobre el texto: se pierde el HTML (negritas, tablas, imágenes). |
| Caducidad de la caché | El resumen de una conversación se guarda sin TTL hasta que llega un mensaje nuevo; traducciones y acciones extraídas, para siempre. |
| Zona horaria | Las fechas de las acciones extraídas se resuelven con la hora del navegador; el resumen diario se envía según la hora local del **servidor**, no la de cada usuario. |
| Notificaciones push | Los avisos inteligentes solo llegan con una pestaña de RustMail abierta. |
| Asistente en varios procesos | El bloqueo de «una respuesta a la vez por conversación» vive en memoria: con varios procesos de RustMail no se respeta. |
| Disponibilidad de otras personas | `find_free_time` solo ve el calendario propio. |
| Reintentos de clasificación | Si el proveedor falla al clasificar un correo, no se reintenta solo (hay un botón para clasificar lo reciente a mano); más de 60 correos por usuario y hora se quedan sin clasificar. |

## Contribuir

Si quieres trabajar en alguno de estos puntos, empieza por [Desarrollo](desarrollo.md) y [Arquitectura](arquitectura.md). Los que más valor aportan hoy: SRS en el reenvío, invitaciones `.ics` con RSVP, limpieza de `blobs/` y de archivos subidos sin usar, y reintentos de envío más largos.
