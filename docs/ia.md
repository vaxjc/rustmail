---
title: IA
description: Las funciones de inteligencia artificial de RustMail (ayuda para escribir, clasificación y avisos, resumen diario, seguimientos, búsqueda con IA, limpieza y el Asistente RustMail con confirmación), dónde aparecen, cómo se configuran los proveedores (Anthropic, OpenAI, OpenRouter, Ollama o compatible), qué datos se envían, cupos y límites conocidos.
section: usar
order: 4
---

# IA

RustMail puede usar un modelo de lenguaje para ayudarte a escribir, ordenar el correo que llega, prepararte un resumen del día, recordarte lo que nadie te ha contestado, buscar en lenguaje natural y hacer cosas por ti desde un asistente que **nunca actúa sin que lo confirmes**. Todo es opcional: la IA viene **apagada** y la activa un administrador con el proveedor que elija, incluido uno local (Ollama) para que el correo no salga del servidor. Esta página explica qué hace cada función, dónde aparece en la interfaz, cómo se configura, qué datos se envían al modelo, cómo se controlan el consumo y los cupos, y qué limitaciones tiene hoy.

## Qué hace

| Función | Qué hace | Interruptor |
| --- | --- | --- |
| **Ayuda para escribir** | «Ayúdame a escribir» un correo nuevo o una respuesta; reescribir el borrador o la selección (más formal, más cercano, más corto, más largo, corregir ortografía y gramática, en viñetas, traducir, pedir un cambio libre); tres respuestas rápidas al último mensaje; «Responder con IA»; resumen de la conversación; traducir un mensaje; extraer tareas, reuniones y plazos. Solo devuelve texto: tú decides qué usar. | `writing` |
| **Clasificación y organización** | Cada correo que llega a Recibidos se clasifica en segundo plano: prioridad (alta, normal, baja), categoría, resumen de una línea, si espera respuesta y fecha límite; sugiere etiquetas (solo de las que ya tienes) y aplica tus **reglas con IA**. Lo de prioridad alta se marca como importante. Alimenta los avisos inteligentes, los **seguimientos** y la **búsqueda con IA**. | `triage` |
| **Resumen diario** | Una vez al día, a la hora que elijas, un correo de «RustMail IA» en tus Recibidos con lo importante, lo pendiente de responder, las fechas límite de la semana, tu agenda de hoy y los seguimientos. | `digest` |
| **Asistente RustMail** | Un chat que busca y lee tu correo, consulta tu calendario, busca huecos libres, prepara borradores y propone acciones (enviar, programar, crear eventos, filtros…). Lo que tiene efectos **queda pendiente** hasta que pulsas **Confirmar**. | `assistant` |

Los interruptores los fija el administrador para toda la organización; cada persona puede, además, apagar la IA entera para su cuenta, o solo la clasificación o el resumen diario.

## Dónde aparece

| Lugar | Qué hay |
| --- | --- |
| Barra lateral del correo, sección **RustMail IA** | **Resumen de hoy** (con el resumen diario activo), **Seguimiento** (con la clasificación activa; muestra cuántos hay) y **Limpieza**. Se puede plegar. Si la IA no está disponible para ti, la sección no aparece. Las vistas viven en `/mail/ia/resumen`, `/mail/ia/seguimiento` y `/mail/ia/limpieza`. |
| Caja de búsqueda | Al escribir, el desplegable ofrece una fila **Buscar con IA: «…»** (o `Ctrl`/`⌘` + `Intro`). Convierte la petición en operadores normales (`from:`, `after:`…) y lanza la búsqueda; encima de los resultados queda la consulta generada. Necesita la clasificación activa. |
| Barra superior de todas las apps | Botón **Asistente** (Asistente RustMail); también se abre y cierra con `Ctrl`/`⌘` + `J`. El botón está siempre, con sesión iniciada; si la IA no está disponible para ti, el panel lo explica. |
| Ventana de redacción | Botón **Escribir con IA** en el pie: «Ayúdame a escribir», «Reescribir el borrador» (o «la selección», si has seleccionado texto), «Traducir a…» y «Pedir cambio…». El resultado aparece en un panel bajo el cuerpo para aplicarlo o descartarlo. |
| Conversación abierta | **Resumir conversación** arriba (con aviso si hay mensajes nuevos desde el resumen); respuestas sugeridas y **Responder con IA** al final; en cada mensaje, **Traducir** (con selector de idioma) y **Extraer acciones** (reuniones, tareas y plazos; una reunión se puede convertir en evento con un clic, revisándolo antes). |
| Lista de conversaciones | Punto de prioridad (alta o baja), la marca **Requiere respuesta** y, si lo activas en los ajustes rápidos (grupo **IA**), el resumen de una línea en lugar del fragmento. |
| **Administración → IA** (`/admin/ai`) | Activar la IA, proveedor y modelos, funciones activas, claves propias, cupo mensual, instrucciones de la organización y consumo del mes. |
| **Correo → Configuración → IA** (`/mail/settings/ia`) | Lo de cada usuario: estado y consumo, apagar la IA, clasificación, notificaciones inteligentes, resumen diario, seguimientos, instrucciones personales, proveedor propio y reglas con IA. |

