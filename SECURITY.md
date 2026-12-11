# Política de seguridad / Security policy

## Cómo informar de una vulnerabilidad

**No abras un issue público.** Informa en privado mediante los avisos de seguridad de GitHub:

<https://github.com/vaxjc/rustmail/security/advisories/new>
(pestaña *Security* → *Report a vulnerability*).

Si no puedes usar GitHub, escribe a **security@rustmail.co**.
> **Nota:** *Dirección provisional: pendiente de confirmar por el proyecto. Hasta que esta nota
> desaparezca, usa preferentemente el aviso privado de GitHub.*

Incluye, si puedes: versión o commit, tipo de instalación (Docker, systemd…), pasos para
reproducirlo, impacto y una prueba de concepto mínima. No incluyas datos personales reales.

## Qué puedes esperar

- Acuse de recibo en un plazo de **3 días laborables**.
- Una primera valoración (gravedad y plan) en un plazo de **10 días laborables**.
- Te mantendremos al tanto y, si quieres, te citaremos en el aviso publicado.
- Pedimos un plazo razonable (normalmente hasta **90 días**) antes de la divulgación pública, que
  coordinaremos contigo.

## Alcance

RustMail es software que cada organización instala en su propio servidor; **no hay un servicio
alojado** en rustmail.co. Entran en el alcance el código de este repositorio (servidor, CLI, web,
instalador y configuraciones de `deploy/`). Quedan fuera las instalaciones concretas de terceros
(avisa a su administrador), los problemas que requieren acceso de administrador al servidor y los
fallos de dependencias ya corregidos en una versión publicada (actualiza).

Por favor, no hagas pruebas contra instalaciones que no sean tuyas, ni ataques de denegación de
servicio, ingeniería social o spam.

## Versiones con soporte

Mientras RustMail esté en `0.x`, solo la última versión publicada recibe correcciones de seguridad.

Cada instalación publica su propio `/.well-known/security.txt`, configurable con
`RUSTMAIL_SECURITY_CONTACT` (ver [docs/seguridad.md](docs/seguridad.md)).

---

*English: please report vulnerabilities privately via GitHub Security Advisories (link above), or
email security@rustmail.co (placeholder, to be confirmed). Do not open public issues. We aim to
acknowledge within 3 business days and coordinate disclosure (typically up to 90 days).*
