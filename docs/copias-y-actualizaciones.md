---
title: Copias y actualizaciones
description: Qué hay que copiar, cómo hacer copias de seguridad en caliente y en frío de SQLite y los mensajes, cómo restaurar y cómo actualizar RustMail.
section: operar
order: 2
---

# Copias y actualizaciones

RustMail no hace copias de seguridad por sí misma: esta página explica qué datos hay que guardar, cómo copiarlos de forma consistente con Docker y sin Docker, cómo restaurarlos y cómo actualizar a una versión nueva. Los comandos completos, también en [`docs/DEPLOY.md`](DEPLOY.md#9-copias-de-seguridad-y-restauración).

## Qué hay que guardar

| Dato | Dónde (Docker) | Dónde (systemd) | Contiene |
| --- | --- | --- | --- |
| Base de datos `rustmail.db` (más `-wal` y `-shm`) | Volumen `rustmail_rustmail-data`, `/data/rustmail.db` | `/var/lib/rustmail/rustmail.db` | Usuarios, sesiones, claves de API, dominios, alias, hilos y metadatos de mensajes, calendario, salas, ajustes (incluidas las credenciales del relay y el secreto de entrada) y cola. |
| Directorio `blobs/` | `/data/blobs` | `/var/lib/rustmail/blobs` | El mensaje original (MIME) de cada correo, con sus adjuntos, organizado por fecha. |
| **Clave maestra** | Volumen `rustmail_rustmail-keys`, `/keys/rustmail-master.key` | `/var/lib/rustmail-keys/rustmail-master.key` | La clave que descifra todo lo demás. **Guárdala aparte de las copias** (si van juntas, la copia deja de estar cifrada) y nunca la pierdas: sin ella no se puede restaurar nada. |
| Configuración | `deploy/.env` | `/etc/rustmail/rustmail.env` | Variables de entorno (puede incluir la URL del relay con su contraseña). |
| Certificados | Volumen `rustmail_caddy-data` | Los de tu proxy | Se vuelven a pedir solos si se pierden (con límites de Let's Encrypt). |

Hacen falta **la base de datos y `blobs/` juntos**: sin `blobs/` no se pueden abrir los adjuntos ni reenviar mensajes; sin la base de datos, los mensajes no están asociados a nadie.

Las copias contienen todo el correo de la organización. Los blobs y los secretos ya van cifrados con la clave maestra, pero los metadatos de la base de datos no (salvo con SQLCipher): **cifra también las copias** (las de `rustmail-cli backup create` ya lo están) y guárdalas fuera del servidor, **en un sitio distinto de la clave maestra**.

## Copias cifradas de RustMail

La forma recomendada. Un solo archivo `.obk` con una instantánea coherente de la base de datos (`VACUUM INTO`, sin parar el servicio) y los blobs del disco, **cifrado entero** (XChaCha20-Poly1305 por segmentos de 64 KiB, con una clave propia envuelta por la clave maestra; un archivo truncado o alterado no se restaura). La clave maestra **no** va dentro.

```sh
# Docker
docker compose exec rustmail rustmail backup create --out /data/copia-$(date +%F).obk
docker compose cp rustmail:/data/copia-$(date +%F).obk backups/
# systemd
sudo -o rustmail RUSTMAIL_MASTER_KEY_FILE=/var/lib/rustmail-keys/rustmail-master.key \
  RUSTMAIL_DATABASE_URL='sqlite:///var/lib/rustmail/rustmail.db?mode=rwc' RUSTMAIL_BLOB_DIR=/var/lib/rustmail/blobs \
  /opt/rustmail/bin/rustmail backup create --out /var/lib/rustmail/copia-$(date +%F).obk
```

`--sin-blobs` hace una copia solo de la base de datos. Los blobs guardados en S3/R2 no se copian (ya cifrados, siguen en el bucket; la copia anota sus claves): para protegerlos de un borrado, activa el versionado o la retención de objetos en el bucket.

**Programadas** (**Administración → Cifrado en reposo → Copias de seguridad cifradas**): cada N horas (24 por defecto) RustMail hace la copia y la sube al almacenamiento S3/R2 configurado en **Administración → Almacenamiento**, bajo `backups/`, y conserva las últimas N (7 por defecto); las más antiguas se borran del bucket. «Hacer copia ahora» lanza una al momento. El resultado de la última queda a la vista en la misma página.

**Restaurar**, con el servidor parado:

```sh
docker compose stop rustmail
docker compose run --rm rustmail rustmail backup restore --in /data/copia-AAAA-MM-DD.obk --force
docker compose start rustmail
```

La copia se descifra con la clave maestra configurada. Si la rotaste después de hacer la copia, pasa la anterior con `--key-file ARCHIVO`; la base de datos restaurada es la de entonces y arranca **con aquella clave** (vuelve a rotar con `rustmail-cli keys rotate` si quieres pasar a la nueva). Sin `--force` no sobrescribe una base de datos existente. Se restauran la base de datos (apartando antes los `-wal`/`-shm`) y los blobs del disco.

### Litestream

[Litestream](https://litestream.io) replica la base de datos SQLite de forma continua a S3/R2 y es compatible con RustMail (modo WAL): úsalo para no perder más de unos segundos de cambios, y las copias `.obk` para tener instantáneas completas con los blobs. Ten en cuenta que Litestream copia la base de datos **tal cual**: los secretos y los blobs van cifrados, pero los metadatos del correo y el índice de búsqueda no (ver [Qué NO se cifra](seguridad.md#qué-no-se-cifra-sin-sqlcipher)); cifra el bucket o usa SQLCipher. Con SQLCipher, Litestream sigue funcionando (replica páginas ya cifradas), pero para restaurar con él necesitas un binario con SQLCipher y la clave. Restaurar con Litestream devuelve una base de datos que necesita la misma clave maestra.

## Reglas para una copia consistente

1. La base de datos usa **modo WAL**: no copies el archivo `.db` en caliente con `cp` o `tar`, porque puede quedar a medias. Usa `sqlite3 … ".backup"` (seguro con el servidor funcionando) o detén el servicio.
2. Copia **primero la base de datos y después `blobs/`**. RustMail escribe el mensaje en disco antes de registrarlo en la base de datos, así que todo lo que la copia de la base de datos referencia estará en `blobs/`.

## Con Docker, en caliente

```sh
cd /opt/rustmail/deploy
mkdir -p backups
# 1. Instantánea consistente de la base de datos (dentro del volumen)
docker compose exec -T rustmail sqlite3 /data/rustmail.db ".backup '/data/backup.db'"
# 2. Empaquetar instantánea + mensajes
docker run --rm -v rustmail_rustmail-data:/data:ro -v "$PWD/backups:/backup" debian:bookworm-slim \
  tar czf "/backup/rustmail-$(date +%F).tar.gz" -C /data backup.db blobs
# 3. Cifrar antes de sacarla del servidor (pide una frase de paso)
gpg --symmetric --cipher-algo AES256 "backups/rustmail-$(date +%F).tar.gz"
rm "backups/rustmail-$(date +%F).tar.gz"
```

La imagen incluye `sqlite3` precisamente para esto. Programa los comandos con `cron` o un temporizador systemd y copia los `.gpg` a otro sitio (otro proveedor, almacenamiento de objetos). Por ejemplo, cada noche a las 3:00:

```sh
# /etc/cron.d/rustmail-backup
0 3 * * * root /opt/rustmail/deploy/backup.sh >> /var/log/rustmail-backup.log 2>&1
```

(`backup.sh` es un script tuyo con los pasos anteriores; con `gpg --batch --passphrase-file` puedes cifrar sin pregunta interactiva.)

## Con Docker, en frío

Más sencillo, con unos segundos sin servicio. El correo que llegue mientras tanto lo reintentarán los remitentes.

```sh
cd /opt/rustmail/deploy
docker compose stop rustmail
docker run --rm -v rustmail_rustmail-data:/data:ro -v "$PWD/backups:/backup" debian:bookworm-slim \
  tar czf "/backup/rustmail-$(date +%F).tar.gz" -C /data .
docker compose start rustmail
```

## Sin Docker

```sh
sudo -o rustmail sqlite3 /var/lib/rustmail/rustmail.db ".backup '/var/lib/rustmail/backup.db'"
sudo tar czf "/root/rustmail-$(date +%F).tar.gz" -C /var/lib/rustmail-cli backup.db blobs
sudo gpg --symmetric --cipher-algo AES256 "/root/rustmail-$(date +%F).tar.gz"
```

## Restaurar

Con Docker:

```sh
cd /opt/rustmail/deploy
gpg -o rustmail.tar.gz -d backups/rustmail-AAAA-MM-DD.tar.gz.gpg
docker compose stop rustmail
mkdir -p restore && tar xzf rustmail.tar.gz -C restore
# En una copia en caliente, la base de datos se llama backup.db
[ -f restore/backup.db ] && mv restore/backup.db restore/rustmail.db
# Apartar la base de datos actual (con sus -wal/-shm) y copiar la restaurada
docker run --rm -v rustmail_rustmail-data:/data -v "$PWD/restore:/restore:ro" debian:bookworm-slim \
  sh -c 'mkdir -p /data/old && mv /data/rustmail.db* /data/old/ 2>/dev/null; cp -a /restore/. /data/ && chown -R 10001:10001 /data'
docker compose start rustmail
```

Retira siempre los `rustmail.db-wal` y `-shm` antiguos antes de arrancar con la copia restaurada: si no, SQLite intentaría mezclarlos con ella. Cuando compruebes que todo está bien, borra `/data/old`.

Sin Docker es lo mismo con `systemctl stop rustmail`, los archivos en `/var/lib/rustmail` y `chown -R rustmail:rustmail`.

Comprueba la restauración de vez en cuando en otra máquina: una copia que nunca se ha restaurado no es una copia.

## Actualizar

```sh
cd /opt/rustmail
# 1. Copia de seguridad (arriba)
# 2. Código nuevo
git pull
# 3. Recompilar y reiniciar
cd deploy
docker compose up -d --build      # con perfiles: docker compose --profile turn up -d --build
docker image prune -f             # opcional: libera imágenes antiguas
docker compose logs -f rustmail
```

- Las **migraciones** de la base de datos (`migrations/`) se aplican solas al arrancar. Son solo hacia delante: para volver a una versión anterior, restaura la copia hecha antes de actualizar.
- Al recibir la señal de parada, RustMail termina los trabajos en curso antes de salir (hasta 30 segundos); el correo que llegue durante el reinicio lo reintentan los remitentes.
- Las llamadas en curso se cortan y los participantes tienen que volver a entrar.
- Lee las notas de la versión antes de actualizar.

Sin Docker: `git pull`, `cargo build --release`, `(cd web && npm ci && npm run build)`, copia `target/release/rustmail` a `/opt/rustmail/bin/` y `web/dist` a `/opt/rustmail/web/dist`, y ejecuta `sudo systemctl restart rustmail`. Los pasos completos están en [Instalación](instalacion.md).

## Espacio en disco

RustMail no borra nunca los archivos de `blobs/`, ni siquiera al eliminar mensajes para siempre o borrar una cuenta, ni purga los trabajos terminados de la cola. Vigila el disco (`du -sh /var/lib/docker/volumes/rustmail_rustmail-data`) y planifica el crecimiento. La limpieza está en la [Hoja de ruta](hoja-de-ruta.md).
