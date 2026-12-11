#!/usr/bin/env bash
# =============================================================================
# RustMail — instalador para un VPS nuevo (Ubuntu 22.04+ / Debian 12+), como root.
#
#   git clone <URL-del-repositorio> /opt/rustmail
#   cd /opt/rustmail && sudo bash deploy/install.sh
#
# O en una sola línea (RUSTMAIL_INSTALL_URL = donde publiques este script, p. ej. la URL «raw» del
# repositorio; el script clona el repositorio en /opt/rustmail si hace falta, ver RUSTMAIL_REPO_URL):
#   curl -fsSL "$RUSTMAIL_INSTALL_URL" | sudo bash
#
# Es idempotente: puedes ejecutarlo varias veces. Nunca borra datos ni sobrescribe un
# deploy/.env existente (como mucho rellena TURN_PASSWORD si está vacía y pediste TURN).
#
# Sin preguntas (p. ej. desde cloud-init), define las variables antes de ejecutarlo:
#   RUSTMAIL_DOMAIN=correo.empresa.com      nombre de la interfaz web (obligatorio)
#   RUSTMAIL_MAIL_HOSTNAME=mail.empresa.com nombre del servidor de correo (MX / HELO)
#   RUSTMAIL_INBOUND=smtp|cloudflare        cómo llega el correo de Internet (por defecto smtp)
#   RUSTMAIL_TURN=si|no                     activar coturn (por defecto no)
#   RUSTMAIL_ROLE=full|relay                RustMail completa (por defecto) o servidor de envío dedicado
#   RUSTMAIL_SEND=ses|cloudflare|zeptomail|smtp|direct   cómo sale el correo (por defecto ses)
#     ses:        RUSTMAIL_SES_REGION (eu-west-1), RUSTMAIL_SMTP_USER, RUSTMAIL_SMTP_PASSWORD
#     cloudflare: RUSTMAIL_SMTP_PASSWORD (token de la API)
#     zeptomail:  RUSTMAIL_SMTP_PASSWORD (token SMTP)
#     smtp:       RUSTMAIL_SMTP_HOST, RUSTMAIL_SMTP_PORT (465 o 587), RUSTMAIL_SMTP_USER, RUSTMAIL_SMTP_PASSWORD
#                 (sin credenciales se configura después en Administración → Envío y recepción)
#     direct:     sin credenciales; el instalador comprueba puerto 25, PTR, listas negras y DNS
#   RUSTMAIL_RELAY_USER / RUSTMAIL_RELAY_PASSWORD / RUSTMAIL_RELAY_DOMAINS
#                                         rol relay: credencial inicial para las otras RustMail
#                                         (la contraseña se genera si no la das)
#   RUSTMAIL_REPO_URL=<url git>             para la instalación en una línea (clonar el repositorio)
#   RUSTMAIL_DRY_RUN=1                      ensayo: pregunta/valida y escribe el .env en un directorio
#                                         temporal (RUSTMAIL_DRY_RUN_DIR) sin instalar ni arrancar nada
#   RUSTMAIL_NONINTERACTIVE=1               no preguntar nada
#   RUSTMAIL_SKIP_OS_CHECK=1                intentar igualmente en otra distribución
# =============================================================================
set -euo pipefail

# Compatibilidad: antes de llamarse RustMail, las variables eran ORBITA_* (y MAILCORE_*). Si solo
# está definido el nombre antiguo, se usa como RUSTMAIL_* y se avisa una vez.
while IFS= read -r _old; do
  _new="RUSTMAIL_${_old#*_}"
  if [[ -z "${!_new+x}" ]]; then
    export "$_new=${!_old}"
    printf '  ! variable obsoleta %s, usa %s\n' "$_old" "$_new" >&2
  fi
done < <(compgen -e | grep -E '^(ORBITA|MAILCORE)_' || true)
unset _old _new

# ---------- utilidades ----------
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

