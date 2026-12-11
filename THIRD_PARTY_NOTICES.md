# Avisos de terceros / Third-party notices

RustMail se distribuye bajo la licencia **AGPL-3.0-or-later** (ver [`LICENSE`](LICENSE)). Usa
componentes de terceros que conservan sus propias licencias. Esta lista recoge los más relevantes;
la lista completa y exacta sale de los manifiestos:

- Rust: `cargo metadata --format-version 1` (o `cargo license`, si lo tienes instalado), a partir de
  `Cargo.lock`.
- Web: `web/package-lock.json` (campo `license` de cada paquete), o `npx license-checker --production`
  dentro de `web/`.

*RustMail is licensed under AGPL-3.0-or-later. It bundles or links third-party components that keep
their own licences; the most relevant ones are listed below. Licences were taken from `cargo metadata`
(Rust) and `web/package-lock.json` (npm) for the versions locked at the time of writing.*

## Interfaz web (npm) — se incluyen en `web/dist`

| Componente | Versión | Licencia | Uso |
| --- | --- | --- | --- |
| [OpenPGP.js](https://github.com/openpgpjs/openpgpjs) (`openpgp`) | 6.3.3 | LGPL-3.0-or-later | Bóveda: cifrado y firma PGP en el navegador. Se distribuye sin modificar; su código fuente está en el repositorio indicado. |
| [Lobe Icons](https://github.com/lobehub/lobe-icons) (`@lobehub/icons`, solo trazados SVG) | — | MIT | `web/src/lib/ProviderLogo.tsx`: logotipos de los proveedores de IA. Se copiaron los trazados, no el paquete. Las marcas pertenecen a sus titulares. |
| [Tiptap](https://github.com/ueberdosis/tiptap) (`@tiptap/*`) | 3.35.2 | MIT | Editor de Documentos y de Redactar. |
| ProseMirror (vía `@tiptap/pm`) | — | MIT | Modelo del editor de texto. |
| [Yjs](https://github.com/yjs/yjs) (`yjs`, `y-protocols`, `lib0`, `@tiptap/y-tiptap`) | 13.6.33 | MIT | Edición en tiempo real. |
| [ExcelJS](https://github.com/exceljs/exceljs) | 4.4.0 | MIT | Importar/exportar `.xlsx` (Hojas de cálculo). |
| [PptxGenJS](https://github.com/gitbrent/PptxGenJS) | 4.0.1 | MIT | Exportar `.pptx` (Presentaciones). |
| [docx](https://github.com/dolanmiu/docx) | 9.16.2 | MIT | Exportar `.docx` (Documentos). |
| [mammoth](https://github.com/mwilliamson/mammoth.js) | 1.13.1 | BSD-2-Clause | Importar `.docx`. |
| [JSZip](https://github.com/Stuk/jszip) | 3.10.2 | MIT OR GPL-3.0-or-later (se usa bajo MIT) | Archivos ZIP de Office. |
| pako (dependencia de JSZip) | 1.0.11 | MIT AND Zlib | Compresión. |
| [DOMPurify](https://github.com/cure53/DOMPurify) | 3.5.1 | MPL-2.0 OR Apache-2.0 (se usa bajo Apache-2.0) | Saneado de HTML en el navegador. |
| [marked](https://github.com/markedjs/marked) | 18.4.1 | MIT | Markdown. |
| [postal-mime](https://github.com/postalsys/postal-mime) | 2.7.6 | MIT-0 | Análisis MIME en el navegador (Bóveda). |
| [@scure/bip39](https://github.com/paulmillr/scure-bip39) | 2.5.0 | MIT | Frase de recuperación de la Bóveda. |
| [React](https://react.dev), React DOM | 18.3.1 | MIT | Interfaz. |
| React Router | 6.30.6 | MIT | Rutas de la web. |
| [Lucide](https://lucide.dev) (`lucide-react`) | 1.89.0 | ISC | Iconos. |

Solo para compilar/probar (no se distribuyen): TypeScript (Apache-2.0), Vite (MIT), Vitest (MIT),
`@vitejs/plugin-react` (MIT).

## Servidor (crates de Rust) — enlazados en el binario `rustmail`

| Componente | Versión | Licencia | Uso |
| --- | --- | --- | --- |
| [rPGP](https://github.com/rpgp/rpgp) (`pgp`) | 0.22.0 | MIT OR Apache-2.0 | Bóveda: cifrar al llegar con la clave pública del usuario y validar claves. |
| [webauthn-rs](https://github.com/kanidm/webauthn-rs) (`webauthn-rs`, `-core`, `-proto`, `webauthn-attestation-ca`) | 0.6.3 | MPL-2.0 | Llaves de acceso (passkeys). Sin modificar; su código fuente está en el repositorio indicado. |
| crypto-glue (dependencia de webauthn-rs) | 0.2.3 | MPL-2.0 | Primitivas criptográficas de webauthn-rs. |
| cssparser, dtoa-short (dependencias de ammonia) | 0.38.0, 0.3.5 | MPL-2.0 | Saneado de CSS del correo. |
| [yrs](https://github.com/y-crdt/y-crdt) | 0.26.0 | MIT | CRDT Yjs en el servidor (documentos, hojas, presentaciones). |
| [axum](https://github.com/tokio-rs/axum), axum-extra | 0.8.9 | MIT | Servidor HTTP. |
| [Tokio](https://tokio.rs), tower, tower-http, tracing | — | MIT | Ejecución asíncrona, middleware y registro. |
| [sqlx](https://github.com/launchbadge/sqlx) | 0.9.1 | MIT OR Apache-2.0 | Acceso a SQLite. |
| libsqlite3-sys | 0.40.0 | MIT | Enlace a SQLite. Con la característica `sqlcipher` incluye además **SQLCipher** (BSD-3-Clause) y **OpenSSL** (Apache-2.0) compilados dentro. SQLite es de dominio público. |
| [rustls](https://github.com/rustls/rustls), tokio-rustls, rustls-native-certs | 0.23.48 | Apache-2.0 OR ISC OR MIT | TLS. |
| [ring](https://github.com/briansmith/ring) | 0.17.14 | Apache-2.0 AND ISC | Criptografía de rustls. |
| rustls-webpki, untrusted | — | ISC | Validación de certificados. |
| [lettre](https://github.com/lettre/lettre) | 0.11.26 | MIT | Envío SMTP por relay. |
| [mail-parser](https://github.com/stalwartlabs/mail-parser), [mail-auth](https://github.com/stalwartlabs/mail-auth) | 0.11.9, 0.7.5 | Apache-2.0 OR MIT | Análisis MIME, SPF/DKIM/DMARC y firma DKIM. |
| [ammonia](https://github.com/rust-ammonia/ammonia) | 4.2.6 | MIT OR Apache-2.0 | Saneado del HTML del correo. |
| [instant-acme](https://github.com/djc/instant-acme) | 0.8.6 | Apache-2.0 | Certificados ACME (Let's Encrypt). |
| rcgen, x509-parser | 0.14.12, 0.18.1 | MIT OR Apache-2.0 | Certificados. |
| argon2, chacha20poly1305, hmac, sha1, sha2, zeroize (RustCrypto) | — | MIT OR Apache-2.0 | Contraseñas y cifrado en reposo. |
| curve25519-dalek, ed25519-dalek, subtle, cx448 | — | BSD-3-Clause | Criptografía de curvas elípticas (dependencias de rPGP y mail-auth). |
| encoding_rs | 0.8.44 | (Apache-2.0 OR MIT) AND BSD-3-Clause | Juegos de caracteres del correo. |
| ICU4X (`icu_*`), tinystr, litemap, potential_utf, unicode-ident, unicode-normalization | — | Unicode-3.0 (con MIT/Apache-2.0 donde se indica) | Normalización Unicode e IDN. |
| reqwest | 0.13.5 | MIT OR Apache-2.0 | Cliente HTTP (IA, Cloudflare, S3). |
| clap | 4.6.10 | MIT OR Apache-2.0 | Línea de comandos (`rustmail-cli`). |
| psl | 2.1.276 | MIT OR Apache-2.0 | Lista de sufijos públicos. |
| qrcode | 0.15.0 | MIT OR Apache-2.0 | Códigos QR (segundo factor). |

El resto de crates del árbol de dependencias usa licencias permisivas (MIT, Apache-2.0, ISC, BSD,
Zlib, 0BSD, Unlicense, CC0-1.0, BSL-1.0 o combinaciones de ellas).

## Recursos de la marca

El logotipo y las variantes de `assets/brand/` son parte de RustMail. El nombre «RustMail» y su
logotipo identifican al proyecto; si distribuyes una versión modificada, deja claro que no es la
oficial.