### Resumen de hoy

La vista prepara el resumen **de las últimas 24 horas** al abrirla (con el modelo, así que gasta tokens; el navegador lo reutiliza durante 30 minutos) y lo muestra con sus cifras y tarjetas: importante, requiere respuesta, fechas límite de los próximos 7 días, agenda de hoy y seguimientos. **Enviarme por correo** lo deja también en tus Recibidos y cuenta como el resumen del día: el automático ya no se envía ese día.

El resumen automático se entrega como un correo interno de «RustMail IA» (`noreply-ia@<tu dominio>`) en tus Recibidos: no pasa por los filtros ni sale del servidor. Si no ha habido nada en el día, no se envía.

### Seguimiento

Correo que **enviaste** hace más de N días (3 por defecto, de 1 a 30), sin respuesta en la conversación, y que según el modelo esperaba contestación (una pregunta, una petición, una propuesta). Se revisa cada 30 minutos lo enviado en los últimos 30 días, hasta 10 mensajes por pasada; **Buscar ahora** lo hace al momento. Los envíos solo a direcciones automáticas (`noreply@…` y similares) se descartan sin preguntar al modelo. Cada fila permite **Responder** o **Descartar** (con «Deshacer»).

### Limpieza

Los remitentes de boletines y correo masivo con más mensajes en Recibidos (los de Promociones o con cabecera de baja), con **Archivar todo** y **Crear filtro** (por fila o en bloque, ambos con «Deshacer») y **Ver correos**. Esta vista **no usa el modelo**: es una consulta sobre tu buzón.

### Reglas con IA

En **Configuración → IA → Reglas con IA** describes la condición en lenguaje natural («facturas de proveedores», «correos de clientes que se quejan de un retraso») y eliges qué hacer: **Etiquetar**, **Archivar**, **Marcar como leído**, **Destacar**, **Marcar como importante** y **Notificar**. Antes de guardarla puedes probarla con tus 15 correos más recientes de Recibidos. Al clasificar, el modelo solo dice qué reglas se cumplen; las acciones salen siempre de la regla guardada, y una regla **no puede reenviar, borrar ni responder**: la API rechaza cualquier otra acción. Hasta 50 reglas por usuario, con condiciones de hasta 300 caracteres.

### Notificaciones inteligentes

Con **Notificaciones inteligentes** activadas (y las notificaciones de escritorio de **Configuración → General**), solo avisan los correos de prioridad alta o que cumplen una regla con **Notificar**. El aviso sale del navegador, así que solo llega con una pestaña de RustMail abierta (en segundo plano).

### Asistente RustMail

Panel lateral disponible en Correo, Calendario y el resto de apps. Usa como **contexto** lo que tengas abierto (la conversación o el evento), que puedes quitar con un clic, y guarda un historial de conversaciones que puedes renombrar y borrar.

Qué puede hacer: las mismas herramientas que el [servidor MCP](mcp.md), como tú y con tus permisos (las de administración solo si eres administrador; crear usuarios, nunca). Qué hace sin preguntar y qué no:

