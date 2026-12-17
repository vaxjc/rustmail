#!/usr/bin/env bash
# =============================================================================
# RustMail — installer for a fresh VPS (Ubuntu 22.04+ / Debian 12+), run as root.
#
#   curl -fsSL https://raw.githubusercontent.com/vaxjc/rustmail/main/deploy/install.sh | sudo bash
#
# (it clones the repository into /opt/rustmail and continues from there), or from a clone:
#   git clone https://github.com/vaxjc/rustmail.git /opt/rustmail
#   cd /opt/rustmail && sudo bash deploy/install.sh
#
# PostgreSQL, HTTPS (Caddy) and everything else run in Docker containers: nothing else to install.
#
# It is idempotent: you can run it several times. It never deletes data or overwrites an existing
# deploy/.env (at most it fills in TURN_PASSWORD if it is empty and you asked for TURN).
#
# Unattended (e.g. from cloud-init): set these variables before running it:
#   RUSTMAIL_DOMAIN=mail.example.com        host name of the web interface (required)
#   RUSTMAIL_MAIL_HOSTNAME=mx.example.com   host name of the mail server (MX / HELO)
#   RUSTMAIL_INBOUND=smtp|cloudflare        how mail arrives from the Internet (default smtp)
#   RUSTMAIL_WEB=direct|tunnel              cloudflare receiving only: tunnel = Cloudflare Tunnel, no public IP
#                                         needed (CLOUDFLARE_TUNNEL_TOKEN); direct = Caddy on 80/443 (default)
#   RUSTMAIL_TURN=yes|no                    enable coturn (default no; `si` is also accepted)
#   RUSTMAIL_ROLE=full|relay                full RustMail (default) or dedicated sending server
#   RUSTMAIL_SEND=ses|cloudflare|zeptomail|smtp|direct   how mail goes out (default ses)
#     ses:        RUSTMAIL_SES_REGION (eu-west-1), RUSTMAIL_SMTP_USER, RUSTMAIL_SMTP_PASSWORD
#     cloudflare: RUSTMAIL_SMTP_PASSWORD (API token)
#     zeptomail:  RUSTMAIL_SMTP_PASSWORD (SMTP token)
#     smtp:       RUSTMAIL_SMTP_HOST, RUSTMAIL_SMTP_PORT (465 or 587), RUSTMAIL_SMTP_USER, RUSTMAIL_SMTP_PASSWORD
#                 (without credentials, configure it later in Admin → Sending and receiving)
#     direct:     no credentials; the installer checks port 25, PTR, blocklists and DNS
#   RUSTMAIL_RELAY_USER / RUSTMAIL_RELAY_PASSWORD / RUSTMAIL_RELAY_DOMAINS
#                                         relay role: initial credential for the other RustMail servers
#                                         (the password is generated if you don't provide one)
#   RUSTMAIL_REPO_URL=<git url>             one-line install: repository to clone (default: the official one)
#   RUSTMAIL_IMAGE=<image>                  prebuilt image to use (default ghcr.io/vaxjc/rustmail:latest);
#   RUSTMAIL_BUILD=1                        build the image on this server instead (needs ~2 GiB of RAM)
#   RUSTMAIL_DRY_RUN=1                      dry run: asks/validates and writes .env to a temporary
#                                         directory (RUSTMAIL_DRY_RUN_DIR) without installing or starting anything
#   RUSTMAIL_NONINTERACTIVE=1               never ask anything
#   RUSTMAIL_SKIP_OS_CHECK=1                try anyway on another distribution
# =============================================================================
set -euo pipefail

# Compatibility: before the RustMail name, variables were ORBITA_* (and MAILCORE_*). If only the old
# name is set, it is used as RUSTMAIL_* with a one-time warning.
while IFS= read -r _old; do
  _new="RUSTMAIL_${_old#*_}"
  if [[ -z "${!_new+x}" ]]; then
    export "$_new=${!_old}"
    printf '  ! deprecated variable %s, use %s\n' "$_old" "$_new" >&2
  fi
done < <(compgen -e | grep -E '^(ORBITA|MAILCORE)_' || true)
unset _old _new

# ---------- helpers ----------
if [[ -t 1 ]]; then
  C_OK=$'\e[32m'; C_WARN=$'\e[33m'; C_ERR=$'\e[31m'; C_B=$'\e[1m'; C_0=$'\e[0m'
else
  C_OK=""; C_WARN=""; C_ERR=""; C_B=""; C_0=""
fi
info()  { printf '%s==>%s %s\n' "$C_B" "$C_0" "$*"; }
ok()    { printf '%s  ✓%s %s\n' "$C_OK" "$C_0" "$*"; }
warn()  { printf '%s  ! %s%s\n' "$C_WARN" "$*" "$C_0" >&2; }
die()   { printf '%sError:%s %s\n' "$C_ERR" "$C_0" "$*" >&2; exit 1; }

DRY_RUN="${RUSTMAIL_DRY_RUN:-0}"

# One-line install (curl … | sudo bash): the script arrives on standard input, without the
# repository next to it. The repository is cloned into /opt/rustmail and the copy there is run.
if [[ ! -f "${BASH_SOURCE[0]:-}" || "$(basename "${BASH_SOURCE[0]:-x}")" != "install.sh" ]]; then
  target="${RUSTMAIL_DIR:-/opt/rustmail}"
  command -v git >/dev/null 2>&1 || { apt-get update -qq && apt-get install -y -qq git; }
  if [[ ! -f "$target/deploy/install.sh" ]]; then
    git clone --depth 1 "${RUSTMAIL_REPO_URL:-https://github.com/vaxjc/rustmail.git}" "$target"
  elif [[ -d "$target/.git" ]]; then
    # Already installed: running the one-liner again updates the code (deploy/.env and data are untouched).
    git -C "$target" pull --ff-only || warn "Could not update $target (local changes?); continuing with the current version."
  fi
  # Standard input was the script itself: questions read from the terminal if there is one.
  if [[ -r /dev/tty ]]; then
    exec bash "$target/deploy/install.sh" < /dev/tty
  fi
  exec bash "$target/deploy/install.sh"
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
DEPLOY_DIR="$SCRIPT_DIR"
ENV_FILE="$DEPLOY_DIR/.env"
ENV_EXAMPLE="$DEPLOY_DIR/.env.example"
if [[ "$DRY_RUN" == "1" ]]; then
  RUSTMAIL_DRY_RUN_DIR="${RUSTMAIL_DRY_RUN_DIR:-$(mktemp -d)}"
  mkdir -p "$RUSTMAIL_DRY_RUN_DIR"
  ENV_FILE="$RUSTMAIL_DRY_RUN_DIR/.env"
