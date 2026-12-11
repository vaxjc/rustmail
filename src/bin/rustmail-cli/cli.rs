//! Definición de la línea de comandos (clap derive) con ayuda en español.

use clap::{Args, CommandFactory, Parser, Subcommand};

const TOP_EXAMPLES: &str = "\
Ejemplos:
  rustmail-cli login --url https://correo.empresa.com
  rustmail-cli whoami
  rustmail-cli mail list --folder inbox --limit 10
  echo \"Hola\" | rustmail-cli mail send --to ana@empresa.com --subject \"Saludo\"
  rustmail-cli cal create --title \"Demo\" --start \"2026-12-11 10:00\" --duration 30m --meet
  rustmail-cli meet create --name \"Reunión de equipo\"
  rustmail-cli tasks add Revisar contrato --due \"2026-12-11 10:00\"
  rustmail-cli admin users list --json | jq '.users[].email'

Variables de entorno:
  RUSTMAIL_URL, RUSTMAIL_TOKEN   tienen prioridad sobre el archivo de configuración (útil en CI)

Códigos de salida: 0 bien · 1 error de la API · 2 uso incorrecto · 3 sin autenticar";

const MAIL_EXAMPLES: &str = "\
Ejemplos:
  rustmail-cli mail list
  rustmail-cli mail list --folder sent --query \"from:ana is:unread\" --limit 20
  rustmail-cli mail read thr_01jf3k...
  rustmail-cli mail send --to ana@empresa.com --cc bruno@empresa.com --subject \"Propuesta\" --text \"Te la adjunto.\"
  rustmail-cli mail send --to ana@empresa.com --subject \"Informe\" --file informe.txt
  generar-informe | rustmail-cli mail send --to equipo@empresa.com --subject \"Informe diario\"
  rustmail-cli mail counts";

const CAL_EXAMPLES: &str = "\
Ejemplos:
  rustmail-cli cal list
  rustmail-cli cal list --from 2026-12-01 --to 2026-12-31
  rustmail-cli cal create --title \"Demo con cliente\" --start \"2026-12-11 10:00\" --duration 45m \\
      --attendees ana@empresa.com,cliente@otra.com --meet
  rustmail-cli cal create --title \"Revisión\" --start 2026-12-11T15:00:00+01:00 --end \"2026-12-11 16:30\"
  rustmail-cli cal delete evt_01jf3k...";

const TASKS_EXAMPLES: &str = "\
Ejemplos:
  rustmail-cli tasks list
  rustmail-cli tasks list --list Trabajo --all
  rustmail-cli tasks add Enviar la propuesta --due \"2026-12-11 10:00\" --list Trabajo
  rustmail-cli tasks add Comprar pan --due mañana --starred
  rustmail-cli tasks done tsk_01jf3k...
  rustmail-cli tasks done tsk_01jf3k... --undo
  rustmail-cli tasks rm tsk_01jf3k...";

const MEET_EXAMPLES: &str = "\
Ejemplos:
  rustmail-cli meet list
  rustmail-cli meet create --name \"Atención a clientes\"
  rustmail-cli meet create --name \"Equipo\" --no-lobby
  rustmail-cli meet delete abc-defg-hij";

const ADMIN_EXAMPLES: &str = "\
Ejemplos:
  rustmail-cli admin overview
  rustmail-cli admin domains add empresa.com
  rustmail-cli admin domains dns empresa.com
  rustmail-cli admin domains catch-all empresa.com ana@empresa.com
  rustmail-cli admin users add bruno@empresa.com --name \"Bruno Díaz\"
  echo \"$CLAVE\" | rustmail-cli admin users add carla@empresa.com --name Carla --admin
  rustmail-cli admin users disable bruno@empresa.com
  rustmail-cli admin users delete bruno@empresa.com --yes
  rustmail-cli admin aliases add ventas@empresa.com --to ana@empresa.com,bruno@empresa.com
  rustmail-cli admin relay set --host smtp.resend.com --port 465 --security tls --user resend
  rustmail-cli admin relay test ana@otra.com
  rustmail-cli admin queue --retry job_01jf3k...";

#[derive(Parser, Debug)]
#[command(
    name = "rustmail-cli",
    version,
    about = "Cliente de línea de comandos de RustMail: correo, calendario, reuniones y administración.",
    after_help = TOP_EXAMPLES,
    disable_help_flag = true,
    disable_version_flag = true,
    disable_help_subcommand = true
)]
pub struct Cli {
    /// Imprime la respuesta JSON de la API tal cual (para jq), en lugar de tablas.
    #[arg(long, global = true, display_order = 900)]
    pub json: bool,

