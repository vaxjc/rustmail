// Encryption of password-protected messages. Everything happens in the browser (WebCrypto):
// the server never sees the password, the key, or the text of the protected copy.
//
//   ikm      = PBKDF2-HMAC-SHA256(NFC password, 16-byte salt, 600 000 iterations) → 32 bytes
//   enc_key  = HKDF-SHA256(ikm, info "orbita-protegido-cifrado-v1") → AES-256-GCM
//   auth_key = HKDF-SHA256(ikm, info "orbita-protegido-acceso-v1")  → 32 bytes
//   verifier = hex(SHA-256(auth_key))   (the only thing the server stores to check)
//
// The content (JSON) is encrypted with AES-256-GCM, a random 12-byte IV and associated data
// "orbita-protegido-v1". To open it, the page sends the access key and the server (which rate-limits
// attempts) returns the ciphertext. WebCrypto has no XChaCha20 or Argon2: hence AES-GCM + PBKDF2.

export const ITERATIONS = 600_000;
const AAD = "orbita-protegido-v1";
const te = new TextEncoder();
const td = new TextDecoder();

type Bytes = Uint8Array<ArrayBuffer>;

function bytes(n: number): Bytes {
  return crypto.getRandomValues(new Uint8Array(new ArrayBuffer(n)));
}

function utf8(s: string): Bytes {
  const e = te.encode(s);
  const out = new Uint8Array(new ArrayBuffer(e.length));
  out.set(e);
  return out;
}

export function toB64(data: ArrayBuffer | Uint8Array): string {
  const u = data instanceof Uint8Array ? data : new Uint8Array(data);
  let s = "";
  for (let i = 0; i < u.length; i += 0x8000) s += String.fromCharCode(...u.subarray(i, i + 0x8000));
  return btoa(s);
}

export function fromB64(s: string): Bytes {
  const bin = atob(s);
  const out = new Uint8Array(new ArrayBuffer(bin.length));
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

const hex = (buf: ArrayBuffer) => [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, "0")).join("");

export type Keys = { enc: CryptoKey; auth: Bytes };

/** Keys from the password (takes ~0.5–1 s on purpose). */
export async function deriveKeys(password: string, salt: Bytes, iterations: number): Promise<Keys> {
  const base = await crypto.subtle.importKey("raw", utf8(password.normalize("NFC")), "PBKDF2", false, ["deriveBits"]);
  const ikm = await crypto.subtle.deriveBits({ name: "PBKDF2", salt, iterations, hash: "SHA-256" }, base, 256);
  const hk = await crypto.subtle.importKey("raw", ikm, "HKDF", false, ["deriveKey", "deriveBits"]);
  const noSalt = new Uint8Array(new ArrayBuffer(0));
  const enc = await crypto.subtle.deriveKey(
    { name: "HKDF", hash: "SHA-256", salt: noSalt, info: utf8("orbita-protegido-cifrado-v1") },
    hk,
    { name: "AES-GCM", length: 256 },
    false,
    ["encrypt", "decrypt"],
  );
  const auth = new Uint8Array(await crypto.subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt: noSalt, info: utf8("orbita-protegido-acceso-v1") }, hk, 256));
  return { enc, auth };
}

export async function verifierOf(auth: Bytes): Promise<string> {
  return hex(await crypto.subtle.digest("SHA-256", auth));
}

export async function encryptJson(key: CryptoKey, value: unknown): Promise<{ iv: string; ciphertext: string }> {
  const iv = bytes(12);
  const ct = await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: utf8(AAD) }, key, utf8(JSON.stringify(value)));
  return { iv: toB64(iv), ciphertext: toB64(ct) };
}

export async function decryptJson<T>(key: CryptoKey, iv: string, ciphertext: string): Promise<T> {
  const pt = await crypto.subtle.decrypt({ name: "AES-GCM", iv: fromB64(iv), additionalData: utf8(AAD) }, key, fromB64(ciphertext));
  return JSON.parse(td.decode(pt)) as T;
}

/** Full protection for a new message: salt, keys, verifier and ciphertext. */
export async function protect(password: string, payload: unknown) {
  const salt = bytes(16);
  const keys = await deriveKeys(password, salt, ITERATIONS);
  const { iv, ciphertext } = await encryptJson(keys.enc, payload);
  return { salt: toB64(salt), iterations: ITERATIONS, iv, ciphertext, verifier: await verifierOf(keys.auth) };
}

export type ProtectedAttachment = { filename: string; content_type: string; size: number; data: string };
/** What is encrypted in a protected message. */
export type ProtectedPayload = {
  v: 1;
  subject: string;
  html: string;
  text: string;
  from: { name: string | null; email: string };
  sent_at: number;
  attachments: ProtectedAttachment[];
};
/** What is encrypted in a secure reply. */
export type ReplyPayload = { v: 1; text: string; sent_at: number };
