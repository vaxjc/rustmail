# Security policy

## Reporting a vulnerability

**Don't open a public issue.** Report it privately through GitHub's private vulnerability reporting:

<https://github.com/vaxjc/rustmail/security/advisories/new>
(the *Security* tab → *Report a vulnerability*).

If possible, include: the version or commit, the install method (Docker Compose, systemd…), steps
to reproduce, the impact and a minimal proof of concept. Don't include real personal data.

## What to expect

- An acknowledgement within **3 business days**.
- A first assessment (severity and plan) within **10 business days**.
- We'll keep you informed and, if you wish, credit you in the published advisory.
- We ask for a reasonable embargo (normally up to **90 days**) before public disclosure, which we'll
  coordinate with you.

## Scope

RustMail is software that each organization installs on its own server; **there is no hosted
service** at rustmail.co. In scope: the code in this repository (server, CLI, web app, installer
and the configurations in `deploy/`). Out of scope: specific third-party installations (contact their
administrator), issues that require administrator access to the server, and dependency bugs already
fixed in a released version (upgrade).

Please don't test against installations that aren't yours, and don't use denial of service, social
engineering or spam.

## Supported versions

While RustMail is at `0.x`, only the latest release receives security fixes.

Each installation publishes its own `/.well-known/security.txt`, configurable with
`RUSTMAIL_SECURITY_CONTACT` (see [docs/security.md](docs/security.md)).