fi

INTERACTIVE=1
if [[ "${RUSTMAIL_NONINTERACTIVE:-0}" == "1" || ! -t 0 ]]; then
  INTERACTIVE=0
fi

# ask VAR "Question" "default value"
ask() {
  local var="$1" prompt="$2" def="${3:-}" answer=""
  if [[ -n "${!var:-}" ]]; then
    return 0
  fi
  if [[ "$INTERACTIVE" == "1" ]]; then
    if [[ -n "$def" ]]; then
      read -r -p "$prompt [$def]: " answer || true
    else
      read -r -p "$prompt: " answer || true
    fi
  fi
  printf -v "$var" '%s' "${answer:-$def}"
}

valid_hostname() {
  [[ "$1" =~ ^([a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?\.)+[a-zA-Z]{2,63}$ ]]
}

# Reads KEY from deploy/.env (without surrounding quotes). Empty if missing.
env_get() {
  local line
  line="$(grep -E "^$1=" "$ENV_FILE" 2>/dev/null | tail -n 1 || true)"
  # deploy/.env from an installation that predates the rename: ORBITA_X / MAILCORE_X.
  if [[ -z "$line" && "$1" == RUSTMAIL_* ]]; then
    line="$(grep -E "^(ORBITA|MAILCORE)_${1#RUSTMAIL_}=" "$ENV_FILE" 2>/dev/null | tail -n 1 || true)"
  fi
  line="${line#*=}"
  line="${line#\'}"; line="${line%\'}"
  line="${line#\"}"; line="${line%\"}"
  printf '%s' "$line"
}

# Writes KEY=VALUE to deploy/.env (replaces the line if it exists, appends it otherwise).
env_set() {
  local key="$1" val="$2" tmp
  tmp="$(mktemp "$(dirname "$ENV_FILE")/.env.XXXXXX")"
  awk -v k="$key" -v v="$val" '
    BEGIN { done = 0 }
    index($0, k "=") == 1 { if (!done) print k "=" v; done = 1; next }
    { print }
    END { if (!done) print k "=" v }
  ' "$ENV_FILE" > "$tmp"
  chmod 600 "$tmp"
  mv "$tmp" "$ENV_FILE"
}

# Can a TCP connection be opened? (no extra tools needed)
tcp_open() {
  timeout 6 bash -c "exec 3<>/dev/tcp/$1/$2" 2>/dev/null
}

# URL-encodes a value (user and password inside RUSTMAIL_RELAY_URL).
urlencode() {
  local s="$1" out="" c i
  for (( i = 0; i < ${#s}; i++ )); do
    c="${s:i:1}"
    case "$c" in
      [a-zA-Z0-9.~_-]) out+="$c" ;;
      *) out+="$(printf '%%%02X' "'$c")" ;;
    esac
  done
  printf '%s' "$out"
}

# choose VAR "Question" default_value "value|text" ...  → numbered menu (accepts a number or a value)
choose() {
  local var="$1" prompt="$2" def="$3" answer="" i=1 opt
  shift 3
  if [[ -n "${!var:-}" ]]; then
    return 0
  fi
  if [[ "$INTERACTIVE" == "1" ]]; then
    printf '\n%s%s%s\n' "$C_B" "$prompt" "$C_0"
    for opt in "$@"; do
      printf '  %d) %s\n' "$i" "${opt#*|}"
      i=$((i + 1))
    done
    read -r -p "Choose [${def}]: " answer || true
    if [[ "$answer" =~ ^[0-9]+$ && "$answer" -ge 1 && "$answer" -le $# ]]; then
      opt="${*:answer:1}"
      answer="${opt%%|*}"
    fi
  fi
  printf -v "$var" '%s' "${answer:-$def}"
}

# Reads a secret without echoing it.
ask_secret() {
  local var="$1" prompt="$2" answer=""
  if [[ -n "${!var:-}" ]]; then
    return 0
  fi
  if [[ "$INTERACTIVE" == "1" ]]; then
    read -r -s -p "$prompt: " answer || true
    printf '\n'
  fi
  printf -v "$var" '%s' "$answer"
}

# ---------- 1. preflight checks ----------
info "Checking the system"
if [[ "$DRY_RUN" == "1" ]]; then
  warn "DRY RUN (RUSTMAIL_DRY_RUN=1): nothing is installed or started; .env goes to $ENV_FILE"
fi
[[ "$DRY_RUN" == "1" || "$(id -u)" -eq 0 ]] || die "run this script as root (sudo bash deploy/install.sh)."
[[ -f "$REPO_DIR/Dockerfile" && -f "$DEPLOY_DIR/docker-compose.yml" ]] \
  || die "Dockerfile or deploy/docker-compose.yml not found. Run the script from the cloned repository."

if [[ "$DRY_RUN" == "1" && ! -r /etc/os-release ]]; then
  ID=ubuntu; VERSION_ID=24.04; PRETTY_NAME="(dry run)"
else
  [[ -r /etc/os-release ]] || die "cannot read /etc/os-release."
  # shellcheck disable=SC1091
  . /etc/os-release
fi
OS_ID="${ID:-}"
OS_VER="${VERSION_ID:-0}"
os_ok=0
case "$OS_ID" in
  ubuntu) [[ "${OS_VER%%.*}" -ge 22 ]] && os_ok=1 ;;
  debian) [[ "${OS_VER%%.*}" -ge 12 ]] && os_ok=1 ;;
esac
if [[ "$os_ok" == "1" ]]; then
  ok "System: ${PRETTY_NAME:-$OS_ID $OS_VER}"
elif [[ "${RUSTMAIL_SKIP_OS_CHECK:-0}" == "1" ]]; then
  warn "Untested system (${PRETTY_NAME:-$OS_ID $OS_VER}); continuing because RUSTMAIL_SKIP_OS_CHECK=1."
else
  die "unsupported system (${PRETTY_NAME:-$OS_ID $OS_VER}). Ubuntu 22.04+ or Debian 12+ is required. To try anyway: RUSTMAIL_SKIP_OS_CHECK=1"
fi

ARCH="$(dpkg --print-architecture 2>/dev/null || echo amd64)"
case "$ARCH" in
  amd64|arm64) ok "Architecture: $ARCH" ;;
  *) warn "Architecture $ARCH is untested; the build might fail." ;;
esac

mem_mb="$(awk '/MemTotal/ { print int($2 / 1024) }' /proc/meminfo 2>/dev/null || echo 4096)"
if [[ "$mem_mb" -lt 900 ]]; then
  warn "This server has ${mem_mb} MiB of RAM; RustMail and PostgreSQL need about 1 GiB."
fi

# ---------- 2. base packages and Docker ----------
if [[ "$DRY_RUN" == "1" ]]; then
  ok "(dry run) Would install ca-certificates, curl, gnupg, openssl and Docker Engine if missing"
else
info "Installing dependencies"
export DEBIAN_FRONTEND=noninteractive
need_pkgs=()
for p in ca-certificates curl gnupg openssl; do
  dpkg -s "$p" >/dev/null 2>&1 || need_pkgs+=("$p")
done
if [[ "${#need_pkgs[@]}" -gt 0 ]]; then
  apt-get update -qq
  apt-get install -y -qq "${need_pkgs[@]}"
fi
ok "Base packages ready"

if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then
  ok "Docker already installed ($(docker --version | cut -d, -f1))"
else
  info "Installing Docker Engine from the official Docker repository"
  install -m 0755 -d /etc/apt/keyrings
  if [[ ! -s /etc/apt/keyrings/docker.asc ]]; then
    curl -fsSL "https://download.docker.com/linux/${OS_ID}/gpg" -o /etc/apt/keyrings/docker.asc
    chmod a+r /etc/apt/keyrings/docker.asc
  fi
  codename="${VERSION_CODENAME:-}"
  [[ -n "$codename" ]] || die "cannot determine the distribution release (VERSION_CODENAME)."
  echo "deb [arch=${ARCH} signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/${OS_ID} ${codename} stable" \
    > /etc/apt/sources.list.d/docker.list
  apt-get update -qq
  apt-get install -y -qq docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin
  systemctl enable --now docker
  ok "Docker installed"
fi
docker info >/dev/null 2>&1 || die "Docker is installed but not responding (systemctl status docker)."
fi

# ---------- 3. installation settings ----------
info "Configuration"
# If .env already exists, take the defaults from it.
if [[ -f "$ENV_FILE" ]]; then
  : "${RUSTMAIL_DOMAIN:=$(env_get RUSTMAIL_DOMAIN)}"
  : "${RUSTMAIL_MAIL_HOSTNAME:=$(env_get RUSTMAIL_HOSTNAME)}"
  # Placeholders from deploy/.env.example (current and older versions) count as unset.
  [[ "$RUSTMAIL_DOMAIN" == "mail.example.com" || "$RUSTMAIL_DOMAIN" == "correo.empresa.com" ]] && RUSTMAIL_DOMAIN=""
  [[ "$RUSTMAIL_MAIL_HOSTNAME" == "mx.example.com" || "$RUSTMAIL_MAIL_HOSTNAME" == "mail.empresa.com" ]] && RUSTMAIL_MAIL_HOSTNAME=""
fi

ask RUSTMAIL_DOMAIN "Web interface domain (e.g. mail.example.com)"
[[ -n "${RUSTMAIL_DOMAIN:-}" ]] || die "RUSTMAIL_DOMAIN is missing."
valid_hostname "$RUSTMAIL_DOMAIN" || die "'$RUSTMAIL_DOMAIN' does not look like a valid domain name."

base_domain="${RUSTMAIL_DOMAIN#*.}"
ask RUSTMAIL_MAIL_HOSTNAME "Mail server host name (MX target)" "mail.${base_domain}"
valid_hostname "$RUSTMAIL_MAIL_HOSTNAME" || die "'$RUSTMAIL_MAIL_HOSTNAME' does not look like a valid domain name."

# RustMail always runs on this server; this only decides how mail from the Internet reaches it.
: "${RUSTMAIL_INBOUND:=$(env_get RUSTMAIL_INBOUND)}"
choose RUSTMAIL_INBOUND "How will mail from the Internet reach this server?" "smtp" \
  "smtp|Directly (port 25) — simplest, any DNS provider; this server needs a public IP with inbound port 25 open." \
  "cloudflare|Through Cloudflare Email Routing — for providers that block port 25 (many clouds and home connections); the domain's DNS must be on Cloudflare."
case "$RUSTMAIL_INBOUND" in
  smtp|cloudflare) ;;
  *) die "RUSTMAIL_INBOUND must be 'smtp' or 'cloudflare'." ;;
