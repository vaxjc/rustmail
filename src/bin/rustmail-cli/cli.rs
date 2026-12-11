//! Command-line definition (clap derive) and its help text.

use clap::{Args, CommandFactory, Parser, Subcommand};

const TOP_EXAMPLES: &str = "\
Examples:
  rustmail-cli login --url https://mail.example.com
  rustmail-cli whoami
  rustmail-cli mail list --folder inbox --limit 10
  echo \"Hi\" | rustmail-cli mail send --to ana@example.com --subject \"Hello\"
  rustmail-cli cal create --title \"Demo\" --start \"2026-12-11 10:00\" --duration 30m --meet
  rustmail-cli meet create --name \"Team meeting\"
  rustmail-cli tasks add Review contract --due \"2026-12-11 10:00\"
  rustmail-cli admin users list --json | jq '.users[].email'

Environment variables:
  RUSTMAIL_URL, RUSTMAIL_TOKEN   take precedence over the config file (useful in CI)

Exit codes: 0 success · 1 API error · 2 incorrect usage · 3 not authenticated";

const MAIL_EXAMPLES: &str = "\
Examples:
  rustmail-cli mail list
  rustmail-cli mail list --folder sent --query \"from:ana is:unread\" --limit 20
  rustmail-cli mail read thr_01jf3k...
  rustmail-cli mail send --to ana@example.com --cc bruno@example.com --subject \"Proposal\" --text \"Attached.\"
  rustmail-cli mail send --to ana@example.com --subject \"Report\" --file report.txt
  generate-report | rustmail-cli mail send --to team@example.com --subject \"Daily report\"
  rustmail-cli mail counts";

const CAL_EXAMPLES: &str = "\
Examples:
  rustmail-cli cal list
  rustmail-cli cal list --from 2026-12-01 --to 2026-12-31
  rustmail-cli cal create --title \"Customer demo\" --start \"2026-12-11 10:00\" --duration 45m \\
      --attendees ana@example.com,customer@other.com --meet
  rustmail-cli cal create --title \"Review\" --start 2026-12-11T15:00:00+01:00 --end \"2026-12-11 16:30\"
  rustmail-cli cal delete evt_01jf3k...";

const TASKS_EXAMPLES: &str = "\
Examples:
  rustmail-cli tasks list
  rustmail-cli tasks list --list Work --all
  rustmail-cli tasks add Send the proposal --due \"2026-12-11 10:00\" --list Work
  rustmail-cli tasks add Buy bread --due tomorrow --starred
  rustmail-cli tasks done tsk_01jf3k...
  rustmail-cli tasks done tsk_01jf3k... --undo
  rustmail-cli tasks rm tsk_01jf3k...";

const MEET_EXAMPLES: &str = "\
Examples:
  rustmail-cli meet list
  rustmail-cli meet create --name \"Customer support\"
  rustmail-cli meet create --name \"Team\" --no-lobby
  rustmail-cli meet delete abc-defg-hij";

const ADMIN_EXAMPLES: &str = "\
Examples:
  rustmail-cli admin overview
  rustmail-cli admin domains add example.com
  rustmail-cli admin domains dns example.com
  rustmail-cli admin domains catch-all example.com ana@example.com
  rustmail-cli admin users add bruno@example.com --name \"Bruno Díaz\"
  echo \"$PASSWORD\" | rustmail-cli admin users add carla@example.com --name Carla --admin
  rustmail-cli admin users disable bruno@example.com
  rustmail-cli admin users delete bruno@example.com --yes
  rustmail-cli admin aliases add sales@example.com --to ana@example.com,bruno@example.com
  rustmail-cli admin relay set --host smtp.resend.com --port 465 --security tls --user resend
  rustmail-cli admin relay test ana@other.com
  rustmail-cli admin queue --retry job_01jf3k...";

