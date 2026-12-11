# Contribuir a RustMail

¡Gracias por tu interés! RustMail es una suite autoalojada: cada organización la instala en su
propio servidor con su propio dominio. Las contribuciones deben encajar con esa idea (no hay un
servicio alojado ni cuentas `@rustmail.co`).

*English: contributions are welcome in Spanish or English. The UI stays in Spanish for now; see
the roadmap for i18n. The rest of this guide is in Spanish.*

## Antes de empezar

- Para errores y propuestas, abre un [issue](https://github.com/vaxjc/rustmail/issues/new/choose).
  Para cambios grandes, coméntalo antes para acordar el enfoque.
- **Problemas de seguridad: nunca en un issue público.** Ver [`SECURITY.md`](SECURITY.md).
- Lee el [Código de conducta](CODE_OF_CONDUCT.md).

## Entorno de desarrollo

Requisitos: Rust estable (edición 2024), Node.js 20+ y `npm`.

```sh
cd web && npm ci && npm run build && cd ..   # interfaz web → web/dist
sh scripts/dev.sh                            # servidor en http://localhost:8090 (demo@rustmail.local / demo1234)
```

`scripts/dev.sh` compila, carga datos de ejemplo y arranca el binario `rustmail`. El cliente de línea
de comandos es `rustmail-cli` (`cargo run --bin rustmail-cli -- --help`). Más detalle en
[docs/desarrollo.md](docs/desarrollo.md).

## Pruebas

```sh
cargo fmt --all
cargo clippy --all-targets
cargo test --no-fail-fast
cd web && npx tsc --noEmit && npx vitest run && npm run build
```

La CI de GitHub ejecuta lo mismo en cada pull request.

## Pautas

- **Interfaz en español**, con un tono claro y directo. No uses nombres de productos de terceros
  en la interfaz (ni de suites ofimáticas ni de correo de otras empresas).
- **Migraciones**: añade un archivo nuevo en `migrations/` con el siguiente número. Nunca edites
  una migración ya publicada (su suma de comprobación se valida al arrancar).
- **Formatos en disco**: no cambies formatos de cifrado ni de almacenamiento sin un plan de
  compatibilidad (lectura de lo antiguo y, si hace falta, una migración).
- **API**: si cambias o añades rutas, actualiza `docs/openapi.json` y la documentación de `docs/`.
- **Seguridad**: nada de secretos, claves ni datos personales reales en el código ni en las pruebas.
  Usa dominios de ejemplo (`rustmail.test`, `empresa.example`).
- Commits pequeños y con un mensaje que explique el porqué.
- Añade una entrada a [`CHANGELOG.md`](CHANGELOG.md) si el cambio se nota al usar RustMail.

## Licencia de las contribuciones

RustMail se publica bajo la [GNU AGPL v3.0 o posterior](LICENSE). Al enviar una contribución
aceptas que se distribuya bajo esa misma licencia (*inbound = outbound*). Si incluyes código o
recursos de terceros, indica su origen y licencia y añádelos a
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md); deben ser compatibles con la AGPL.