esac

# With Cloudflare receiving, the server doesn't even need a public IP: Cloudflare Tunnel carries the web.
RUSTMAIL_WEB="${RUSTMAIL_WEB:-$(env_get RUSTMAIL_WEB)}"
if [[ "$RUSTMAIL_INBOUND" == "cloudflare" ]]; then
  choose RUSTMAIL_WEB "How will people reach the web interface?" "direct" \
    "direct|This server has a public IP — RustMail gets its HTTPS certificates itself (ports 80 and 443)." \
    "tunnel|Cloudflare Tunnel — no public IP or open ports (a server at home or behind NAT); you paste a tunnel token."
else
  RUSTMAIL_WEB=direct
fi
case "$RUSTMAIL_WEB" in
  direct) ;;
  tunnel)
    : "${CLOUDFLARE_TUNNEL_TOKEN:=$(env_get CLOUDFLARE_TUNNEL_TOKEN)}"
    if [[ -z "${CLOUDFLARE_TUNNEL_TOKEN:-}" && "$INTERACTIVE" == "1" ]]; then
      printf '  Create it in Cloudflare: Zero Trust → Networks → Tunnels → Create a tunnel (cloudflared),\n'
      printf '  then add a public hostname %s → http://rustmail:8080 and copy the token.\n' "$RUSTMAIL_DOMAIN"
    fi
    ask_secret CLOUDFLARE_TUNNEL_TOKEN "Tunnel token (hidden)"
    [[ -n "${CLOUDFLARE_TUNNEL_TOKEN:-}" ]] || die "Cloudflare Tunnel needs CLOUDFLARE_TUNNEL_TOKEN."
    ;;
  *) die "RUSTMAIL_WEB must be 'direct' or 'tunnel'." ;;
