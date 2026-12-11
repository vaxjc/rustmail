//! Inbox tabs: Primary / Promotions / Notifications, decided from headers and the sender address.
//!
//! - **Promotions**: newsletters and marketing (bulk mail with an unsubscribe link or campaign headers).
//! - **Notifications**: automated, transactional mail meant for one recipient (receipts, shipping updates,
//!   security alerts, sign-in codes, password resets, CI / code-hosting notifications, calendar
//!   invitations and replies, delivery reports, auto-replies).
//! - **Primary**: everything else, i.e. mail written by people.
//!
//! The decision is deterministic: [`signals`] extracts boolean facts from the message and [`classify`]
//! walks a short, ordered rule table (first match wins). [`explain`] returns the rule that fired.

use mail_parser::{Message, MimeHeaders};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Primary,
    Promotions,
    Notifications,
}

impl Category {
    /// Every category, in tab order (as stored in `messages.category` and used by the API).
    pub const ALL: [Category; 3] = [Category::Primary, Category::Promotions, Category::Notifications];

    pub fn as_str(self) -> &'static str {
        match self {
            Category::Primary => "primary",
            Category::Promotions => "promotions",
            Category::Notifications => "notifications",
        }
    }

    pub fn parse(s: &str) -> Option<Category> {
        Category::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

/// Facts extracted from a message. Each field is one independent, explainable signal.
#[derive(Debug, Default, Clone, Copy)]
pub struct Signals {
    // ----- Bulk / marketing -----
    pub list_unsubscribe: bool,
    pub list_id: bool,
    /// `Precedence: bulk | junk`.
    pub bulk_precedence: bool,
    /// `Precedence: list` (discussion lists and some notification systems).
    pub list_precedence: bool,
    /// Campaign headers of marketing platforms (Mailchimp, generic `X-Campaign*`, marketing `X-Mailer`).
    pub campaign_header: bool,
    /// Headers of general-purpose sending platforms used for both marketing and transactional mail
    /// (SendGrid, Mailgun, Amazon SES, `Feedback-ID`, CSA). Weak on its own.
    pub relay_esp_header: bool,

    // ----- Automated / transactional -----
    /// `Auto-Submitted` with a value other than `no` (RFC 3834).
    pub auto_submitted: bool,
    /// `Auto-Submitted: auto-replied` or `Precedence: auto_reply` (vacation / out-of-office replies).
    pub auto_replied: bool,
    /// `X-Auto-Response-Suppress` (set by Exchange / Outlook on machine-generated mail).
    pub auto_response_suppress: bool,
    /// Headers that identify a notification system (GitHub, GitLab, Gitea, Jira, Bugzilla, …).
    pub service_header: bool,
    /// Headers of transactional-only sending services (Postmark, Mandrill).
    pub transactional_esp_header: bool,
    /// `X-Mailer` of software that sends application mail (PHPMailer, Nodemailer, …). Weak on its own.
    pub transactional_mailer: bool,
    /// Sender cannot receive replies: no-reply, do-not-reply, mailer-daemon, postmaster, bounce, …
    pub robot_sender: bool,
    /// Sender is a role mailbox used for machine mail: notifications, alerts, security, billing, orders, …
    pub role_sender: bool,
    /// The message answers another one (`In-Reply-To` / `References`).
    pub is_reply: bool,
    /// `multipart/report`: delivery status (DSN) or disposition (read receipt) notification.
    pub delivery_report: bool,
    /// A `text/calendar` part with a `METHOD` (invitation, reply, cancellation).
    pub calendar_method: bool,
}

/// Campaign headers of marketing platforms: strong marketing evidence.
const CAMPAIGN_HEADERS: &[&str] =
    &["X-Campaign", "X-Campaign-Id", "X-CampaignID", "X-Mailchimp-Campaign", "X-MC-User", "X-Mailjet-Campaign", "X-Klaviyo-Campaign"];

/// Substrings of `X-Mailer` that identify marketing software.
const MARKETING_MAILERS: &[&str] =
    &["mailchimp", "mailerlite", "klaviyo", "campaign monitor", "sendinblue", "brevo", "acumbamail", "mailrelay"];

/// General-purpose sending platforms (marketing and transactional alike).
const RELAY_ESP_HEADERS: &[&str] = &["X-SG-EID", "X-Mailgun-Tag", "X-Mailgun-Sid", "X-SES-Outgoing", "Feedback-ID", "X-CSA-Complaints"];

/// Transactional-only sending services.
const TRANSACTIONAL_ESP_HEADERS: &[&str] = &["X-PM-Message-Id", "X-Mandrill-User"];

/// Substrings of `X-Mailer` that identify application (non-human) mail software.
const TRANSACTIONAL_MAILERS: &[&str] = &["phpmailer", "nodemailer", "swiftmailer", "symfony mailer", "actionmailer"];

/// Headers set by notification systems; any one of them identifies the mail as a notification.
const SERVICE_HEADERS: &[&str] = &[
    "X-GitHub-Reason",
    "X-GitLab-NotificationReason",
    "X-GitLab-Pipeline-Id",
    "X-Gitea-Reason",
    "X-Forgejo-Reason",
    "X-JIRA-FingerPrint",
    "X-Bugzilla-Reason",
    "X-Notifications",
];

/// Local parts (normalized: lowercase, letters and digits only) of addresses that cannot be replied to.
/// Matched as a substring so `support-noreply`, `no_reply+abc` and `donotreply-billing` are caught.
const ROBOT_FRAGMENTS: &[&str] = &["noreply", "donotreply", "dontreply", "mailerdaemon"];

/// Robot local parts matched as a prefix (normalized).
const ROBOT_PREFIXES: &[&str] = &["postmaster", "bounce", "nobody", "autoconfirm", "autoreply"];

/// Role words in the sender's local part (split on `.`, `-`, `_`, `+`).
const ROLE_WORDS: &[&str] = &[
    "notification",
    "notifications",
    "notify",
    "notifier",
    "alert",
    "alerts",
    "security",
    "account",
    "accounts",
    "billing",
    "receipt",
    "receipts",
    "order",
    "orders",
    "invoice",
    "invoices",
    "shipping",
    "shipment",
    "shipments",
    "tracking",
    "verify",
    "verification",
    "confirmation",
    "statement",
    "statements",
];

pub fn signals(msg: &Message<'_>) -> Signals {
    fn raw<'m>(msg: &'m Message<'_>, name: &'static str) -> Option<&'m str> {
        msg.header_raw(name).map(str::trim).filter(|v| !v.is_empty())
    }
    let has = |name: &'static str| raw(msg, name).is_some();
    let lower = |name: &'static str| raw(msg, name).map(str::to_ascii_lowercase).unwrap_or_default();

    let precedence = lower("Precedence");
    let auto_submitted = lower("Auto-Submitted");
    let auto_submitted_value = auto_submitted.split(';').next().unwrap_or("").trim().to_string();
    let mailer = lower("X-Mailer");
    let from = msg.from().and_then(|a| a.first()).and_then(|a| a.address()).unwrap_or("").to_ascii_lowercase();
    let (robot_sender, role_sender) = sender_kind(&from);

    let delivery_report = msg
        .content_type()
        .is_some_and(|ct| ct.ctype().eq_ignore_ascii_case("multipart") && ct.subtype().is_some_and(|s| s.eq_ignore_ascii_case("report")));
    let calendar_method = msg.parts.iter().any(|p| {
        p.content_type().is_some_and(|ct| {
            ct.ctype().eq_ignore_ascii_case("text")
                && ct.subtype().is_some_and(|s| s.eq_ignore_ascii_case("calendar"))
                && (ct.attribute("method").is_some()
                    || p.text_contents().is_some_and(|t| t.lines().any(|l| l.trim_start().to_ascii_uppercase().starts_with("METHOD:"))))
        })
    });

    Signals {
        list_unsubscribe: has("List-Unsubscribe"),
        list_id: has("List-Id"),
        bulk_precedence: matches!(precedence.as_str(), "bulk" | "junk"),
        list_precedence: precedence == "list",
        campaign_header: CAMPAIGN_HEADERS.iter().any(|h| has(h)) || MARKETING_MAILERS.iter().any(|m| mailer.contains(m)),
        relay_esp_header: RELAY_ESP_HEADERS.iter().any(|h| has(h)),
        auto_submitted: !auto_submitted_value.is_empty() && auto_submitted_value != "no",
        auto_replied: auto_submitted_value == "auto-replied" || matches!(precedence.as_str(), "auto_reply" | "auto-reply"),
        auto_response_suppress: has("X-Auto-Response-Suppress"),
        service_header: SERVICE_HEADERS.iter().any(|h| has(h)),
        transactional_esp_header: TRANSACTIONAL_ESP_HEADERS.iter().any(|h| has(h)),
        transactional_mailer: TRANSACTIONAL_MAILERS.iter().any(|m| mailer.contains(m)),
        robot_sender,
        role_sender,
        is_reply: has("In-Reply-To") || has("References"),
        delivery_report,
        calendar_method,
    }
}