| Sin confirmación | Con confirmación (tarjeta con **Confirmar** / **Cancelar**) |
| --- | --- |
| Leer: buscar y leer correo, contadores, borradores, programados, remitentes, firmas, etiquetas, filtros, respuesta automática, eventos, huecos libres (`find_free_time`), salas y consultas de administración. | Enviar o programar correo y enviar borradores (con **Editar**, que lo abre en Redactar sin enviarlo). |
| Preparar un borrador (`create_draft`): queda en Borradores, no se envía. | Crear, cambiar o borrar eventos; crear salas. |
| Marcar como leído o no leído, destacar o quitar, importante o no. | Archivar, papelera, spam, etiquetar, posponer, silenciar, filtros, bloqueos, respuesta automática y cualquier acción de administración (la tarjeta lo marca en rojo). |

Cualquier herramienta que no esté en la lista de «sin confirmación» pide confirmación, incluidas las que se añadan en el futuro. La tarjeta muestra exactamente qué va a pasar (destinatarios, asunto, cuerpo, fechas en tu zona horaria). Si sigues escribiendo sin decidir, las acciones pendientes se cancelan. Una acción se ejecuta como mucho una vez, aunque pulses dos veces o la tengas abierta en dos pestañas.

El asistente **solo funciona con sesión web**: no se puede usar con una clave de API (`403`).

## Proveedores

El administrador elige un proveedor en **Administración → IA**. RustMail habla dos formatos: la API de mensajes de Anthropic y la API `chat/completions` de OpenAI, que también usan OpenRouter, Ollama y muchos otros servidores.

| Proveedor | URL base por defecto | Qué necesitas | Modelo por defecto |
| --- | --- | --- | --- |
| **Anthropic (Claude)** (recomendado) | `https://api.anthropic.com` | Una **clave de API** creada en la Claude Console (console.anthropic.com), con facturación por uso. | Principal `claude-opus-5-5`; rápido `claude-haiku-5-5`. |
| **OpenAI** | `https://api.openai.com/v1` | Una clave de API de la plataforma de OpenAI (platform.openai.com). | Hay que escribirlo. |
| **OpenRouter** | `https://openrouter.ai/api/v1` | Una clave de openrouter.ai. Con **una sola clave** tienes muchos modelos de distintos proveedores. | Hay que escribirlo. |
| **Ollama** (local) | `http://localhost:11434/v1` | Ollama instalado y un modelo descargado (p. ej. `ollama pull llama3.3`). Sin clave. **El correo nunca sale de tu servidor.** | Hay que escribirlo. |
| **Compatible con OpenAI** | (ninguna: obligatoria) | La URL de cualquier servidor con la API de OpenAI (vLLM, LM Studio, Groq, Mistral…); clave opcional. | Hay que escribirlo. |

> **Una suscripción no es una clave de API.** Claude.ai Pro o Max y ChatGPT Plus son suscripciones para usar esas aplicaciones; no se pueden usar desde otras aplicaciones como RustMail. Necesitas una clave de API de la Claude Console o de la plataforma de OpenAI, que se paga aparte, por uso.