esac

# Server role and how mail goes out.
: "${RUSTMAIL_ROLE:=$(env_get RUSTMAIL_ROLE)}"
choose RUSTMAIL_ROLE "What are you installing?" "full" \
  "full|Full RustMail — mail, calendar, documents and meetings for your team" \
  "relay|Dedicated sending server — only delivers outgoing mail from other RustMail installations"
case "$RUSTMAIL_ROLE" in
  full|relay) ;;
  *) die "RUSTMAIL_ROLE must be 'full' or 'relay'." ;;
esac

if [[ "$RUSTMAIL_ROLE" == "relay" ]]; then
  RUSTMAIL_SEND=direct
  ok "A dedicated sending server delivers directly (outbound port 25, PTR, SPF and DKIM)."
else
  : "${RUSTMAIL_SEND:=$(env_get RUSTMAIL_SEND)}"
  [[ "${RUSTMAIL_SEND:-}" == "smtp" && -z "$(env_get RUSTMAIL_RELAY_URL)" && -f "$ENV_FILE" ]] && RUSTMAIL_SEND=""
  choose RUSTMAIL_SEND "How will mail be sent to the Internet?" "ses" \
    "ses|Amazon SES (recommended) — the best deliverability for very little money; you must verify the domain and request to leave the sandbox." \
    "cloudflare|Cloudflare Email Service — convenient if your DNS is already on Cloudflare; a newer service with volume limits." \
    "zeptomail|ZeptoMail — good deliverability for transactional mail; prepaid credits." \
    "smtp|Another SMTP server — any provider or your own RustMail sending server; you provide host and credentials." \
    "direct|From this server (direct delivery) — no third parties or quotas; requires open port 25, reverse DNS (PTR) and IP warm-up."
fi
case "$RUSTMAIL_SEND" in
  ses|cloudflare|zeptomail|smtp|direct) ;;
  *) die "RUSTMAIL_SEND must be ses, cloudflare, zeptomail, smtp or direct." ;;
esac

relay_url=""
case "$RUSTMAIL_SEND" in
  ses)
    ask RUSTMAIL_SES_REGION "Amazon SES region" "eu-west-1"
    [[ "$RUSTMAIL_SES_REGION" =~ ^[a-z]{2}(-[a-z]+)+-[0-9]$ ]] || die "'$RUSTMAIL_SES_REGION' does not look like an AWS region (e.g. eu-west-1)."
    RUSTMAIL_SMTP_HOST="email-smtp.${RUSTMAIL_SES_REGION}.amazonaws.com"; RUSTMAIL_SMTP_PORT=465
    ask RUSTMAIL_SMTP_USER "SES SMTP user (starts with AKIA…; empty = configure it later in the web interface)"
    ;;
  cloudflare)
    RUSTMAIL_SMTP_HOST="smtp.mx.cloudflare.net"; RUSTMAIL_SMTP_PORT=465; RUSTMAIL_SMTP_USER="api_token"
    ;;
  zeptomail)
    RUSTMAIL_SMTP_HOST="smtp.zeptomail.com"; RUSTMAIL_SMTP_PORT=587; RUSTMAIL_SMTP_USER="emailapikey"
    ;;
  smtp)
    ask RUSTMAIL_SMTP_HOST "SMTP server (e.g. smtp.example.com; empty = configure it later in the web interface)"
    if [[ -n "$RUSTMAIL_SMTP_HOST" ]]; then
      valid_hostname "$RUSTMAIL_SMTP_HOST" || die "'$RUSTMAIL_SMTP_HOST' does not look like a valid server name."
      ask RUSTMAIL_SMTP_PORT "Port (465 = TLS, 587 = STARTTLS)" "587"
      [[ "$RUSTMAIL_SMTP_PORT" =~ ^[0-9]+$ ]] || die "invalid port: $RUSTMAIL_SMTP_PORT"
      ask RUSTMAIL_SMTP_USER "SMTP user"
    fi
    ;;
esac
if [[ "$RUSTMAIL_SEND" != "direct" && -n "${RUSTMAIL_SMTP_HOST:-}" && -n "${RUSTMAIL_SMTP_USER:-}" ]]; then
  case "$RUSTMAIL_SEND" in
    cloudflare) ask_secret RUSTMAIL_SMTP_PASSWORD "Cloudflare API token with send permission (empty = later)" ;;
    zeptomail)  ask_secret RUSTMAIL_SMTP_PASSWORD "ZeptoMail SMTP token (empty = later)" ;;
    *)          ask_secret RUSTMAIL_SMTP_PASSWORD "SMTP password (hidden; empty = later)" ;;
  esac
  if [[ -n "${RUSTMAIL_SMTP_PASSWORD:-}" ]]; then
    if [[ "$RUSTMAIL_SMTP_PORT" == "465" ]]; then
      relay_url="smtps://$(urlencode "$RUSTMAIL_SMTP_USER"):$(urlencode "$RUSTMAIL_SMTP_PASSWORD")@${RUSTMAIL_SMTP_HOST}:465"
    else
      relay_url="smtp://$(urlencode "$RUSTMAIL_SMTP_USER"):$(urlencode "$RUSTMAIL_SMTP_PASSWORD")@${RUSTMAIL_SMTP_HOST}:${RUSTMAIL_SMTP_PORT}?tls=required"
    fi
  fi