#[derive(Parser, Debug)]
#[command(
    name = "rustmail-cli",
    version,
    about = "RustMail command-line client: mail, calendar, meetings and administration.",
    after_help = TOP_EXAMPLES,
    disable_help_flag = true,
    disable_version_flag = true,
    disable_help_subcommand = true
)]
pub struct Cli {
    /// Prints the API's JSON response as is (for jq) instead of tables.
    #[arg(long, global = true, display_order = 900)]
    pub json: bool,

    /// Config file profile, for multiple instances (default: "default").
    #[arg(long, global = true, display_order = 901, value_name = "NAME", default_value = "default", hide_default_value = true)]
    pub profile: String,

    /// Shows this help.
    #[arg(short = 'h', long = "help", global = true, display_order = 902, action = clap::ArgAction::Help)]
    help: Option<bool>,

    /// Shows the version.
    #[arg(short = 'V', long = "version", display_order = 903, action = clap::ArgAction::Version)]
    version: Option<bool>,

    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Subcommand, Debug)]
pub enum Cmd {
    /// Saves the server URL and an API key (prompted without echo or read from standard input).
    Login(LoginArgs),
    /// Removes the profile's saved key (does not revoke it on the server).
    Logout,
    /// Shows the user of the key in use.
    Whoami,
    /// Shows the rustmail version.
    Version,
    /// Mail: list, read, send and count unread.
    #[command(subcommand, after_help = MAIL_EXAMPLES)]
    Mail(MailCmd),
    /// Calendar: list, create and delete events.
    #[command(subcommand, after_help = CAL_EXAMPLES)]
    Cal(CalCmd),
    /// Meet: video call rooms.
    #[command(subcommand, after_help = MEET_EXAMPLES)]
    Meet(MeetCmd),
    /// Tasks: list, add, complete and delete.
    #[command(subcommand, after_help = TASKS_EXAMPLES)]
    Tasks(TasksCmd),
    /// Drive: list, upload, download, create folders, share and delete files.
    #[command(subcommand, after_help = crate::drive::DRIVE_EXAMPLES)]
    Drive(crate::drive::DriveCmd),
    /// Random aliases to hide your email: create, list, enable and disable.
    #[command(subcommand, after_help = crate::alias::ALIAS_EXAMPLES)]
    Alias(crate::alias::AliasCmd),
    /// Server administration (requires an admin-scope key).
    #[command(subcommand, after_help = ADMIN_EXAMPLES)]
    Admin(AdminCmd),
    /// Master key for encryption at rest (on the server, no API): generate, check status and rotate.
    #[command(subcommand, after_help = crate::local::KEYS_EXAMPLES)]
    Keys(crate::local::KeysCmd),
    /// Encrypted server backups: create and restore.
    #[command(subcommand, after_help = crate::local::KEYS_EXAMPLES)]
    Backup(crate::local::BackupCmd),
}

#[derive(Args, Debug)]
pub struct LoginArgs {
    /// Server URL, e.g. https://mail.example.com (http:// only for localhost).
    #[arg(long)]
    pub url: Option<String>,
}

// ---------- Mail ----------

