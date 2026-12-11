---
title: Primeros pasos
description: Del servidor recién instalado a un equipo funcionando, con el asistente inicial, el DNS, el servidor de envío, usuarios, alias y la primera reunión.
section: empezar
order: 3
---

# Primeros pasos

Esta guía va desde un RustMail recién instalado hasta un equipo que envía y recibe correo y hace videollamadas con clientes. Se hace todo desde la web, en este orden: el asistente inicial, los registros DNS, el servidor de envío, los usuarios y alias, una prueba de correo y la primera reunión. Si aún no has instalado RustMail, empieza por [Instalación](instalacion.md).

## 1. Asistente inicial (`/setup`)

Abre `https://correo.empresa.com/setup`. Mientras no exista ningún usuario, cualquier página de RustMail te lleva ahí.

| Campo | Qué poner |
| --- | --- |
| Tu dominio de correo | El dominio de las direcciones, sin `http://` ni `@`: `empresa.com`. |
| Nombre | Tu nombre visible. |
| Correo electrónico | Tu dirección, que debe ser de ese dominio: `ana@empresa.com`. |
| Contraseña | Mínimo 8 caracteres. Usa una larga y única: esta cuenta administra todo el servidor. |

Al pulsar **Crear cuenta e instalar**, RustMail da de alta el dominio, crea tu buzón, te hace **administrador** y deja la sesión iniciada. El asistente no se puede volver a usar: a partir de ahora responde `409` («RustMail ya está instalado»).

> Hazlo justo después del primer arranque. Hasta que lo completes, cualquiera que llegue a `/setup` podría quedarse con la instalación.

También se puede crear el primer usuario por línea de órdenes, sin asistente. El primer usuario que se crea, por cualquier vía, es administrador:

```sh
docker compose exec rustmail rustmail add-user ana@empresa.com "Ana Pérez" 'una-contraseña-larga'
```

## 2. Registros DNS

Ve a **Administración → Dominios** y abre tu dominio. La sección **Registros DNS** muestra lo que RustMail espera y lo compara **en vivo** con lo publicado:

| Estado | Significado |
| --- | --- |
| **Correcto** | Publicado y con el valor esperado. |
| **Falta** | No hay nada publicado. |
| **Distinto** | Hay algo, pero no coincide (por ejemplo, el MX apunta a otro servidor o hay dos registros SPF). |
| **Revisar a mano** | RustMail no puede comprobarlo, como las claves DKIM que te da tu proveedor de envío. |

Crea en el panel de tu proveedor de DNS los registros que falten. Lo mínimo, en modo SMTP directo:

| Tipo | Nombre | Valor |
| --- | --- | --- |
| A | `correo.empresa.com` | IP del servidor (web) |
| A | `mail.empresa.com` | IP del servidor (correo) |
| MX | `empresa.com` | `10 mail.empresa.com` |
| TXT | `empresa.com` | `v=spf1 include:<proveedor> ~all` |
| TXT | `_dmarc.empresa.com` | `v=DMARC1; p=none; adkim=r; aspf=r` |
| CNAME/TXT | los que indique tu proveedor | registros DKIM |

Además, pide a tu proveedor del VPS el registro inverso (PTR) de la IP con el nombre `mail.empresa.com`. Qué es cada registro, y cómo cambia la tabla con Cloudflare, está en [Dominios y DNS](dominios-y-dns.md). Los cambios de DNS pueden tardar desde minutos hasta horas en verse; recarga la página para volver a comprobar.

## 3. Conecta un servidor de envío

Sin servidor de envío, RustMail solo entrega correo entre usuarios del propio servidor. Para escribir a direcciones de fuera:

1. Crea una cuenta en un proveedor SMTP y verifica tu dominio allí (te dará los registros DKIM del paso anterior). La guía paso a paso para Cloudflare Email Service, Amazon SES y los demás proveedores está en [Envío de correo](envio-de-correo.md).
2. En **Administración → Envío y recepción → Servidor de envío**, elige el proveedor. La plantilla rellena el servidor, el puerto y la seguridad; tú pones el usuario y la contraseña SMTP.
3. Pulsa **Guardar** y, en **Probar el envío**, manda un correo de prueba a una dirección externa tuya. Si falla, el mensaje muestra la respuesta exacta del servidor SMTP.

## 4. Crea usuarios y alias

En **Administración → Usuarios → Nuevo usuario**: dirección (de un dominio ya dado de alta), nombre, contraseña inicial y, si quieres, rol de administrador. Comunica la contraseña a la persona por un canal seguro y pídele que la cambie en **Configuración de la cuenta** (menú de su usuario, `/settings`). Para entrar, en `/login` escribe primero su correo, pulsa **Siguiente** y después la contraseña; **Usar otra cuenta** vuelve al primer paso.

En **Administración → Alias y listas** puedes crear direcciones que reparten el correo a varias personas. Un ejemplo típico para un equipo comercial:

| Alias | Entrega a |
| --- | --- |
| `ventas@empresa.com` | Todo el equipo comercial |
| `info@empresa.com` | Recepción y dirección |
| `dmarc@empresa.com` | La persona que revisa los informes DMARC |

Más opciones (desactivar cuentas, restablecer contraseñas, catch-all) en [Administración](administracion.md).

## 5. Prueba el correo

1. Desde una cuenta externa (por ejemplo, tu correo personal), escribe a `ana@empresa.com`. Debe aparecer en **Recibidos** en segundos, sin recargar.
2. Responde desde RustMail. En el mensaje recibido fuera, «Mostrar original» o equivalente debe indicar `SPF: PASS`, `DKIM: PASS` y `DMARC: PASS`.
3. Si algo no llega, revisa **Administración → Cola** y [Solución de problemas](solucion-de-problemas.md).

## 6. Tu primera reunión

1. Ve a **Reuniones** y pulsa **Nueva reunión**. Ponle un nombre («Demo de producto – Ventas») y deja marcada **Sala de espera** para que los invitados sin cuenta tengan que esperar a que les admitas.
2. Copia el enlace (`https://correo.empresa.com/meet/abc-defg-hij`) y envíaselo al cliente.
3. Entra en la sala. Cuando el cliente llegue, el panel **Personas** se abre solo y te muestra quién espera: **admítele**, **recházale** o **derívale** a la sala de un compañero.

Si prefieres agendarla, crea un evento en **Calendario**, añade al cliente como invitado y marca **Añadir videollamada de RustMail**: el cliente recibe una invitación por correo con el enlace. Todo sobre salas, subsalas y avisos en [Reuniones](reuniones.md).

> Si las videollamadas conectan pero no hay audio ni vídeo entre algunas personas, suele faltar un servidor TURN. Ver [Reuniones](reuniones.md#requisitos-navegador-https-y-turn).

## Siguientes pasos

- Copias de seguridad automáticas: [Copias y actualizaciones](copias-y-actualizaciones.md).
- Endurecer la instalación: [Seguridad](seguridad.md).
- Activar la IA (ayuda para escribir, clasificación, resumen diario y Asistente RustMail) en **Administración → IA**: [IA](ia.md).
- Automatizar con la [API](api-http.md), la [CLI](cli.md) o un [asistente por MCP](mcp.md).