fi

if [[ "$RUSTMAIL_ROLE" == "relay" ]]; then
  : "${RUSTMAIL_RELAY_USER:=$(env_get RUSTMAIL_SUBMISSION_USER)}"
  ask RUSTMAIL_RELAY_USER "User that other RustMail servers will send through this server with" "rustmail"
  ask RUSTMAIL_RELAY_DOMAINS "Allowed sender domains, comma-separated (empty = any)" "$base_domain"
  : "${RUSTMAIL_RELAY_PASSWORD:=$(env_get RUSTMAIL_SUBMISSION_PASSWORD)}"
  if [[ -z "${RUSTMAIL_RELAY_PASSWORD:-}" ]]; then
    RUSTMAIL_RELAY_PASSWORD="$(openssl rand -base64 24 | tr -d '/+=' | cut -c1-28)"
  fi
  [[ "${#RUSTMAIL_RELAY_PASSWORD}" -ge 16 ]] || die "RUSTMAIL_RELAY_PASSWORD must be at least 16 characters long."
  RUSTMAIL_TURN=no
fi

[[ "$RUSTMAIL_ROLE" == "relay" ]] || ask RUSTMAIL_TURN "Enable a TURN server for meetings (coturn)? yes/no" "no"
case "$(printf '%s' "$RUSTMAIL_TURN" | tr '[:upper:]' '[:lower:]')" in
  si|sí|s|yes|y|1|true) RUSTMAIL_TURN=si ;;
  *) RUSTMAIL_TURN=no ;;
esac

ok "Web: https://$RUSTMAIL_DOMAIN$([[ "$RUSTMAIL_WEB" == "tunnel" ]] && echo " (Cloudflare Tunnel)") · Mail: $RUSTMAIL_MAIL_HOSTNAME · Receiving: $RUSTMAIL_INBOUND · TURN: $([[ "$RUSTMAIL_TURN" == "si" ]] && echo yes || echo no)"
ok "Role: $([[ "$RUSTMAIL_ROLE" == "relay" ]] && echo "dedicated sending server" || echo "full RustMail") · Sending: $RUSTMAIL_SEND$([[ -n "$relay_url" ]] && echo " (credentials saved)")"

# ---------- 4. deploy/.env ----------
if [[ -f "$ENV_FILE" ]]; then
  ok "deploy/.env already exists: not overwriting it (edit it by hand to change anything)"
  current_domain="$(env_get RUSTMAIL_DOMAIN)"
  if [[ "$current_domain" != "$RUSTMAIL_DOMAIN" ]]; then
    warn "deploy/.env has RUSTMAIL_DOMAIN=$current_domain, which differs from $RUSTMAIL_DOMAIN. The value in deploy/.env will be used."
    RUSTMAIL_DOMAIN="$current_domain"
  fi
else
  [[ -f "$ENV_EXAMPLE" ]] || die "deploy/.env.example is missing."
  install -m 600 "$ENV_EXAMPLE" "$ENV_FILE"
  env_set RUSTMAIL_DOMAIN "$RUSTMAIL_DOMAIN"
  env_set RUSTMAIL_BASE_URL "https://$RUSTMAIL_DOMAIN"
  env_set RUSTMAIL_HOSTNAME "$RUSTMAIL_MAIL_HOSTNAME"
  env_set TURN_DOMAIN "turn.${base_domain}"
  ok "Created deploy/.env (mode 600)"
fi
chmod 600 "$ENV_FILE"

# Sending: role and mode are always written; credentials only if there were none.
env_set RUSTMAIL_INBOUND "$RUSTMAIL_INBOUND"
env_set RUSTMAIL_WEB "$RUSTMAIL_WEB"
[[ "$RUSTMAIL_WEB" == "tunnel" ]] && env_set CLOUDFLARE_TUNNEL_TOKEN "$CLOUDFLARE_TUNNEL_TOKEN"
env_set RUSTMAIL_ROLE "$RUSTMAIL_ROLE"
env_set RUSTMAIL_SEND "$RUSTMAIL_SEND"
[[ -n "${RUSTMAIL_IMAGE:-}" ]] && env_set RUSTMAIL_IMAGE "$RUSTMAIL_IMAGE"
if [[ -n "$relay_url" && -z "$(env_get RUSTMAIL_RELAY_URL)" ]]; then
  env_set RUSTMAIL_RELAY_URL "'${relay_url}'"
  ok "RUSTMAIL_RELAY_URL saved in $ENV_FILE (mode 600)"
fi
if [[ "$RUSTMAIL_ROLE" == "relay" ]]; then
  env_set RUSTMAIL_SUBMISSION_USER "$RUSTMAIL_RELAY_USER"
  env_set RUSTMAIL_SUBMISSION_PASSWORD "$RUSTMAIL_RELAY_PASSWORD"
  env_set RUSTMAIL_SUBMISSION_DOMAINS "${RUSTMAIL_RELAY_DOMAINS:-}"
  env_set RUSTMAIL_SUBMISSION_BIND "0.0.0.0"
fi
chmod 600 "$ENV_FILE"

# PostgreSQL password for the `postgres` service in docker-compose.yml (generated once, never overwritten).
if [[ -z "$(env_get POSTGRES_PASSWORD)" ]]; then
  env_set POSTGRES_PASSWORD "$(openssl rand -hex 24)"
  ok "Generated POSTGRES_PASSWORD in deploy/.env"
