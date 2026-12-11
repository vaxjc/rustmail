// Bóveda y PGP: criptografía del navegador. El servidor solo guarda lo que sale de aquí ya cifrado.
//
// Claves (todo con WebCrypto salvo OpenPGP, que hace OpenPGP.js, LGPL-3.0-o-posterior):
//
//   K               = 32 bytes aleatorios. Cifra la clave privada OpenPGP (sin contraseña propia):
//   secret_blob     = AES-256-GCM(K, clave privada en binario)         datos asociados "orbita-boveda-secreta-v1"
//   password_wrap   = AES-256-GCM(PBKDF2-SHA256(contraseña NFC, sal, 600 000), K)   "orbita-boveda-contraseña-v1"
//   recovery_wrap   = AES-256-GCM(HKDF-SHA256(entropía BIP39 de 256 bits), K)       "orbita-boveda-frase-v1"
//
// Cambiar la contraseña o la frase solo vuelve a envolver K; renovar la caducidad vuelve a cifrar la privada
// con la misma K. WebCrypto no tiene Argon2id y la CSP de RustMail no permite WebAssembly, así que se usa
// PBKDF2 con 600 000 iteraciones (la recomendación de OWASP para PBKDF2-HMAC-SHA256).
//
// Las claves son Curve25519 «legacy» (EdDSA + ECDH, formato v4): las que entiende GnuPG 2.2/2.4 y casi
// cualquier cliente OpenPGP. Las de RFC 9580 (X25519/Ed25519 v6) aún no las lee GnuPG.

import * as openpgp from "openpgp";
import { entropyToMnemonic, mnemonicToEntropy, validateMnemonic } from "@scure/bip39";
import { wordlist as spanish } from "@scure/bip39/wordlists/spanish.js";

export type Bytes = Uint8Array<ArrayBuffer>;
export type WrappedBlob = { v: 1; alg: "AES-256-GCM"; iv: string; ct: string; kdf?: "pbkdf2-sha256" | "hkdf-bip39"; salt?: string; iter?: number };

export const PBKDF2_ITERATIONS = 600_000;
const AAD_SECRET = "orbita-boveda-secreta-v1";
const AAD_PASSWORD = "orbita-boveda-contraseña-v1";
const AAD_PHRASE = "orbita-boveda-frase-v1";
const te = new TextEncoder();
const td = new TextDecoder();

// ---------- utilidades ----------

export function bytes(n: number): Bytes {
  return crypto.getRandomValues(new Uint8Array(new ArrayBuffer(n)));
}

export function copy(u: Uint8Array): Bytes {
  const out = new Uint8Array(new ArrayBuffer(u.length));
  out.set(u);
  return out;
}

export function utf8(s: string): Bytes {
  return copy(te.encode(s));
}

export function fromUtf8(u: Uint8Array): string {
  return td.decode(u);
}

export function toB64(data: ArrayBuffer | Uint8Array): string {
  const u = data instanceof Uint8Array ? data : new Uint8Array(data);
  let s = "";
  for (let i = 0; i < u.length; i += 0x8000) s += String.fromCharCode(...u.subarray(i, i + 0x8000));
  return btoa(s);
}

export function fromB64(s: string): Bytes {
  const bin = atob(s.replace(/\s+/g, ""));
  const out = new Uint8Array(new ArrayBuffer(bin.length));
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

async function aesKey(raw: Bytes, usage: KeyUsage[] = ["encrypt", "decrypt"]): Promise<CryptoKey> {
  return crypto.subtle.importKey("raw", raw, "AES-GCM", false, usage);
}

export async function seal(key: CryptoKey, data: Bytes, aad: string, extra: Partial<WrappedBlob> = {}): Promise<WrappedBlob> {
  const iv = bytes(12);
  const ct = await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: utf8(aad) }, key, data);
  return { v: 1, alg: "AES-256-GCM", ...extra, iv: toB64(iv), ct: toB64(ct) };
}

export async function open(key: CryptoKey, blob: WrappedBlob, aad: string): Promise<Bytes> {
  const pt = await crypto.subtle.decrypt({ name: "AES-GCM", iv: fromB64(blob.iv), additionalData: utf8(aad) }, key, fromB64(blob.ct));
  return new Uint8Array(pt);
}

