---
title: Reuniones
description: Salas de videollamada, sala de espera, admitir y derivar, subsalas para hablar a solas con un cliente, avisos, privacidad y requisitos de navegador, HTTPS y TURN.
section: usar
order: 3
---

# Reuniones

La app **Reuniones** (`/meet`) ofrece videollamadas en el navegador, pensadas para atender a clientes: cada sala puede tener **sala de espera**, el anfitrión decide quién entra, puede **derivar** a una persona a la sala de un compañero y puede llevarse a alguien a una **subsala** privada sin colgar la llamada. Esta página explica las salas y los roles, la sala de espera, la derivación, las subsalas y los avisos, qué ve cada persona y qué necesita el navegador y la red.

## Salas y roles

Una **sala** es permanente: tiene un nombre, un propietario y un código con formato `abc-defg-hij`. Su enlace es `https://correo.empresa.com/meet/abc-defg-hij`. Puedes reutilizarla tantas veces como quieras.

| Rol | Quién | Qué puede hacer |
| --- | --- | --- |
| **Anfitrión** | Cualquier persona con cuenta en RustMail que entra con la sesión iniciada, en **cualquier** sala de la organización. | Admitir, rechazar, derivar y expulsar; crear y cerrar subsalas, mover a la gente entre ellas y enviar avisos. Entra directamente, sin esperar. |
| **Invitado** | Quien entra con el enlace sin iniciar sesión. Solo tiene que escribir su nombre. | Hablar, ver, compartir pantalla y chatear en su espacio. Si la sala tiene sala de espera, espera a que un anfitrión le admita. |

En **Reuniones** verás **Mis salas** (las tuyas) y **Salas del equipo** (las de tus compañeros), con cuántas personas hay dentro y cuántas esperan. Para entrar en una sala por su código, escríbelo (o pega el enlace) en el campo de la página principal.

### Crear una sala

**Nueva reunión** → nombre (por ejemplo, «Demo de producto – Ventas») y la casilla **Sala de espera** (marcada por defecto). Sin sala de espera, cualquiera con el enlace entra directamente. Solo el propietario puede **eliminar** la sala.

Los eventos del [Calendario](calendario.md) con **Añadir videollamada de RustMail** crean su propia sala, siempre con sala de espera.

> Un buen esquema para un equipo comercial: una sala **«Recepción de ventas»** con sala de espera cuyo enlace se publica en la web o en la firma de correo, y una sala por comercial. Quien atiende la recepción admite a cada cliente o lo deriva a la sala de quien le corresponda.

## Sala de espera

Cuando un invitado abre el enlace de una sala con sala de espera, escribe su nombre y pulsa **Pedir unirse**. Mientras espera:

- **No ve ni oye nada** de la llamada ni sabe quién está dentro. El servidor no le envía ninguna señalización hasta que le admiten.
- Ve el mensaje «Espera a que alguien te dé acceso»; no debe cerrar la página.

A los anfitriones que están en la sala se les abre el panel **Personas** con la sección **En sala de espera**, que muestra cada nombre y cuánto tiempo lleva esperando. Para cada persona:

| Acción | Resultado |
| --- | --- |
| **Admitir** (✓) | Entra en la sala principal. |
| **Admitir a todos** | Aparece si esperan dos o más. |
| **Rechazar** (✕) | Ve «Un anfitrión ha rechazado tu solicitud» y se desconecta. Puede volver a pedir acceso con el mismo enlace. |
| **Derivar a otra reunión** (⇄) | Ver abajo. |

Si no hay ningún anfitrión dentro, el invitado sigue esperando hasta que entre alguno.

## Derivar a otra sala

**Derivar** manda a una persona, esté esperando o ya dentro, a **otra sala** de la organización. Pulsa el icono ⇄ junto a su nombre y elige la sala de destino.