    /// Perfil del archivo de configuración, para varias instancias (por defecto: «default»).
    #[arg(long, global = true, display_order = 901, value_name = "NOMBRE", default_value = "default", hide_default_value = true)]
    pub profile: String,

    /// Muestra esta ayuda.
    #[arg(short = 'h', long = "help", global = true, display_order = 902, action = clap::ArgAction::Help)]
    help: Option<bool>,

    /// Muestra la versión.
    #[arg(short = 'V', long = "version", display_order = 903, action = clap::ArgAction::Version)]
    version: Option<bool>,

    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Subcommand, Debug)]
pub enum Cmd {
    /// Guarda la URL del servidor y una clave de API (la pide sin eco o la lee de la entrada estándar).
    Login(LoginArgs),
    /// Borra la clave guardada del perfil (no la revoca en el servidor).
    Logout,
    /// Muestra el usuario de la clave en uso.
    Whoami,
    /// Muestra la versión de rustmail.
    Version,
    /// Correo: listar, leer, enviar y contar no leídos.
    #[command(subcommand, after_help = MAIL_EXAMPLES)]
    Mail(MailCmd),
    /// Calendario: listar, crear y borrar eventos.
    #[command(subcommand, after_help = CAL_EXAMPLES)]
    Cal(CalCmd),
    /// Reuniones: salas de videollamada.
    #[command(subcommand, after_help = MEET_EXAMPLES)]
    Meet(MeetCmd),
    /// Tareas: listar, añadir, completar y borrar.
    #[command(subcommand, after_help = TASKS_EXAMPLES)]
    Tasks(TasksCmd),
    /// Drive: listar, subir, descargar, crear carpetas, compartir y borrar archivos.
    #[command(subcommand, after_help = crate::drive::DRIVE_EXAMPLES)]
    Drive(crate::drive::DriveCmd),
    /// Alias aleatorios para ocultar tu correo: crear, listar, activar y desactivar.
    #[command(subcommand, after_help = crate::alias::ALIAS_EXAMPLES)]
    Alias(crate::alias::AliasCmd),
    /// Administración del servidor (requiere una clave de alcance admin).
    #[command(subcommand, after_help = ADMIN_EXAMPLES)]
    Admin(AdminCmd),
    /// Clave maestra del cifrado en reposo (en el servidor, sin API): generar, ver estado y rotar.
    #[command(subcommand, after_help = crate::local::KEYS_EXAMPLES)]
    Keys(crate::local::KeysCmd),
    /// Base de datos del servidor: cifrarla entera con SQLCipher.
    #[command(subcommand, after_help = crate::local::KEYS_EXAMPLES)]
    Db(crate::local::DbCmd),
    /// Copias de seguridad cifradas del servidor: crear y restaurar.
    #[command(subcommand, after_help = crate::local::KEYS_EXAMPLES)]
    Backup(crate::local::BackupCmd),
}

#[derive(Args, Debug)]
pub struct LoginArgs {
    /// URL del servidor, p. ej. https://correo.empresa.com (http:// solo para localhost).
    #[arg(long)]
    pub url: Option<String>,
}

// ---------- Correo ----------