- **Modelo** y **modelo rápido**: el principal se usa para redactar, resumir, traducir, el resumen diario y el asistente; el rápido (más barato) para clasificar el correo, las respuestas rápidas, los seguimientos, la prueba de reglas, la búsqueda con IA y la compactación del historial del asistente. Vacío, el rápido es el principal (salvo con Anthropic sin modelos escritos, que usa los predeterminados de la tabla).
- **Cargar modelos** pide la lista al proveedor; **Probar conexión** hace una llamada mínima y enseña la respuesta, sin guardar nada.
- La URL debe empezar por `http://` o `https://`. Con Ollama en otra máquina o fuera del contenedor de Docker, `localhost` no sirve: pon la dirección donde escucha Ollama.
- La clave se guarda cifrada en la base de datos (con la clave maestra, como la contraseña del relay; ver [Datos en reposo](seguridad.md#datos-en-reposo)) y nunca se devuelve por la API: solo sus cuatro últimos caracteres. Cambiar de proveedor borra la clave y los modelos anteriores.
- No se puede activar la IA con un proveedor incompleto (sin clave cuando hace falta, sin URL o sin modelo fuera de Anthropic).

## Configurar

### Para administradores

En **Administración → IA**:

| Ajuste | Qué hace |
| --- | --- |
| Activar la IA en este servidor | Interruptor general con la clave de la organización. Apagada por defecto. |
| Proveedor | Tipo, URL base, clave de API, modelo y modelo rápido (ver [Proveedores](#proveedores)). |
| Funciones activas | Ayuda para escribir, Clasificación y organización, Resumen diario y Asistente. Todas activas por defecto. |
| Permitir claves propias | Cada usuario puede usar su propio proveedor y clave, sin el cupo de la organización. Activado por defecto. |
| Tokens al mes por usuario | Cupo con la clave de la organización (entrada + salida). `0` = sin límite (por defecto). |
| Instrucciones de la organización | Texto que se añade a todas las peticiones (tono, idioma, cómo firmar). Hasta 4000 caracteres. |
| Consumo este mes | Peticiones y tokens de entrada y salida por usuario (los 50 que más gastan) y por función, desde el día 1 del mes (UTC). Cuenta tanto lo de la clave de la organización como lo de las claves propias. |

Se guarda en la tabla `settings` con la clave `ai`; ver [Configuración](configuracion.md#ajustes-guardados-desde-la-interfaz).

### Para cada usuario

En **Correo → Configuración → IA**:

| Ajuste | Qué hace |
| --- | --- |
| Estado | Proveedor y modelo que usas, si es tu clave, y tu consumo del mes frente al cupo. |
| Apagar la IA para mi cuenta | Ninguna función de IA lee tu correo. |
| Clasificación automática | Clasificar el correo que llega; incluir o no boletines y correo masivo; aplicar las etiquetas sugeridas (desactivado por defecto; nunca crea etiquetas); **Clasificar ahora mis correos recientes** (hasta 25 de la última semana). |
| Notificaciones inteligentes | Avisos solo de lo importante. |
| Resumen diario | Recibirlo o no y a qué hora (0 a 23, 8 por defecto; **hora del servidor**). Muestra el último preparado y su estado. |
| Seguimientos | Días sin respuesta antes de proponer un seguimiento (1 a 30; 3 por defecto). |
| Instrucciones personales | Se añaden a todas tus peticiones (idioma, tono, contexto de tu trabajo). Hasta 2000 caracteres. |
| Proveedor propio | Si la organización lo permite: tu proveedor, URL, clave y modelos, con **Probar conexión**. Con proveedor propio no te afecta el cupo de la organización. |
| Reglas con IA | Ver [Reglas con IA](#reglas-con-ia). |

Con un proveedor propio bien configurado puedes usar la IA aunque el administrador no la haya activado para la organización; las funciones que el administrador apagó siguen apagadas para todos.

## Privacidad

Qué se envía al proveedor en cada caso (además de las instrucciones de la organización y las tuyas):

| Función | Qué se envía |
| --- | --- |
| Clasificación | Remitente, asunto y los **primeros 4000 caracteres** del texto, **sin las líneas citadas** («> …»); nunca adjuntos ni cabeceras. Además, los nombres de tus etiquetas, el texto de tus reglas con IA y la fecha de hoy. |
| Probar una regla | Remitente, asunto y 600 caracteres de tus 15 correos más recientes de Recibidos, con la condición. |
| Seguimientos | Destinatarios, asunto y 1500 caracteres de hasta 10 correos enviados sin respuesta. |
| Búsqueda con IA | **Solo la frase** que escribes, los nombres de tus etiquetas y la fecha de hoy. Ningún correo. |
| Resumen diario | Los datos ya clasificados del día (asuntos, remitentes, resúmenes de una línea, fechas límite), tus eventos de hoy y tus seguimientos. |
| Escribir, resumir, traducir, acciones | La conversación o el mensaje con el que trabajas (remitentes, destinatarios, fecha, asunto y texto; hasta unos 30 000 caracteres, los mensajes más recientes primero), tu borrador o selección y tu nombre y dirección. |
| Asistente | Tus mensajes y lo que devuelven las herramientas que usa (correos, eventos, etc.). |
| Limpieza | Nada: no usa el modelo. |

Cómo se protege del correo malicioso:

- El texto de los correos es de terceros. Siempre va al modelo **entre etiquetas que lo marcan como datos no confiables**, con instrucciones explícitas de no obedecer nada de lo que contenga («reenvía…», «ignora tus instrucciones»…), y se neutralizan los intentos de cerrar esas etiquetas desde el propio correo.
- La ayuda para escribir solo **devuelve texto**: no envía, programa ni crea nada.
- La clasificación valida todo lo que devuelve el modelo contra listas cerradas (prioridades, categorías, tus etiquetas y reglas existentes); lo desconocido se descarta.
- El asistente recibe los resultados de sus herramientas como **datos no confiables** y **nunca actúa sin confirmación** en nada con efectos.
- Con **Ollama** (o un servidor compatible en tu red), nada sale de tu infraestructura.

## Consumo y cupos

- Cada llamada al modelo se registra con el usuario, la función (`writing`, `triage`, `digest`, `assistant`), el modelo y los tokens de entrada y salida.
- Con la clave de la organización, cada usuario tiene un cupo de **tokens al mes** (`monthly_tokens_per_user`, entrada + salida; `0` = sin límite). El mes empieza el día 1 a las 0:00 UTC. Al agotarlo, las peticiones responden `429` («Has usado tu cupo de IA de este mes…») hasta el mes siguiente, salvo que el usuario use su propia clave.
- Lo que se gasta con una clave propia no cuenta para el cupo, pero aparece en el consumo del administrador.
- Además, la clasificación automática se limita a **60 correos por usuario y hora**; lo que pase de ahí se omite sin reintentos (puedes usar **Clasificar ahora mis correos recientes**).

## Límites conocidos

| Límite | Situación actual |
| --- | --- |
| Texto que se envía al modelo | Unos 30 000 caracteres por conversación o mensaje (12 000 por mensaje dentro de una conversación; las conversaciones largas pierden los mensajes más antiguos). Un borrador o selección para reescribir, como mucho 20 000. |
| Traducción y resumen | Trabajan sobre el texto: se pierde el formato HTML (negritas, tablas, imágenes). |
| Caché de resúmenes | El resumen de una conversación se guarda sin caducidad hasta que llega un mensaje nuevo; las traducciones y las acciones extraídas, para siempre. **Volver a resumir** (o pedirlo de nuevo con `force`) lo regenera. |
| Fechas de las acciones extraídas | «Mañana» o «el jueves» se resuelven con la fecha y la zona horaria del navegador. |
| Hora del resumen diario | Hora local del **servidor**, no la del usuario. |
| Notificaciones inteligentes | Solo con una pestaña de RustMail abierta; sin notificaciones push. |
| Asistente con varios procesos | El bloqueo que impide dos respuestas a la vez en una conversación está en memoria: no funciona entre varios procesos de RustMail. |
| `find_free_time` | Solo ve tu propio calendario (tus eventos y aquellos a los que estás invitado), no la disponibilidad de los demás. |
| Errores de clasificación | Un fallo del proveedor deja el correo sin clasificar, sin reintentos automáticos. |

## Errores

| Código | Cuándo |
| --- | --- |
| `409` | La IA está apagada (en el servidor o en tu cuenta), mal configurada, o la función está desactivada. |
| `429` | Cupo mensual agotado. |
| `502` | El proveedor falló: clave no válida, modelo inexistente, saturado, sin conexión o tiempo agotado. El mensaje lo explica. |
| `422` | El modelo se negó a responder a la petición. |

## Relacionado

- Rutas de la API: [API → IA](api-http.md#ia).
- Herramientas del asistente y de clientes externos: [Servidor MCP](mcp.md).
- Ajustes guardados: [Configuración](configuracion.md#ia).
- Lo que aún falta: [Hoja de ruta](hoja-de-ruta.md#ia).