#[derive(Subcommand, Debug)]
pub enum MailCmd {
    /// Lists the conversations in a folder.
    List {
        /// Folder: inbox (default), starred, sent, archive, spam, trash, all, snoozed or important.
        #[arg(long, value_name = "FOLDER", default_value = "inbox", hide_default_value = true, hide_possible_values = true, value_parser = ["inbox", "starred", "sent", "archive", "spam", "trash", "all", "snoozed", "important"])]
        folder: String,
        /// Search: free text and operators from: to: subject: is:unread has:attachment after:YYYY-MM-DD…
        #[arg(long, short = 'q', value_name = "Q")]
        query: Option<String>,
        /// Maximum number of conversations (1–100).
        #[arg(long, short = 'n', value_name = "N", value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: Option<u32>,
    },
    /// Shows a full conversation as text.
    Read {
        /// Conversation id (ID column of `rustmail-cli mail list`).
        #[arg(value_name = "CONVERSATION-ID")]
        thread_id: String,
    },
    /// Sends an email (or schedules it with --at, or saves it with --draft). The body comes from --text, --file or standard input.
    Send {
        /// Recipients (repeatable or comma-separated).
        #[arg(long, required = true, value_delimiter = ',', value_name = "EMAIL")]
        to: Vec<String>,
        /// Cc (repeatable or comma-separated).
        #[arg(long, value_delimiter = ',', value_name = "EMAIL")]
        cc: Vec<String>,
        /// Bcc (repeatable or comma-separated).
        #[arg(long, value_delimiter = ',', value_name = "EMAIL")]
        bcc: Vec<String>,
        /// Subject.
        #[arg(long, short = 's', value_name = "SUBJECT")]
        subject: String,
        /// Plain-text body.
        #[arg(long, value_name = "TEXT", conflicts_with = "file")]
        text: Option<String>,
        /// Reads the body from a text file ("-" = standard input).
        #[arg(long, value_name = "FILE")]
        file: Option<std::path::PathBuf>,
        /// HTML body, read from a file (in addition to the text, which is used as the alternative).
        #[arg(long, value_name = "FILE")]
        html: Option<std::path::PathBuf>,
        /// Sender: your address or one of your aliases (see `rustmail-cli mail identities`).
        #[arg(long, value_name = "EMAIL")]
        from: Option<String>,
        /// Attaches a file (repeatable).
        #[arg(long = "attach", short = 'a', value_name = "FILE")]
        attach: Vec<std::path::PathBuf>,
        /// Replies in the same thread (id of a message from `rustmail-cli mail read`).
        #[arg(long, value_name = "MESSAGE-ID")]
        reply_to: Option<String>,
        /// Don't add your default signature.
        #[arg(long)]
        no_signature: bool,
        /// Schedules sending: "2026-12-11 08:00", RFC 3339 or "+2h" (at least one minute).
        #[arg(long, value_name = "WHEN", conflicts_with = "draft")]
        at: Option<String>,
        /// Saves the message to Drafts without sending it.
        #[arg(long)]
        draft: bool,
    },
    /// Lists drafts.
    Drafts {
        /// Maximum number of drafts (1–100).
        #[arg(long, short = 'n', value_name = "N", value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: Option<u32>,
    },
    /// Lists pending scheduled sends.
    Scheduled {
        /// Maximum (1–100).
        #[arg(long, short = 'n', value_name = "N", value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: Option<u32>,
    },
    /// Sends a draft now (or schedules it with --at).
    SendDraft {
        /// Draft id (ID column of `rustmail-cli mail drafts`).
        #[arg(value_name = "DRAFT-ID")]
        id: String,
        /// Schedules sending instead of sending right away.
        #[arg(long, value_name = "WHEN")]
        at: Option<String>,
    },
    /// Cancels a scheduled send; the message goes back to Drafts.
    Cancel {
        /// Send id (ID column of `rustmail-cli mail scheduled`).
        #[arg(value_name = "ID")]
        id: String,
    },
    /// Deletes a draft (if it was scheduled, also cancels it).
    DeleteDraft {
        #[arg(value_name = "DRAFT-ID")]
        id: String,
    },
    /// Addresses you can send from (yours and your aliases).
    Identities,
    /// Counts unread messages per folder.
    Counts,
}

// ---------- Calendar ----------

