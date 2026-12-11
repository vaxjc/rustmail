---
title: Dominios y DNS
description: Dar de alta dominios, qué son MX, SPF, DKIM, DMARC y PTR explicados sin jerga, la comprobación DNS en vivo, el catch-all y los alias y listas.
section: administrar
order: 2
---

# Dominios y DNS

Para que una dirección como `ana@empresa.com` funcione, RustMail necesita que el dominio esté dado de alta y que su DNS diga al resto de Internet dónde entregar el correo y quién puede enviarlo en su nombre. Esta página explica cómo añadir dominios, qué hace cada registro DNS (MX, SPF, DKIM, DMARC, PTR) en lenguaje sencillo, cómo leer la comprobación en vivo de **Administración → Dominios**, el catch-all y los alias y listas.

## Dominios

Un dominio dado de alta es un dominio para el que RustMail **acepta** correo. Cualquier mensaje a otro dominio se rechaza al llegar (RustMail no es un relay abierto).

| Acción | Dónde | Notas |
| --- | --- | --- |
| Añadir | **Administración → Dominios → Añadir dominio** | Solo el nombre: `empresa.com`, sin `http://` ni `@`. El primero se crea con el asistente inicial. |
| Ver DNS | Pulsa el dominio | Comprobación en vivo (abajo). |
| Catch-all | Pulsa el dominio | Ver [Catch-all](#catch-all). |
| Eliminar | Menú del dominio | Solo si ya no tiene usuarios ni alias. |

Puedes tener varios dominios (`empresa.com`, `empresa.es`, `marca.com`…) en el mismo servidor; cada usuario o alias pertenece a uno.

## Los registros DNS, sin jerga

| Registro | Para qué sirve | Analogía |
| --- | --- | --- |
| **MX** | Dice a qué servidor hay que entregar el correo para `@empresa.com`. Sin MX correcto, no recibes nada. | La dirección postal del buzón. |
| **A / AAAA** | Traduce un nombre (`mail.empresa.com`, `correo.empresa.com`) a la IP del servidor. | El número de la calle. |
| **SPF** (TXT) | Lista quién está autorizado a enviar correo con tu dominio (tu proveedor de envío, Cloudflare…). | La lista de mensajeros autorizados. |
| **DKIM** (CNAME o TXT) | Publica la clave con la que se firman tus mensajes; quien los recibe comprueba la firma. En RustMail firma tu proveedor de envío. | El sello en el sobre. |
| **DMARC** (TXT en `_dmarc`) | Dice qué hacer con un correo que dice ser tuyo pero no pasa SPF ni DKIM (nada, cuarentena o rechazo) y adónde enviar informes. | Las instrucciones para el cartero si el sello es falso. |
| **PTR** (DNS inverso) | Traduce la IP de tu servidor a su nombre. Muchos servidores desconfían de una IP sin PTR. Se configura en el panel del proveedor del servidor, no en tu DNS. Solo importa si recibes por SMTP directo. | El nombre en el timbre. |

Sin SPF, DKIM y DMARC correctos, tus correos acabarán en spam o serán rechazados por los grandes proveedores de correo.

## Comprobación en vivo

En **Administración → Dominios →** *(tu dominio)*, la tabla **Registros DNS** lista lo que RustMail espera, lo consulta en ese momento y muestra lo que hay publicado:

| Estado | Significado | Qué hacer |
| --- | --- | --- |
| **Correcto** | Publicado con el valor esperado. | Nada. |
| **Falta** | No se encontró nada (o la consulta no respondió en 5 segundos). | Crear el registro. |
| **Distinto** | Hay algo, pero no coincide. | Corregirlo; la columna de lo publicado muestra qué hay. |
| **Revisar a mano** | RustMail no puede comprobarlo (las claves DKIM las da tu proveedor). | Copiar los registros del panel del proveedor y verificarlos allí. |

Lo que se espera depende del modo de recepción y del servidor de envío configurados:

### Modo SMTP directo

| Tipo | Nombre | Valor esperado |
| --- | --- | --- |
| MX | `empresa.com` | `10 mail.empresa.com` (el valor de `RUSTMAIL_HOSTNAME`) |
| A | `mail.empresa.com` | La IP pública del servidor (basta con que resuelva a alguna IP) |
| TXT (SPF) | `empresa.com` | `v=spf1 include:<proveedor> ~all` |
| CNAME (DKIM) | `<selector>._domainkey.empresa.com` | Los que te dé tu proveedor de envío (revisar a mano) |
| TXT (DMARC) | `_dmarc.empresa.com` | `v=DMARC1; p=none; adkim=r; aspf=r` (vale cualquier registro que empiece por `v=DMARC1`) |

Además: el registro `A` de la web (`correo.empresa.com`) y el **PTR** de la IP con el nombre `mail.empresa.com`, que RustMail no comprueba.

### Modo Cloudflare

> Si el dominio está en Cloudflare, puedes dejar que RustMail publique estos registros: ver [Configuración automática con Cloudflare](recepcion-de-correo.md#configuración-automática-con-cloudflare).

| Tipo | Nombre | Valor esperado |
| --- | --- | --- |
| MX | `empresa.com` | `route1/2/3.mx.cloudflare.net` (los crea Cloudflare al activar Email Routing) |
| TXT (SPF) | `empresa.com` | `v=spf1 include:_spf.mx.cloudflare.net include:<proveedor> ~all` |
| DKIM y DMARC | | Igual que arriba |

No hace falta PTR: tu servidor no habla SMTP con nadie.

### El `include` del SPF según el proveedor

RustMail reconoce el proveedor por el nombre del servidor de envío y propone su `include`:

| Proveedor (servidor de envío) | `include` esperado |
| --- | --- |
| Cloudflare Email Service (`smtp.mx.cloudflare.net`) | `include:_spf.mx.cloudflare.net` |
| Amazon SES (`*.amazonaws.com`) | `include:amazonses.com` |
| Postmark (`*.postmarkapp.com`) | `include:spf.mtasv.net` |
| Mailgun (`*.mailgun.org`) | `include:mailgun.org` |
| Brevo (`*.brevo.com`) | `include:spf.brevo.com` |
| SendGrid (`*.sendgrid.net`) | `include:sendgrid.net` |
| Zoho Mail (`smtp.zoho.com`) | `include:zohomail.com` (otras regiones: el que indique el panel de Zoho) |
| Otros (Resend, Zoho ZeptoMail…) | RustMail no lo conoce: añade el que indique tu proveedor. |

Reglas de oro del SPF:

- **Un solo** registro `v=spf1` por nombre. Si hay dos, ambos fallan; la comprobación lo marca como **Distinto** y te pide unirlos.
- Si usas Cloudflare para recibir **y** otro proveedor para enviar, todo va en el mismo registro: `v=spf1 include:_spf.mx.cloudflare.net include:amazonses.com ~all`.
- Algunos proveedores (Amazon SES con MAIL FROM personalizado, Resend, Postmark) usan además un **subdominio de rebote** con su propio MX y SPF. Créalo tal como te lo indiquen; RustMail no lo comprueba.

### DMARC por etapas

1. Empieza con `p=none` y una dirección para informes: `v=DMARC1; p=none; rua=mailto:dmarc@empresa.com`. Crea un alias `dmarc@` hacia quien los vaya a revisar.
2. Tras 2–4 semanas, cuando todo tu correo legítimo pase SPF o DKIM alineados, sube a `p=quarantine`.
3. Más adelante, si quieres, `p=reject`.

## Catch-all

El **catch-all** de un dominio recoge el correo enviado a direcciones que no existen (`cualquiercosa@empresa.com`) y lo entrega a un usuario. Se configura en la página del dominio, **Recoger todo (catch-all)**: elige un usuario o **Nadie (rechazar)**.

Orden de entrega de un mensaje entrante: buzón exacto → alias → catch-all del dominio → rechazo (`550`).

Úsalo con cuidado: con catch-all activo, todo el spam dirigido a direcciones inventadas llega a ese buzón, y los remitentes nunca reciben un rebote cuando escriben mal una dirección.

## Alias y listas

Un **alias** es una dirección sin buzón propio que entrega el correo a uno o varios usuarios. Con varios destinatarios funciona como una **lista de distribución**: cada destinatario recibe su copia en su bandeja.

| Acción | Dónde |
| --- | --- |
| Crear | **Administración → Alias y listas → Nuevo alias**: la parte antes de la `@`, el dominio y los usuarios de destino. |
| Cambiar destinatarios | **Editar alias**. |
| Eliminar | **Eliminar alias**. |

Reglas:

- La dirección debe ser de un dominio dado de alta y no puede coincidir con un usuario ni con otro alias.
- Los destinos son siempre **usuarios** de RustMail (no direcciones externas ni otros alias).
- Para responder, cada persona responde desde **su propia dirección**: RustMail aún no permite enviar «como» el alias.

Ejemplos para un equipo comercial:

| Alias | Entrega a | Para qué |
| --- | --- | --- |
| `ventas@empresa.com` | Todo el equipo comercial | Dirección pública en la web. |
| `facturacion@empresa.com` | Administración y la jefa de ventas | Dudas sobre facturas. |
| `dmarc@empresa.com` | Quien revisa la entrega | Informes DMARC. |
| `postmaster@empresa.com`, `abuse@empresa.com` | Un administrador | Direcciones que los RFC esperan que existan. |

## Relacionado

- Qué proveedor de envío usar y cómo configurarlo: [Envío de correo](envio-de-correo.md).
- SMTP directo frente a Cloudflare: [Recepción de correo](recepcion-de-correo.md).
- Desde la CLI: `rustmail-cli admin domains dns empresa.com` (ver [CLI](cli.md)).
