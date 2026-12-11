# Contributing to RustMail

Thanks for your interest! RustMail is a self-hosted suite: each organization installs it on its own
server with its own domain. Contributions should fit that idea (there is no hosted service and there
are no `@rustmail.co` accounts).

Contributions are welcome in English or Spanish.

## Before you start

- For bugs and ideas, open an [issue](https://github.com/vaxjc/rustmail/issues/new/choose). For
  large changes, discuss the approach in an issue first.
- **Security problems never go in a public issue.** See [`SECURITY.md`](SECURITY.md).
- Read the [Code of Conduct](CODE_OF_CONDUCT.md).

## Development setup

Requirements: stable Rust (2024 edition), Node.js 20+ with `npm`, and PostgreSQL 16+ (18
recommended) with the `unaccent` extension available (it ships with the official `postgres` images
and the `postgresql-contrib` packages).

`scripts/dev.sh` uses `RUSTMAIL_DATABASE_URL` if it is set, otherwise
`postgres://rustmail@127.0.0.1:55432/rustmail_dev`, which must already exist. One way to get it:

```sh
docker run -d --name rustmail-pg -p 55432:5432 \
  -e POSTGRES_USER=rustmail -e POSTGRES_HOST_AUTH_METHOD=trust -e POSTGRES_DB=rustmail_dev \
  postgres:18
```

(`trust` authentication is for a local development container only.) Then:

```sh
cd web && npm ci && npm run build && cd ..   # web UI → web/dist
sh scripts/dev.sh                            # server on http://localhost:8090 (demo@rustmail.local / demo1234)
```

`scripts/dev.sh` builds the server, loads demo data (migrations run automatically at startup) and
starts the `rustmail` binary. The command-line client is `rustmail-cli`
(`cargo run --bin rustmail-cli -- --help`). More in [docs/development.md](docs/development.md).

## Tests

The Rust tests create a throwaway database per test on the server given by
`RUSTMAIL_TEST_DATABASE_URL` (default `postgres://rustmail@127.0.0.1:55432/postgres`, so the
container above works as is) and drop it afterwards; the role needs permission to create databases.
Backup tests also need `pg_dump` and `pg_restore` at least as new as the server; point
`RUSTMAIL_PG_BIN_DIR` at them if they are not on `PATH`.

```sh
cargo fmt --all
cargo clippy --all-targets
cargo test --no-fail-fast
cd web && npx tsc --noEmit && npx vitest run && npm run build
```

GitHub CI runs the same checks, against a `postgres:18` service, on every pull request.

## Guidelines

- **UI text is translated.** The web UI is in English (default) and eight more languages. Every
  user-visible string goes through the module's i18n catalogue (`en` and `es` in the `.ts` file, the
  others in `web/src/locales/<locale>/<id>.json`); a test fails if any language is incomplete. If you
  can't translate a new key into a language, ask in the pull request rather than leaving English. See [`web/src/lib/i18n/README.md`](web/src/lib/i18n/README.md) for the
  conventions. Keep copy short and clear, and never use other companies' product names in the UI.
- **Migrations**: add a new file in `migrations/` with the next number. Never edit a migration that
  has been released (sqlx checks their checksums at startup).
- **On-disk formats**: don't change encryption or storage formats without a compatibility plan
  (reading the old format and, if needed, a migration).
- **API**: if you add or change routes, update `docs/openapi.json` and the docs in `docs/`.
- **Security**: no secrets, keys or real personal data in code or tests. Use example domains
  (`rustmail.test`, `example.com`).
- Small commits with a message that explains why.
- Add an entry to [`CHANGELOG.md`](CHANGELOG.md) if the change is visible to people using RustMail.

## Licensing of contributions

RustMail is released under the [GNU AGPL v3.0 or later](LICENSE). By submitting a contribution you
agree that it is distributed under the same license (*inbound = outbound*). If you include
third-party code or assets, state their origin and license and add them to
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md); they must be compatible with the AGPL.
