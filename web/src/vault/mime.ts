// MIME for the Vault and PGP: building PGP/MIME (RFC 3156, encrypted and signed, with protected headers)
// and reading what arrives: encrypted PGP/MIME, signed PGP/MIME, "inline" PGP (encrypted or clear-signed) or
// normal mail. Content parsing (text, HTML, attachments) is done by postal-mime (MIT-0).

import PostalMime from "postal-mime";
import type * as openpgp from "openpgp";
import { t as tr } from "./i18n";
import { bytes, copy, decrypt, encryptArmored, fromUtf8, toB64, utf8, verifyCleartext, verifyDetached, type Bytes, type Signature } from "./crypto";

// ---------- reading ----------

export type Part = { headers: Map<string, string>; headerText: string; body: string; raw: string };
export type ShownAttachment = { filename: string; contentType: string; size: number; data: Bytes };
export type PgpState = { encrypted: boolean; signature: Signature; signer?: string };
export type Shown = {
  subject: string | null;
  text: string | null;
  html: string | null;
  attachments: ShownAttachment[];
  pgp: PgpState;
  /** Headers of the whole message (for replying). */
  messageId?: string;
  references?: string;
};

/** Bytes ⇄ "binary" string (one character per byte): lets MIME parts be cut without altering bytes. */
export function latin1(u: Uint8Array): string {
  let s = "";
  for (let i = 0; i < u.length; i += 0x8000) s += String.fromCharCode(...u.subarray(i, i + 0x8000));
  return s;
}
export function fromLatin1(s: string): Bytes {
  const out = new Uint8Array(new ArrayBuffer(s.length));
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i) & 0xff;
  return out;
}

export function splitPart(raw: string): Part {
  const m = /\r?\n\r?\n/.exec(raw);
  const headerText = m ? raw.slice(0, m.index) : raw;
  const body = m ? raw.slice(m.index + m[0].length) : "";
  const headers = new Map<string, string>();
  for (const line of headerText.replace(/\r?\n[ \t]+/g, " ").split(/\r?\n/)) {
    const i = line.indexOf(":");
    if (i > 0) {
      const k = line.slice(0, i).trim().toLowerCase();
      if (!headers.has(k)) headers.set(k, line.slice(i + 1).trim());
    }
  }
  return { headers, headerText, body, raw };
}

export function param(value: string | undefined, name: string): string | null {
  if (!value) return null;
  const re = new RegExp(`(?:^|;)\\s*${name}\\s*=\\s*(?:"([^"]*)"|([^;\\s]*))`, "i");
  const m = re.exec(value);
  return m ? (m[1] ?? m[2] ?? null) : null;
}

const mediaType = (p: Part) => (p.headers.get("content-type") ?? "text/plain").split(";")[0].trim().toLowerCase();

/** Parts of a multipart as is (without the boundary line). RFC 2046: the CRLF before the boundary belongs to it. */
export function multipartParts(p: Part): string[] {
  const boundary = param(p.headers.get("content-type"), "boundary");
  if (!boundary) return [];
  const delim = `--${boundary}`;
  const out: string[] = [];
  const lines = p.body.split(/(?<=\n)/);
  let cur: string[] | null = null;
  for (const line of lines) {
    const t = line.replace(/\r?\n$/, "");
    if (t === delim || t === `${delim}--`) {
      if (cur) {
        const s = cur.join("");
        out.push(s.replace(/\r?\n$/, ""));
      }
      if (t === `${delim}--`) {
        cur = null;
        break;
      }
      cur = [];
    } else if (cur) cur.push(line);
  }
  return out;
}

function decodeTransfer(p: Part): Bytes {
  const enc = (p.headers.get("content-transfer-encoding") ?? "").toLowerCase();
  if (enc === "base64") {
    const bin = atob(p.body.replace(/[^A-Za-z0-9+/=]/g, ""));
    return fromLatin1(bin);
  }
  if (enc === "quoted-printable") {
    return fromLatin1(p.body.replace(/=\r?\n/g, "").replace(/=([0-9A-Fa-f]{2})/g, (_, h: string) => String.fromCharCode(parseInt(h, 16))));
  }
  return fromLatin1(p.body);
}