- La persona se reconecta sola a la nueva sala y **entra directamente**, sin pasar por la sala de espera de destino. Para ello recibe un permiso de un solo uso que caduca a los **2 minutos**.
- Quien está en la sala de destino la verá llegar como cualquier otro participante.

Es el caso típico de recepción: el cliente espera, quien recibe ve su nombre y lo deriva a la sala de la comercial que lleva su cuenta.

## Subsalas

Dentro de una misma llamada, los anfitriones pueden abrir **subsalas**. Cada persona admitida está en la **sala principal** o en una subsala; el audio, el vídeo y el chat solo se comparten con quien está en el mismo espacio. Hay un máximo de 50 subsalas por llamada.

En el panel **Personas**, los anfitriones ven la sala principal y cada subsala con su gente. Las acciones disponibles:

| Acción | Dónde | Qué hace |
| --- | --- | --- |
| **Crear subsala** | Arriba del panel | Crea una subsala vacía con el nombre que elijas («Subsala 1» si no pones ninguno). |
| **Llevármelo a una subsala privada** | Icono de puerta junto a una persona | Crea una subsala «Nombre – privada» y os mueve a los dos. Es la forma de hablar a solas con un cliente sin colgar la llamada principal. |
| **Ir juntos a** | Mismo menú | Mueve a esa persona a una subsala existente (o a la principal) y tú vas con ella. |
| **Enviar sin mí a** | Mismo menú | Mueve a esa persona a otra subsala (o a la principal) y tú te quedas donde estás. |
| **Unirme** | Cabecera de cada espacio | Te cambias tú solo a esa subsala o a la principal. |
| **Volver a la sala principal** | Banda superior dentro de una subsala | Igual que «Unirme» en la sala principal. |
| **Cerrar** (✕) | Cabecera de cada subsala | Cierra esa subsala; quien estuviera dentro vuelve a la principal. |
| **Cerrar todas** | Arriba del panel | Cierra todas las subsalas y reúne a todo el mundo en la principal. |

Los invitados no pueden moverse solos entre subsalas: los mueve un anfitrión. Dentro de una subsala, todo el mundo ve una banda «Subsala: …» en la parte superior.

### Ejemplo: separar a un cliente para negociar

1. En la llamada están Marta (cliente), Jorge (de su equipo) y tú.
2. En **Personas**, junto a Marta: **Llevármelo a una subsala privada**. Marta y tú pasáis a «Marta – privada»; Jorge se queda en la principal y deja de veros y oíros.
3. Al terminar, **Volver a la sala principal** (o **Ir juntos a → Sala principal** desde el menú de Marta).

> Ten en cuenta que si te llevas al cliente y no queda ningún anfitrión en la sala principal, nadie podrá admitir allí a quien llegue a la sala de espera hasta que vuelvas.

## Avisos a todas las subsalas

En el chat, los anfitriones tienen la casilla **Enviar como aviso a todas las subsalas**. El aviso llega a **todas** las personas de la llamada, estén en el espacio que estén (por ejemplo, «Volvemos a la sala principal en 2 minutos»). Un mensaje normal de chat solo lo ven quienes están en tu mismo espacio.

## Durante la llamada

- **Micrófono** y **cámara**: botones de la barra inferior.
- **Presentar pantalla**: comparte una pantalla, ventana o pestaña; se muestra destacada para los demás.
- **Chat**: «Los mensajes solo los ve quien está en la llamada y se borran al terminar». No se guardan en el servidor.
- **Copiar enlace de la reunión**: para invitar a alguien más.
- **Expulsar** (solo anfitriones): saca a una persona de la llamada. No la bloquea: si la sala no tiene sala de espera, puede volver a entrar con el enlace.
- **Salir de la llamada**: botón rojo. Puedes **Volver a unirse** desde la pantalla de salida.

## Privacidad: quién ve qué

