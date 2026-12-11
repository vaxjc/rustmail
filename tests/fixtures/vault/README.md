# Claves de prueba

Estas claves OpenPGP (`*.sec.asc` y `*.pub.asc`) son **solo para las pruebas automáticas** de la Bóveda
(`tests/vault.rs`). Se generaron con OpenPGP.js para identidades ficticias `@rustmail.test`, no protegen
nada real y son públicas a propósito. No las uses fuera de las pruebas.

Para regenerarlas, crea claves curve25519 nuevas con los mismos nombres de usuario y sustituye los archivos.
