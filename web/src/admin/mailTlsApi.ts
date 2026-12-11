// Cliente de la API de cifrado del correo entrante (ver src/api/mail_tls.rs y docs/recepcion-de-correo.md).
import { req, type InboundMode } from "../api";

export type AcmeChallenge = "auto" | "http-01" | "dns-01";
export type AcmeSettings = { enabled: boolean; email: string; staging: boolean; challenge: AcmeChallenge; directory_url?: string };

export type MailCert = {
  source: "files" | "acme";
  subject: string;
  names: string[];
  issuer: string;
  not_before: number;
  not_after: number;
  days_left: number;
  covers_hostname: boolean;
  self_signed: boolean;
  staging: boolean;
  /** Por qué un remitente con MTA-STS en «enforce» no lo aceptaría (o null si lo aceptaría). */
  trusted_problem: string | null;
};

export type MailTlsOverview = {
  hostname: string;
  starttls: boolean;
  implicit_tls_addr: string | null;
  smtp_addr: string;
  files: { cert: string | null; key: string | null; error: string | null; reload_secs: number } | null;
  cert: MailCert | null;
  acme: {
    settings: AcmeSettings;
    directory: string;
    available: boolean;
    name_problem: string | null;
    status: {
      running: boolean;
      last_attempt_at: number | null;
      last_success_at: number | null;
      last_error: string | null;
      failures: number;
      next_check_at: number | null;
      last_method: string | null;
    };
    rotation_pending: boolean;
    renew_before_days: number;
  };
  dane: { name: string; current: string | null; next: string | null };
  cloudflare_connected: boolean;
  inbound_mode: InboundMode;
};

export type MtaStsMode = "off" | "testing" | "enforce";
export type MtaStsServed = { mode: "testing" | "enforce" | "none"; mx: string[]; max_age: number; text: string; id: string; retire_until: number | null };
export type DomainMailTls = {
  domain: string;
  mode: MtaStsMode;
  max_age: number;
  served: MtaStsServed | null;
  policy_url: string;
  records: { kind: string; host: string; value: string }[];
  tlsa: { name: string; values: string[] } | null;
  enforce_problem: string | null;
  tlsrpt_address: string;
  cloudflare_connected: boolean;
  inbound_mode: InboundMode;
};

export type TlsFailure = { result_type: string; sending_mta_ip: string | null; receiving_mx: string | null; count: number };
export type TlsReports = {
  since: number;
  orgs: { org: string; reports: number; success: number; failure: number; last_end: number; failure_types: [string, number][] }[];
  recent: { id: string; domain: string; org: string; policy_type: string; start: number; end: number; success: number; failure: number; failures: TlsFailure[] }[];
};

export type TlsStep = { step: string; status: "ok" | "skip" | "warn" | "error"; detail: string };

export const mailTlsApi = {
  overview: () => req<MailTlsOverview>("GET", "/api/admin/mail-tls"),
  saveAcme: (s: { enabled: boolean; email: string; staging: boolean; challenge: AcmeChallenge }) =>
    req<MailTlsOverview>("PUT", "/api/admin/mail-tls/acme", s),
  renew: () => req<MailTlsOverview>("POST", "/api/admin/mail-tls/acme/renew"),
  rotateKey: () => req<MailTlsOverview>("POST", "/api/admin/mail-tls/acme/rotate-key"),
  reports: () => req<TlsReports>("GET", "/api/admin/mail-tls/reports"),
  domain: (id: string) => req<DomainMailTls>("GET", `/api/admin/domains/${id}/mail-tls`),
  setDomain: (id: string, mode: MtaStsMode, max_age: number) => req<DomainMailTls>("PUT", `/api/admin/domains/${id}/mail-tls`, { mode, max_age }),
  publishCloudflare: (id: string) =>
    req<{ ok: boolean; error?: string; steps: TlsStep[] }>("POST", `/api/admin/domains/${id}/mail-tls/cloudflare`),
};
