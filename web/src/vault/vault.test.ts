// Vault cryptography tests (vitest, Node: native WebCrypto).
// Interoperability tests use messages and keys generated with GnuPG 2.4 (see fixtures/).
import { describe, expect, it } from "vitest";
import * as openpgp from "openpgp";
import {
  canonicalWords,
  decrypt,
  encryptBinary,
  fromUtf8,
  generateUserKey,
  openEnvelope,
  openSecret,
  phraseProblem,
  readPublic,
  sealEnvelope,
  unwrapWithPassword,
  unwrapWithPhrase,
  utf8,
  wrapWithPassword,
} from "./crypto";
import { buildEncrypted, buildInner, fromLatin1, readMime, type Keys } from "./mime";
import { inSpanish } from "../lib/i18n/test-utils";
import anaSec from "./fixtures/ana.sec.asc?raw";
import externaPub from "./fixtures/externa.pub.asc?raw";
import gpgPgpMime from "./fixtures/gpg-pgpmime.eml?raw";
import gpgInline from "./fixtures/gpg-inline-signed.eml?raw";
import gpgMimeSigned from "./fixtures/gpg-mime-signed.eml?raw";

// Tests use fewer iterations (the minimum accepted) to run fast.
const ITER = 100_000;

describe("key and wrappers", () => {
  it("generates, wraps with the password and the phrase, and reopens", async () => {
    const e = await generateUserKey("Ana", "ana@rustmail.test", "contraseña-1", ITER);
    expect(e.fingerprint).toMatch(/^[0-9A-F]{40}$/);
    expect(e.phrase.split(" ")).toHaveLength(24);
    expect(phraseProblem(e.phrase)).toBeNull();
    // The public key is "legacy" Curve25519 (EdDSA/ECDH v4), readable by GnuPG 2.2/2.4.
    const pub = await readPublic(e.publicArmored);
    expect(pub.getAlgorithmInfo().algorithm).toBe("eddsaLegacy");
    expect(pub.getUserIDs()[0]).toContain("<ana@rustmail.test>");
    expect(e.body.secret_blob.ct).not.toContain("PRIVATE");

    const k1 = await unwrapWithPassword(e.body.password_wrap, "contraseña-1");
    const u1 = await openSecret(k1, e.body.secret_blob);
    expect(u1.privateKey.getFingerprint().toUpperCase()).toBe(e.fingerprint);
    await expect(unwrapWithPassword(e.body.password_wrap, "otra")).rejects.toThrow(/password doesn't open your key/);

    // The phrase, typed without accents and in uppercase, also opens the key.
    const sloppy = e.phrase.normalize("NFD").replace(/[̀-ͯ]/g, "").toUpperCase();
    expect(canonicalWords(sloppy).join(" ")).toBe(e.phrase);
    const k2 = await unwrapWithPhrase(e.body.recovery_wrap, sloppy);
    expect(Buffer.from(k2).equals(Buffer.from(k1))).toBe(true);

    // Password change: only K is rewrapped.
    const w = await wrapWithPassword(k1, "contraseña-2", ITER);
    expect(Buffer.from(await unwrapWithPassword(w, "contraseña-2")).equals(Buffer.from(k1))).toBe(true);
  }, 60_000);

  it("rejects misspelled phrases", () => {
    const words = canonicalWords("ábaco ".repeat(24));
    expect(words).toHaveLength(24);
    expect(phraseProblem(words.join(" "))).toMatch(/final check/);
    expect(phraseProblem("ábaco abdomen")).toBe("The phrase has 24 words (you typed 2).");
    expect(phraseProblem(`${"ábaco ".repeat(23)}zzzz`)).toMatch(/aren't on the list: zzzz/);
  });

  it("explains phrase problems in Spanish", () => {
    expect(inSpanish(() => phraseProblem("ábaco abdomen"))).toBe("La frase tiene 24 palabras (has escrito 2).");
    expect(inSpanish(() => phraseProblem(`${"ábaco ".repeat(23)}zzzz`))).toMatch(/no son de la lista/);
  });
});

describe("encrypt and decrypt", () => {
  it("round trip with signature and envelope", async () => {
    const ana = await openpgp.readPrivateKey({ armoredKey: anaSec });
    const ext = await readPublic(externaPub);
    const data = utf8("Texto con ñ y tildes: áéíóú");
    const ct = await encryptBinary(data, [ana.toPublic()], ana);
    const ok = await decrypt(ct, ana, [ana.toPublic()]);
    expect(fromUtf8(ok.data)).toBe("Texto con ñ y tildes: áéíóú");
    expect(ok.signature).toBe("valid");
    // Signed by a key that isn't among the known ones.
    expect((await decrypt(ct, ana, [ext])).signature).toBe("unknown_key");

    const env = await openEnvelope(await sealEnvelope({ v: 1, subject: "Hola", snippet: "x", text: "cuerpo" }, ana.toPublic()), ana);
    expect(env).toMatchObject({ subject: "Hola", text: "cuerpo" });
  });
});

describe("PGP/MIME", () => {
  it("builds and reads an encrypted, signed message with protected headers", async () => {
    const ana = await openpgp.readPrivateKey({ armoredKey: anaSec });
    const msg = {
      from: "ana@rustmail.test",
      fromName: "Ana Núñez",
      to: ["ana@rustmail.test"],
      cc: [],
      subject: "Presupuesto confidencial",
      text: "Hola, adjunto el presupuesto.",
      html: "<p>Hola, adjunto el <b>presupuesto</b>.</p>",
      attachments: [{ filename: "presupuesto año.txt", contentType: "text/plain", data: utf8("total: 1000 €") }],
    };
    const built = await buildEncrypted(msg, [ana.toPublic()], ana);
    expect(built.raw).toContain("Subject: ...");
    expect(built.raw).not.toContain("Presupuesto confidencial");
    expect(built.raw).toContain('protocol="application/pgp-encrypted"');
    const keys: Keys = { privateKey: ana, verify: async () => [ana.toPublic()] };
    const shown = await readMime(utf8(built.raw), "ana@rustmail.test", keys);
    expect(shown.subject).toBe("Presupuesto confidencial");
    expect(shown.text?.trim()).toBe("Hola, adjunto el presupuesto.");
    expect(shown.html).toContain("<b>presupuesto</b>");
    expect(shown.pgp).toMatchObject({ encrypted: true, signature: "valid" });
    expect(shown.attachments).toHaveLength(1);
    expect(shown.attachments[0].filename).toBe("presupuesto año.txt");
    expect(fromUtf8(shown.attachments[0].data)).toBe("total: 1000 €");
    expect(shown.messageId).toBe(built.messageId);
  });

  it("the inner body carries the real headers", () => {
    const inner = buildInner({ from: "a@b.test", to: ["c@d.test"], cc: [], subject: "Año nuevo", text: "x", html: null, attachments: [] }, "<1@b.test>", "Thu, 10 Dec 2026 10:00:00 +0000");
    expect(inner).toContain('protected-headers="v1"');
    expect(inner).toContain("Subject: =?UTF-8?B?");
    expect(inner.includes("\r\n")).toBe(true);
  });
});

describe("interoperability with GnuPG 2.4", () => {
  const keys = async (): Promise<Keys> => {
    const ana = await openpgp.readPrivateKey({ armoredKey: anaSec });
    const ext = await readPublic(externaPub);
    return { privateKey: ana, verify: async (from) => (from === "externa@gpg.test" ? [ext] : []) };
  };

  it("decrypts and verifies GnuPG PGP/MIME (encrypted + signed)", async () => {
    const shown = await readMime(fromLatin1(gpgPgpMime), "externa@gpg.test", await keys());
    expect(shown.pgp).toMatchObject({ encrypted: true, signature: "valid" });
    expect(shown.subject).toBe("Informe trimestral cifrado");
    expect(shown.text).toContain("pingüino-42");
    expect(shown.attachments.map((a) => a.filename)).toEqual(["datos.csv"]);
  });

  it("without the sender's key: «clave desconocida»", async () => {
    const k = await keys();
    const shown = await readMime(fromLatin1(gpgPgpMime), "otro@gpg.test", { ...k, verify: async () => [] });
    expect(shown.pgp.signature).toBe("unknown_key");
  });

  it("verifies an inline signature (clearsign)", async () => {
    const shown = await readMime(fromLatin1(gpgInline), "externa@gpg.test", await keys());
    expect(shown.pgp).toMatchObject({ encrypted: false, signature: "valid" });
    expect(shown.text).toContain("Firmado en claro por GnuPG.");
    expect(shown.text).not.toContain("BEGIN PGP");
  });

  it("verifies signed PGP/MIME and detects tampering", async () => {
    const k = await keys();
    const ok = await readMime(fromLatin1(gpgMimeSigned), "externa@gpg.test", k);
    expect(ok.pgp.signature).toBe("valid");
    expect(ok.text).toContain("Texto firmado con PGP/MIME.");
    const tampered = gpgMimeSigned.replace("Texto firmado", "Texto alterado");
    const bad = await readMime(fromLatin1(tampered), "externa@gpg.test", k);
    expect(bad.pgp.signature).toBe("invalid");
  });

  it("encrypts for a GnuPG key", async () => {
    const ext = await readPublic(externaPub);
    const ana = await openpgp.readPrivateKey({ armoredKey: anaSec });
    const built = await buildEncrypted({ from: "ana@rustmail.test", to: ["externa@gpg.test"], cc: [], subject: "Hola", text: "hola", html: null, attachments: [] }, [ext], ana);
    const pkesk = (await openpgp.readMessage({ armoredMessage: /-----BEGIN PGP MESSAGE-----[\s\S]*-----END PGP MESSAGE-----/.exec(built.raw)![0] })).getEncryptionKeyIDs();
    expect(pkesk.map((id) => id.toHex())).toContain(ext.getSubkeys()[0].getKeyID().toHex());
  });
});
