// Passkeys (WebAuthn) in the browser: converts the server's JSON options
// (base64url) to what `navigator.credentials.create/get` expect, and the response back to JSON.

import { t } from "./lib.i18n";

type Json = Record<string, unknown>;

export function b64urlToBuf(s: string): ArrayBuffer {
  const b64 = s.replace(/-/g, "+").replace(/_/g, "/") + "===".slice((s.length + 3) % 4);
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out.buffer;
}

export function bufToB64url(buf: ArrayBuffer | ArrayBufferView): string {
  const bytes = buf instanceof ArrayBuffer ? new Uint8Array(buf) : new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength);
  let bin = "";
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** Does the browser support passkeys? (It also needs a secure context: HTTPS or localhost.) */
export function passkeysSupported(): boolean {
  return typeof window !== "undefined" && window.isSecureContext && typeof window.PublicKeyCredential === "function" && !!navigator.credentials;
}

/** Does it support passkey autofill in the email field (conditional mediation)? */
export async function conditionalSupported(): Promise<boolean> {
  if (!passkeysSupported()) return false;
  const pkc = window.PublicKeyCredential as unknown as { isConditionalMediationAvailable?: () => Promise<boolean> };
  try {
    return (await pkc.isConditionalMediationAvailable?.()) ?? false;
  } catch {
    return false;
  }
}

const descriptors = (list: unknown) =>
  Array.isArray(list) ? (list as Json[]).map((c) => ({ ...c, id: b64urlToBuf(c.id as string) }) as PublicKeyCredentialDescriptor) : undefined;

/** Registering a passkey: server options (`{publicKey: …}`) → credential ready to send. */
export async function createPasskey(options: { publicKey: Json }): Promise<Json> {
  const pk = options.publicKey;
  const user = pk.user as Json;
  const publicKey = {
    ...pk,
    challenge: b64urlToBuf(pk.challenge as string),
    user: { ...user, id: b64urlToBuf(user.id as string) },
    excludeCredentials: descriptors(pk.excludeCredentials) ?? [],
  } as unknown as PublicKeyCredentialCreationOptions;
  const cred = (await navigator.credentials.create({ publicKey })) as PublicKeyCredential | null;
  if (!cred) throw new Error(t("passkey.noneCreated"));
  const r = cred.response as AuthenticatorAttestationResponse;
  return {
    id: cred.id,
    rawId: bufToB64url(cred.rawId),
    type: cred.type,
    response: {
      attestationObject: bufToB64url(r.attestationObject),
      clientDataJSON: bufToB64url(r.clientDataJSON),
      transports: typeof r.getTransports === "function" ? r.getTransports() : undefined,
    },
    extensions: cred.getClientExtensionResults?.() ?? {},
  };
}

/**
 * Sign-in with a passkey. `conditional`: autofill in the email field (keeps
 * waiting until the user picks a passkey or it's cancelled with `signal`).
 */
export async function getPasskey(options: { publicKey: Json }, opts: { conditional?: boolean; signal?: AbortSignal } = {}): Promise<Json> {
  const pk = options.publicKey;
  const publicKey = {
    ...pk,
    challenge: b64urlToBuf(pk.challenge as string),
    allowCredentials: descriptors(pk.allowCredentials) ?? [],
  } as unknown as PublicKeyCredentialRequestOptions;
  const req: CredentialRequestOptions = { publicKey, signal: opts.signal };
  if (opts.conditional) (req as { mediation?: string }).mediation = "conditional";
  const cred = (await navigator.credentials.get(req)) as PublicKeyCredential | null;
  if (!cred) throw new Error(t("passkey.noneChosen"));
  const r = cred.response as AuthenticatorAssertionResponse;
  return {
    id: cred.id,
    rawId: bufToB64url(cred.rawId),
    type: cred.type,
    response: {
      authenticatorData: bufToB64url(r.authenticatorData),
      clientDataJSON: bufToB64url(r.clientDataJSON),
      signature: bufToB64url(r.signature),
      userHandle: r.userHandle ? bufToB64url(r.userHandle) : null,
    },
    extensions: cred.getClientExtensionResults?.() ?? {},
  };
}

/** Readable message for browser errors (cancelled, not allowed…). */
export function passkeyError(e: unknown): string | null {
  const name = e instanceof DOMException ? e.name : "";
  if (name === "AbortError") return null;
  if (name === "NotAllowedError") return t("passkey.cancelled");
  if (name === "InvalidStateError") return t("passkey.alreadyRegistered");
  if (name === "SecurityError") return t("passkey.notAllowedHere");
  if (name === "NotSupportedError") return t("passkey.notSupported");
  return e instanceof Error ? e.message : t("passkey.failed");
}