#[derive(Subcommand, Debug)]
pub enum MailCmd {
    /// Lista las conversaciones de una carpeta.
    List {
        /// Carpeta: inbox (por defecto), starred, sent, archive, spam, trash, all, snoozed (pospuestas) o important.
        #[arg(long, value_name = "CARPETA", default_value = "inbox", hide_default_value = true, hide_possible_values = true, value_parser = ["inbox", "starred", "sent", "archive", "spam", "trash", "all", "snoozed", "important"])]
        folder: String,
        /// Búsqueda: texto libre y operadores from: to: subject: is:unread has:attachment after:AAAA-MM-DD…
        #[arg(long, short = 'q', value_name = "Q")]
        query: Option<String>,
        /// Máximo de conversaciones (1–100).
        #[arg(long, short = 'n', value_name = "N", value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: Option<u32>,
    },
    /// Muestra una conversación completa en texto.
    Read {
        /// Id de la conversación (columna ID de `rustmail-cli mail list`).
        #[arg(value_name = "ID-CONVERSACIÓN")]
        thread_id: String,
    },
    /// Envía un correo (o lo programa con --at, o lo guarda con --draft). El cuerpo sale de --text, --file o de la entrada estándar.
    Send {
        /// Destinatarios (repetible o separados por comas).
        #[arg(long, required = true, value_delimiter = ',', value_name = "EMAIL")]
        to: Vec<String>,
        /// Con copia (repetible o separados por comas).
        #[arg(long, value_delimiter = ',', value_name = "EMAIL")]
        cc: Vec<String>,
        /// Con copia oculta (repetible o separados por comas).
        #[arg(long, value_delimiter = ',', value_name = "EMAIL")]
        bcc: Vec<String>,
        /// Asunto.
        #[arg(long, short = 's', value_name = "ASUNTO")]
        subject: String,
        /// Cuerpo en texto plano.
        #[arg(long, value_name = "TEXTO", conflicts_with = "file")]
        text: Option<String>,
        /// Lee el cuerpo de un archivo de texto («-» = entrada estándar).
        #[arg(long, value_name = "ARCHIVO")]
        file: Option<std::path::PathBuf>,
        /// Cuerpo en HTML, leído de un archivo (además del texto, que se usa como alternativa).
        #[arg(long, value_name = "ARCHIVO")]
        html: Option<std::path::PathBuf>,
        /// Remitente: tu dirección o un alias tuyo (ver `rustmail-cli mail identities`).
        #[arg(long, value_name = "EMAIL")]
        from: Option<String>,
        /// Adjunta un archivo (repetible).
        #[arg(long = "attach", short = 'a', value_name = "ARCHIVO")]
        attach: Vec<std::path::PathBuf>,
        /// Responde en el mismo hilo (id de un mensaje de `rustmail-cli mail read`).
        #[arg(long, value_name = "ID-MENSAJE")]
        reply_to: Option<String>,
        /// No añadir tu firma predeterminada.
        #[arg(long)]
        no_signature: bool,
        /// Programa el envío: «2026-12-11 08:00», RFC 3339 o «+2h» (mínimo un minuto).
        #[arg(long, value_name = "CUÁNDO", conflicts_with = "draft")]
        at: Option<String>,
        /// Guarda el mensaje en Borradores sin enviarlo.
        #[arg(long)]
        draft: bool,
    },
    /// Lista los borradores.
    Drafts {
        /// Máximo de borradores (1–100).
        #[arg(long, short = 'n', value_name = "N", value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: Option<u32>,
    },
    /// Lista los envíos programados pendientes.
    Scheduled {
        /// Máximo (1–100).
        #[arg(long, short = 'n', value_name = "N", value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: Option<u32>,
    },
    /// Envía ahora un borrador (o lo programa con --at).
    SendDraft {
        /// Id del borrador (columna ID de `rustmail-cli mail drafts`).
        #[arg(value_name = "ID-BORRADOR")]
        id: String,
        /// Programa el envío en vez de enviarlo ya.
        #[arg(long, value_name = "CUÁNDO")]
        at: Option<String>,
    },
    /// Cancela un envío programado; el mensaje vuelve a Borradores.
    Cancel {
        /// Id del envío (columna ID de `rustmail-cli mail scheduled`).
        #[arg(value_name = "ID")]
        id: String,
    },
    /// Borra un borrador (si estaba programado, también lo cancela).
    DeleteDraft {
        #[arg(value_name = "ID-BORRADOR")]
        id: String,
    },
    /// Direcciones desde las que puedes enviar (la tuya y tus alias).
    Identities,
    /// Cuenta los no leídos por carpeta.
    Counts,
}

// ---------- Calendario ----------

#[derive(Subcommand, Debug)]
pub enum CalCmd {
    /// Lista los eventos de un rango (por defecto, de hoy a 30 días).
    List {
        /// Desde (AAAA-MM-DD, «AAAA-MM-DD HH:MM» o RFC 3339). Por defecto, hoy.
        #[arg(long, value_name = "FECHA")]
        from: Option<String>,
        /// Hasta, incluido (AAAA-MM-DD, «AAAA-MM-DD HH:MM» o RFC 3339). Por defecto, desde + 30 días.
        #[arg(long, value_name = "FECHA")]
        to: Option<String>,
    },
    /// Crea un evento (con invitados y sala de reunión si se pide).
    Create {
        /// Título del evento.
        #[arg(long, value_name = "TÍTULO")]
        title: String,
        /// Inicio: «AAAA-MM-DD HH:MM» en hora local, o RFC 3339.
        #[arg(long, value_name = "INICIO")]
        start: String,
        /// Fin: mismo formato que --start.
        #[arg(long, value_name = "FIN", conflicts_with = "duration")]
        end: Option<String>,
        /// Duración: 30m, 1h, 1h30m… (por defecto 1h).
        #[arg(long, value_name = "DURACIÓN")]
        duration: Option<String>,
        /// Invitados, separados por comas; reciben la invitación por correo.
        #[arg(long, value_delimiter = ',', value_name = "EMAILS")]
        attendees: Vec<String>,
        /// Crea una sala de reunión y añade el enlace al evento.
        #[arg(long)]
        meet: bool,
    },
    /// Borra un evento (solo el organizador).
    Delete {
        /// Id del evento (columna ID de `rustmail-cli cal list`).
        #[arg(value_name = "ID-EVENTO")]
        event_id: String,
    },
}