// ---------- K y sus envoltorios ----------

async function passwordKey(password: string, salt: Bytes, iterations: number): Promise<CryptoKey> {
  const base = await crypto.subtle.importKey("raw", utf8(password.normalize("NFC")), "PBKDF2", false, ["deriveKey"]);
  return crypto.subtle.deriveKey({ name: "PBKDF2", hash: "SHA-256", salt, iterations }, base, { name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
}

async function phraseKey(entropy: Bytes): Promise<CryptoKey> {
  const base = await crypto.subtle.importKey("raw", entropy, "HKDF", false, ["deriveKey"]);
  return crypto.subtle.deriveKey(
    { name: "HKDF", hash: "SHA-256", salt: utf8("orbita-boveda"), info: utf8(AAD_PHRASE) },
    base,
    { name: "AES-GCM", length: 256 },
    false,
    ["encrypt", "decrypt"],
  );
}

export async function wrapWithPassword(k: Bytes, password: string, iterations = PBKDF2_ITERATIONS): Promise<WrappedBlob> {
  const salt = bytes(16);
  return seal(await passwordKey(password, salt, iterations), k, AAD_PASSWORD, { kdf: "pbkdf2-sha256", salt: toB64(salt), iter: iterations });
}

export async function unwrapWithPassword(blob: WrappedBlob, password: string): Promise<Bytes> {
  if (blob.kdf !== "pbkdf2-sha256" || !blob.salt || !blob.iter) throw new Error("Formato de clave no reconocido");
  if (blob.iter < 100_000 || blob.iter > 10_000_000) throw new Error("Parámetros de derivación fuera de rango");
  try {
    return await open(await passwordKey(password, fromB64(blob.salt), blob.iter), blob, AAD_PASSWORD);
  } catch {
    throw new Error("La contraseña no abre tu clave");
  }
}

export async function wrapWithPhrase(k: Bytes, phrase: string): Promise<WrappedBlob> {
  return seal(await phraseKey(phraseEntropy(phrase)), k, AAD_PHRASE, { kdf: "hkdf-bip39" });
}

export async function unwrapWithPhrase(blob: WrappedBlob, phrase: string): Promise<Bytes> {
  const entropy = phraseEntropy(phrase);
  try {
    return await open(await phraseKey(entropy), blob, AAD_PHRASE);
  } catch {
    throw new Error("La frase es válida pero no corresponde a esta cuenta");
  }
}

// ---------- frase de recuperación (BIP39, lista española, 24 palabras) ----------

const plain = (w: string) => w.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();
const BY_PLAIN = new Map(spanish.map((w) => [plain(w), w]));

export function newPhrase(): string {
  return entropyToMnemonic(bytes(32), spanish);
}

/** Palabras canónicas a partir de lo que se escribió: sin importar tildes, mayúsculas ni espacios de más. */
export function canonicalWords(input: string): string[] {
  return input
    .trim()
    .split(/[\s,.;]+/)
    .filter(Boolean)
    .map((w) => BY_PLAIN.get(plain(w)) ?? w);
}

export function phraseProblem(input: string): string | null {
  const words = canonicalWords(input);
  if (words.length !== 24) return `La frase tiene 24 palabras (has escrito ${words.length}).`;
  const unknown = words.filter((w) => !BY_PLAIN.has(plain(w)));
  if (unknown.length) return `Estas palabras no son de la lista: ${unknown.slice(0, 3).join(", ")}.`;
  if (!validateMnemonic(words.join(" "), spanish)) return "Alguna palabra está mal o fuera de orden (la comprobación final no coincide).";
  return null;
}

function phraseEntropy(input: string): Bytes {
  const problem = phraseProblem(input);
  if (problem) throw new Error(problem);
  return copy(mnemonicToEntropy(canonicalWords(input).join(" "), spanish));
}

/** Tres posiciones distintas (1–24) para confirmar que se apuntó la frase. */
export function pickCheckPositions(n = 3): number[] {
  const out = new Set<number>();
  const r = bytes(16);
  let i = 0;
  while (out.size < n) out.add((r[i++ % r.length] + i) % 24);
  return [...out].sort((a, b) => a - b);
}

export function wordMatches(expected: string, typed: string): boolean {
  return plain(expected) === plain(typed.trim());
}

// ---------- clave OpenPGP ----------

export type Unlocked = { k: Bytes; privateKey: openpgp.PrivateKey; publicKey: openpgp.PublicKey };

export type Enrolment = {
  phrase: string;
  publicArmored: string;
  fingerprint: string;
  body: { public_key: string; secret_blob: WrappedBlob; password_wrap: WrappedBlob; recovery_wrap: WrappedBlob };
  unlocked: Unlocked;
};

/** Caducidad por defecto: 2 años (se renueva desde Configuración sin cambiar de clave). */
export const KEY_LIFETIME_SECONDS = 2 * 365 * 86400;

export async function generateUserKey(name: string, email: string, password: string, iterations = PBKDF2_ITERATIONS): Promise<Enrolment> {
  const { privateKey, publicKey } = await openpgp.generateKey({
    type: "ecc",
    curve: "curve25519Legacy",
    userIDs: [{ name, email }],
    keyExpirationTime: KEY_LIFETIME_SECONDS,
    format: "object",
  });
  const k = bytes(32);
  const phrase = newPhrase();
  const secret_blob = await seal(await aesKey(k), copy(privateKey.write()), AAD_SECRET);
  return {
    phrase,
    publicArmored: publicKey.armor(),
    fingerprint: publicKey.getFingerprint().toUpperCase(),
    body: { public_key: publicKey.armor(), secret_blob, password_wrap: await wrapWithPassword(k, password, iterations), recovery_wrap: await wrapWithPhrase(k, phrase) },
    unlocked: { k, privateKey, publicKey },
  };
}

export async function openSecret(k: Bytes, secretBlob: WrappedBlob): Promise<Unlocked> {
  let bin: Bytes;
  try {
    bin = await open(await aesKey(k), secretBlob, AAD_SECRET);
  } catch {
    throw new Error("No se pudo abrir la clave privada");
  }
  const privateKey = await openpgp.readPrivateKey({ binaryKey: bin });
  return { k, privateKey, publicKey: privateKey.toPublic() };
}

export async function sealSecret(k: Bytes, privateKey: openpgp.PrivateKey): Promise<WrappedBlob> {
  return seal(await aesKey(k), copy(privateKey.write()), AAD_SECRET);
}

/** Renueva la caducidad (misma clave, misma huella) por otros dos años. */
export async function renewKey(u: Unlocked): Promise<{ privateKey: openpgp.PrivateKey; publicArmored: string; secret_blob: WrappedBlob }> {
  const user = await u.privateKey.getPrimaryUser();
  const reformatted = await openpgp.reformatKey({
    privateKey: u.privateKey,
    userIDs: [{ name: user.user.userID?.name ?? "", email: user.user.userID?.email ?? "" }],
    keyExpirationTime: KEY_LIFETIME_SECONDS,
    format: "object",
  });
  return { privateKey: reformatted.privateKey, publicArmored: reformatted.publicKey.armor(), secret_blob: await sealSecret(u.k, reformatted.privateKey) };
}

export async function readPublic(armoredOrBinary: string | Uint8Array): Promise<openpgp.PublicKey> {
  if (typeof armoredOrBinary === "string") return openpgp.readKey({ armoredKey: armoredOrBinary });
  return openpgp.readKey({ binaryKey: armoredOrBinary });
}

export async function keyInfo(key: openpgp.PublicKey | openpgp.PrivateKey) {
  const exp = await key.getExpirationTime();
  return {
    fingerprint: key.getFingerprint().toUpperCase(),
    created: key.getCreationTime(),
    expires: exp instanceof Date ? exp : null,
    emails: key.getUserIDs(),
  };
}

export function groupFingerprint(f: string): string {
  return f.toUpperCase().replace(/[^0-9A-F]/g, "").replace(/(.{4})/g, "$1 ").trim();
}

// ---------- cifrar y descifrar ----------

export async function encryptBinary(data: Uint8Array, to: openpgp.PublicKey[], signWith?: openpgp.PrivateKey): Promise<Bytes> {
  const message = await openpgp.createMessage({ binary: copy(data) });
  const out = await openpgp.encrypt({ message, encryptionKeys: to, signingKeys: signWith, format: "binary" });
  return copy(out as Uint8Array);
}

export async function encryptArmored(data: Uint8Array, to: openpgp.PublicKey[], signWith?: openpgp.PrivateKey): Promise<string> {
  const message = await openpgp.createMessage({ binary: copy(data) });
  return (await openpgp.encrypt({ message, encryptionKeys: to, signingKeys: signWith, format: "armored" })) as string;
}

export type Signature = "none" | "valid" | "invalid" | "unknown_key";

export type Decrypted = { data: Bytes; signature: Signature; signer?: string };

async function readAny(input: Uint8Array | string): Promise<openpgp.Message<Uint8Array>> {
  if (typeof input === "string") return (await openpgp.readMessage({ armoredMessage: input })) as openpgp.Message<Uint8Array>;
  // Binario o armadura dentro de bytes.
  const head = fromUtf8(input.subarray(0, 64));
  if (head.includes("-----BEGIN PGP MESSAGE-----")) return (await openpgp.readMessage({ armoredMessage: fromUtf8(input) })) as openpgp.Message<Uint8Array>;
  return openpgp.readMessage({ binaryMessage: copy(input) });
}

export async function signatureState(sigs: openpgp.VerifyMessageResult["signatures"], known: openpgp.PublicKey[]): Promise<{ signature: Signature; signer?: string }> {
  if (!sigs.length) return { signature: "none" };
  const s = sigs[0];
  const signer = s.keyID.toHex().toUpperCase();
  const knownKey = known.some((k) => k.getKeys(s.keyID).length > 0);
  if (!knownKey) return { signature: "unknown_key", signer };
  try {
    await s.verified;
    return { signature: "valid", signer };
  } catch {
    return { signature: "invalid", signer };
  }
}

export async function decrypt(input: Uint8Array | string, key: openpgp.PrivateKey, verifyWith: openpgp.PublicKey[] = []): Promise<Decrypted> {
  const message = await readAny(input);
  const r = await openpgp.decrypt({ message, decryptionKeys: key, verificationKeys: verifyWith.length ? verifyWith : undefined, format: "binary", expectSigned: false });
  const sig = await signatureState(r.signatures, verifyWith);
  return { data: copy(r.data as Uint8Array), ...sig };
}

export async function signDetached(data: Uint8Array, key: openpgp.PrivateKey): Promise<string> {
  const message = await openpgp.createMessage({ binary: copy(data) });
  return (await openpgp.sign({ message, signingKeys: key, detached: true, format: "armored" })) as string;
}

export async function verifyDetached(data: Uint8Array, armoredSignature: string, keys: openpgp.PublicKey[]): Promise<{ signature: Signature; signer?: string }> {
  const message = await openpgp.createMessage({ binary: copy(data) });
  const signature = await openpgp.readSignature({ armoredSignature });
  if (!keys.length) {
    const id = signature.getSigningKeyIDs()[0];
    return { signature: "unknown_key", signer: id?.toHex().toUpperCase() };
  }
  const r = await openpgp.verify({ message, signature, verificationKeys: keys });
  return signatureState(r.signatures, keys);
}

export async function verifyCleartext(armored: string, keys: openpgp.PublicKey[]): Promise<{ text: string; signature: Signature; signer?: string }> {
  const message = await openpgp.readCleartextMessage({ cleartextMessage: armored });
  const text = message.getText();
  if (!keys.length) {
    const id = message.getSigningKeyIDs()[0];
    return { text, signature: "unknown_key", signer: id?.toHex().toUpperCase() };
  }
  const r = await openpgp.verify({ message, verificationKeys: keys });
  return { text, ...(await signatureState(r.signatures, keys)) };
}

// ---------- sobre cifrado (asunto, fragmento, adjuntos, texto para buscar) ----------

export type Envelope = {
  v: number;
  subject: string | null;
  snippet: string;
  text?: string;
  attachments?: { index: number; filename: string | null; content_type: string; size: number }[];
};

export async function sealEnvelope(env: Envelope, to: openpgp.PublicKey): Promise<string> {
  return toB64(await encryptBinary(utf8(JSON.stringify(env)), [to]));
}

export async function openEnvelope(b64: string, key: openpgp.PrivateKey): Promise<Envelope> {
  const r = await decrypt(fromB64(b64), key);
  return JSON.parse(fromUtf8(r.data)) as Envelope;
}