fi
chmod 600 "$ENV_FILE"

if [[ "$RUSTMAIL_TURN" == "si" ]]; then
  turn_domain="$(env_get TURN_DOMAIN)"
  if [[ -z "$(env_get TURN_PASSWORD)" ]]; then
    turn_pass="$(openssl rand -hex 24)"
    env_set TURN_PASSWORD "$turn_pass"
    ok "Generated TURN_PASSWORD in deploy/.env"
    ice_now="$(env_get RUSTMAIL_ICE_SERVERS)"
    if [[ "$ice_now" == '[{"urls":["stun:stun.cloudflare.com:3478"]}]' || -z "$ice_now" ]]; then
      turn_user="$(env_get TURN_USER)"; turn_user="${turn_user:-rustmail}"
      ice="[{\"urls\":[\"stun:${turn_domain}:3478\"]},{\"urls\":[\"turn:${turn_domain}:3478?transport=udp\",\"turn:${turn_domain}:3478?transport=tcp\"],\"username\":\"${turn_user}\",\"credential\":\"${turn_pass}\"}]"
      env_set RUSTMAIL_ICE_SERVERS "'${ice}'"
      ok "RUSTMAIL_ICE_SERVERS points to turn:${turn_domain}:3478"
    fi
  fi
  # Behind NAT (private IP on the interface) coturn needs the public IP.
  if [[ -z "$(env_get TURN_EXTERNAL_IP)" ]]; then
    local_ips="$(hostname -I 2>/dev/null || true)"
    pub_ip="$(curl -fsS --max-time 5 https://1.1.1.1/cdn-cgi/trace 2>/dev/null | awk -F= '/^ip=/{print $2}' || true)"
    if [[ -n "$pub_ip" && " $local_ips " != *" $pub_ip "* ]]; then
      env_set TURN_EXTERNAL_IP "$pub_ip"
      ok "The server is behind NAT: TURN_EXTERNAL_IP=$pub_ip"
    fi
  fi
fi

# ---------- 5. firewall ----------
info "Firewall"
if [[ "$DRY_RUN" == "1" ]]; then
  ok "(dry run) Would open 22, 80, 443$([[ "$RUSTMAIL_INBOUND" == "smtp" ]] && echo ", 25")$([[ "$RUSTMAIL_ROLE" == "relay" ]] && echo ", 587, 465") in ufw if it is installed"
elif command -v ufw >/dev/null 2>&1; then
  ufw allow 22/tcp >/dev/null
  ufw allow 80/tcp >/dev/null
  ufw allow 443/tcp >/dev/null
  ufw allow 443/udp >/dev/null
  if [[ "$RUSTMAIL_INBOUND" == "smtp" ]]; then
    ufw allow 25/tcp >/dev/null
  fi
  if [[ "$RUSTMAIL_ROLE" == "relay" ]]; then
    ufw allow 587/tcp >/dev/null
    ufw allow 465/tcp >/dev/null
  fi
  if [[ "$RUSTMAIL_TURN" == "si" ]]; then
    ufw allow 3478/tcp >/dev/null
    ufw allow 3478/udp >/dev/null
    ufw allow 49160:49200/udp >/dev/null
  fi
  if ufw status | grep -q "Status: active"; then
    ok "Rules added to ufw (active)"
  else
    warn "ufw is installed but inactive. Rules added; enable it with: ufw enable"
  fi
  warn "Docker publishes its ports on its own (iptables), so ufw does not filter them. Use your provider's firewall too."
else
  warn "No ufw found. Open these in your provider's firewall: 22, 80, 443 (tcp) and 443 (udp)$([[ "$RUSTMAIL_INBOUND" == "smtp" ]] && echo ", 25 (tcp)")$([[ "$RUSTMAIL_ROLE" == "relay" ]] && echo ", 587 and 465 (tcp)")$([[ "$RUSTMAIL_TURN" == "si" ]] && echo ", 3478 (tcp/udp), 49160-49200 (udp)")."
fi

# ---------- 6. port 25 and DNS ----------
info "Network checks"
vendor="$(cat /sys/class/dmi/id/sys_vendor 2>/dev/null || true) $(cat /sys/class/dmi/id/product_name 2>/dev/null || true)"
case "$vendor" in
  *Amazon*|*Microsoft*|*DigitalOcean*|*Hetzner*|*Vultr*)
    warn "This looks like a server on ${vendor## }. Many clouds block port 25 by default; you have to ask them to unblock it (or receive with Cloudflare Email Routing and send through a provider)." ;;
esac

outbound25=0
if [[ "$DRY_RUN" != "1" ]]; then
  # Large mailbox providers' mail servers, only to see whether outbound port 25 is open (closes without sending anything).
  for mx in outlook-com.olc.protection.outlook.com mx1.mail.icloud.com mta5.am0.yahoodns.net; do
    if tcp_open "$mx" 25; then outbound25=1; break; fi
  done
fi
if [[ "$outbound25" == "1" ]]; then
  ok "Outbound port 25 is open (a sign that your provider does not filter it)"
elif [[ "$RUSTMAIL_SEND" == "direct" ]]; then
  warn "Outbound port 25 seems BLOCKED: direct delivery will NOT work like this."
  warn "Ask your provider to open it (usually a support form) or choose Amazon SES (RUSTMAIL_SEND=ses)."
else
  warn "Outbound port 25 seems blocked. This does not affect sending (RustMail sends through a relay on 465/587),"
  warn "but it usually means the provider also filters INBOUND port 25."
fi
if [[ "$RUSTMAIL_INBOUND" == "smtp" ]]; then
  warn "Once it is running, check inbound port 25 from ANOTHER machine: nc -vz $RUSTMAIL_MAIL_HOSTNAME 25"
fi