// ---------- Reuniones ----------

#[derive(Subcommand, Debug)]
pub enum MeetCmd {
    /// Lista las salas de reunión de la organización.
    List,
    /// Crea una sala y muestra su enlace.
    Create {
        /// Nombre de la sala.
        #[arg(long, value_name = "NOMBRE")]
        name: String,
        /// Sin sala de espera: los invitados entran directamente.
        #[arg(long)]
        no_lobby: bool,
    },
    /// Elimina una sala (solo su propietario).
    Delete {
        /// Código de la sala (abc-defg-hij).
        #[arg(value_name = "CÓDIGO")]
        code: String,
    },
}

// ---------- Tareas ----------

#[derive(Subcommand, Debug)]
pub enum TasksCmd {
    /// Lista las tareas pendientes (con --all, también las completadas).
    List {
        /// Solo esta lista (nombre o id).
        #[arg(long, value_name = "LISTA")]
        list: Option<String>,
        /// Incluye las completadas.
        #[arg(long)]
        all: bool,
        /// Solo las destacadas.
        #[arg(long)]
        starred: bool,
    },
    /// Añade una tarea (arriba de la lista).
    Add {
        /// Título (puede ir sin comillas).
        #[arg(value_name = "TÍTULO", required = true, num_args = 1..)]
        title: Vec<String>,
        /// Lista (nombre o id); por defecto, «Mis tareas».
        #[arg(long, value_name = "LISTA")]
        list: Option<String>,
        /// Fecha: AAAA-MM-DD, «AAAA-MM-DD HH:MM» (hora local), hoy o mañana.
        #[arg(long, value_name = "FECHA")]
        due: Option<String>,
        /// Notas.
        #[arg(long, value_name = "TEXTO")]
        notes: Option<String>,
        /// La marca como destacada.
        #[arg(long)]
        starred: bool,
        /// Crea una subtarea de esta tarea.
        #[arg(long, value_name = "ID-TAREA")]
        parent: Option<String>,
    },
    /// Marca una tarea como completada (si se repite, crea la siguiente).
    Done {
        /// Id de la tarea (columna ID de `rustmail-cli tasks list`).
        #[arg(value_name = "ID-TAREA")]
        id: String,
        /// La vuelve a abrir.
        #[arg(long)]
        undo: bool,
    },
    /// Borra una tarea y sus subtareas.
    Rm {
        #[arg(value_name = "ID-TAREA")]
        id: String,
    },
}

// ---------- Administración ----------