#[derive(Subcommand, Debug)]
pub enum CalCmd {
    /// Lists events in a range (default: from today to 30 days ahead).
    List {
        /// From (YYYY-MM-DD, "YYYY-MM-DD HH:MM" or RFC 3339). Default: today.
        #[arg(long, value_name = "DATE")]
        from: Option<String>,
        /// To, inclusive (YYYY-MM-DD, "YYYY-MM-DD HH:MM" or RFC 3339). Default: from + 30 days.
        #[arg(long, value_name = "DATE")]
        to: Option<String>,
    },
    /// Creates an event (with guests and a meeting room if requested).
    Create {
        /// Event title.
        #[arg(long, value_name = "TITLE")]
        title: String,
        /// Start: "YYYY-MM-DD HH:MM" in local time, or RFC 3339.
        #[arg(long, value_name = "START")]
        start: String,
        /// End: same format as --start.
        #[arg(long, value_name = "END", conflicts_with = "duration")]
        end: Option<String>,
        /// Duration: 30m, 1h, 1h30m… (default 1h).
        #[arg(long, value_name = "DURATION")]
        duration: Option<String>,
        /// Guests, comma-separated; they get the invitation by email.
        #[arg(long, value_delimiter = ',', value_name = "EMAILS")]
        attendees: Vec<String>,
        /// Creates a meeting room and adds the link to the event.
        #[arg(long)]
        meet: bool,
    },
    /// Deletes an event (organizer only).
    Delete {
        /// Event id (ID column of `rustmail-cli cal list`).
        #[arg(value_name = "EVENT-ID")]
        event_id: String,
    },
}

// ---------- Meet ----------

#[derive(Subcommand, Debug)]
pub enum MeetCmd {
    /// Lists the organization's meeting rooms.
    List,
    /// Creates a room and shows its link.
    Create {
        /// Room name.
        #[arg(long, value_name = "NAME")]
        name: String,
        /// No lobby: guests join directly.
        #[arg(long)]
        no_lobby: bool,
    },
    /// Deletes a room (owner only).
    Delete {
        /// Room code (abc-defg-hij).
        #[arg(value_name = "CODE")]
        code: String,
    },
}

// ---------- Tasks ----------

#[derive(Subcommand, Debug)]
pub enum TasksCmd {
    /// Lists pending tasks (with --all, completed ones too).
    List {
        /// Only this list (name or id).
        #[arg(long, value_name = "LIST")]
        list: Option<String>,
        /// Includes completed ones.
        #[arg(long)]
        all: bool,
        /// Only starred ones.
        #[arg(long)]
        starred: bool,
    },
    /// Adds a task (at the top of the list).
    Add {
        /// Title (quotes optional).
        #[arg(value_name = "TITLE", required = true, num_args = 1..)]
        title: Vec<String>,
        /// List (name or id); default: "My tasks".
        #[arg(long, value_name = "LIST")]
        list: Option<String>,
        /// Date: YYYY-MM-DD, "YYYY-MM-DD HH:MM" (local time), today or tomorrow.
        #[arg(long, value_name = "DATE")]
        due: Option<String>,
        /// Notes.
        #[arg(long, value_name = "TEXT")]
        notes: Option<String>,
        /// Marks it as starred.
        #[arg(long)]
        starred: bool,
        /// Creates a subtask of this task.
        #[arg(long, value_name = "TASK-ID")]
        parent: Option<String>,
    },
    /// Marks a task as completed (if it repeats, creates the next one).
    Done {
        /// Task id (ID column of `rustmail-cli tasks list`).
        #[arg(value_name = "TASK-ID")]
        id: String,
        /// Reopens it.
        #[arg(long)]
        undo: bool,
    },
    /// Deletes a task and its subtasks.
    Rm {
        #[arg(value_name = "TASK-ID")]
        id: String,
    },
}

// ---------- Admin ----------

