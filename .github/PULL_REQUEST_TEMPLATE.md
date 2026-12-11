## What changes

<!-- Short summary and why. Link the issue: Closes #… -->

## How it was tested

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --all-targets` with no new warnings
- [ ] `cargo test --no-fail-fast` (against PostgreSQL, see `RUSTMAIL_TEST_DATABASE_URL`)
- [ ] `cd web && npx tsc --noEmit && npx vitest run && npm run build`
- [ ] Manually tested in the browser (if it touches the UI)

## Checklist

- [ ] All new UI text goes through the i18n catalogues, in English and Spanish (see `web/src/lib/i18n/README.md`); no third-party product names.
- [ ] Docs updated (`docs/`, and `docs/openapi.json` if the API changes).
- [ ] Schema changes are new files in `migrations/`; released migrations are never edited.
- [ ] No secrets, keys or personal data in code or tests.
- [ ] `CHANGELOG.md` entry if the change is visible to people using RustMail.
- [ ] I agree to license my contribution under AGPL-3.0-or-later.