/// `(robot, role)` for a sender address.
fn sender_kind(addr: &str) -> (bool, bool) {
    let local = addr.split('@').next().unwrap_or("");
    if local.is_empty() {
        return (false, false);
    }
    let squashed: String = local.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let robot = ROBOT_FRAGMENTS.iter().any(|f| squashed.contains(f)) || ROBOT_PREFIXES.iter().any(|p| squashed.starts_with(p));
    let role = local.split(['.', '-', '_', '+']).any(|w| ROLE_WORDS.contains(&w));
    (robot, role)
}

/// One row of the rule table.
struct Rule {
    /// Short identifier, returned by [`explain`].
    name: &'static str,
    when: fn(&Signals) -> bool,
    then: Category,
}

/// Ordered rule table: the first rule whose condition holds decides. Anything that matches no rule
/// is Primary, so mail from a person's normal address with none of these headers always stays there.
const RULES: &[Rule] = &[
    // 1. Delivery reports and auto-replies are generated by a mail system in answer to something the
    //    user sent. They never carry marketing, and old vacation programs also set `Precedence: bulk`,
    //    so they are decided before any marketing rule.
    Rule { name: "delivery-report-or-auto-reply", when: |s| s.delivery_report || s.auto_replied, then: Category::Notifications },
    // 2. Campaign headers of marketing platforms: newsletters and promotions, whatever else is present.
    Rule { name: "campaign-header", when: |s| s.campaign_header, then: Category::Promotions },
    // 3. A notification system identifies itself (`X-GitHub-Reason`, …) or the mail is a calendar
    //    invitation / reply. Beats `List-Unsubscribe`, `List-Id` and `Precedence`, which GitHub, Jira and
    //    similar services add to every notification.
    Rule { name: "service-header-or-calendar", when: |s| s.service_header || s.calendar_method, then: Category::Notifications },
    // 4. `Precedence: bulk | junk` is the classic bulk-mail marker.
    Rule { name: "bulk-precedence", when: |s| s.bulk_precedence, then: Category::Promotions },
    // 5. Machine-generated (RFC 3834) from an address that is not a person: transactional even when the
    //    sender also adds an unsubscribe link (many shops and banks do).
    Rule {
        name: "auto-submitted-from-robot",
        when: |s| s.auto_submitted && (s.robot_sender || s.role_sender),
        then: Category::Notifications,
    },
    // 6. Unsubscribe link (required by large mailbox providers for bulk senders), `Precedence: list`, or two
    //    weak bulk signals together. A lone `List-Id` (discussion lists) is not enough.
    Rule {
        name: "unsubscribe-or-list",
        when: |s| s.list_unsubscribe || s.list_precedence || (s.list_id && s.relay_esp_header),
        then: Category::Promotions,
    },
    // 7. Any single strong automated signal. A role mailbox (billing@, orders@, …) only counts when the
    //    message is not a reply, so a person answering from a team address stays in Primary.
    Rule {
        name: "automated",
        when: |s| {
            s.auto_submitted || s.auto_response_suppress || s.robot_sender || s.transactional_esp_header || (s.role_sender && !s.is_reply)
        },
        then: Category::Notifications,
    },
    // 8. Two weak automated hints together: a general-purpose sending platform plus application mail
    //    software. Either alone is common for people relaying their own mail.
    Rule { name: "application-mail", when: |s| s.relay_esp_header && s.transactional_mailer, then: Category::Notifications },
];

