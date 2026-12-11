---
title: Administración
description: El panel de administración de RustMail, con resumen, usuarios y roles, desactivar y eliminar cuentas, contraseñas, la cola y la cuenta de cada usuario.
section: administrar
order: 1
---

# Administración

La **Administración** (`/admin`) es la parte de RustMail que gestiona el servidor: dominios, usuarios, alias, envío y recepción y la cola de trabajos. Solo la ven los administradores; los demás reciben «No tienes permiso para ver esta página». Esta página describe sus secciones, cómo se gestionan las cuentas (roles, desactivar, eliminar, contraseñas) y qué puede hacer cada usuario en su propia cuenta. Los dominios y alias tienen su página en [Dominios y DNS](dominios-y-dns.md); el envío y la recepción, en [Envío de correo](envio-de-correo.md) y [Recepción de correo](recepcion-de-correo.md).

## Secciones

| Sección | Qué hay | Más información |
| --- | --- | --- |
| **Resumen** | Versión, nombre del servidor, URL pública, dirección SMTP de entrada, número de usuarios, dominios, alias y mensajes guardados; trabajos pendientes y fallidos de la cola; si hay servidor de envío; modo de recepción. | — |
| **Dominios** | Dominios dados de alta, comprobación DNS en vivo, catch-all y **Configurar con Cloudflare** (recepción y envío automáticos con un token de API). | [Dominios y DNS](dominios-y-dns.md), [Recepción](recepcion-de-correo.md#configuración-automática-con-cloudflare) |
| **Usuarios** | Cuentas, roles, desactivar, contraseñas, eliminar. | Abajo |
| **Alias y listas** | Direcciones que reparten el correo a uno o varios usuarios. | [Dominios y DNS](dominios-y-dns.md#alias-y-listas) |
| **Envío y recepción** | Servidor de envío (relay SMTP) y prueba; modo de recepción y secreto de Cloudflare; servidores ICE de las reuniones; datos del servidor (solo lectura). | [Envío](envio-de-correo.md), [Recepción](recepcion-de-correo.md), [Reuniones](reuniones.md#configurar-turn) |
| **Cola** | Envíos y tareas en segundo plano que no han terminado, con su error y el botón para reintentar los fallidos. | [Envío de correo](envio-de-correo.md#cola-y-reintentos) |

## Roles

RustMail tiene dos roles:

| Rol | Puede |
| --- | --- |
| **Usuario** | Usar Correo, Calendario y Reuniones (en Reuniones es anfitrión de cualquier sala) y gestionar su propia cuenta. |
| **Administrador** | Lo anterior, más toda la Administración. |

El **primer usuario** de la instalación (el del asistente `/setup` o el primero creado con `rustmail add-user`) es administrador. Después, un administrador puede dar o quitar el rol a otros con **Hacer administrador** / **Quitar administrador**. Nadie puede quitarse su propio rol, así que siempre queda al menos un administrador.

No hay roles más finos (por ejemplo, «administrador de un dominio») ni grupos.

## Usuarios

### Crear

**Usuarios → Nuevo usuario**:

| Campo | Reglas |
| --- | --- |
| Dirección de correo | De un dominio ya dado de alta. Letras, números, punto, guion o `+`. No puede coincidir con otro usuario ni con un alias. |
| Nombre | El que verán los destinatarios. Hasta 100 caracteres. |
| Contraseña inicial | Mínimo 8 caracteres. Cópiala antes de guardar y compártela por un canal seguro. |
| Administrador | Opcional. |

Cada usuario tiene su buzón, su calendario y sus etiquetas. También se pueden crear desde el servidor:

```sh
docker compose exec rustmail rustmail add-user laura@empresa.com "Laura Gómez" 'contraseña-inicial-larga'
```

`rustmail add-user` da de alta el dominio si no existía y no hace administrador al usuario salvo que sea el primero. O con la [CLI](cli.md): `rustmail-cli admin users add laura@empresa.com --name "Laura Gómez"`.

### Desactivar y activar

**Desactivar** impide que la persona inicie sesión y cierra al momento todas sus sesiones abiertas. Su buzón **sigue recibiendo correo** y sus datos se conservan; sus claves de API dejan de funcionar mientras esté desactivada. **Activar** lo revierte. Útil para bajas temporales o cuando alguien deja la empresa y aún quieres conservar y revisar su correo.

Al intentar iniciar sesión, una cuenta desactivada recibe el mismo mensaje que una contraseña incorrecta.

### Restablecer una contraseña

**Restablecer contraseña** en la fila del usuario: escribe una nueva (mínimo 8 caracteres) y compártela por un canal seguro. No hay recuperación de contraseña por correo: si alguien la olvida, un administrador se la restablece. Si el olvidado es el único administrador, ver [Solución de problemas](solucion-de-problemas.md#he-perdido-la-contraseña-del-administrador).

Restablecer la contraseña de otra persona cierra todas sus sesiones abiertas. Sus claves de API, en cambio, siguen funcionando: si sospechas que la cuenta está comprometida, desactívala (las claves dejan de valer mientras esté desactivada) y pídele que revise y revoque sus claves.

### Foto de perfil

En la fila del usuario, el menú de la foto permite **Cambiar foto** o **Quitar foto** de otra persona (por ejemplo, si subió una imagen inadecuada). Se admiten PNG, JPEG y WebP de hasta 2 MB; el servidor la recorta a un cuadrado de 512 px y quita los metadatos (EXIF, ubicación).

### Eliminar

**Eliminar** (con confirmación «Eliminar para siempre») borra la cuenta, su buzón y **todo su correo**, sus etiquetas, borradores, firmas, plantillas, filtros y demás ajustes del correo, sus sesiones, los eventos que organizó y las salas de las que era propietaria. No se puede deshacer salvo restaurando una copia de seguridad, y nadie puede eliminarse a sí mismo.

Si quieres conservar su correo, desactívala en lugar de eliminarla, o redirige su dirección: elimina la cuenta y crea un alias con la misma dirección que entregue a otra persona.

> Los mensajes originales se quedan en el directorio `blobs/` del disco aunque se borre la cuenta: RustMail aún no libera ese espacio. Ver [Hoja de ruta](hoja-de-ruta.md).

## La cuenta de cada usuario

Cualquier usuario gestiona lo suyo en **Configuración de la cuenta** (`/settings`, en el menú de su usuario):

| Sección | Qué permite |
| --- | --- |
| **Perfil** | Cambiar el nombre visible y la foto de perfil (**Cambiar foto**: elegir, arrastrar o pegar una imagen, recortarla y guardarla; **Quitar foto** vuelve a las iniciales). La foto solo la ven las personas de la organización con sesión. La dirección de correo solo la puede cambiar un administrador (en la práctica, creando una cuenta nueva o un alias). |
| **Contraseña** | Cambiarla escribiendo la actual. Al cambiarla se cierra la sesión en los demás dispositivos. |
| **Sesiones** | **Cerrar las demás sesiones**: cierra todas salvo la actual. |
| **Claves de API** | Crear, ver y revocar claves para la [API](api-http.md), la [CLI](cli.md) y [MCP](mcp.md). Solo desde la web. |

Las sesiones duran 30 días. Tras 10 intentos fallidos de inicio de sesión con la misma dirección en 15 minutos, RustMail deja de aceptar intentos para esa dirección durante un rato. Ver [Seguridad](seguridad.md).

## Administrar sin la web

| Herramienta | Qué cubre |
| --- | --- |
| `rustmail` (en el servidor) | `add-user`, `add-mailbox`, `inbox` (lista hilos de un buzón), `seed-demo`. Ver [Configuración](configuracion.md#subcomandos-de-rustmail). |
| [CLI `rustmail-cli`](cli.md) | Dominios, DNS, usuarios, alias, relay y cola con una clave de alcance `admin`. |
| [API](api-http.md) | Todo `/api/admin/*`. |
| [MCP](mcp.md) | Consultar y crear usuarios, dominios y alias; ver la cola. No borra ni cambia el servidor de envío. |