# Instalación en una línea (curl … | sudo bash): el script llega por la entrada estándar, sin el
# repositorio al lado. Se clona en /opt/rustmail (o se actualiza) y se ejecuta la copia de allí.
if [[ ! -f "${BASH_SOURCE[0]:-}" || "$(basename "${BASH_SOURCE[0]:-x}")" != "install.sh" ]]; then
  target="${RUSTMAIL_DIR:-/opt/rustmail}"
  if [[ ! -f "$target/deploy/install.sh" ]]; then
    [[ -n "${RUSTMAIL_REPO_URL:-}" ]] || die "instalación en una línea: define RUSTMAIL_REPO_URL (URL git del repositorio de RustMail), p. ej. curl -fsSL \"\$RUSTMAIL_INSTALL_URL\" | sudo RUSTMAIL_REPO_URL=<url> bash"
    command -v git >/dev/null 2>&1 || { apt-get update -qq && apt-get install -y -qq git; }
    git clone --depth 1 "$RUSTMAIL_REPO_URL" "$target"
  fi
  # La entrada estándar era el propio script: las preguntas leen del terminal si lo hay.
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

# ask VAR "Pregunta" "valor por defecto"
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

# Lee KEY de deploy/.env (sin comillas envolventes). Vacío si no existe.
env_get() {
  local line
  line="$(grep -E "^$1=" "$ENV_FILE" 2>/dev/null | tail -n 1 || true)"
  # deploy/.env de una instalación anterior al cambio de nombre: ORBITA_X / MAILCORE_X.
  if [[ -z "$line" && "$1" == RUSTMAIL_* ]]; then
    line="$(grep -E "^(ORBITA|MAILCORE)_${1#RUSTMAIL_}=" "$ENV_FILE" 2>/dev/null | tail -n 1 || true)"
  fi
  line="${line#*=}"
  line="${line#\'}"; line="${line%\'}"
  line="${line#\"}"; line="${line%\"}"
  printf '%s' "$line"
}

# Escribe KEY=VALOR en deploy/.env (sustituye la línea si existe, si no la añade).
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

# ¿Se puede abrir una conexión TCP? (sin herramientas extra)
tcp_open() {
  timeout 6 bash -c "exec 3<>/dev/tcp/$1/$2" 2>/dev/null
}

# Codifica para URL (usuario y clave dentro de RUSTMAIL_RELAY_URL).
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

# choose VAR "Pregunta" valor_por_defecto "valor|texto" ...  → menú numerado (acepta número o valor)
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
    read -r -p "Elige [${def}]: " answer || true
    if [[ "$answer" =~ ^[0-9]+$ && "$answer" -ge 1 && "$answer" -le $# ]]; then
      opt="${*:answer:1}"
      answer="${opt%%|*}"
    fi
  fi
  printf -v "$var" '%s' "${answer:-$def}"
}

# Lee un secreto sin mostrarlo.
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

# ---------- 1. comprobaciones previas ----------
info "Comprobando el sistema"
if [[ "$DRY_RUN" == "1" ]]; then
  warn "MODO ENSAYO (RUSTMAIL_DRY_RUN=1): no se instala ni se arranca nada; el .env va a $ENV_FILE"
fi
[[ "$DRY_RUN" == "1" || "$(id -u)" -eq 0 ]] || die "ejecuta este script como root (sudo bash deploy/install.sh)."
[[ -f "$REPO_DIR/Dockerfile" && -f "$DEPLOY_DIR/docker-compose.yml" ]] \
  || die "no encuentro Dockerfile ni deploy/docker-compose.yml. Ejecuta el script desde el repositorio clonado."

if [[ "$DRY_RUN" == "1" && ! -r /etc/os-release ]]; then
  ID=ubuntu; VERSION_ID=24.04; PRETTY_NAME="(ensayo)"
else
  [[ -r /etc/os-release ]] || die "no puedo leer /etc/os-release."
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
  ok "Sistema: ${PRETTY_NAME:-$OS_ID $OS_VER}"
elif [[ "${RUSTMAIL_SKIP_OS_CHECK:-0}" == "1" ]]; then
  warn "Sistema no probado (${PRETTY_NAME:-$OS_ID $OS_VER}); continúo porque RUSTMAIL_SKIP_OS_CHECK=1."
else
  die "sistema no compatible (${PRETTY_NAME:-$OS_ID $OS_VER}). Se necesita Ubuntu 22.04+ o Debian 12+. Para intentarlo igualmente: RUSTMAIL_SKIP_OS_CHECK=1"
fi

ARCH="$(dpkg --print-architecture 2>/dev/null || echo amd64)"
case "$ARCH" in
  amd64|arm64) ok "Arquitectura: $ARCH" ;;
  *) warn "Arquitectura $ARCH no probada; la compilación podría fallar." ;;
esac

