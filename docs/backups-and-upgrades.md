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

**Scheduled backups** (**Admin → Encryption at rest → Encrypted backups**): every N hours (24 by default) RustMail takes a backup in the same format and stores it at the chosen **destination**, keeping the last N (7 by default) and deleting older ones there. **Back up now** starts one immediately. The result of the last run is shown on the same page.

| Destination | Where | Setup |
| --- | --- | --- |
| S3/R2 storage | Under `backups/` in the bucket configured in **Admin → Storage**. | Configure the bucket first. |
| Local directory | Files named `rustmail-backup-YYYYMMDD-HHMMSS-xxxxxx.obk` in `RUSTMAIL_BACKUP_DIR`, written to a hidden temporary file and renamed when complete, with permissions `0600`. | Set `RUSTMAIL_BACKUP_DIR` on the server (the web app can't choose another path). |

The local directory is meant to be a disk you copy elsewhere (another disk, an NFS or SMB mount, a folder `rsync` or `restic` picks up): a backup on the same disk as the data doesn't survive losing that disk. In Docker, mount a volume or host path and point the variable at it:

```yaml
# deploy/docker-compose.yml → services.rustmail
    environment:
      RUSTMAIL_BACKUP_DIR: /backups
    volumes:
      - /srv/rustmail-backups:/backups
```

Retention only ever deletes files with that exact name pattern that RustMail itself created, never anything else in the directory.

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
- If you pinned the image to a version or digest (`image: …:0.1.0` or `…@sha256:…`), change it: `docker compose pull` keeps bringing the same one.

Without Docker: `git pull`, `cargo build --release`, `(cd web && npm ci && npm run build)`, copy `target/release/rustmail` to `/opt/rustmail/bin/` and `web/dist` to `/opt/rustmail/web/dist`, and run `sudo systemctl restart rustmail`. The full steps are in [Installation](installation.md).

### Updating from the web app

When there's a new version, **Admin → Overview** shows **Update now**. RustMail backs up the database, asks for the new version to be installed and restarts; the page reloads by itself when it's back. If the backup fails, nothing is installed.

A container can't replace itself, and RustMail has no access to Docker (that would give it the whole machine). Something outside has to do it:

- **Installed with `deploy/install.sh`**: the installer sets up `rustmail-update`, a small systemd service on the server. RustMail can only ask it to "update"; it always installs the image in `deploy/.env` (or the published one). If you installed before this existed, run `git pull && bash deploy/install.sh` once. It isn't set up if you build the image yourself. Log: `journalctl -u rustmail-update`.
- **Forja, Portainer or another panel**: in the panel, use the image `ghcr.io/vaxjc/rustmail:latest`, not a version or a digest, and turn on automatic deploys; copy its deploy address (webhook) and paste it in **Overview → Set up**. RustMail calls it with `POST` only when you press the button. In Portainer, the webhook has to pull the image again. The address is stored encrypted and isn't shown again.

The backup is `update-backups/before-update-<date>-<id>.obk` in the data volume (`/data`). The last three are kept. It holds the **database only**, encrypted with your master key: it's for going back after an update, not a replacement for your regular backups. There's no automatic way back: to return to the earlier version, set its image and [restore](#restoring-an-encrypted-backup) that file.

If the version hasn't changed after 15 minutes, the update counts as failed. The usual cause is an image pinned to a version.

### New version notice

RustMail never installs anything unless an administrator asks for it. Once a day the server asks GitHub which is the latest published release and, if it's newer than yours, **Admin → Overview** shows it with links to the release notes and to this page. **Check now** asks right away.

The request carries nothing about your server or its users, not even the version you run; GitHub only sees the server's IP address. Turn it off with the checkbox in **Overview**, or for good with `RUSTMAIL_UPDATE_CHECK=false`. Only releases count: changes in `main` that haven't been released yet, and the `edge` image, aren't announced.

### Upgrading PostgreSQL

RustMail supports PostgreSQL 16 and later (19 is recommended). Minor PostgreSQL updates (for example 19.1 to 19.2) only need a new image or package and a restart. A **major** upgrade changes the on-disk format, so the data directory can't simply be reused by the new version: follow the standard PostgreSQL procedure, either a dump and restore (`pg_dump`/`pg_restore`) into a cluster of the new version or `pg_upgrade`. Take a backup first. With Docker, the dump-and-restore route means dumping from the old `postgres` service, switching the image to the new version with an empty `postgres-data` volume, and restoring into it.

## Disk space

RustMail frees space on its own with a background **cleanup** that runs 10 minutes after starting and then every 6 hours (`RUSTMAIL_CLEANUP_INTERVAL_HOURS`). Each run deletes:

| What | When |
| --- | --- |
| Finished jobs (done, cancelled or failed) and finished direct delivery rows | Older than 30 days (`RUSTMAIL_JOB_RETENTION_DAYS`). |
| Expired sessions | Always. |
| Attachments uploaded in Compose that no draft and no pending job uses (never sent, or discarded with their draft) | Uploaded more than 7 days ago (`RUSTMAIL_UPLOAD_RETENTION_DAYS`). |
| Files in `blobs/raw`, `blobs/avatars` and `blobs/sigimg` nothing refers to anymore (messages deleted forever, deleted accounts, replaced photos, leftovers of interrupted writes) | Files older than 24 hours (`RUSTMAIL_BLOB_GRACE_HOURS`). |

A file is only deleted if, at that moment, no column of any table whose name contains `blob` or ends in `_key` holds its key and no pending or failed job mentions it, so new features are covered as long as they follow that naming. Drive files (`blobs/drive`) have their own sweeper. Only one cleanup runs at a time, also across several processes.

**Admin → Operations → Freeing space** shows the last runs (what each one deleted and how much space it freed) and has a **Free space now** button. `RUSTMAIL_CLEANUP=false` turns off the automatic runs (the button still works). Keep watching the disk (`du -sh /var/lib/docker/volumes/rustmail_rustmail-data /var/lib/docker/volumes/rustmail_postgres-data`): mail you keep still grows.