/// Category of a message from its signals.
pub fn classify(s: Signals) -> Category {
    explain(&s).map(|r| r.1).unwrap_or(Category::Primary)
}

/// The rule that decided the category (`None` = no rule matched, Primary).
pub fn explain(s: &Signals) -> Option<(&'static str, Category)> {
    RULES.iter().find(|r| (r.when)(s)).map(|r| (r.name, r.then))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_parser::MessageParser;

    fn sig(raw: &str) -> Signals {
        let msg = MessageParser::default().parse(raw.as_bytes()).unwrap();
        signals(&msg)
    }

    fn cat(raw: &str) -> Category {
        classify(sig(raw))
    }

    #[test]
    fn category_names_roundtrip() {
        for c in Category::ALL {
            assert_eq!(Category::parse(c.as_str()), Some(c));
        }
        assert_eq!(Category::parse("social"), None);
    }

    #[test]
    fn newsletter_is_promotions() {
        assert_eq!(cat("From: a@b.com\r\nList-Unsubscribe: <https://b.com/u>\r\nSubject: Oferta\r\n\r\nhola"), Category::Promotions);
        assert_eq!(cat("From: a@b.com\r\nPrecedence: bulk\r\n\r\nhola"), Category::Promotions);
    }

    #[test]
    fn newsletter_with_campaign_header_is_promotions() {
        let raw = "From: Tienda <news@shop.example>\r\nTo: ana@example.com\r\nSubject: 30% off this weekend\r\n\
                   List-Unsubscribe: <https://shop.example/u/123>, <mailto:unsub@shop.example>\r\n\
                   List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\nX-Mailchimp-Campaign: 8f1c2\r\n\
                   Feedback-ID: 123:campaign:mailchimp\r\n\r\nDeals!";
        assert_eq!(cat(raw), Category::Promotions);
        // Even when the marketing platform marks it as automated and sends from no-reply.
        let raw = "From: noreply@shop.example\r\nAuto-Submitted: auto-generated\r\nX-Campaign: spring\r\n\
                   List-Unsubscribe: <https://shop.example/u>\r\n\r\nDeals!";
        assert_eq!(cat(raw), Category::Promotions);
        assert_eq!(cat("From: hello@brand.example\r\nX-Mailer: MailChimp Mailer - **CID123**\r\n\r\nNews"), Category::Promotions);
    }

    #[test]
    fn discussion_list_and_personal_stay_primary() {
        assert_eq!(cat("From: a@b.com\r\nList-Id: <dev.lists.b.com>\r\n\r\nhola"), Category::Primary);
        assert_eq!(cat("From: a@b.com\r\nSubject: Hola\r\n\r\nqué tal"), Category::Primary);
        let personal = "From: Luis Pérez <luis.perez@gmail.com>\r\nTo: ana@example.com\r\nSubject: Cena el sábado\r\n\
                        Message-ID: <abc@mail.gmail.com>\r\nX-Mailer: Apple Mail (2.3774)\r\n\
                        Content-Type: text/plain; charset=utf-8\r\n\r\n¿Te viene bien a las nueve?";
        assert_eq!(cat(personal), Category::Primary);
        // Relayed through a general-purpose platform (Amazon SES) but written by a person.
        assert_eq!(
            cat("From: maria@empresa.example\r\nX-SES-Outgoing: 2026.01.01-1.2.3.4\r\nFeedback-ID: 1.eu-west-1.abc:AmazonSES\r\n\r\nHola"),
            Category::Primary
        );
        let list = "From: dev@person.example\r\nTo: rust-dev@lists.example.org\r\nSubject: Re: [rust-dev] RFC\r\n\
                    List-Id: Rust development <rust-dev.lists.example.org>\r\nList-Post: <mailto:rust-dev@lists.example.org>\r\n\
                    In-Reply-To: <x@y>\r\n\r\nI agree.";
        assert_eq!(cat(list), Category::Primary);
    }

    #[test]
    fn order_confirmation_from_noreply_is_notification() {
        let raw = "From: Shop <noreply@shop.example>\r\nTo: ana@example.com\r\nSubject: Your order #1234 has shipped\r\n\
                   Content-Type: text/html\r\n\r\n<p>Tracking: 1Z999</p>";
        assert_eq!(cat(raw), Category::Notifications);
        assert_eq!(cat("From: orders@shop.example\r\nSubject: Order confirmation\r\n\r\nThanks"), Category::Notifications);
        assert_eq!(cat("From: shipment-tracking@amazon.example\r\nSubject: Shipped\r\n\r\nOn its way"), Category::Notifications);
        assert_eq!(cat("From: auto-confirm@amazon.example\r\nSubject: Your order\r\n\r\nThanks"), Category::Notifications);
    }

    #[test]
    fn github_notification_beats_list_unsubscribe() {
        let raw = "From: Octo Cat <notifications@github.com>\r\nTo: repo <repo@noreply.github.com>\r\n\
                   Subject: Re: [org/repo] Fix parser (PR #42)\r\nIn-Reply-To: <org/repo/pull/42@github.com>\r\n\
                   List-ID: org/repo <repo.org.github.com>\r\nList-Archive: https://github.com/org/repo\r\n\
                   List-Unsubscribe: <mailto:unsub+abc@reply.github.com>, <https://github.com/notifications/unsubscribe/abc>\r\n\
                   Precedence: list\r\nX-GitHub-Reason: review_requested\r\nX-GitHub-Sender: octocat\r\n\r\nLGTM";
        let s = sig(raw);
        assert!(s.list_unsubscribe && s.service_header);
        assert_eq!(classify(s), Category::Notifications);
        assert_eq!(explain(&s).unwrap().0, "service-header-or-calendar");
    }

    #[test]
    fn password_reset_with_auto_submitted_is_notification() {
        let raw = "From: Example <no-reply@accounts.example.com>\r\nSubject: Reset your password\r\n\
                   Auto-Submitted: auto-generated\r\n\r\nUse this link";
        assert_eq!(cat(raw), Category::Notifications);
        // A lone unsubscribe link does not win over auto-generated mail from a no-reply sender.
        let raw = "From: no-reply@accounts.example.com\r\nSubject: Your sign-in code is 123456\r\n\
                   Auto-Submitted: auto-generated\r\nList-Unsubscribe: <https://example.com/u>\r\n\r\n123456";
        assert_eq!(cat(raw), Category::Notifications);
        assert_eq!(explain(&sig(raw)).unwrap().0, "auto-submitted-from-robot");
    }

    #[test]
    fn bank_alert_is_notification() {
        let raw = "From: Banco <alerts@bank.example>\r\nTo: ana@example.com\r\nSubject: Card payment of 42,00 EUR\r\n\
                   X-Auto-Response-Suppress: All\r\n\r\nA payment was made";
        assert_eq!(cat(raw), Category::Notifications);
        assert_eq!(cat("From: security@bank.example\r\nSubject: New sign-in\r\n\r\nWas it you?"), Category::Notifications);
    }

    #[test]
    fn transactional_services_are_notifications() {
        assert_eq!(cat("From: receipts@app.example\r\nX-PM-Message-Id: 1c2d\r\n\r\nReceipt"), Category::Notifications);
        assert_eq!(cat("From: hello@app.example\r\nX-PM-Message-Id: 1c2d\r\n\r\nYour invoice"), Category::Notifications);
        assert_eq!(cat("From: web@site.example\r\nX-SG-EID: abc\r\nX-Mailer: PHPMailer 6.9\r\n\r\nReset"), Category::Notifications);
        assert_eq!(
            cat(
                "From: jira@company.example\r\nPrecedence: bulk\r\nAuto-Submitted: auto-generated\r\nX-JIRA-FingerPrint: 1a2b\r\n\r\nIssue updated"
            ),
            Category::Notifications
        );
    }

    #[test]
    fn dsn_bounce_is_notification() {
        let raw = "From: Mail Delivery System <MAILER-DAEMON@mx.example>\r\nTo: ana@example.com\r\n\
                   Subject: Undelivered Mail Returned to Sender\r\nAuto-Submitted: auto-replied\r\nMIME-Version: 1.0\r\n\
                   Content-Type: multipart/report; report-type=delivery-status; boundary=\"b\"\r\n\r\n\
                   --b\r\nContent-Type: text/plain\r\n\r\nThe mail could not be delivered.\r\n\
                   --b\r\nContent-Type: message/delivery-status\r\n\r\nReporting-MTA: dns; mx.example\r\n\r\n\
                   Final-Recipient: rfc822; x@y.example\r\nAction: failed\r\nStatus: 5.1.1\r\n\r\n--b--\r\n";
        let s = sig(raw);
        assert!(s.delivery_report);
        assert_eq!(classify(s), Category::Notifications);
        // Bounce without the MIME report wrapper: the sender gives it away.
        assert_eq!(cat("From: MAILER-DAEMON@mx.example\r\nSubject: failure notice\r\n\r\nSorry"), Category::Notifications);
    }

    #[test]
    fn auto_reply_is_notification() {
        assert_eq!(
            cat(
                "From: luis@empresa.example\r\nSubject: Fuera de la oficina\r\nAuto-Submitted: auto-replied\r\nPrecedence: bulk\r\n\r\nVuelvo el lunes"
            ),
            Category::Notifications
        );
    }

    #[test]
    fn calendar_invitation_is_notification() {
        let raw = "From: calendar@company.example\r\nSubject: Invitation: Weekly sync\r\nMIME-Version: 1.0\r\n\
                   Content-Type: multipart/mixed; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nYou are invited\r\n\
                   --b\r\nContent-Type: text/calendar; charset=utf-8; method=REQUEST\r\n\r\nBEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nEND:VCALENDAR\r\n--b--\r\n";
        assert!(sig(raw).calendar_method);
        assert_eq!(cat(raw), Category::Notifications);
    }

    #[test]
    fn replies_from_role_addresses_stay_primary() {
        // A person answering from a team mailbox, inside a conversation.
        assert_eq!(
            cat("From: billing@vendor.example\r\nIn-Reply-To: <q@me>\r\nSubject: Re: invoice question\r\n\r\nSure, fixed."),
            Category::Primary
        );
        // Words that merely contain a role word do not count.
        assert_eq!(cat("From: accountant.maria@firm.example\r\nSubject: Taxes\r\n\r\nHi"), Category::Primary);
        assert_eq!(cat("From: noelia@example.com\r\nSubject: Hola\r\n\r\nHi"), Category::Primary);
    }
}