mem_mb="$(awk '/MemTotal/ { print int($2 / 1024) }' /proc/meminfo 2>/dev/null || echo 4096)"
if [[ "$mem_mb" -lt 1800 ]]; then
  warn "Este servidor tiene ${mem_mb} MiB de RAM. Compilar RustMail necesita ~2 GiB: si la compilación falla, añade swap (p. ej. fallocate -l 2G /swapfile && chmod 600 /swapfile && mkswap /swapfile && swapon /swapfile)."
fi

# ---------- 2. paquetes base y Docker ----------
if [[ "$DRY_RUN" == "1" ]]; then
  ok "(ensayo) Se instalarían ca-certificates, curl, gnupg, openssl y Docker Engine si faltan"
else
info "Instalando dependencias"
export DEBIAN_FRONTEND=noninteractive
need_pkgs=()
for p in ca-certificates curl gnupg openssl; do
  dpkg -s "$p" >/dev/null 2>&1 || need_pkgs+=("$p")
done
if [[ "${#need_pkgs[@]}" -gt 0 ]]; then
  apt-get update -qq
  apt-get install -y -qq "${need_pkgs[@]}"
fi
ok "Paquetes base listos"

if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then
  ok "Docker ya instalado ($(docker --version | cut -d, -f1))"
else
  info "Instalando Docker Engine desde el repositorio oficial de Docker"
  install -m 0755 -d /etc/apt/keyrings
  if [[ ! -s /etc/apt/keyrings/docker.asc ]]; then
    curl -fsSL "https://download.docker.com/linux/${OS_ID}/gpg" -o /etc/apt/keyrings/docker.asc
    chmod a+r /etc/apt/keyrings/docker.asc
  fi
  codename="${VERSION_CODENAME:-}"
  [[ -n "$codename" ]] || die "no puedo determinar la versión de la distribución (VERSION_CODENAME)."
  echo "deb [arch=${ARCH} signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/${OS_ID} ${codename} stable" \
    > /etc/apt/sources.list.d/docker.list
  apt-get update -qq
  apt-get install -y -qq docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin
  systemctl enable --now docker
  ok "Docker instalado"
fi
docker info >/dev/null 2>&1 || die "Docker está instalado pero no responde (systemctl status docker)."
fi

# ---------- 3. datos de la instalación ----------
info "Configuración"
# Si ya hay .env, tomamos de ahí los valores por defecto.
if [[ -f "$ENV_FILE" ]]; then
  : "${RUSTMAIL_DOMAIN:=$(env_get RUSTMAIL_DOMAIN)}"
  : "${RUSTMAIL_MAIL_HOSTNAME:=$(env_get RUSTMAIL_HOSTNAME)}"
  [[ "$RUSTMAIL_DOMAIN" == "correo.empresa.com" ]] && RUSTMAIL_DOMAIN=""
  [[ "$RUSTMAIL_MAIL_HOSTNAME" == "mail.empresa.com" ]] && RUSTMAIL_MAIL_HOSTNAME=""
fi

ask RUSTMAIL_DOMAIN "Dominio de la interfaz web (p. ej. correo.empresa.com)"
[[ -n "${RUSTMAIL_DOMAIN:-}" ]] || die "falta RUSTMAIL_DOMAIN."
valid_hostname "$RUSTMAIL_DOMAIN" || die "'$RUSTMAIL_DOMAIN' no parece un nombre de dominio válido."

base_domain="${RUSTMAIL_DOMAIN#*.}"
ask RUSTMAIL_MAIL_HOSTNAME "Nombre del servidor de correo (destino del MX)" "mail.${base_domain}"
valid_hostname "$RUSTMAIL_MAIL_HOSTNAME" || die "'$RUSTMAIL_MAIL_HOSTNAME' no parece un nombre de dominio válido."

ask RUSTMAIL_INBOUND "¿Cómo recibirás el correo? smtp (puerto 25 directo) o cloudflare (Email Routing)" "smtp"
case "$RUSTMAIL_INBOUND" in
  smtp|cloudflare) ;;
  *) die "RUSTMAIL_INBOUND debe ser 'smtp' o 'cloudflare'." ;;
esac

# Papel del servidor y cómo sale el correo.
: "${RUSTMAIL_ROLE:=$(env_get RUSTMAIL_ROLE)}"
choose RUSTMAIL_ROLE "¿Qué vas a instalar?" "full" \
  "full|RustMail completa — correo, calendario, documentos y reuniones para tu equipo" \
  "relay|Servidor de envío dedicado — solo entrega el correo saliente de otras instalaciones de RustMail"
