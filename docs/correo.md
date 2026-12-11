---
title: Correo
description: Uso diario del correo en RustMail, con carpetas, conversaciones, etiquetas anidadas, posponer y silenciar, búsqueda, redacción con formato, adjuntos, firmas, plantillas, deshacer y programar envíos, filtros, bloqueos, reenvío y respuesta automática.
section: usar
order: 1
---

# Correo

La app **Correo** (`/mail`) es la bandeja de entrada de RustMail. Esta página explica cómo se organiza el correo (carpetas, conversaciones, pestañas, etiquetas), cómo posponer, silenciar o marcar como importante una conversación, cómo buscar, los atajos de teclado, cómo redactar (formato, adjuntos, firmas, plantillas, borradores, «Deshacer» y envío programado) y todo lo que se ajusta en **Configuración**: preferencias, filtros, remitentes bloqueados, reenvío y respuesta automática. Los cambios llegan en tiempo real: un correo nuevo aparece sin recargar la página.

## Carpetas

| Carpeta | Qué contiene |
| --- | --- |
| **Recibidos** | El correo que llega, con las pestañas **Principal** y **Promociones** (si están activadas). |
| **Destacados** | Conversaciones con algún mensaje destacado (estrella), salvo las que están en spam o papelera. |
| **Pospuestos** | Conversaciones que has [pospuesto](#posponer-silenciar-e-importante), ordenadas por la hora en que volverán. |
| **Importantes** | Conversaciones marcadas como importantes, salvo spam y papelera. |
| **Enviados** | Lo que has enviado (también las respuestas automáticas). |
| **Borradores** | Mensajes a medio escribir, guardados en el servidor. Ver [Borradores](#borradores). |
| **Programados** | Envíos con fecha y hora, pendientes de salir. Ver [Programar el envío](#programar-el-envío). |
| **Archivo** | Lo que has archivado: sale de Recibidos pero no se borra. |
| **Spam** | Lo que has marcado como spam y el correo de [remitentes bloqueados](#remitentes-bloqueados). |
| **Papelera** | Lo que has eliminado. Desde aquí (o desde Spam) puedes **eliminar para siempre**. |
| **Todos** | Todo salvo spam y papelera. |

Debajo de las carpetas aparecen tus **etiquetas**.

> RustMail no tiene todavía un filtro antispam: solo va a Spam lo que marcas tú y lo de remitentes que bloqueas. Lo que sí hace es verificar SPF, DKIM y DMARC de cada mensaje y avisarte cuando no cuadran (ver [Remitentes verificados](#remitentes-verificados-y-avisos)). Ver [Hoja de ruta](hoja-de-ruta.md).

## Conversaciones

Con la **vista de conversación** (activada por defecto) la bandeja muestra **conversaciones** (hilos), no mensajes sueltos. Un mensaje se une a una conversación:

1. Si responde a otro mensaje del buzón (cabeceras `In-Reply-To` o `References`), o
2. si le faltan esas cabeceras, tiene el mismo asunto (sin `Re:`, `Fwd:`, `RV:`…), llega dentro de los 7 días siguientes **y** su remitente ya participa en la conversación.

La segunda condición evita que un desconocido se cuele en una conversación ajena copiando el asunto. La lista va de la más reciente a la más antigua, con 50 conversaciones por página (25, 50 o 100 según tu [configuración](#general)). Si desactivas la vista de conversación, cada mensaje aparece en su propia fila (salvo en Pospuestos, que siempre agrupa).

### Panel de lectura

Con el **panel de lectura** activado (*A la derecha de la lista* o *Debajo de la lista*), la conversación se abre junto a la lista en lugar de sustituirla. Solo se usa en ventanas de **1100 píxeles de ancho o más**; en pantallas más estrechas, la conversación ocupa la pantalla como siempre.

## Principal y Promociones

En **Recibidos**, el correo se reparte en dos pestañas:

| Pestaña | Qué va ahí |
| --- | --- |
| **Principal** | Correo personal y listas de discusión. |
| **Promociones** | Boletines y envíos masivos: mensajes con cabecera `List-Unsubscribe` (baja de lista) o `Precedence: bulk`/`list`/`junk`, o con dos señales débiles a la vez (`List-Id` y una cabecera típica de plataformas de envío masivo como `X-Mailchimp-Campaign` o `Feedback-ID`). |

La clasificación se hace al recibir el mensaje y no se puede cambiar a mano por ahora. Al buscar no se muestran las pestañas: la búsqueda mira todo el correo. Puedes ocultar las pestañas en **Configuración → Bandeja de entrada**: entonces Recibidos lo muestra todo junto.

## Etiquetas

Las etiquetas son tuyas (cada usuario tiene las suyas) y se aplican a la **conversación** entera, no a un mensaje.

- **Crear**: botón **+** junto a «Etiquetas» en la barra lateral, o **Configuración → Etiquetas**. Eliges nombre, color y, si quieres, **Anidar dentro de** otra etiqueta.
- **Anidadas**: una etiqueta dentro de otra se guarda como `Padre/Hijo` y aparece sangrada bajo su madre en la barra lateral, con una flecha para plegar y desplegar (la web recuerda lo plegado). Hasta 5 niveles. El nombre no puede contener `/`: para anidar usa **Anidar dentro de**.
- **Color**: el de la etiqueta en la barra lateral y en las conversaciones.
- **En la barra lateral**: *Mostrar*, *Ocultar* o *Mostrar si tiene mensajes sin leer*. Una madre se muestra si alguna hija debe mostrarse. Si hay ocultas, al final aparece **Gestionar etiquetas (N ocultas)**.
- **Contadores**: cada etiqueta muestra cuántas conversaciones sin leer tiene (sin contar spam ni papelera).
- **Aplicar o quitar**: selecciona conversaciones (o abre una) y usa **Etiquetar** en la barra de acciones; tiene un buscador.
- **Mover a**: aplica la etiqueta **y** saca la conversación de Recibidos (la archiva).
- **Ver**: pulsa la etiqueta en la barra lateral, o busca `label:nombre`.
- **Editar o borrar**: el lápiz junto a la etiqueta en la barra lateral, o **Configuración → Etiquetas**. Renombrar una madre renombra también sus hijas. **Borrar una etiqueta borra también sus subetiquetas**; las conversaciones no se borran, solo pierden la etiqueta.

Límites: 500 etiquetas por usuario y 80 caracteres por nombre completo (`Padre/Hijo` incluido).

## Acciones sobre conversaciones

Selecciona una o varias conversaciones (casilla o tecla `x`) y usa la barra de acciones: marcar como leído o no leído, destacar, archivar, mover a Recibidos, eliminar (a la Papelera), marcar como spam o como no spam, **Etiquetar**, **Mover a**, **Posponer**, y eliminar para siempre (solo en Papelera y Spam). Se pueden procesar hasta 500 conversaciones de una vez. Dentro de una conversación, el menú **Más acciones** (⋮) añade *Marcar como importante*, *Silenciar*, *Dejar de posponer*, **Filtrar mensajes como este** y **Bloquear a «remitente»**.

Marcar como spam nunca mueve tus propios mensajes enviados de esa conversación. Al devolver a Recibidos una conversación, tus mensajes vuelven a Enviados.

## Posponer, silenciar e importante

| Acción | Qué hace |
| --- | --- |
| **Posponer** | Saca la conversación de Recibidos hasta la hora que elijas: *Más tarde hoy* (18:00), *Mañana* (8:00), *Este fin de semana* (sábado 8:00), *La próxima semana* (lunes 8:00) o **Elegir fecha y hora** (como mucho, un año). Mientras tanto está en **Pospuestos**. A la hora indicada vuelve **al principio de Recibidos** y su último mensaje se marca como no leído (RustMail lo comprueba cada 20 segundos). Si llega una respuesta antes, vuelve en ese momento. Si estaba archivada, se pospone su último mensaje. El aviso tiene **Deshacer**. |
| **Dejar de posponer** | La devuelve a Recibidos ya. |
| **Silenciar** | La archiva y las respuestas nuevas van directamente al **Archivo**, sin pasar por Recibidos. Sigue apareciendo en búsquedas, Todos y sus etiquetas. **Dejar de silenciar** lo revierte para lo que llegue después. |
| **Marcar como importante** | La añade a **Importantes**. Con *Importantes primero* como tipo de bandeja, sube al principio de Recibidos. Si los **marcadores de importancia** están activados, la lista muestra una marca junto a ella. Los filtros también pueden marcarla. |

## Búsqueda

Escribe en la barra de búsqueda (o pulsa `/`). El texto libre busca en asunto, remitente, destinatarios y cuerpo, sin distinguir acentos ni mayúsculas, y por prefijo (`presu` encuentra «presupuesto»). Puedes combinarlo con operadores:

| Operador | Ejemplo | Busca |
| --- | --- | --- |
| `from:` | `from:marta` | Remitente (dirección o nombre) que contiene «marta». |
| `to:` | `to:ventas@empresa.com` | Destinatario en Para o CC. |
| `subject:` | `subject:factura` | Asunto que contiene «factura». |
| `is:unread` / `is:read` | `is:unread` | Sin leer / leídos. |
| `is:starred` | `is:starred` | Destacados. |
| `has:attachment` | `has:attachment` | Con adjuntos. |
| `in:` | `in:sent`, `in:snoozed` | Una carpeta: `inbox`, `starred`, `snoozed`, `important`, `sent`, `archive`, `spam`, `trash`, `all`. |
| `label:` | `label:clientes` | Conversaciones con esa etiqueta. |
| `after:` / `before:` | `after:2026-11-01 before:2026-12-01` | Recibidos desde / antes de una fecha (`AAAA-MM-DD`, en UTC). |
| `"…"` | `"plan anual"` | Frase exacta. |
| `-` | `-boletín` | Excluir una palabra. |

Los valores con espacios van entre comillas: `from:"ana ruiz"`. Sin `in:`, la búsqueda mira todo el correo **salvo spam y papelera**. Encima de los resultados, **Crear filtro con esta búsqueda** abre un filtro nuevo con esos criterios.

Con la IA activa, el desplegable de la búsqueda ofrece además **Buscar con IA** (o `Ctrl`/`⌘` + `Intro`): escribe lo que buscas con tus palabras («facturas de proveedores del mes pasado con adjunto») y RustMail lo convierte en estos operadores. Ver [IA](ia.md).

Ejemplos útiles para un equipo comercial:

```text
from:cliente.example has:attachment after:2026-12-01
is:unread label:leads
subject:presupuesto -borrador
in:sent to:marta@cliente.example
```

## Atajos de teclado

Pulsa `?` para ver la lista en pantalla. Los atajos no actúan mientras escribes en un campo de texto, y se pueden desactivar en **Configuración → General**.

| Tecla | Acción |
| --- | --- |
| `j` / `k` | Conversación más antigua / más reciente (en la lista mueve la selección; dentro de una conversación, abre la siguiente o la anterior). |
| `o` / `Enter` | Abrir conversación. |
| `u` | Volver a la lista. |
| `/` | Buscar. |
| `?` | Mostrar atajos. |
| `c` | Redactar. |
| `r` | Responder. |
| `a` | Responder a todos. |
| `f` | Reenviar. |
| `e` | Archivar. |
| `#` | Eliminar. |
| `s` | Destacar. |
| `x` | Seleccionar conversación. |
| `Shift` + `i` | Marcar como leído. |
| `Shift` + `u` | Marcar como no leído. |
| `Ctrl` / `⌘` + `Enter` | Enviar (en la ventana de redacción); en la búsqueda, **Buscar con IA**. |
| `Ctrl` / `⌘` + `J` | Abrir o cerrar el Asistente RustMail (en cualquier app). |
| `Esc` | Guardar el borrador y cerrar la ventana de redacción. |

En el editor: `Ctrl`/`⌘` + `B`, `I` y `U` (negrita, cursiva, subrayado), `Ctrl`/`⌘` + `K` (enlace), `Ctrl`/`⌘` + `Mayús` + `7` / `8` (lista numerada / con viñetas) y `Ctrl`/`⌘` + `Mayús` + `9` (cita).

## Redactar, responder y reenviar

- **Redactar** (`c` o botón **Redactar**) abre una ventana flotante. Puedes tener hasta tres a la vez, minimizarlas o verlas a pantalla completa; una cuarta sustituye a la más antigua (que queda en Borradores).
- **Responder**, **Responder a todos** y **Reenviar** se abren al pie de la conversación; **Abrir en una ventana** las pasa a una ventana flotante. La respuesta se mantiene en el mismo hilo para ti y para el destinatario.
- **De**: si algún alias de la organización te entrega correo (por ejemplo `ventas@empresa.com`), aparece un selector para enviar **como ese alias**. Solo se puede enviar desde tu dirección o desde un alias que te incluya.
- **Para**, **Cc** y **Cco**: al escribir aparecen **sugerencias** (personas de la organización, alias y listas, gente que te escribe y a quien escribes, ordenadas por frecuencia). `Enter`, `Tab`, coma, punto y coma o espacio (tras una dirección completa) convierten lo escrito en una ficha; una dirección mal escrita se marca. Los destinatarios en Cco no aparecen en las cabeceras del mensaje.
- **Formato**: el botón **Opciones de formato** muestra la barra: negrita, cursiva, subrayado, listas, cita, enlace y quitar formato. El mensaje sale con HTML y con su versión en texto plano.
- Máximo 100 destinatarios por mensaje (Para + Cc + Cco).

Qué pasa cuando el mensaje sale:

| Destinatario | Entrega |
| --- | --- |
| Otro usuario o alias de tu organización | Al momento, dentro del propio servidor. |
| Dirección de otro dominio | Por el servidor de envío configurado, con reintentos automáticos. Si no hay ninguno configurado, el mensaje se queda en la cola y acaba como fallido. Ver [Envío de correo](envio-de-correo.md#cola-y-reintentos). |
| Dirección de tu dominio que no existe | El envío se rechaza con un error («La dirección … no existe en la organización»). |

### Borradores

Todo lo que escribes se **guarda solo en el servidor** (algo más de un segundo después de dejar de teclear, y al cerrar la ventana), con destinatarios, asunto, formato y adjuntos. Por eso puedes cerrar la ventana, recargar la página o seguir en otro dispositivo:

- **Borradores** (barra lateral) lista los mensajes a medio escribir; pulsa uno para retomarlo o descártalo con la papelera.
- Una **respuesta** a medio escribir se retoma sola al abrir la conversación. (Un **reenvío** a medio escribir solo aparece en Borradores, no en la conversación.)
- **Descartar borrador** (papelera de la ventana) lo borra junto con sus adjuntos.

### Adjuntos

- **Adjuntar**: botón del clip, o arrastra archivos a la ventana de redacción. Se suben mientras sigues escribiendo; **Enviar** espera a que terminen.
- **Reenviar** incluye los adjuntos del mensaje original; puedes quitar los que no quieras antes de enviar.
- Hasta **50 adjuntos** por mensaje, y el mensaje completo (con adjuntos y su codificación, que ocupa un tercio más) no puede superar el **tamaño máximo de mensaje**: 25 MiB por defecto (`RUSTMAIL_MAX_MESSAGE_BYTES`).
- **Recibidos**: aparecen al pie del mensaje y se descargan con un clic. Por seguridad, los archivos HTML, SVG, XML o JavaScript se descargan siempre como archivo genérico, nunca se abren en el navegador dentro de RustMail.

### Firmas

Se crean en **Configuración → Redactar → Firma**: puedes tener hasta 20, con formato (negrita, enlaces, listas…). En **Firma predeterminada** eliges cuál se añade **para mensajes nuevos** y cuál **para respuestas y reenvíos** (o *Sin firma*). La primera firma que creas pasa a ser la predeterminada para ambos.

Al redactar, el botón **Firma** de la ventana cambia la firma de ese mensaje o la quita; la firma va al final del texto, antes del mensaje citado.

**Imágenes y HTML en la firma.** El botón **Insertar imagen** del editor (o pegar o soltar una imagen) añade un logo o una foto: PNG, JPEG, GIF o WebP de hasta 1 MB (se reduce a 600 px de ancho). Pulsa la imagen para cambiar su tamaño (pequeña, mediana, grande u original), su texto alternativo o ponerle un enlace. Con **HTML** editas el código de la firma y con **Importar HTML** pegas la de un generador de firmas (con tablas y estilos). Si la firma usa tablas u otras estructuras que el editor visual no sabe editar, se queda en modo HTML con una vista previa, para no perder el formato. Al guardar se quitan scripts, formularios y estilos peligrosos. Las imágenes subidas viajan **dentro** del mensaje (no como enlaces), así que se ven aunque el destinatario bloquee las imágenes remotas y no le avisan de cuándo lo abres; una imagen externa (`https://…`) se conserva, pero se avisa de que puede no mostrarse.

### Plantillas

Respuestas prediseñadas para lo que escribes a menudo (envío de tarifas, confirmación de reunión…). En la ventana de redacción, el botón **Plantillas**:

- **Insertar plantilla**: añade su texto donde está el cursor y, si el asunto está vacío, pone el de la plantilla.
- **Guardar mensaje como plantilla**: guarda el asunto y el texto actuales (sin la firma ni el mensaje citado) con un nombre.

En **Configuración → Redactar → Plantillas** se crean, editan, renombran y borran. Hasta 100 plantillas, con nombres distintos.

### Deshacer el envío

Tras pulsar **Enviar**, el mensaje espera unos segundos antes de salir y el aviso «Enviando…» ofrece **Deshacer**: el mensaje vuelve a la ventana de redacción como borrador, intacto. El margen se elige en **Configuración → Redactar → Deshacer envío**: 5 segundos por defecto, o 10, 20, 30 o *Desactivado*. Si cierras la página durante ese margen, el mensaje sale igualmente: el envío lo hace el servidor.

### Programar el envío

La flecha junto a **Enviar** → **Programar envío** ofrece *Esta tarde* (18:00), *Mañana por la mañana* (8:00), *El lunes por la mañana* (8:00) o **Elegir fecha y hora** (de un minuto a un año vista; en la hora de tu navegador). El mensaje pasa a **Programados**, donde ves cuándo saldrá.

- **Cancelar envío** (en Programados, o **Deshacer** en el aviso) lo devuelve a Borradores. Para cambiar un envío programado, edítalo: el envío se cancela y vuelve a Borradores.
- Lo envía el servidor a la hora indicada, aunque no tengas RustMail abierto.
- Si a esa hora no se puede enviar (por ejemplo, un destinatario interno ya no existe), vuelve a **Borradores** con el motivo.

## Mensajes que caducan

En Redactar, el botón del reloj (**Caduca en…**) pone fecha de caducidad a un mensaje: 1 hora, 12 horas, 1 día, 3 días, 1 semana o 4 semanas. Al caducar, RustMail borra el contenido de **todas las copias que guarda** (tu Enviados y los buzones de los destinatarios de la organización): cuerpo, adjuntos, índice de búsqueda y resúmenes de IA. Queda una lápida con el asunto y el texto «Este mensaje ha caducado». En la conversación, una ficha indica cuánto falta.

A los destinatarios **externos** no se les puede borrar un correo ya entregado a su servidor. Para que también caduque para ellos, envíalo **protegido con contraseña**: solo reciben un enlace, y el contenido se borra cuando el enlace caduca.

## Correo protegido con contraseña

El botón del candado (**Proteger con contraseña**) pide una contraseña (mínimo 8 caracteres), una pista opcional y cuándo caduca el enlace (de 1 hora a 28 días; 7 días por defecto). Al enviar:

- Los destinatarios **de la organización** reciben el correo normal.
- Cada destinatario **externo** recibe solo un aviso, «<Nombre> te ha enviado un mensaje protegido», con un enlace personal `https://tu-servidor/p/…` y la pista. El aviso no lleva ni el asunto ni el contenido.
- Abren el enlace sin cuenta, escriben la contraseña y leen el mensaje y sus adjuntos. Pueden **responder de forma segura**: la respuesta se cifra con la misma contraseña y te llega a Recibidos como «Respuesta protegida de …», en la misma conversación; la abres con **Leer respuesta** y la contraseña.

La contraseña debes darla por otro medio (teléfono, en persona…). En tu mensaje enviado verás, por destinatario, si lo ha **abierto** (y cuándo) o no, los intentos fallidos y el botón **Revocar**, que borra la copia protegida al instante. Al caducar o revocar se borran también las respuestas seguras.

**Cifrado.** La copia protegida se cifra en tu navegador con AES-256-GCM; la clave sale de la contraseña con PBKDF2-SHA-256 (600 000 iteraciones, sal aleatoria de 16 bytes) y HKDF. El servidor solo guarda el texto cifrado y un verificador (SHA-256 de una clave de acceso derivada, distinta de la de cifrado), con el que limita los intentos: tras 5 fallos seguidos el enlace se bloquea 15 minutos, tras 20 en total queda bloqueado para siempre, y una misma IP no puede fallar más de 30 veces por hora entre todos los enlaces. Tu copia en Enviados y las de los destinatarios internos son correo normal de RustMail (no cifrado de extremo a extremo).

## Ocultar mi correo (alias aleatorios)

Para registrarte en tiendas, boletines o foros sin dar tu dirección, crea un **alias aleatorio** como `nube.parque.42@tu-dominio`: desde **Configuración → Alias** o con **Crear alias** junto al selector «De» de Redactar. Cada alias tiene una nota, contadores de mensajes recibidos y bloqueados y la fecha de último uso.

- Lo que llega a un alias entra en tu buzón con una insignia que indica el alias.
- Al responder, RustMail elige el alias como remitente y no incluye tu nombre real.
- **Desactívalo** cuando empiece a llegar spam: según elijas, el correo se **rechaza** (el remitente recibe un error de dirección inexistente) o se **descarta sin avisar**.
- Borrar un alias lo libera para siempre; lo ya recibido se queda.

El administrador decide si se pueden crear, cuántos por usuario (20 por defecto) y en qué dominio (en **Administración → Alias y listas**). También desde la [CLI](cli.md) (`rustmail-cli alias`) y el [servidor MCP](mcp.md).

## Bóveda y cifrado OpenPGP

En Configuración → Cifrado cada persona puede crear su clave OpenPGP (se genera en el navegador) y una frase de recuperación de 24 palabras. Con la clave:

- **Leer correo cifrado o firmado** de cualquier programa OpenPGP (Thunderbird, GnuPG, Proton…): se descifra en el navegador y se marca con «Cifrado», «Firmado y verificado», «Firma no válida» o «Clave desconocida».
- **Enviar cifrado**: al redactar, si todos los destinatarios tienen clave conocida aparece «Cifrado de extremo a extremo». Se envía al momento (sin deshacer ni programar).
- **Publicar la clave** (WKD) y adjuntarla en lo que envías (Autocrypt), para que otros te escriban cifrado.
- **Claves de contactos**: se encuentran solas (compañeros, WKD, Autocrypt) o se importan; verifícalas comparando la huella por otro canal.

La **Bóveda** guarda tu correo cifrado con tu clave en cuanto llega: el servidor solo conserva remitente, destinatarios, fecha, tamaño, carpeta y marcas. A cambio, la búsqueda del contenido funciona en tu navegador, los filtros solo usan remitente, destinatario, adjuntos y tamaño, la IA no lee tu correo y los avisos no muestran el asunto. Puedes mover tu correo actual a la Bóveda y salir de ella cuando quieras. Lo que envías sin el candado sale en claro como cualquier correo; solo se cifra tu copia de Enviados. Detalles y límites: [Seguridad → Bóveda y PGP](seguridad.md#bóveda-y-pgp).

## Configuración del correo

El engranaje de la cabecera del correo abre los **Ajustes rápidos** (densidad, tipo de bandeja de entrada, panel de lectura y vista de conversación) y el enlace **Ver toda la configuración** (`/mail/settings`). Las preferencias se guardan en tu cuenta y se aplican en cualquier navegador. Pestañas:

### General

| Ajuste | Opciones |
| --- | --- |
| Tamaño máximo de página | 25, 50 (por defecto) o 100 conversaciones. |
| Vista de conversación | Activada (por defecto) o desactivada (un mensaje por fila). |
| Densidad | Predeterminada, Cómoda o Compacta. |
| Fragmentos | Mostrar un trozo del mensaje junto al asunto, o solo el asunto. |
| Combinaciones de teclas | Activadas (por defecto) o desactivadas. |
| Notificaciones de escritorio | Un aviso del navegador cuando llega correo nuevo a Recibidos y RustMail está en segundo plano. El navegador pide permiso la primera vez. |
| Formato de hora | 24 horas (por defecto) o 12 horas. |
| Idioma | Solo español por ahora. |

### Etiquetas

Lista de etiquetas con su visibilidad en la barra lateral (*Mostrar*, *Ocultar*, *Si hay sin leer*), y botones para crear, editar y eliminar. Ver [Etiquetas](#etiquetas).

### Bandeja de entrada

| Ajuste | Opciones |
| --- | --- |
| Tipo de bandeja de entrada | **Predeterminada** (lo más reciente primero), **Importantes primero**, **No leídos primero** o **Destacados primero**. Solo cambia el orden de Recibidos (sin búsqueda). |
| Pestañas | Mostrar u ocultar **Principal** y **Promociones**. |
| Marcadores de importancia | Mostrar u ocultar la marca de las conversaciones importantes. |
| Panel de lectura | Ninguno (por defecto), a la derecha o debajo de la lista. Ver [Panel de lectura](#panel-de-lectura). |

### Filtros

Un **filtro** aplica acciones a cada mensaje que llega y cumple unos criterios. Se crean en **Configuración → Filtros y direcciones bloqueadas → Crear filtro**, desde una búsqueda (**Crear filtro con esta búsqueda**) o desde un mensaje (**Filtrar mensajes como este**, que rellena el remitente).

| Criterio | Detalle |
| --- | --- |
| De / Para | Dirección o nombre. En Para cuentan Para y CC. Separa alternativas con comas o `OR`. |
| Asunto | Texto del asunto. |
| Contiene las palabras / No contiene | Busca en asunto, cuerpo, remitente y destinatarios. Términos separados por espacios (deben aparecer todos), `OR` para alternativas y comillas para frases. |
| Con archivos adjuntos | Solo mensajes con adjuntos. |
| Tamaño | Mayor o menor que N MB. |

Sin distinguir mayúsculas ni tildes. Al pulsar **Continuar** ves cuántas conversaciones actuales cumplen los criterios (con un ejemplo) y eliges las acciones (al menos una):

| Acción | Efecto |
| --- | --- |
| Saltar Recibidos (archivar) | Va directo al Archivo. |
| Marcar como leído | Llega leído. |
| Destacar | Llega con estrella. |
| Aplicar la etiqueta | Una etiqueta existente (o crea una nueva desde ahí). |
| Reenviar a | Solo a direcciones de tu organización o a [direcciones de reenvío](#reenvío) confirmadas. |
| Eliminar (mover a la papelera) | Va a la Papelera. |
| No enviar nunca a Spam | Gana a un [bloqueo](#remitentes-bloqueados). |
| Marcar siempre como importante | Va a Importantes. |

Marca **Aplicar también a las N conversaciones que coinciden** para aplicarlo además a lo que ya tienes (todas las acciones salvo reenviar; se miran los 5000 mensajes más recientes, sin Enviados ni Papelera, y Spam solo con *No enviar nunca a Spam*).

Cómo se combinan: los filtros se aplican en orden de creación y, si varios coinciden, sus acciones se suman. Si uno archiva y otro elimina, gana eliminar; si el remitente está bloqueado, va a Spam salvo que un filtro diga *No enviar nunca a Spam*. Hasta 200 filtros por usuario.

### Remitentes bloqueados

En la misma pestaña, **Direcciones bloqueadas**: el correo nuevo de esas direcciones, o de dominios enteros escritos como `@dominio.com`, va **directamente a Spam**. También se bloquea desde un mensaje con **Más acciones → Bloquear a «remitente»**, que ofrece *Mover también a Spam los mensajes que ya tienes de este remitente* (los de Recibidos, Archivo y Pospuestos). **Desbloquear** afecta solo a lo que llegue después. Hasta 1000 bloqueos.

Bloquear no avisa al remitente ni rechaza el mensaje: simplemente lo archiva en Spam.

### Reenvío

**Configuración → Reenvío** reenvía automáticamente una copia de **todo el correo entrante** (salvo Spam y Papelera) a otra dirección:

1. **Añadir dirección de reenvío**: RustMail le envía un **código de 6 cifras** (caduca en 7 días; **Reenviar código** pide otro, como mucho uno por minuto).
2. Quien lea ese buzón te da el código y lo escribes con **Introducir código** (5 intentos por código). Sin código no se reenvía nada: así nadie puede desviar tu correo a una dirección que no controla.
3. Elige **Reenviar una copia del correo entrante** a esa dirección y qué hacer **con la copia de RustMail**: conservarla en Recibidos, marcarla como leída, archivarla o eliminarla (a la papelera).

Detalles:

- Se reenvía el mensaje original, intacto, con su remitente original. Si el destino es un servidor con DMARC estricto, puede rechazar los mensajes de dominios que publican `p=reject` (ver [Hoja de ruta](hoja-de-ruta.md#correo)).
- Para reenviar solo una parte del correo, usa un filtro con **Reenviar a**. Los filtros pueden reenviar sin confirmación a direcciones de la organización.
- RustMail corta los bucles de reenvío: un mensaje no se reenvía más de tres veces ni dos veces al mismo destino.
- Si el reenvío falla, el mensaje se queda en tu buzón igualmente y no se reintenta.
- Quitar la dirección desactiva el reenvío hacia ella.
- El reenvío **solo se configura desde la web**: una clave de API no puede verlo ni cambiarlo.

### Respuesta automática

**Configuración → Respuesta automática** contesta solo mientras estás fuera:

- **Primer día** y, opcionalmente, **Último día** (incluido). Fuera de esas fechas no responde, aunque esté activada.
- **Asunto** (si lo dejas vacío, «Re: asunto original») y **Mensaje** con formato básico (negrita, cursiva, subrayado, listas y enlaces).
- **Responder solo a personas a las que he escrito alguna vez** y **Responder solo a personas de mi organización**.

Cuando está activa, un aviso encima de la bandeja lo recuerda, con **Finalizar ahora**. Cómo se comporta (según el RFC 3834, la norma de las respuestas automáticas):

- Responde **como mucho una vez cada 4 días** a cada remitente. Guardar cambios reinicia esa cuenta: quien ya recibió la anterior recibirá la nueva.
- **Nunca** responde a rebotes, a correo automático (`Auto-Submitted`), masivo (`Precedence: bulk`, `list` o `junk`), de listas (`List-*`) o de Promociones, a direcciones como `no-reply@…`, `mailer-daemon@…` o `postmaster@…`, ni a lo que va a Spam o a la Papelera.
- La respuesta lleva `Auto-Submitted: auto-replied` (para que otros contestadores no le respondan) y se guarda en **Enviados**, dentro de la misma conversación.

### Redactar

Firmas y firma predeterminada, margen de **Deshacer envío** y plantillas. Ver [Firmas](#firmas), [Deshacer el envío](#deshacer-el-envío) y [Plantillas](#plantillas).

### Alias

Tus alias aleatorios: crear, nota, activar/desactivar, qué hacer con el correo cuando están desactivados y borrar. Ver [Ocultar mi correo](#ocultar-mi-correo-alias-aleatorios).

### IA

Si el administrador activó la IA: estado y consumo, apagarla para tu cuenta, clasificación automática, notificaciones inteligentes, resumen diario y su hora, días para los seguimientos, instrucciones personales, proveedor propio y reglas con IA. Ver [IA](ia.md#para-cada-usuario).

## Remitentes verificados y avisos

RustMail calcula SPF, DKIM y DMARC de cada mensaje que llega de Internet:

- Un **escudo** junto al remitente indica que el mensaje pasa DMARC: el dominio del remitente lo autoriza.
- Un **aviso** encima del cuerpo indica que el mensaje **no pasa DMARC**: puede que no lo haya enviado quien dice ser. Desconfía de enlaces, adjuntos y peticiones de pago.

Si el remitente no publica DMARC no se muestra ni lo uno ni lo otro. El HTML de los correos se limpia en el servidor (sin scripts ni formularios) y se muestra aislado en un marco sin permisos; las imágenes remotas sí se cargan. Ver [Seguridad](seguridad.md#correo-entrante).

## Límites

| Límite | Valor |
| --- | --- |
| Destinatarios por mensaje | 100 (Para + Cc + Cco) |
| Adjuntos por mensaje | 50, dentro del tamaño máximo de mensaje (25 MiB por defecto) |
| Envío programado / posponer | De un minuto a un año vista |
| Firmas / plantillas | 20 / 100 |
| Etiquetas | 500, hasta 5 niveles, 80 caracteres |
| Filtros / remitentes bloqueados | 200 / 1000 |
| Direcciones de reenvío | 20 |
| Respuesta automática | Una por remitente cada 4 días |
| Caducidad de un mensaje | De 5 minutos a un año (en la web: de 1 hora a 4 semanas) |
| Enlace protegido | De 1 hora a 28 días; 20 respuestas seguras por destinatario, 1 MiB cada una |
| Intentos de contraseña | 5 seguidos (bloqueo de 15 min), 20 en total por enlace, 30 fallos por IP y hora |
| Alias aleatorios | 20 por usuario (configurable) |

## Relacionado

- Ayuda para escribir, clasificación, resumen diario, seguimientos, limpieza y Asistente RustMail: [IA](ia.md).
- [Calendario](calendario.md) y [Reuniones](reuniones.md).
- Alias, listas y catch-all: [Dominios y DNS](dominios-y-dns.md#alias-y-listas).
- Leer, enviar, filtrar y programar desde scripts o asistentes: [API](api-http.md), [CLI](cli.md), [MCP](mcp.md).
