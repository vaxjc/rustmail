// Privacidad del correo (ver src/api/privacy.rs): preferencias, cuerpo con imágenes y ajustes de administración.
import { req, type Message } from "../../api";

export type RemoteImagesMode = "proxy" | "ask" | "never";

/** Informe que el servidor adjunta a cada mensaje HTML. */
export type PrivacyReport = {
  trackers: number;
  tracker_domains: string[];
  remote_images: number;
  images_blocked: boolean;
  links_cleaned: number;
  mode: RemoteImagesMode;
  sender_allowed: boolean;
  /** Se puede pulsar «Mostrar imágenes» (modo «preguntar»). */
  can_show: boolean;
};

export type SenderReport = {
  auth: "pass" | "fail" | "unknown";
  spoofed_org: boolean;
  first_time: boolean;
  lookalike: { domain: string; target: string; reason: "homoglyph" | "other_suffix" | "typo" | "embedded"; org: boolean } | null;
  punycode: { ascii: string; unicode: string } | null;
  reply_to: { address: string; domain: string } | null;
  /** Nombre visible engañoso: «PayPal <x@otro>», «jefe@empresa <x@otro>» (ver src/privacy/senders.rs). */
  display_name?: { kind: "address" | "brand" | "org"; claims: string; name: string } | null;
};

/** Mensaje con los campos de privacidad (opcionales: un servidor antiguo no los manda). */
export type PrivateMessage = Message & { privacy?: PrivacyReport | null; sender?: SenderReport | null };

export type PrivacyPrefs = { remote_images: RemoteImagesMode; confirm_links: boolean; allowed_senders: string[] };

export type AdminPrivacy = {
  ip_retention_days: number;
  allowed_days: number[];
  security_contact: string | null;
  security_contact_default: string;
  hsts: boolean;
  proxy_private_allowed: boolean;
};

let cached: Promise<PrivacyPrefs> | null = null;

export const privacyApi = {
  /** Preferencias del usuario (se piden una vez y se comparten entre mensajes). */
  prefs(fresh = false): Promise<PrivacyPrefs> {
    if (!cached || fresh) {
      cached = req<PrivacyPrefs>("GET", "/api/mail/privacy");
      cached.catch(() => (cached = null));
    }
    return cached;
  },
  async savePrefs(p: Partial<Pick<PrivacyPrefs, "remote_images" | "confirm_links">>) {
    const r = await req<PrivacyPrefs>("PUT", "/api/mail/privacy", p);
    cached = Promise.resolve(r);
    return r;
  },
  async allowSender(address: string) {
    const r = await req<PrivacyPrefs>("POST", "/api/mail/privacy/senders", { address });
    cached = Promise.resolve(r);
    return r;
  },
  async removeSender(address: string) {
    const r = await req<PrivacyPrefs>("DELETE", `/api/mail/privacy/senders/${encodeURIComponent(address)}`);
    cached = Promise.resolve(r);
    return r;
  },
  body: (messageId: string, showImages: boolean) =>
    req<{ html_body: string | null; privacy: PrivacyReport | null }>(
      "GET",
      `/api/mail/messages/${encodeURIComponent(messageId)}/body${showImages ? "?images=show" : ""}`,
    ),
  adminGet: () => req<AdminPrivacy>("GET", "/api/admin/privacy"),
  adminPut: (b: { ip_retention_days?: number; security_contact?: string }) => req<AdminPrivacy>("PUT", "/api/admin/privacy", b),
  adminCleanup: () => req<{ cleaned: { messages: number; sessions: number; security_events: number; jobs: number } }>("POST", "/api/admin/privacy/cleanup"),
};