#[derive(Subcommand, Debug)]
pub enum AdminCmd {
    /// Estado del servidor.
    Overview,
    /// Dominios de correo y su DNS.
    #[command(subcommand)]
    Domains(DomainsCmd),
    /// Cuentas de usuario.
    #[command(subcommand)]
    Users(UsersCmd),
    /// Alias y listas de distribución.
    #[command(subcommand)]
    Aliases(AliasesCmd),
    /// Servidor de envío (relay SMTP) para el correo a Internet.
    #[command(subcommand)]
    Relay(RelayCmd),
    /// Configuración automática del correo de un dominio en Cloudflare.
    #[command(subcommand)]
    Cloudflare(CloudflareCmd),
    /// Cola de envío: trabajos pendientes y fallidos.
    Queue {
        /// Vuelve a poner en cola un trabajo fallido.
        #[arg(long, value_name = "ID-TRABAJO")]
        retry: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum DomainsCmd {
    /// Lista los dominios.
    List,
    /// Añade un dominio.
    Add {
        #[arg(value_name = "DOMINIO")]
        domain: String,
    },
    /// Comprueba en vivo los registros DNS que necesita el dominio.
    Dns {
        #[arg(value_name = "DOMINIO")]
        domain: String,
    },
    /// Elimina un dominio (debe estar vacío de usuarios y alias).
    Delete {
        #[arg(value_name = "DOMINIO")]
        domain: String,
    },
    /// Define a quién llega el correo para direcciones inexistentes del dominio («none» lo desactiva).
    CatchAll {
        #[arg(value_name = "DOMINIO")]
        domain: String,
        /// Email de un usuario existente, o «none».
        #[arg(value_name = "EMAIL|none")]
        target: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum UsersCmd {
    /// Lista los usuarios.
    List,
    /// Crea un usuario. La contraseña se pide sin eco (dos veces) o se lee de la entrada estándar.
    Add {
        #[arg(value_name = "EMAIL")]
        email: String,
        /// Nombre visible.
        #[arg(long, value_name = "NOMBRE")]
        name: String,
        /// Lo hace administrador.
        #[arg(long)]
        admin: bool,
    },
    /// Desactiva un usuario: no puede entrar y se cierran sus sesiones (sigue recibiendo correo).
    Disable {
        #[arg(value_name = "EMAIL")]
        email: String,
    },
    /// Reactiva un usuario desactivado.
    Enable {
        #[arg(value_name = "EMAIL")]
        email: String,
    },
    /// Borra un usuario, su buzón y todo su correo. Irreversible: exige --yes.
    Delete {
        #[arg(value_name = "EMAIL")]
        email: String,
        /// Confirma el borrado.
        #[arg(long)]
        yes: bool,
    },
    /// Cambia la contraseña de un usuario (por prompt sin eco o entrada estándar).
    ResetPassword {
        #[arg(value_name = "EMAIL")]
        email: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum AliasesCmd {
    /// Lista los alias.
    List,
    /// Crea un alias que entrega a uno o varios usuarios.
    Add {
        #[arg(value_name = "DIRECCIÓN")]
        address: String,
        /// Destinos: emails de usuarios, separados por comas.
        #[arg(long, required = true, value_delimiter = ',', value_name = "EMAILS")]
        to: Vec<String>,
    },
    /// Sustituye los destinos de un alias.
    Set {
        #[arg(value_name = "DIRECCIÓN")]
        address: String,
        /// Destinos: emails de usuarios, separados por comas.
        #[arg(long, required = true, value_delimiter = ',', value_name = "EMAILS")]
        to: Vec<String>,
    },
    /// Elimina un alias.
    Delete {
        #[arg(value_name = "DIRECCIÓN")]
        address: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum CloudflareCmd {
    /// Muestra si hay un token conectado y las zonas que ve.
    Status,
    /// Conecta un token de API de Cloudflare (se pide sin eco o se lee de la entrada estándar).
    Connect {
        /// Nombre del Email Worker (por defecto rustmail-email).
        #[arg(long, value_name = "NOMBRE")]
        worker: Option<String>,
    },
    /// Olvida el token (lo ya configurado en Cloudflare sigue funcionando).
    Disconnect,
    /// Estado de recepción y envío de un dominio en Cloudflare.
    Check {
        #[arg(value_name = "DOMINIO")]
        domain: String,
    },
    /// Activa Email Routing, despliega el Worker y envía todo el correo del dominio a RustMail.
    Receive {
        #[arg(value_name = "DOMINIO")]
        domain: String,
        /// URL pública HTTPS de /api/inbound (por defecto la última usada o la del servidor).
        #[arg(long, value_name = "URL")]
        url: Option<String>,
        /// Borra los MX de otro proveedor (dejará de recibir el correo del dominio).
        #[arg(long)]
        replace_mx: bool,
    },
    /// Da de alta el dominio en Cloudflare Email Service y publica sus registros DNS.
    Send {
        #[arg(value_name = "DOMINIO")]
        domain: String,
        /// Usa además Cloudflare como servidor de envío, con el mismo token.
        #[arg(long)]
        set_relay: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum RelayCmd {
    /// Muestra el servidor de envío configurado.
    Show,
    /// Configura el servidor de envío. La contraseña se pide sin eco o se lee de la entrada estándar
    /// (vacía = conservar la actual).
    Set {
        /// Servidor SMTP, p. ej. smtp.resend.com.
        #[arg(long, value_name = "HOST")]
        host: String,
        /// Puerto (465 para tls, 587 para starttls).
        #[arg(long, value_name = "PUERTO", value_parser = clap::value_parser!(u16).range(1..))]
        port: u16,
        /// Seguridad de la conexión: tls, starttls o none.
        #[arg(long, value_name = "MODO", hide_possible_values = true, value_parser = ["tls", "starttls", "none"])]
        security: String,
        /// Usuario SMTP.
        #[arg(long, value_name = "USUARIO")]
        user: String,
    },
    /// Envía un correo de prueba por el servidor de envío.
    Test {
        #[arg(value_name = "EMAIL")]
        to: String,
    },
    /// Quita el servidor de envío (solo correo interno).
    Remove,
}

const TEMPLATE: &str = "{before-help}{about-with-newline}\nUso: {usage}\n\n{all-args}{after-help}";

/// Comando con plantillas y encabezados en español, en todos los niveles.
pub fn command() -> clap::Command {
    fn localize(c: clap::Command, path: String) -> clap::Command {
        let c = c.subcommand_value_name("COMANDO");
        let mut probe = c.clone().bin_name(&path);
        let usage = probe.render_usage().to_string();
        let mut usage = usage.trim_start_matches("Usage:").trim().replace("[OPTIONS]", "[OPCIONES]");
        // Las opciones globales (--json, --profile, --help) aún no se han propagado al subcomando.
        if !usage.contains("[OPCIONES]") {
            usage = usage.replacen(&path, &format!("{path} [OPCIONES]"), 1);
        }
        let c = c
            .help_template(TEMPLATE)
            .override_usage(usage)
            .subcommand_help_heading("Comandos")
            .mut_args(|a| {
                if a.get_help_heading().is_some() {
                    a
                } else if a.is_positional() {
                    a.help_heading("Argumentos")
                } else {
                    a.help_heading("Opciones")
                }
            });
        let names: Vec<String> = c.get_subcommands().map(|s| s.get_name().to_string()).collect();
        names.into_iter().fold(c, |c, n| {
            let sub_path = format!("{path} {n}");
            c.mut_subcommand(n, |s| localize(s, sub_path))
        })
    }
    localize(Cli::command(), "rustmail-cli".into())
}

/// Traduce los errores de uso de clap y sale con código 2 (ayuda y versión salen con 0).
pub fn exit_with(e: clap::Error) -> ! {
    use clap::error::{ContextKind, ContextValue, ErrorKind};
    let ctx = |k: ContextKind| -> String {
        match e.get(k) {
            Some(ContextValue::String(s)) => s.clone(),
            Some(ContextValue::Strings(v)) => v.join(", "),
            Some(ContextValue::StyledStr(s)) => s.to_string(),
            Some(ContextValue::StyledStrs(v)) => v.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(", "),
            Some(ContextValue::Number(n)) => n.to_string(),
            _ => String::new(),
        }
    };
    let msg = match e.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => e.exit(),
        ErrorKind::MissingRequiredArgument => format!("faltan argumentos obligatorios: {}", ctx(ContextKind::InvalidArg)),
        ErrorKind::UnknownArgument => format!("argumento desconocido: {}", ctx(ContextKind::InvalidArg)),
        ErrorKind::InvalidSubcommand => format!("comando desconocido: {}", ctx(ContextKind::InvalidSubcommand)),
        ErrorKind::MissingSubcommand => "falta el comando".to_string(),
        ErrorKind::ArgumentConflict => {
            format!("{} no se puede usar junto con {}", ctx(ContextKind::InvalidArg), ctx(ContextKind::PriorArg))
        }
        ErrorKind::InvalidValue => {
            let valid = ctx(ContextKind::ValidValue);
            let mut m = format!("valor no válido «{}» para {}", ctx(ContextKind::InvalidValue), ctx(ContextKind::InvalidArg));
            if !valid.is_empty() {
                m.push_str(&format!(" (posibles: {valid})"));
            }
            m
        }
        ErrorKind::ValueValidation => format!("valor no válido «{}» para {}", ctx(ContextKind::InvalidValue), ctx(ContextKind::InvalidArg)),
        ErrorKind::TooManyValues => format!("demasiados valores para {}", ctx(ContextKind::InvalidArg)),
        _ => e.kind().to_string(),
    };
    let suggested = ctx(ContextKind::SuggestedArg) + &ctx(ContextKind::SuggestedSubcommand);
    eprintln!("rustmail-cli: {msg}");
    if !suggested.is_empty() {
        eprintln!("  ¿Querías decir {suggested}?");
    }
    let usage = ctx(ContextKind::Usage);
    if !usage.is_empty() {
        eprintln!("\n{}", usage.replace("Usage:", "Uso:").replace("[OPTIONS]", "[OPCIONES]"));
    }
    eprintln!("\nMás información con --help.");
    std::process::exit(2)
}
