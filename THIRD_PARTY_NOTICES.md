# Third-party notices

RustMail is distributed under the **AGPL-3.0-or-later** license (see [`LICENSE`](LICENSE)). It uses
third-party components that keep their own licenses. This list covers the most relevant ones; the
complete and exact list comes from the manifests:

- Rust: `cargo metadata --format-version 1` (or `cargo license`, if installed), from `Cargo.lock`.
- Web: `web/package-lock.json` (the `license` field of each package), or
  `npx license-checker --production` inside `web/`.

Licenses were taken from `cargo metadata` (Rust) and `web/package-lock.json` (npm) for the versions
locked at the time of writing.

## Web interface (npm) — bundled in `web/dist`

| Component | Version | License | Use |
| --- | --- | --- | --- |
| [OpenPGP.js](https://github.com/openpgpjs/openpgpjs) (`openpgp`) | 6.3.3 | LGPL-3.0-or-later | Vault: PGP encryption and signing in the browser. Distributed unmodified; its source code is in the linked repository. |
| [Lobe Icons](https://github.com/lobehub/lobe-icons) (`@lobehub/icons`, SVG paths only) | — | MIT | `web/src/lib/ProviderLogo.tsx`: AI provider logos. The paths were copied, not the package. Trademarks belong to their owners. |
| [Tiptap](https://github.com/ueberdosis/tiptap) (`@tiptap/*`) | 3.35.2 | MIT | Documents editor and the mail composer. |
| ProseMirror (via `@tiptap/pm`) | — | MIT | Text editor model. |
| [Yjs](https://github.com/yjs/yjs) (`yjs`, `y-protocols`, `lib0`, `@tiptap/y-tiptap`) | 13.6.33 | MIT | Real-time co-editing. |
| [ExcelJS](https://github.com/exceljs/exceljs) | 4.4.0 | MIT | `.xlsx` import/export (Spreadsheets). |
| [PptxGenJS](https://github.com/gitbrent/PptxGenJS) | 4.0.1 | MIT | `.pptx` export (Presentations). |
| [docx](https://github.com/dolanmiu/docx) | 9.16.2 | MIT | `.docx` export (Documents). |
| [mammoth](https://github.com/mwilliamson/mammoth.js) | 1.13.1 | BSD-2-Clause | `.docx` import. |
| [JSZip](https://github.com/Stuk/jszip) | 3.10.2 | MIT OR GPL-3.0-or-later (used under MIT) | Office ZIP containers. |
| pako (JSZip dependency) | 1.0.11 | MIT AND Zlib | Compression. |
| [DOMPurify](https://github.com/cure53/DOMPurify) | 3.5.1 | MPL-2.0 OR Apache-2.0 (used under Apache-2.0) | HTML sanitizing in the browser. |
| [marked](https://github.com/markedjs/marked) | 18.4.1 | MIT | Markdown. |
| [postal-mime](https://github.com/postalsys/postal-mime) | 2.7.6 | MIT-0 | MIME parsing in the browser (Vault). |
| [@scure/bip39](https://github.com/paulmillr/scure-bip39) | 2.5.0 | MIT | Vault recovery phrase. |
| [React](https://react.dev), React DOM | 18.3.1 | MIT | UI. |
| React Router | 6.30.6 | MIT | Web app routing. |
| [Lucide](https://lucide.dev) (`lucide-react`) | 1.89.0 | ISC | Icons. |

Build/test only (not distributed): TypeScript (Apache-2.0), Vite (MIT), Vitest (MIT),
`@vitejs/plugin-react` (MIT).

## Server (Rust crates) — linked into the `rustmail` binary

| Component | Version | License | Use |
| --- | --- | --- | --- |
| [rPGP](https://github.com/rpgp/rpgp) (`pgp`) | 0.22.0 | MIT OR Apache-2.0 | Vault: encrypt on arrival with the user's public key and validate keys. |
| [webauthn-rs](https://github.com/kanidm/webauthn-rs) (`webauthn-rs`, `-core`, `-proto`, `webauthn-attestation-ca`) | 0.6.3 | MPL-2.0 | Passkeys. Unmodified; its source code is in the linked repository. |
| crypto-glue (webauthn-rs dependency) | 0.2.3 | MPL-2.0 | Cryptographic primitives for webauthn-rs. |
| cssparser, dtoa-short (ammonia dependencies) | 0.38.0, 0.3.5 | MPL-2.0 | Mail CSS sanitizing. |
| [yrs](https://github.com/y-crdt/y-crdt) | 0.26.0 | MIT | Yjs CRDT on the server (documents, spreadsheets, presentations). |
| [axum](https://github.com/tokio-rs/axum), axum-extra | 0.8.9 | MIT | HTTP server. |
| [Tokio](https://tokio.rs), tower, tower-http, tracing | — | MIT | Async runtime, middleware and logging. |
| [sqlx](https://github.com/launchbadge/sqlx) (`sqlx`, `sqlx-postgres`) | 0.9.1 | MIT OR Apache-2.0 | PostgreSQL access and migrations. |
| [rustls](https://github.com/rustls/rustls), tokio-rustls, rustls-native-certs | 0.23.48 | Apache-2.0 OR ISC OR MIT | TLS. |
| [ring](https://github.com/briansmith/ring) | 0.17.14 | Apache-2.0 AND ISC | Cryptography for rustls. |
| rustls-webpki, untrusted | — | ISC | Certificate validation. |
| [lettre](https://github.com/lettre/lettre) | 0.11.26 | MIT | SMTP relay sending. |
| [mail-parser](https://github.com/stalwartlabs/mail-parser), [mail-auth](https://github.com/stalwartlabs/mail-auth) | 0.11.9, 0.7.5 | Apache-2.0 OR MIT | MIME parsing, SPF/DKIM/DMARC and DKIM signing. |
| [ammonia](https://github.com/rust-ammonia/ammonia) | 4.2.6 | MIT OR Apache-2.0 | Mail HTML sanitizing. |
| [instant-acme](https://github.com/djc/instant-acme) | 0.8.6 | Apache-2.0 | ACME certificates (Let's Encrypt). |
| rcgen, x509-parser | 0.14.12, 0.18.1 | MIT OR Apache-2.0 | Certificates. |
| argon2, chacha20poly1305, hmac, sha1, sha2, zeroize (RustCrypto) | — | MIT OR Apache-2.0 | Passwords and encryption at rest. |
| curve25519-dalek, ed25519-dalek, subtle, cx448 | — | BSD-3-Clause | Elliptic-curve cryptography (rPGP and mail-auth dependencies). |
| encoding_rs | 0.8.44 | (Apache-2.0 OR MIT) AND BSD-3-Clause | Mail character sets. |
| ICU4X (`icu_*`), tinystr, litemap, potential_utf, unicode-ident, unicode-normalization | — | Unicode-3.0 (with MIT/Apache-2.0 where stated) | Unicode normalization and IDN. |
| reqwest | 0.13.5 | MIT OR Apache-2.0 | HTTP client (AI, Cloudflare, S3). |
| clap | 4.6.10 | MIT OR Apache-2.0 | Command line (`rustmail-cli`). |
| psl | 2.1.276 | MIT OR Apache-2.0 | Public Suffix List. |
| qrcode | 0.15.0 | MIT OR Apache-2.0 | QR codes (two-factor setup). |
| [image](https://github.com/image-rs/image) (PNG, JPEG, WebP) | 0.25.10 | MIT OR Apache-2.0 | Re-encoding profile photos and signature images. |

The remaining crates in the dependency tree use permissive licenses (MIT, Apache-2.0, ISC, BSD,
Zlib, 0BSD, Unlicense, CC0-1.0, BSL-1.0 or combinations of them).

RustMail talks to PostgreSQL over the network and, for backups, runs the `pg_dump` and `pg_restore`
programs; neither is linked into the binary. The Docker image installs the PostgreSQL client tools
(PostgreSQL License) from the PostgreSQL apt repository.

## Brand assets

The logo and its variants in `assets/brand/` are part of RustMail. The "RustMail" name and logo
identify the project; if you distribute a modified version, make clear that it is not the official one.
