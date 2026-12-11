---
title: Calendario
description: Vistas, eventos, invitados, videollamadas e invitaciones por correo en el calendario de RustMail, y sus límites actuales.
section: usar
order: 2
---

# Calendario

La app **Calendario** (`/calendar`) es la agenda de cada usuario. Esta página explica las vistas y los atajos, cómo crear y editar eventos, qué pasa al invitar a compañeros y a personas de fuera, cómo añadir una videollamada y qué no hace todavía el calendario. Como en el correo, los cambios llegan en tiempo real: si un compañero te invita, el evento aparece sin recargar.

## Vistas y navegación

| Vista | Tecla | Qué muestra |
| --- | --- | --- |
| Día | `d` | Un día por horas. |
| Semana | `w` | Siete días por horas. |
| Mes | `m` | Cuadrícula del mes; al pulsar un día del minicalendario lateral se abre ese día. |

| Tecla | Acción |
| --- | --- |
| `t` | Ir a hoy (también el botón **Hoy**). |
| `j` o `n` | Periodo siguiente. |
| `k` o `p` | Periodo anterior. |
| `c` | Crear un evento (a la próxima hora en punto). |

Las horas se muestran en la zona horaria de tu navegador.

## Crear un evento

Pulsa **Crear** (o `c`), o haz clic en un hueco de la vista de día o semana. Campos:

| Campo | Notas |
| --- | --- |
| Título | Si lo dejas vacío, se guarda como «(Sin título)». |
| Inicio y fin | La hora de fin debe ser posterior a la de inicio. Un evento no puede durar más de un año. |
| Todo el día | Ocupa días completos, sin hora. |
| Ubicación y descripción | Texto libre. |
| Color | Para distinguirlo en la vista. |
| Invitados | Direcciones de correo, de dentro o de fuera de la organización. |
| Añadir videollamada de RustMail | Crea una sala de reunión para el evento (ver abajo). |

## Invitados e invitaciones

Al guardar un evento con invitados nuevos, RustMail envía **una invitación por correo** a cada uno, desde tu dirección, con el título, la fecha y hora (en UTC), la ubicación, la descripción y, si la hay, el enlace a la videollamada.

| Invitado | Qué recibe |
| --- | --- |
| Usuario de tu organización | La invitación en su bandeja **y** el evento en su calendario, marcado como invitado. |
| Persona de fuera | Solo el correo de invitación, enviado por el servidor de envío. |

Límites actuales, para que no te sorprendan:

- La invitación es un correo de **texto**; no lleva archivo `.ics`, así que los calendarios externos (Outlook, Apple y otros) no la añaden solos con un botón de aceptar.
- **No hay respuesta de asistencia (RSVP)**: el estado de cada invitado (Pendiente, Asistirá, No asistirá, Quizás) se muestra, pero por ahora siempre queda en **Pendiente** porque no hay forma de responder desde RustMail.
- Si editas un evento, solo reciben invitación los invitados **añadidos**; los que ya estaban no reciben aviso del cambio. Si lo eliminas, nadie recibe aviso por correo (el evento desaparece del calendario de los compañeros).
- No hay eventos periódicos (repetir cada semana…), ni recordatorios, ni calendarios compartidos o de recursos.

Está todo en la [Hoja de ruta](hoja-de-ruta.md).

## Quién puede editar

Solo el **organizador** (quien creó el evento) puede editarlo o eliminarlo. Los invitados lo ven en su calendario con el organizador indicado, pero no pueden cambiarlo.

## Eventos con videollamada

Si marcas **Añadir videollamada de RustMail**, el evento tiene su propia sala de reunión:

- La sala se llama como el evento, tú eres su propietario y tiene la **sala de espera activada**: los invitados sin cuenta esperan a que un anfitrión les admita.
- El enlace (`https://correo.empresa.com/meet/abc-defg-hij`) va en la invitación y en el propio evento, con un botón para copiarlo.
- La sala aparece también en **Reuniones → Mis salas** y sigue existiendo aunque borres el evento; elimínala desde allí si ya no la necesitas.

Todo sobre las reuniones en [Reuniones](reuniones.md).

## Ejemplo: agendar una demo con un cliente

1. **Crear** → título «Demo con Marta (Cliente S.A.)», mañana de 10:00 a 10:45.
2. Invitados: `marta@cliente.example` y `laura@empresa.com` (la comercial que te acompaña).
3. Marca **Añadir videollamada de RustMail** y guarda.
4. Marta recibe un correo con el enlace; Laura ve el evento en su calendario. A la hora, entra en la sala y admite a Marta cuando aparezca en la sala de espera.

Lo mismo por API o CLI:

```sh
rustmail-cli cal create --title "Demo con Marta (Cliente S.A.)" \
  --start "2026-12-11 10:00" --duration 45m \
  --attendees marta@cliente.example,laura@empresa.com --meet
```

Ver [CLI](cli.md) y [API](api-http.md#crear-una-reunión-y-un-evento).