public_ip=""
[[ "$DRY_RUN" == "1" ]] || public_ip="$(curl -fsS --max-time 5 https://1.1.1.1/cdn-cgi/trace 2>/dev/null | awk -F= '/^ip=/{print $2}' || true)"
dns_ip="$(getent ahostsv4 "$RUSTMAIL_DOMAIN" 2>/dev/null | awk 'NR==1{print $1}' || true)"
if [[ "$RUSTMAIL_WEB" == "tunnel" ]]; then
  ok "Web through Cloudflare Tunnel: Cloudflare creates the $RUSTMAIL_DOMAIN record when you add the public hostname"
elif [[ -z "$dns_ip" ]]; then
  warn "$RUSTMAIL_DOMAIN does not resolve yet. Create the A record → ${public_ip:-SERVER_IP}. Caddy will retry the certificate on its own."
elif [[ -n "$public_ip" && "$dns_ip" != "$public_ip" ]]; then
  warn "$RUSTMAIL_DOMAIN resolves to $dns_ip, but this server goes out through $public_ip."
  warn "That is normal if you use the Cloudflare proxy (orange cloud); otherwise, fix the A record."
else
  ok "$RUSTMAIL_DOMAIN points to this server ($dns_ip)"
fi

# ---------- 7. build and start ----------
if [[ "$DRY_RUN" == "1" ]]; then
  ok "(dry run) Would download the prebuilt image (or build it) and run: docker compose up -d"
  info "Dry run result: $ENV_FILE"
  grep -E '^(RUSTMAIL_|RUSTMAIL_HOSTNAME|RUSTMAIL_BASE_URL|RUSTMAIL_SUBMISSION_USER|RUSTMAIL_SUBMISSION_DOMAINS)' "$ENV_FILE" || true
  grep -qE '^RUSTMAIL_RELAY_URL=.+' "$ENV_FILE" && echo "RUSTMAIL_RELAY_URL=(set, not shown)"
  exit 0
fi
cd "$DEPLOY_DIR"
profiles=()
services=()
if [[ "$RUSTMAIL_TURN" == "si" ]]; then
  profiles+=(--profile turn)
fi
if [[ "$RUSTMAIL_WEB" == "tunnel" ]]; then
  # Cloudflare terminates HTTPS: Caddy isn't started (PostgreSQL starts as a dependency).
  profiles+=(--profile tunnel)
  services=(rustmail cloudflared)
  [[ "$RUSTMAIL_TURN" == "si" ]] && services+=(coturn)
fi
# Prebuilt image (a minute) unless RUSTMAIL_BUILD=1; if it can't be downloaded (no release for this
# version yet, no access to the registry…), the image is built here from the cloned code.
build_args=()
if [[ "${RUSTMAIL_BUILD:-0}" != "1" ]]; then
  info "Downloading RustMail and PostgreSQL"
  rm_image="${RUSTMAIL_IMAGE:-$(env_get RUSTMAIL_IMAGE)}"
  rm_image="${rm_image:-ghcr.io/vaxjc/rustmail:latest}"
  # Compose only warns when an image that can also be built is missing: check that it is there.
  if docker compose "${profiles[@]}" pull --quiet && docker image inspect "$rm_image" >/dev/null 2>&1; then
    ok "Images downloaded ($rm_image)"
  else
    warn "The prebuilt RustMail image could not be downloaded: building it on this server instead."
    build_args=(--build)
  fi
else
  build_args=(--build)