#[derive(Subcommand, Debug)]
pub enum AdminCmd {
    /// Server status.
    Overview,
    /// Mail domains and their DNS.
    #[command(subcommand)]
    Domains(DomainsCmd),
    /// User accounts.
    #[command(subcommand)]
    Users(UsersCmd),
    /// Aliases and distribution lists.
    #[command(subcommand)]
    Aliases(AliasesCmd),
    /// Outgoing server (SMTP relay) for mail to the Internet.
    #[command(subcommand)]
    Relay(RelayCmd),
    /// Automatic mail setup for a domain on Cloudflare.
    #[command(subcommand)]
    Cloudflare(CloudflareCmd),
    /// Send queue: pending and failed jobs.
    Queue {
        /// Re-queues a failed job.
        #[arg(long, value_name = "JOB-ID")]
        retry: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum DomainsCmd {
    /// Lists domains.
    List,
    /// Adds a domain.
    Add {
        #[arg(value_name = "DOMAIN")]
        domain: String,
    },
    /// Checks live the DNS records the domain needs.
    Dns {
        #[arg(value_name = "DOMAIN")]
        domain: String,
    },
    /// Deletes a domain (it must have no users or aliases).
    Delete {
        #[arg(value_name = "DOMAIN")]
        domain: String,
    },
    /// Sets who gets mail for nonexistent addresses in the domain ("none" turns it off).
    CatchAll {
        #[arg(value_name = "DOMAIN")]
        domain: String,
        /// Email of an existing user, or "none".
        #[arg(value_name = "EMAIL|none")]
        target: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum UsersCmd {
    /// Lists users.
    List,
    /// Creates a user. The password is prompted without echo (twice) or read from standard input.
    Add {
        #[arg(value_name = "EMAIL")]
        email: String,
        /// Display name.
        #[arg(long, value_name = "NAME")]
        name: String,
        /// Makes them an admin.
        #[arg(long)]
        admin: bool,
    },
    /// Disables a user: they can't sign in and their sessions are closed (they still receive mail).
    Disable {
        #[arg(value_name = "EMAIL")]
        email: String,
    },
    /// Re-enables a disabled user.
    Enable {
        #[arg(value_name = "EMAIL")]
        email: String,
    },
    /// Deletes a user, their mailbox and all their mail. Irreversible: requires --yes.
    Delete {
        #[arg(value_name = "EMAIL")]
        email: String,
        /// Confirms the deletion.
        #[arg(long)]
        yes: bool,
    },
    /// Changes a user's password (via a prompt without echo or standard input).
    ResetPassword {
        #[arg(value_name = "EMAIL")]
        email: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum AliasesCmd {
    /// Lists aliases.
    List,
    /// Creates an alias that delivers to one or more users.
    Add {
        #[arg(value_name = "ADDRESS")]
        address: String,
        /// Targets: user emails, comma-separated.
        #[arg(long, required = true, value_delimiter = ',', value_name = "EMAILS")]
        to: Vec<String>,
    },
    /// Replaces an alias's targets.
    Set {
        #[arg(value_name = "ADDRESS")]
        address: String,
        /// Targets: user emails, comma-separated.
        #[arg(long, required = true, value_delimiter = ',', value_name = "EMAILS")]
        to: Vec<String>,
    },
    /// Deletes an alias.
    Delete {
        #[arg(value_name = "ADDRESS")]
        address: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum CloudflareCmd {
    /// Shows whether a token is connected and the zones it can see.
    Status,
    /// Connects a Cloudflare API token (prompted without echo or read from standard input).
    Connect {
        /// Email Worker name (default rustmail-email).
        #[arg(long, value_name = "NAME")]
        worker: Option<String>,
    },
    /// Forgets the token (what is already set up on Cloudflare keeps working).
    Disconnect,
    /// Receiving and sending status of a domain on Cloudflare.
    Check {
        #[arg(value_name = "DOMAIN")]
        domain: String,
    },
    /// Enables Email Routing, deploys the Worker and sends all the domain's mail to RustMail.
    Receive {
        #[arg(value_name = "DOMAIN")]
        domain: String,
        /// Public HTTPS URL of /api/inbound (default: the last one used or the server's).
        #[arg(long, value_name = "URL")]
        url: Option<String>,
        /// Deletes another provider's MX records (it will stop receiving the domain's mail).
        #[arg(long)]
        replace_mx: bool,
    },
    /// Registers the domain with Cloudflare Email Service and publishes its DNS records.
    Send {
        #[arg(value_name = "DOMAIN")]
        domain: String,
        /// Also uses Cloudflare as the outgoing server, with the same token.
        #[arg(long)]
        set_relay: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum RelayCmd {
    /// Shows the configured outgoing server.
    Show,
    /// Configures the outgoing server. The password is prompted without echo or read from standard input
    /// (empty = keep the current one).
    Set {
        /// SMTP server, e.g. smtp.resend.com.
        #[arg(long, value_name = "HOST")]
        host: String,
        /// Port (465 for tls, 587 for starttls).
        #[arg(long, value_name = "PORT", value_parser = clap::value_parser!(u16).range(1..))]
        port: u16,
        /// Connection security: tls, starttls or none.
        #[arg(long, value_name = "MODE", hide_possible_values = true, value_parser = ["tls", "starttls", "none"])]
        security: String,
        /// SMTP user.
        #[arg(long, value_name = "USER")]
        user: String,
    },
    /// Sends a test email through the outgoing server.
    Test {
        #[arg(value_name = "EMAIL")]
        to: String,
    },
    /// Removes the outgoing server (internal mail only).
    Remove,
}

const TEMPLATE: &str = "{before-help}{about-with-newline}\nUsage: {usage}\n\n{all-args}{after-help}";

/// Command with the help templates and headings applied at every level.
pub fn command() -> clap::Command {
    fn localize(c: clap::Command, path: String) -> clap::Command {
        let c = c.subcommand_value_name("COMMAND");
        let mut probe = c.clone().bin_name(&path);
        let usage = probe.render_usage().to_string();
        let mut usage = usage.trim_start_matches("Usage:").trim().to_string();
        // The global options (--json, --profile, --help) haven't been propagated to the subcommand yet.
        if !usage.contains("[OPTIONS]") {
            usage = usage.replacen(&path, &format!("{path} [OPTIONS]"), 1);
        }
        let c = c.help_template(TEMPLATE).override_usage(usage).subcommand_help_heading("Commands").mut_args(|a| {
            if a.get_help_heading().is_some() {
                a
            } else if a.is_positional() {
                a.help_heading("Arguments")
            } else {
                a.help_heading("Options")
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

/// Formats clap's usage errors and exits with code 2 (help and version exit with 0).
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
        ErrorKind::MissingRequiredArgument => format!("missing required arguments: {}", ctx(ContextKind::InvalidArg)),
        ErrorKind::UnknownArgument => format!("unknown argument: {}", ctx(ContextKind::InvalidArg)),
        ErrorKind::InvalidSubcommand => format!("unknown command: {}", ctx(ContextKind::InvalidSubcommand)),
        ErrorKind::MissingSubcommand => "missing command".to_string(),
        ErrorKind::ArgumentConflict => {
            format!("{} can't be used together with {}", ctx(ContextKind::InvalidArg), ctx(ContextKind::PriorArg))
        }
        ErrorKind::InvalidValue => {
            let valid = ctx(ContextKind::ValidValue);
            let mut m = format!("invalid value \"{}\" for {}", ctx(ContextKind::InvalidValue), ctx(ContextKind::InvalidArg));
            if !valid.is_empty() {
                m.push_str(&format!(" (possible values: {valid})"));
            }
            m
        }
        ErrorKind::ValueValidation => format!("invalid value \"{}\" for {}", ctx(ContextKind::InvalidValue), ctx(ContextKind::InvalidArg)),
        ErrorKind::TooManyValues => format!("too many values for {}", ctx(ContextKind::InvalidArg)),
        _ => e.kind().to_string(),
    };
    let suggested = ctx(ContextKind::SuggestedArg) + &ctx(ContextKind::SuggestedSubcommand);
    eprintln!("rustmail-cli: {msg}");
    if !suggested.is_empty() {
        eprintln!("  Did you mean {suggested}?");
    }
    let usage = ctx(ContextKind::Usage);
    if !usage.is_empty() {
        eprintln!("\n{usage}");
    }
    eprintln!("\nFor more information, try --help.");
    std::process::exit(2)
}
