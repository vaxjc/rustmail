---
title: Backups and upgrades
description: What to back up, how to take encrypted RustMail backups or plain PostgreSQL dumps, how to restore them, and how to upgrade RustMail and PostgreSQL.
section: operar
order: 2
---

# Backups and upgrades

This page explains what data has to be kept, the two ways to back it up (RustMail's own encrypted backups and a plain PostgreSQL dump), how to restore, and how to upgrade to a new version. The deployment guide, [`docs/DEPLOY.md`](DEPLOY.md), has the same commands.

## What to back up

| Data | Where (Docker) | Where (systemd) | Contains |
| --- | --- | --- | --- |
| PostgreSQL database | `postgres` service, volume `rustmail_postgres-data` | Your PostgreSQL server, database `rustmail` | Users, sessions, API keys, domains, aliases, threads and message metadata and text, calendar, tasks, meeting rooms, Drive metadata, settings (including the relay credentials and the inbound secret, encrypted) and the job queue. |
| Blobs (`blobs/`) | Volume `rustmail_rustmail-data`, `/data/blobs` | `/var/lib/rustmail/blobs` | The original message (MIME) of every email with its attachments, Drive files and documents, already encrypted. |
| **Master key** | Volume `rustmail_rustmail-keys`, `/keys/rustmail-master.key` | `/var/lib/rustmail-keys/rustmail-master.key` | The key that decrypts everything else. **Store it separately from the backups** (if they travel together, the backup is no longer protected) and never lose it: without it nothing can be restored. |
| Configuration | `deploy/.env` | `/etc/rustmail/rustmail.env` | Environment variables (including `POSTGRES_PASSWORD` or the database URL, and possibly the relay URL with its password). |
| Certificates | Volume `rustmail_caddy-data` | Those of your proxy | Requested again automatically if lost (subject to Let's Encrypt rate limits). |

You need **the database and the blobs together**: without the blobs, attachments can't be opened and messages can't be forwarded; without the database, the blobs aren't linked to anyone.

Backups contain all of the organisation's mail. Blobs and secrets are already encrypted with the master key, but the message text and metadata in the database are not (see [What is not encrypted](security.md#what-is-not-encrypted)). RustMail's own backups are encrypted as a whole; a plain `pg_dump` is not, so **encrypt it yourself**. Keep all backups off the server and **in a different place from the master key**.

## Encrypted RustMail backups

The recommended option. A single `.obk` file containing:

- `manifest.json` (date, version, blob count),
- `db/rustmail.pgdump`: a PostgreSQL dump in custom format (`pg_dump --format=custom --no-owner --no-privileges`), taken in a single repeatable-read transaction, so it is consistent and **the server keeps running**,
- the blobs from disk exactly as stored (already encrypted), unless you pass `--no-blobs`.

The whole file is **encrypted** (XChaCha20-Poly1305 STREAM in 64 KiB segments, with its own file key wrapped by the master key); a truncated or tampered file won't restore. The master key is **not** included.

```sh
# Docker
cd /opt/rustmail/deploy
docker compose exec rustmail rustmail backup create --out /data/rustmail-$(date +%F).obk
docker compose cp rustmail:/data/rustmail-$(date +%F).obk backups/
docker compose exec rustmail rm /data/rustmail-$(date +%F).obk

# systemd (same variables as the service)
sudo -u rustmail env \
  RUSTMAIL_DATABASE_URL='postgres://rustmail:PASSWORD@127.0.0.1:5432/rustmail' \
  RUSTMAIL_BLOB_DIR=/var/lib/rustmail/blobs \
  RUSTMAIL_MASTER_KEY_FILE=/var/lib/rustmail-keys/rustmail-master.key \
  /opt/rustmail/bin/rustmail backup create --out /var/lib/rustmail/rustmail-$(date +%F).obk
```

`rustmail-cli backup create` is the same command; it runs locally against the database and blobs, not through the API.

- `--no-blobs` backs up only the database and the manifest.
- Drive blobs stored in S3/R2 are not copied: they stay in the bucket, already encrypted, and the manifest lists their keys. To protect them against deletion, enable versioning or object retention on the bucket.
- `pg_dump` must have a major version **equal to or newer than** the PostgreSQL server. RustMail looks for it in `RUSTMAIL_PG_BIN_DIR`, then in `PATH`, then in `/usr/lib/postgresql/*/bin` and the Homebrew directories. The Docker image ships the PostgreSQL 19 client; with systemd, install the client package that matches your server (for example `postgresql-client-19`). The database password is passed to `pg_dump` through `PGPASSWORD`, never on the command line.

**Scheduled backups** (**Admin → Encryption at rest → Encrypted backups**): every N hours (24 by default) RustMail takes a backup in the same format and uploads it under `backups/` to the S3/R2 storage configured in **Admin → Storage**, keeping the last N (7 by default); older ones are deleted from the bucket. **Back up now** starts one immediately. The result of the last run is shown on the same page.

### Restoring an encrypted backup

With the RustMail server stopped:

```sh
cd /opt/rustmail/deploy
docker compose cp backups/rustmail-YYYY-MM-DD.obk rustmail:/data/
docker compose stop rustmail
docker compose run --rm rustmail rustmail backup restore --in /data/rustmail-YYYY-MM-DD.obk --force
docker compose start rustmail
```

- The dump is restored into the database in `RUSTMAIL_DATABASE_URL` with `pg_restore --clean --if-exists --no-owner --no-privileges --single-transaction`, and the blobs into `RUSTMAIL_BLOB_DIR`. `pg_restore` follows the same version rule as `pg_dump`.
- Without `--force`, the restore refuses to run if the target database already contains RustMail's schema. An installation that has started at least once has it, so restoring over it needs `--force`. To restore onto a new server, create an empty database and restore before the first start.
- The backup is decrypted with the configured master key. If you rotated the key after taking the backup, pass the old one with `--key-file FILE`. The restored database is the one from back then and starts **with that old key**; rotate again with `rustmail keys rotate` if you want to move to the new one.
- Backups made by older versions of RustMail that used SQLite cannot be restored by this version.

## Plain PostgreSQL dumps

You can also back up the database with the standard PostgreSQL tools. With Docker:

```sh
cd /opt/rustmail/deploy
mkdir -p backups
docker compose exec -T postgres pg_dump -U rustmail -Fc rustmail > backups/rustmail-$(date +%F).pgdump
```

With systemd, run `pg_dump -Fc` against your server in the same way.

A plain dump is **not encrypted**: it contains the text and metadata of every message. Encrypt it before it leaves the server, for example `gpg --symmetric --cipher-algo AES256 backups/rustmail-$(date +%F).pgdump`. It also contains only the database: back up the blobs (the `rustmail_rustmail-data` volume or `/var/lib/rustmail/blobs`) as well, and, separately, the master key.

Take the database dump **first and the blobs afterwards**. RustMail writes each blob to disk before recording it in the database, so every blob the dump refers to will be in the copy of `blobs/`.

To restore, stop RustMail, restore the dump into the database (for example `pg_restore --clean --if-exists --no-owner -d rustmail`), put the blobs back in place with the right owner (UID 10001 in Docker, `rustmail` with systemd) and start RustMail with the same master key.

### Automating it

Schedule whichever method you use with `cron` or a systemd timer and copy the result to another place (another provider, object storage). For example, every night at 3:00:

```sh
# /etc/cron.d/rustmail-backup
0 3 * * * root /opt/rustmail/deploy/backup.sh >> /var/log/rustmail-backup.log 2>&1
```

(`backup.sh` is your own script with the steps above; `gpg --batch --passphrase-file` encrypts without an interactive prompt.)

Test a restore on another machine from time to time: a backup that has never been restored is not a backup.

## Upgrading

```sh
cd /opt/rustmail
# 1. Back up first (see above)
# 2. Get the new code and image, and restart (keeps deploy/.env, your answers and the data)
git pull
bash deploy/install.sh
# …or by hand:
cd deploy
docker compose pull && docker compose up -d   # with profiles: docker compose --profile turn up -d
#                                             # (`up -d --build` if you compile the image yourself)
docker image prune -f             # optional: frees old images
docker compose logs -f rustmail
```

- Database **migrations** are embedded in the binary and run automatically at startup. They only go forward: to return to an earlier version, restore the backup you took before upgrading.
- When it receives the stop signal, RustMail finishes the jobs in progress before exiting (up to 30 seconds); senders retry mail that arrives during the restart.
- Calls in progress are cut and participants have to rejoin.
- Read the release notes before upgrading.

Without Docker: `git pull`, `cargo build --release`, `(cd web && npm ci && npm run build)`, copy `target/release/rustmail` to `/opt/rustmail/bin/` and `web/dist` to `/opt/rustmail/web/dist`, and run `sudo systemctl restart rustmail`. The full steps are in [Installation](installation.md).

### Upgrading PostgreSQL

RustMail supports PostgreSQL 16 and later (19 is recommended). Minor PostgreSQL updates (for example 19.1 to 19.2) only need a new image or package and a restart. A **major** upgrade changes the on-disk format, so the data directory can't simply be reused by the new version: follow the standard PostgreSQL procedure, either a dump and restore (`pg_dump`/`pg_restore`) into a cluster of the new version or `pg_upgrade`. Take a backup first. With Docker, the dump-and-restore route means dumping from the old `postgres` service, switching the image to the new version with an empty `postgres-data` volume, and restoring into it.

## Disk space

RustMail never deletes the files in `blobs/`, not even when messages are deleted forever or an account is removed, and it doesn't purge finished jobs from the queue. Watch the disk (`du -sh /var/lib/docker/volumes/rustmail_rustmail-data /var/lib/docker/volumes/rustmail_postgres-data`) and plan for growth. Cleanup is on the [Roadmap](roadmap.md).