fi
if [[ ${#build_args[@]} -gt 0 ]]; then
  # Building (Rust + web interface) needs ~2 GiB of memory: add temporary swap on small servers.
  swap_mb="$(awk '/SwapTotal/ { print int($2 / 1024) }' /proc/meminfo 2>/dev/null || echo 0)"
  if [[ $((mem_mb + swap_mb)) -lt 2500 && ! -e /swapfile-rustmail ]]; then
    info "Adding 2 GiB of swap for the build (/swapfile-rustmail, removed afterwards)"
    if fallocate -l 2G /swapfile-rustmail 2>/dev/null && chmod 600 /swapfile-rustmail \
      && mkswap /swapfile-rustmail >/dev/null && swapon /swapfile-rustmail; then
      trap 'swapoff /swapfile-rustmail 2>/dev/null; rm -f /swapfile-rustmail' EXIT
    else
      rm -f /swapfile-rustmail
      warn "Could not add swap; if the build fails for lack of memory, use a server with 2 GiB of RAM."
    fi
  fi
  info "Building RustMail (the first time takes 10-20 minutes)"
fi
# "Update now" in Admin → Overview: RustMail can't touch Docker; it leaves a request in a directory and this
# service, outside the container, installs the published image (deploy/update.sh). Not when building here.
update_dir=/var/lib/rustmail-update
if [[ ${#build_args[@]} -eq 0 && -d /run/systemd/system ]]; then
  install -d -m 755 "$update_dir" "$update_dir/status"
  install -d -m 700 -o 10001 -g 10001 "$update_dir/request"
  cat > /etc/systemd/system/rustmail-update.service <<EOF_UNIT
[Unit]
Description=Install the latest RustMail (requested in Admin → Overview)
Wants=network-online.target
After=network-online.target docker.service

[Service]
Type=oneshot
ExecStart=/bin/bash "$DEPLOY_DIR/update.sh" $update_dir ${profiles[*]} -- ${services[*]}
EOF_UNIT
  cat > /etc/systemd/system/rustmail-update.path <<EOF_UNIT
[Unit]
Description=Wait for RustMail update requests

[Path]
PathExists=$update_dir/request/update

[Install]
WantedBy=multi-user.target
EOF_UNIT
  systemctl daemon-reload
  if systemctl enable --now --quiet rustmail-update.path; then
    env_set RUSTMAIL_UPDATE_REQUEST "$update_dir/request"
    env_set RUSTMAIL_UPDATE_STATUS "$update_dir/status"
    env_set RUSTMAIL_UPDATE_DIR /update
    ok "Updates from the web app ready (Admin → Overview)"
  else
    warn "Updates from the web app could not be set up; update by running this installer again."
  fi
elif [[ -n "$(env_get RUSTMAIL_UPDATE_DIR)" ]]; then
  systemctl disable --now --quiet rustmail-update.path 2>/dev/null || true
  env_set RUSTMAIL_UPDATE_DIR ""
fi
docker compose "${profiles[@]}" up -d "${build_args[@]}" "${services[@]}"
ok "Containers started (PostgreSQL included)"

info "Waiting for RustMail to respond"
cid="$(docker compose ps -q rustmail)"
health=""
for _ in $(seq 1 60); do
  health="$(docker inspect --format '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' "$cid" 2>/dev/null || true)"
  [[ "$health" == "healthy" ]] && break
  sleep 3
done
if [[ "$health" == "healthy" ]]; then
  ok "RustMail is running"
else
  warn "RustMail is not 'healthy' yet (status: ${health:-unknown}). Check: cd $DEPLOY_DIR && docker compose logs -f rustmail"
fi

# ---------- 8. next steps ----------
mail_domain="${RUSTMAIL_MAIL_HOSTNAME#*.}"

# Direct delivery: "Can this server send mail?" with the exact DNS records.
if [[ "$RUSTMAIL_SEND" == "direct" && "$health" == "healthy" ]]; then
  info "Can this server send mail?"
  check_args=(--hostname "$RUSTMAIL_MAIL_HOSTNAME")
  if [[ "$RUSTMAIL_ROLE" == "relay" ]]; then
    IFS=', ' read -r -a relay_domains <<< "${RUSTMAIL_RELAY_DOMAINS:-}"
    for d in "${relay_domains[@]}"; do [[ -n "$d" ]] && check_args+=(--domain "$d"); done
  else
    check_args+=(--domain "$mail_domain")
    [[ "$RUSTMAIL_INBOUND" == "smtp" ]] && check_args+=(--mx)
  fi
  docker compose exec -T rustmail rustmail direct-check "${check_args[@]}" \
    || warn "The checks could not be run; repeat them in the web interface: Admin → Sending mode → Check."
  warn "If port 25 is blocked or the PTR is missing, mail will end up in spam or be rejected. Fix it before sending."
  warn "Warm up the IP gradually (start with a few dozen messages a day; see docs/sending-mail.md)."
fi
cat <<EOF

${C_B}Next steps${C_0}

 1. DNS (at your domain's provider):
$(if [[ "$RUSTMAIL_WEB" == "tunnel" ]]; then
    echo "      ${RUSTMAIL_DOMAIN}: created by Cloudflare when you add the tunnel's public hostname"
    echo "        (Zero Trust → Networks → Tunnels → your tunnel → Public hostname → http://rustmail:8080)"
  else
    echo "      A     ${RUSTMAIL_DOMAIN}        → ${public_ip:-SERVER_IP}"
  fi)
EOF
if [[ "$RUSTMAIL_INBOUND" == "smtp" ]]; then
  cat <<EOF
      A     ${RUSTMAIL_MAIL_HOSTNAME}  → ${public_ip:-SERVER_IP}
      MX    ${mail_domain}          → ${RUSTMAIL_MAIL_HOSTNAME} (priority 10)
      PTR   ${public_ip:-IP}  → ${RUSTMAIL_MAIL_HOSTNAME}   (set in your VPS provider's control panel)
EOF
else
  cat <<EOF
      MX    added by Cloudflare when you enable Email Routing (see deploy/cloudflare/README.md)
EOF
fi
if [[ "$RUSTMAIL_TURN" == "si" ]]; then
  cat <<EOF
      A     $(env_get TURN_DOMAIN)  → ${public_ip:-SERVER_IP}   (not proxied by Cloudflare)
EOF
fi
cat <<EOF
$(if [[ "$RUSTMAIL_SEND" == "direct" ]]; then
    echo "    SPF (with ip4:${public_ip:-IP}), DKIM (selector rustmail…) and DMARC: the exact records are shown above"
    echo "    and in Admin → Domains. The PTR is requested from your VPS provider, not set in your DNS."
  else
    echo "    SPF, DKIM and DMARC depend on the sending provider: see docs/sending-mail.md."
  fi)

 2. Open https://${RUSTMAIL_DOMAIN}/setup and create the domain and the administrator account.

 3. Admin → Sending and receiving:
EOF
case "$RUSTMAIL_SEND" in
  direct) echo "      - Direct sending enabled: review limits, warm-up and the queue in Admin → Sending mode." ;;
  *) if [[ -n "$relay_url" || -n "$(env_get RUSTMAIL_RELAY_URL)" ]]; then
       echo "      - The sending server is already configured; try it with \"Test\" and verify your domain with the provider."
     else
       echo "      - Configure the sending server (Amazon SES, Cloudflare, ZeptoMail…): without it there is only internal mail."
     fi ;;
esac
if [[ "$RUSTMAIL_ROLE" == "relay" ]]; then
  cat <<EOF

 ${C_B}Dedicated sending server${C_0}: on each RustMail that will use it, Admin → Sending and receiving →
    "Your own RustMail server" with:
      Server:     ${RUSTMAIL_MAIL_HOSTNAME}   Port: 587 (STARTTLS) or 465 (TLS)
      User:       ${RUSTMAIL_RELAY_USER}
      Password:   the RUSTMAIL_SUBMISSION_PASSWORD value in $ENV_FILE
    Create more credentials (one per installation) in Admin → Sending mode → Credentials.
EOF
fi
if [[ "$RUSTMAIL_INBOUND" == "cloudflare" ]]; then
  cat <<EOF
      - Choose "Cloudflare" for receiving and follow deploy/cloudflare/README.md for the Worker.
EOF
fi
cat <<EOF

 4. Admin → Domains → DNS checks live that all records are correct.

 5. Backups: docs/DEPLOY.md, "Backups" section.

Useful commands (from $DEPLOY_DIR):
  docker compose logs -f rustmail        view logs
  docker compose ps                    status
  cd $REPO_DIR && git pull && bash deploy/install.sh   update (keeps your answers and data)

EOF
