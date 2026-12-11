## Qué cambia / What changes

<!-- Resumen breve y por qué. / Short summary and why. Enlaza el issue: Closes #… -->

## Cómo se ha probado / How it was tested

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --all-targets` sin avisos nuevos / no new warnings
- [ ] `cargo test --no-fail-fast`
- [ ] `cd web && npx tsc --noEmit && npx vitest run && npm run build`
- [ ] Probado a mano en el navegador (si toca la web) / Manually tested in the browser (if UI)

## Lista / Checklist

- [ ] La interfaz sigue en español y sin nombres de productos de terceros. / UI text stays in Spanish, no third-party product names.
- [ ] Documentación actualizada (`docs/`, `docs/openapi.json` si cambia la API). / Docs updated.
- [ ] Migraciones nuevas en `migrations/` (nunca se editan las ya publicadas). / New migrations only; never edit released ones.
- [ ] Sin secretos, claves ni datos personales en el código o las pruebas. / No secrets or personal data.
- [ ] Entrada en `CHANGELOG.md` si es visible para quien usa RustMail. / CHANGELOG entry if user-visible.
- [ ] Acepto que mi contribución se publique bajo AGPL-3.0-or-later. / I agree to license my contribution under AGPL-3.0-or-later.