case "$RUSTMAIL_ROLE" in
  full|relay) ;;
  *) die "RUSTMAIL_ROLE debe ser 'full' o 'relay'." ;;
esac

if [[ "$RUSTMAIL_ROLE" == "relay" ]]; then
  RUSTMAIL_SEND=direct
  ok "Un servidor de envío dedicado entrega directamente (puerto 25 de salida, PTR, SPF y DKIM)."
else
  : "${RUSTMAIL_SEND:=$(env_get RUSTMAIL_SEND)}"
  [[ "${RUSTMAIL_SEND:-}" == "smtp" && -z "$(env_get RUSTMAIL_RELAY_URL)" && -f "$ENV_FILE" ]] && RUSTMAIL_SEND=""
  choose RUSTMAIL_SEND "¿Cómo enviará el correo a Internet?" "ses" \
    "ses|Amazon SES (recomendado) — la mejor entregabilidad por muy poco dinero; hay que verificar el dominio y pedir salir del «sandbox»." \
    "cloudflare|Cloudflare Email Service — cómodo si tu DNS ya está en Cloudflare; servicio reciente y con límites de volumen." \
    "zeptomail|ZeptoMail — buena entregabilidad para correo transaccional; prepago por créditos." \
    "smtp|Otro servidor SMTP — cualquier proveedor o tu propio «Servidor RustMail» de envío; tú pones host y credenciales." \
    "direct|Desde este servidor (entrega directa) — sin terceros ni cuotas; exige puerto 25 abierto, DNS inverso (PTR) y calentar la IP."
fi
case "$RUSTMAIL_SEND" in
  ses|cloudflare|zeptomail|smtp|direct) ;;
  *) die "RUSTMAIL_SEND debe ser ses, cloudflare, zeptomail, smtp o direct." ;;
esac

relay_url=""
case "$RUSTMAIL_SEND" in
  ses)
    ask RUSTMAIL_SES_REGION "Región de Amazon SES" "eu-west-1"
    [[ "$RUSTMAIL_SES_REGION" =~ ^[a-z]{2}(-[a-z]+)+-[0-9]$ ]] || die "'$RUSTMAIL_SES_REGION' no parece una región de AWS (p. ej. eu-west-1)."
    RUSTMAIL_SMTP_HOST="email-smtp.${RUSTMAIL_SES_REGION}.amazonaws.com"; RUSTMAIL_SMTP_PORT=465
    ask RUSTMAIL_SMTP_USER "Usuario SMTP de SES (empieza por AKIA…; vacío = configurarlo luego en la web)"
    ;;
  cloudflare)
    RUSTMAIL_SMTP_HOST="smtp.mx.cloudflare.net"; RUSTMAIL_SMTP_PORT=465; RUSTMAIL_SMTP_USER="api_token"
    ;;
  zeptomail)
    RUSTMAIL_SMTP_HOST="smtp.zeptomail.com"; RUSTMAIL_SMTP_PORT=587; RUSTMAIL_SMTP_USER="emailapikey"
    ;;
  smtp)
    ask RUSTMAIL_SMTP_HOST "Servidor SMTP (p. ej. envio.empresa.com; vacío = configurarlo luego en la web)"
    if [[ -n "$RUSTMAIL_SMTP_HOST" ]]; then
      valid_hostname "$RUSTMAIL_SMTP_HOST" || die "'$RUSTMAIL_SMTP_HOST' no parece un nombre de servidor válido."
      ask RUSTMAIL_SMTP_PORT "Puerto (465 = TLS, 587 = STARTTLS)" "587"
      [[ "$RUSTMAIL_SMTP_PORT" =~ ^[0-9]+$ ]] || die "puerto no válido: $RUSTMAIL_SMTP_PORT"
      ask RUSTMAIL_SMTP_USER "Usuario SMTP"
    fi
    ;;
