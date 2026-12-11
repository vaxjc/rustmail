# Test keys

These OpenPGP keys (`*.sec.asc` and `*.pub.asc`) are **only for the automated Vault tests**
(`tests/vault.rs`). They were generated with OpenPGP.js for fictitious `@rustmail.test` identities, protect
nothing real and are public on purpose. Don't use them outside the tests.

To regenerate them, create new curve25519 keys with the same user names and replace the files.
