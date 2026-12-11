// Llaves de acceso (WebAuthn) en el navegador: convierte las opciones JSON del servidor
// (base64url) a lo que esperan `navigator.credentials.create/get`, y la respuesta de vuelta a JSON.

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

/** ¿El navegador admite llaves de acceso? (Necesita además un contexto seguro: HTTPS o localhost.) */
export function passkeysSupported(): boolean {
  return typeof window !== "undefined" && window.isSecureContext && typeof window.PublicKeyCredential === "function" && !!navigator.credentials;
}

/** ¿Admite el autocompletado de llaves en el campo de correo (mediación condicional)? */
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

/** Alta de una llave: opciones del servidor (`{publicKey: …}`) → credencial lista para enviar. */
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
  if (!cred) throw new Error("No se creó ninguna llave de acceso");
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
 * Inicio de sesión con una llave. `conditional`: autocompletado en el campo de correo (se queda
 * esperando hasta que el usuario elige una llave o se cancela con `signal`).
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
  if (!cred) throw new Error("No se eligió ninguna llave de acceso");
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

/** Mensaje legible para los errores del navegador (cancelado, no permitido…). */
export function passkeyError(e: unknown): string | null {
  const name = e instanceof DOMException ? e.name : "";
  if (name === "AbortError") return null;
  if (name === "NotAllowedError") return "Se canceló o se agotó el tiempo. Vuelve a intentarlo.";
  if (name === "InvalidStateError") return "Esta llave de acceso ya está registrada en tu cuenta.";
  if (name === "SecurityError") return "Este navegador no permite usar llaves de acceso en esta dirección.";
  if (name === "NotSupportedError") return "Este dispositivo no admite llaves de acceso.";
  return e instanceof Error ? e.message : "No se pudo usar la llave de acceso";
}