esac
if [[ "$RUSTMAIL_SEND" != "direct" && -n "${RUSTMAIL_SMTP_HOST:-}" && -n "${RUSTMAIL_SMTP_USER:-}" ]]; then
  case "$RUSTMAIL_SEND" in
    cloudflare) ask_secret RUSTMAIL_SMTP_PASSWORD "Token de la API de Cloudflare con permiso de envío (vacío = luego)" ;;
    zeptomail)  ask_secret RUSTMAIL_SMTP_PASSWORD "Token SMTP de ZeptoMail (vacío = luego)" ;;
    *)          ask_secret RUSTMAIL_SMTP_PASSWORD "Contraseña SMTP (no se muestra; vacío = luego)" ;;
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
  ask RUSTMAIL_RELAY_USER "Usuario para que otras RustMail envíen por este servidor" "rustmail"
  ask RUSTMAIL_RELAY_DOMAINS "Dominios remitentes permitidos, separados por comas (vacío = cualquiera)" "$base_domain"
  : "${RUSTMAIL_RELAY_PASSWORD:=$(env_get RUSTMAIL_SUBMISSION_PASSWORD)}"
  if [[ -z "${RUSTMAIL_RELAY_PASSWORD:-}" ]]; then
    RUSTMAIL_RELAY_PASSWORD="$(openssl rand -base64 24 | tr -d '/+=' | cut -c1-28)"
  fi
  [[ "${#RUSTMAIL_RELAY_PASSWORD}" -ge 16 ]] || die "RUSTMAIL_RELAY_PASSWORD debe tener al menos 16 caracteres."
  RUSTMAIL_TURN=no
fi

[[ "$RUSTMAIL_ROLE" == "relay" ]] || ask RUSTMAIL_TURN "¿Activar servidor TURN para reuniones (coturn)? si/no" "no"
case "$(printf '%s' "$RUSTMAIL_TURN" | tr '[:upper:]' '[:lower:]')" in
  si|sí|s|yes|y|1|true) RUSTMAIL_TURN=si ;;
  *) RUSTMAIL_TURN=no ;;
esac

ok "Web: https://$RUSTMAIL_DOMAIN · Correo: $RUSTMAIL_MAIL_HOSTNAME · Recepción: $RUSTMAIL_INBOUND · TURN: $RUSTMAIL_TURN"
ok "Papel: $([[ "$RUSTMAIL_ROLE" == "relay" ]] && echo "servidor de envío dedicado" || echo "RustMail completa") · Envío: $RUSTMAIL_SEND$([[ -n "$relay_url" ]] && echo " (credenciales guardadas)")"

# ---------- 4. deploy/.env ----------
if [[ -f "$ENV_FILE" ]]; then
  ok "deploy/.env ya existe: no lo sobrescribo (edítalo a mano si quieres cambiar algo)"
  current_domain="$(env_get RUSTMAIL_DOMAIN)"
  if [[ "$current_domain" != "$RUSTMAIL_DOMAIN" ]]; then
    warn "deploy/.env tiene RUSTMAIL_DOMAIN=$current_domain, distinto de $RUSTMAIL_DOMAIN. Se usará el de deploy/.env."
    RUSTMAIL_DOMAIN="$current_domain"
  fi
else
  [[ -f "$ENV_EXAMPLE" ]] || die "falta deploy/.env.example."
  install -m 600 "$ENV_EXAMPLE" "$ENV_FILE"
  env_set RUSTMAIL_DOMAIN "$RUSTMAIL_DOMAIN"
  env_set RUSTMAIL_BASE_URL "https://$RUSTMAIL_DOMAIN"
  env_set RUSTMAIL_HOSTNAME "$RUSTMAIL_MAIL_HOSTNAME"
  env_set TURN_DOMAIN "turn.${base_domain}"
  ok "Creado deploy/.env (permisos 600)"
fi
chmod 600 "$ENV_FILE"

# Envío: se escribe siempre el papel y el modo; las credenciales solo si no había ninguna.
env_set RUSTMAIL_ROLE "$RUSTMAIL_ROLE"
env_set RUSTMAIL_SEND "$RUSTMAIL_SEND"
if [[ -n "$relay_url" && -z "$(env_get RUSTMAIL_RELAY_URL)" ]]; then
  env_set RUSTMAIL_RELAY_URL "'${relay_url}'"
  ok "RUSTMAIL_RELAY_URL guardada en $ENV_FILE (permisos 600)"
fi
if [[ "$RUSTMAIL_ROLE" == "relay" ]]; then
  env_set RUSTMAIL_SUBMISSION_USER "$RUSTMAIL_RELAY_USER"
  env_set RUSTMAIL_SUBMISSION_PASSWORD "$RUSTMAIL_RELAY_PASSWORD"
  env_set RUSTMAIL_SUBMISSION_DOMAINS "${RUSTMAIL_RELAY_DOMAINS:-}"
  env_set RUSTMAIL_SUBMISSION_BIND "0.0.0.0"