const PGP_MSG = /-----BEGIN PGP MESSAGE-----[\s\S]*?-----END PGP MESSAGE-----/;
const PGP_SIGNED = /-----BEGIN PGP SIGNED MESSAGE-----[\s\S]*?-----END PGP SIGNATURE-----/;

async function render(raw: Bytes, pgp: PgpState): Promise<Shown> {
  const email = await PostalMime.parse(copy(raw));
  const part = splitPart(latin1(raw.subarray(0, Math.min(raw.length, 64 * 1024))));
  return {
    subject: email.subject ?? null,
    text: email.text ?? null,
    html: email.html ?? null,
    attachments: (email.attachments ?? []).map((a) => {
      const content = a.content as ArrayBuffer | Uint8Array | string;
      const data = typeof content === "string" ? utf8(content) : copy(content instanceof Uint8Array ? content : new Uint8Array(content));
      return { filename: a.filename ?? tr("mime.attachment"), contentType: a.mimeType ?? "application/octet-stream", size: data.length, data };
    }),
    pgp,
    messageId: part.headers.get("message-id"),
    references: part.headers.get("references"),
  };
}

export type Keys = { privateKey?: openpgp.PrivateKey; verify: (fromEmail: string) => Promise<openpgp.PublicKey[]> };

/**
 * Reads a MIME (already decrypted from the Vault or as it arrived) and removes the OpenPGP layer if there is one.
 * `fromEmail` is the sender: their known keys are used to verify the signature.
 */
export async function readMime(raw: Bytes, fromEmail: string, keys: Keys): Promise<Shown> {
  const top = splitPart(latin1(raw));
  const ct = top.headers.get("content-type");
  const type = mediaType(top);

  // Encrypted PGP/MIME (RFC 3156 §4).
  if (type === "multipart/encrypted" && /application\/pgp-encrypted/i.test(param(ct, "protocol") ?? "")) {
    const parts = multipartParts(top);
    const payload = parts.map(splitPart).find((p) => mediaType(p) === "application/octet-stream") ?? (parts[1] ? splitPart(parts[1]) : null);
    if (!payload) throw new Error(tr("mime.incomplete"));
    if (!keys.privateKey) throw new LockedError();
    const verifyWith = await keys.verify(fromEmail);
    const d = await decrypt(fromUtf8(decodeTransfer(payload)), keys.privateKey, verifyWith);
    const inner = await readMime(d.data, fromEmail, keys);
    // A signature inside (encrypted multipart/signed) counts too.
    const signature = d.signature !== "none" ? d.signature : inner.pgp.signature;
    const shown = { ...inner, pgp: { encrypted: true, signature, signer: d.signer ?? inner.pgp.signer } };
    // Protected headers: the inner subject replaces the outer "...".
    if (!shown.subject) shown.subject = splitPart(latin1(d.data.subarray(0, 16 * 1024))).headers.get("subject") ?? null;
    return { ...shown, messageId: top.headers.get("message-id") ?? shown.messageId, references: top.headers.get("references") ?? shown.references };
  }

  // Signed PGP/MIME (RFC 3156 §5): the signature covers the first part, byte for byte with CRLF.
  if (type === "multipart/signed" && /application\/pgp-signature/i.test(param(ct, "protocol") ?? "")) {
    const parts = multipartParts(top);
    if (parts.length >= 2) {
      const signed = parts[0].replace(/\r?\n/g, "\r\n");
      const sigPart = splitPart(parts[1]);
      const verifyWith = await keys.verify(fromEmail);
      const v = await verifyDetached(fromLatin1(signed), fromUtf8(decodeTransfer(sigPart)), verifyWith).catch(() => ({ signature: "invalid" as Signature, signer: undefined }));
      const inner = await readMime(fromLatin1(parts[0]), fromEmail, keys);
      const shown = await render(raw, { encrypted: inner.pgp.encrypted, signature: v.signature, signer: v.signer });
      return { ...shown, text: inner.text, html: inner.html, attachments: inner.attachments.length ? inner.attachments : shown.attachments.filter((a) => !/pgp-signature/i.test(a.contentType)) };
    }
  }

  const shown = await render(raw, { encrypted: false, signature: "none" });
  const text = shown.text ?? "";

  // Inline PGP: an encrypted or signed block in the text body.
  const enc = PGP_MSG.exec(text);
  if (enc) {
    if (!keys.privateKey) throw new LockedError();
    const verifyWith = await keys.verify(fromEmail);
    const d = await decrypt(enc[0], keys.privateKey, verifyWith);
    const inner = fromUtf8(d.data);
    return { ...shown, text: text.replace(enc[0], inner), html: null, pgp: { encrypted: true, signature: d.signature, signer: d.signer } };
  }
  const sig = PGP_SIGNED.exec(text);
  if (sig) {
    const verifyWith = await keys.verify(fromEmail);
    const v = await verifyCleartext(sig[0], verifyWith).catch(() => ({ text: sig[0], signature: "invalid" as Signature, signer: undefined }));
    return { ...shown, text: text.replace(sig[0], v.text), html: null, pgp: { encrypted: false, signature: v.signature, signer: v.signer } };
  }
  // Encrypted .pgp/.asc attachments (some clients): left as attachments; the user downloads them.
  return shown;
}