| Persona | Qué ve |
| --- | --- |
| Invitado en la sala de espera | Nada de la llamada. Solo sabe que está esperando. |
| Invitado admitido | A las personas de **su mismo espacio** (principal o subsala), con su nombre y si tienen micrófono, cámara o pantalla activos. No ve quién hay en otras subsalas ni quién espera. |
| Anfitrión | A todas las personas en todos los espacios, la sala de espera y el mapa de subsalas. |

El audio y el vídeo viajan cifrados (WebRTC usa DTLS-SRTP) **directamente entre navegadores**, o a través del servidor TURN si hace falta; nunca pasan por el servidor de RustMail, que solo reparte la señalización. El servidor de RustMail no puede grabar las llamadas, y RustMail no ofrece grabación.

El estado en vivo de las llamadas (quién está, subsalas, sala de espera) vive en memoria: si el servidor se reinicia, las llamadas en curso se cortan y hay que volver a entrar. Las salas en sí no se pierden.

## Requisitos: navegador, HTTPS y TURN

| Requisito | Por qué |
| --- | --- |
| Navegador actual (Chrome, Edge, Firefox, Safari), en escritorio o móvil. | Usa WebRTC estándar. No hay que instalar nada. |
| **HTTPS** | Los navegadores solo dan acceso a cámara y micrófono en páginas seguras (`https://` o `localhost`). Con `http://` las reuniones no pueden usar los dispositivos. |
| Permiso de cámara y micrófono | El navegador lo pide la primera vez. Si lo deniegas, cámbialo en los permisos del sitio. |
| Red | Por defecto se usa el STUN público de Cloudflare, que basta en la mayoría de redes domésticas. En redes corporativas, móviles con CGNAT o detrás de cortafuegos estrictos hace falta un servidor **TURN**. |

### Cuántas personas

Las llamadas usan una **malla**: cada navegador envía su audio y vídeo a cada uno de los demás. Funciona bien hasta **unas 6–8 personas** por espacio; a partir de ahí el ancho de banda de subida y la CPU de cada participante se convierten en el límite. Las subsalas ayudan, porque cada una es una malla aparte. Un servidor de medios (SFU) para reuniones grandes está en la [Hoja de ruta](hoja-de-ruta.md).

### Configurar TURN

Si la llamada conecta pero algunas personas no se ven ni se oyen, configura TURN. Con la instalación de Docker:

1. Crea `A turn.empresa.com → IP del servidor` (si usas Cloudflare, **sin proxy**: nube gris).
2. En `deploy/.env`: `TURN_DOMAIN`, `TURN_PASSWORD` (`openssl rand -hex 24`) y, si el servidor está detrás de NAT (AWS EC2 y otras nubes…), `TURN_EXTERNAL_IP`.
3. Abre `3478/udp`, `3478/tcp` y `49160-49200/udp`.
4. Arranca: `docker compose --profile turn up -d`.
5. En **Administración → Envío y recepción → Reuniones**, pon los servidores ICE (o en `RUSTMAIL_ICE_SERVERS`):

```json
[{"urls":["stun:turn.empresa.com:3478"]},
 {"urls":["turn:turn.empresa.com:3478?transport=udp","turn:turn.empresa.com:3478?transport=tcp"],
  "username":"rustmail","credential":"TU_TURN_PASSWORD"}]
```

Las credenciales TURN se entregan al navegador de cada participante, también a los invitados sin cuenta; por eso la configuración incluida de coturn prohíbe retransmitir hacia redes privadas. Con Cloudflare Tunnel no puedes alojar TURN en la misma máquina (no recibe UDP): usa otra máquina con IP pública o un servicio TURN gestionado. Más detalle en [`docs/DEPLOY.md`](DEPLOY.md#7-https-y-reuniones).

## Desde la API, la CLI o MCP

Crear y listar salas se puede automatizar (`POST /api/meet/rooms`, `rustmail-cli meet create`, herramienta MCP `create_room`). La llamada en sí (sala de espera, subsalas) solo se maneja desde la web: el WebSocket de las reuniones no acepta claves de API. Ver [API](api-http.md).