fi
chmod 600 "$ENV_FILE"

if [[ "$RUSTMAIL_TURN" == "si" ]]; then
  turn_domain="$(env_get TURN_DOMAIN)"
  if [[ -z "$(env_get TURN_PASSWORD)" ]]; then
    turn_pass="$(openssl rand -hex 24)"
    env_set TURN_PASSWORD "$turn_pass"
    ok "Generada TURN_PASSWORD en deploy/.env"
    ice_now="$(env_get RUSTMAIL_ICE_SERVERS)"
    if [[ "$ice_now" == '[{"urls":["stun:stun.cloudflare.com:3478"]}]' || -z "$ice_now" ]]; then
      turn_user="$(env_get TURN_USER)"; turn_user="${turn_user:-rustmail}"
      ice="[{\"urls\":[\"stun:${turn_domain}:3478\"]},{\"urls\":[\"turn:${turn_domain}:3478?transport=udp\",\"turn:${turn_domain}:3478?transport=tcp\"],\"username\":\"${turn_user}\",\"credential\":\"${turn_pass}\"}]"
      env_set RUSTMAIL_ICE_SERVERS "'${ice}'"
      ok "RUSTMAIL_ICE_SERVERS apunta a turn:${turn_domain}:3478"
    fi
  fi
  # Detrás de NAT (IP privada en la interfaz) coturn necesita la IP pública.
  if [[ -z "$(env_get TURN_EXTERNAL_IP)" ]]; then
    local_ips="$(hostname -I 2>/dev/null || true)"
    pub_ip="$(curl -fsS --max-time 5 https://1.1.1.1/cdn-cgi/trace 2>/dev/null | awk -F= '/^ip=/{print $2}' || true)"
    if [[ -n "$pub_ip" && " $local_ips " != *" $pub_ip "* ]]; then
      env_set TURN_EXTERNAL_IP "$pub_ip"
      ok "El servidor está detrás de NAT: TURN_EXTERNAL_IP=$pub_ip"
    fi
  fi
fi

# ---------- 5. cortafuegos ----------
info "Cortafuegos"
if [[ "$DRY_RUN" == "1" ]]; then
  ok "(ensayo) Se abrirían 22, 80, 443$([[ "$RUSTMAIL_INBOUND" == "smtp" ]] && echo ", 25")$([[ "$RUSTMAIL_ROLE" == "relay" ]] && echo ", 587, 465") en ufw si está instalado"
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
    ok "Reglas añadidas a ufw (activo)"
  else
    warn "ufw está instalado pero inactivo. Reglas añadidas; actívalo con: ufw enable"
  fi
  warn "Docker publica sus puertos por su cuenta (iptables), así que ufw no los filtra. Usa también el cortafuegos de tu proveedor."
else
  warn "No hay ufw. Abre en el cortafuegos de tu proveedor: 22, 80, 443 (tcp) y 443 (udp)$([[ "$RUSTMAIL_INBOUND" == "smtp" ]] && echo ", 25 (tcp)")$([[ "$RUSTMAIL_ROLE" == "relay" ]] && echo ", 587 y 465 (tcp)")$([[ "$RUSTMAIL_TURN" == "si" ]] && echo ", 3478 (tcp/udp), 49160-49200 (udp)")."
fi

# ---------- 6. puerto 25 y DNS ----------
info "Comprobaciones de red"
vendor="$(cat /sys/class/dmi/id/sys_vendor 2>/dev/null || true) $(cat /sys/class/dmi/id/product_name 2>/dev/null || true)"
case "$vendor" in
  *Amazon*|*Microsoft*|*DigitalOcean*|*Hetzner*|*Vultr*)
    warn "Parece un servidor en ${vendor## }. Muchas nubes bloquean el puerto 25 por defecto; hay que pedir que lo desbloqueen (o recibir con Cloudflare Email Routing y enviar con un proveedor)." ;;
esac

outbound25=0
if [[ "$DRY_RUN" != "1" ]]; then
  # Servidores de correo de grandes buzones, solo para ver si el 25 saliente está abierto (se cierra sin enviar nada).
  for mx in outlook-com.olc.protection.outlook.com mx1.mail.icloud.com mta5.am0.yahoodns.net; do
    if tcp_open "$mx" 25; then outbound25=1; break; fi
  done
fi
if [[ "$outbound25" == "1" ]]; then
  ok "El puerto 25 saliente está abierto (señal de que tu proveedor no lo filtra)"