export class LockedError extends Error {
  constructor() {
    super(tr("err.locked"));
    this.name = "LockedError";
  }
}

/** Does it look OpenPGP-encrypted (without decrypting it)? For the list and to decide whether the key is needed. */
export function looksPgp(text: string | null | undefined): boolean {
  return !!text && text.includes("-----BEGIN PGP MESSAGE-----");
}

// ---------- building ----------

export type OutgoingAttachment = { filename: string; contentType: string; data: Uint8Array };
export type Outgoing = {
  from: string;
  fromName?: string;
  to: string[];
  cc: string[];
  subject: string;
  text: string;
  html: string | null;
  attachments: OutgoingAttachment[];
  inReplyTo?: string;
  references?: string;
  /** Own public key in armour to attach it (optional). */
  attachKey?: string;
};

const CRLF = "\r\n";

function encodeWord(s: string): string {
  // eslint-disable-next-line no-control-regex
  if (/^[\x20-\x7e]*$/.test(s)) return s;
  return `=?UTF-8?B?${toB64(utf8(s))}?=`;
}

function address(email: string, name?: string): string {
  if (!name) return email;
  const n = /[",;<>@()]/.test(name) && /^[\x20-\x7e]*$/.test(name) ? `"${name.replace(/(["\\])/g, "\\$1")}"` : encodeWord(name);
  return `${n} <${email}>`;
}

function b64Lines(data: Uint8Array): string {
  return toB64(data).replace(/(.{76})/g, `$1${CRLF}`);
}

function boundary(): string {
  return `rustmail-${toB64(bytes(12)).replace(/[^A-Za-z0-9]/g, "")}`;
}

function filenameParam(name: string): string {
  // eslint-disable-next-line no-control-regex
  if (/^[\x20-\x7e]*$/.test(name) && !/["\\]/.test(name)) return `filename="${name}"`;
  return `filename*=UTF-8''${encodeURIComponent(name)}`;
}

export function messageId(fromEmail: string): string {
  const domain = fromEmail.split("@")[1] ?? "rustmail.invalid";
  return `<${toB64(bytes(15)).replace(/[^A-Za-z0-9]/g, "")}@${domain}>`;
}

function rfc2822Date(d = new Date()): string {
  return d.toUTCString().replace("GMT", "+0000");
}

/** Inner body (what gets encrypted), with protected headers ("protected-headers=v1"). */
export function buildInner(m: Outgoing, mid: string, date: string): string {
  const mixed = boundary();
  const alt = boundary();
  const head = [
    `Content-Type: multipart/mixed; boundary="${mixed}"; protected-headers="v1"`,
    `From: ${address(m.from, m.fromName)}`,
    `To: ${m.to.join(", ")}`,
    ...(m.cc.length ? [`Cc: ${m.cc.join(", ")}`] : []),
    `Subject: ${encodeWord(m.subject)}`,
    `Date: ${date}`,
    `Message-ID: ${mid}`,
  ];
  const textPart = [`Content-Type: text/plain; charset=utf-8`, `Content-Transfer-Encoding: base64`, "", b64Lines(utf8(m.text))].join(CRLF);
  const body = m.html
    ? [
        `Content-Type: multipart/alternative; boundary="${alt}"`,
        "",
        `--${alt}`,
        textPart,
        `--${alt}`,
        `Content-Type: text/html; charset=utf-8`,
        `Content-Transfer-Encoding: base64`,
        "",
        b64Lines(utf8(m.html)),
        `--${alt}--`,
      ].join(CRLF)
    : textPart;
  const parts = [body];
  for (const a of m.attachments) {
    parts.push(
      [
        `Content-Type: ${a.contentType || "application/octet-stream"}`,
        `Content-Disposition: attachment; ${filenameParam(a.filename)}`,
        `Content-Transfer-Encoding: base64`,
        "",
        b64Lines(a.data),
      ].join(CRLF),
    );
  }
  if (m.attachKey) {
    parts.push([`Content-Type: application/pgp-keys`, `Content-Disposition: attachment; filename="clave-publica.asc"`, "", m.attachKey.replace(/\r?\n/g, CRLF)].join(CRLF));
  }
  return [...head, "", ...parts.flatMap((p) => [`--${mixed}`, p]), `--${mixed}--`, ""].join(CRLF);
}

/** Encrypted and signed PGP/MIME (RFC 3156 §6.2: signature and encryption in a single OpenPGP message). */
export async function buildEncrypted(m: Outgoing, to: openpgp.PublicKey[], signWith: openpgp.PrivateKey): Promise<{ raw: string; inner: string; messageId: string }> {
  const mid = messageId(m.from);
  const date = rfc2822Date();
  const inner = buildInner(m, mid, date);
  const armored = await encryptArmored(utf8(inner), to, signWith);
  const outer = boundary();
  const head = [
    `From: ${address(m.from, m.fromName)}`,
    `To: ${m.to.join(", ")}`,
    ...(m.cc.length ? [`Cc: ${m.cc.join(", ")}`] : []),
    // Real subject only inside (protected headers).
    `Subject: ...`,
    `Date: ${date}`,
    `Message-ID: ${mid}`,
    ...(m.inReplyTo ? [`In-Reply-To: ${m.inReplyTo}`] : []),
    ...(m.references ? [`References: ${m.references}`] : []),
    `MIME-Version: 1.0`,
    `Content-Type: multipart/encrypted; protocol="application/pgp-encrypted"; boundary="${outer}"`,
  ];
  const raw = [
    ...head,
    "",
    tr("mime.preamble"),
    `--${outer}`,
    `Content-Type: application/pgp-encrypted`,
    `Content-Description: PGP/MIME version identification`,
    "",
    "Version: 1",
    "",
    `--${outer}`,
    `Content-Type: application/octet-stream; name="encrypted.asc"`,
    `Content-Description: OpenPGP encrypted message`,
    `Content-Disposition: inline; filename="encrypted.asc"`,
    "",
    armored.replace(/\r?\n/g, CRLF).trimEnd(),
    "",
    `--${outer}--`,
    "",
  ].join(CRLF);
  return { raw, inner, messageId: mid };
}

/** Plain text from the editor's HTML (for the text/plain part). */
export function htmlToText(html: string): string {
  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("br").forEach((b) => b.replaceWith("\n"));
  doc.querySelectorAll("p, div, li, tr, h1, h2, h3, blockquote").forEach((e) => e.append("\n"));
  return (doc.body.textContent ?? "").replace(/\n{3,}/g, "\n\n").trim();
}