elif [[ "$RUSTMAIL_SEND" == "direct" ]]; then
  warn "El puerto 25 saliente parece BLOQUEADO: así NO se puede entregar directamente."
  warn "Pide a tu proveedor que lo abra (suele ser un formulario de soporte) o elige Amazon SES (RUSTMAIL_SEND=ses)."
else
  warn "El puerto 25 saliente parece bloqueado. No afecta al envío (RustMail envía por un relay en 465/587),"
  warn "pero suele indicar que el proveedor también filtra el 25 ENTRANTE."
fi
if [[ "$RUSTMAIL_INBOUND" == "smtp" ]]; then
  warn "Comprueba el 25 entrante desde OTRA máquina cuando esté arrancado: nc -vz $RUSTMAIL_MAIL_HOSTNAME 25"
  warn "RustMail aún no ofrece STARTTLS: los remitentes entregarán en texto plano. Si te importa, usa Cloudflare Email Routing."
fi

public_ip=""
[[ "$DRY_RUN" == "1" ]] || public_ip="$(curl -fsS --max-time 5 https://1.1.1.1/cdn-cgi/trace 2>/dev/null | awk -F= '/^ip=/{print $2}' || true)"
dns_ip="$(getent ahostsv4 "$RUSTMAIL_DOMAIN" 2>/dev/null | awk 'NR==1{print $1}' || true)"
if [[ -z "$dns_ip" ]]; then
  warn "$RUSTMAIL_DOMAIN aún no resuelve. Crea el registro A → ${public_ip:-IP_DEL_SERVIDOR}. Caddy reintentará el certificado solo."
elif [[ -n "$public_ip" && "$dns_ip" != "$public_ip" ]]; then
  warn "$RUSTMAIL_DOMAIN resuelve a $dns_ip, pero este servidor sale por $public_ip."
  warn "Si usas el proxy de Cloudflare (nube naranja) es normal; si no, corrige el registro A."
else
  ok "$RUSTMAIL_DOMAIN apunta a este servidor ($dns_ip)"
fi

# ---------- 7. compilar y arrancar ----------
if [[ "$DRY_RUN" == "1" ]]; then
  ok "(ensayo) Se ejecutaría: docker compose up -d --build"
  info "Resultado del ensayo: $ENV_FILE"
  grep -E '^(RUSTMAIL_|RUSTMAIL_HOSTNAME|RUSTMAIL_BASE_URL|RUSTMAIL_SUBMISSION_USER|RUSTMAIL_SUBMISSION_DOMAINS)' "$ENV_FILE" || true
  grep -qE '^RUSTMAIL_RELAY_URL=.+' "$ENV_FILE" && echo "RUSTMAIL_RELAY_URL=(definida, no se muestra)"
  exit 0
fi
info "Compilando y arrancando RustMail (la primera vez tarda varios minutos)"
cd "$DEPLOY_DIR"
profiles=()
if [[ "$RUSTMAIL_TURN" == "si" ]]; then
  profiles+=(--profile turn)
fi
docker compose "${profiles[@]}" up -d --build
ok "Contenedores arrancados"

info "Esperando a que RustMail responda"
cid="$(docker compose ps -q rustmail)"
health=""
for _ in $(seq 1 60); do
  health="$(docker inspect --format '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' "$cid" 2>/dev/null || true)"
  [[ "$health" == "healthy" ]] && break
  sleep 3
done
if [[ "$health" == "healthy" ]]; then
  ok "RustMail está en marcha"
else
  warn "RustMail aún no está 'healthy' (estado: ${health:-desconocido}). Revisa: cd $DEPLOY_DIR && docker compose logs -f rustmail"
fi

# ---------- 8. siguientes pasos ----------
mail_domain="${RUSTMAIL_MAIL_HOSTNAME#*.}"

# Entrega directa: «¿Puede este servidor enviar correo?» con los registros DNS exactos.
if [[ "$RUSTMAIL_SEND" == "direct" && "$health" == "healthy" ]]; then
  info "¿Puede este servidor enviar correo?"
  check_args=(--hostname "$RUSTMAIL_MAIL_HOSTNAME")
  if [[ "$RUSTMAIL_ROLE" == "relay" ]]; then
    IFS=', ' read -r -a relay_domains <<< "${RUSTMAIL_RELAY_DOMAINS:-}"
    for d in "${relay_domains[@]}"; do [[ -n "$d" ]] && check_args+=(--domain "$d"); done
  else
    check_args+=(--domain "$mail_domain")
    [[ "$RUSTMAIL_INBOUND" == "smtp" ]] && check_args+=(--mx)
  fi
  docker compose exec -T rustmail rustmail direct-check "${check_args[@]}" \
    || warn "No se pudieron hacer las comprobaciones; repítelas en la web: Administración → Envío → Comprobar."
  warn "Si el puerto 25 está bloqueado o falta el PTR, el correo acabará en spam o rechazado. Arréglalo antes de enviar."
  warn "La IP se «calienta» poco a poco (empieza con unas decenas de mensajes al día; ver docs/envio-de-correo.md)."
fi
cat <<EOF

${C_B}Siguientes pasos${C_0}

 1. DNS (en el proveedor de tu dominio):
      A     ${RUSTMAIL_DOMAIN}        → ${public_ip:-IP_DEL_SERVIDOR}
EOF
if [[ "$RUSTMAIL_INBOUND" == "smtp" ]]; then
  cat <<EOF
      A     ${RUSTMAIL_MAIL_HOSTNAME}  → ${public_ip:-IP_DEL_SERVIDOR}
      MX    ${mail_domain}          → ${RUSTMAIL_MAIL_HOSTNAME} (prioridad 10)
      PTR   ${public_ip:-IP}  → ${RUSTMAIL_MAIL_HOSTNAME}   (se configura en el panel del proveedor del VPS)
EOF
else
  cat <<EOF
      MX    los pone Cloudflare al activar Email Routing (ver deploy/cloudflare/README.md)
EOF
fi
if [[ "$RUSTMAIL_TURN" == "si" ]]; then
  cat <<EOF
      A     $(env_get TURN_DOMAIN)  → ${public_ip:-IP_DEL_SERVIDOR}   (sin proxy de Cloudflare)
EOF
fi
cat <<EOF
$(if [[ "$RUSTMAIL_SEND" == "direct" ]]; then
    echo "    SPF (con ip4:${public_ip:-IP}), DKIM (selector rustmail…) y DMARC: los registros exactos están arriba"
    echo "    y en Administración → Dominios. El PTR se pide al proveedor del VPS, no en tu DNS."
  else
    echo "    SPF, DKIM y DMARC dependen del proveedor de envío: ver docs/envio-de-correo.md."
  fi)

 2. Abre https://${RUSTMAIL_DOMAIN}/setup y crea el dominio y la cuenta de administrador.

 3. Administración → Envío y recepción:
EOF
case "$RUSTMAIL_SEND" in
  direct) echo "      - Envío directo activado: revisa límites, calentamiento y la cola en Administración → Envío." ;;
  *) if [[ -n "$relay_url" || -n "$(env_get RUSTMAIL_RELAY_URL)" ]]; then
       echo "      - El servidor de envío ya está configurado; pruébalo con «Probar» y verifica tu dominio en el proveedor."
     else
       echo "      - Configura el servidor de envío (Amazon SES, Cloudflare, ZeptoMail…): sin él solo hay correo interno."
     fi ;;
esac
if [[ "$RUSTMAIL_ROLE" == "relay" ]]; then
  cat <<EOF

 ${C_B}Servidor de envío dedicado${C_0}: en cada RustMail que vaya a usarlo, Administración → Envío y recepción →
    «Servidor RustMail propio» con:
      Servidor:   ${RUSTMAIL_MAIL_HOSTNAME}   Puerto: 587 (STARTTLS) o 465 (TLS)
      Usuario:    ${RUSTMAIL_RELAY_USER}
      Contraseña: la de RUSTMAIL_SUBMISSION_PASSWORD en $ENV_FILE
    Crea más credenciales (una por instalación) en Administración → Envío → Credenciales.
EOF
fi
if [[ "$RUSTMAIL_INBOUND" == "cloudflare" ]]; then
  cat <<EOF
      - Elige "Cloudflare" como recepción y sigue deploy/cloudflare/README.md para el Worker.
EOF
fi
cat <<EOF

 4. Administración → Dominios → DNS comprueba en vivo que todos los registros están bien.

 5. Copias de seguridad: docs/DEPLOY.md, sección «Copias de seguridad».

Comandos útiles (desde $DEPLOY_DIR):
  docker compose logs -f rustmail        ver registros
  docker compose ps                    estado
  git pull && docker compose up -d --build   actualizar

EOF
