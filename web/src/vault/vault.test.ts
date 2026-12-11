// Pruebas de la criptografía de la Bóveda (vitest, Node: WebCrypto nativo).
// Las de interoperabilidad usan mensajes y claves generados con GnuPG 2.4 (ver fixtures/).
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
import anaSec from "./fixtures/ana.sec.asc?raw";
import externaPub from "./fixtures/externa.pub.asc?raw";
import gpgPgpMime from "./fixtures/gpg-pgpmime.eml?raw";
import gpgInline from "./fixtures/gpg-inline-signed.eml?raw";
import gpgMimeSigned from "./fixtures/gpg-mime-signed.eml?raw";

// En las pruebas se usan menos iteraciones (el mínimo aceptado) para ir rápido.
const ITER = 100_000;

describe("clave y envoltorios", () => {
  it("genera, envuelve con la contraseña y con la frase, y vuelve a abrir", async () => {
    const e = await generateUserKey("Ana", "ana@rustmail.test", "contraseña-1", ITER);
    expect(e.fingerprint).toMatch(/^[0-9A-F]{40}$/);
    expect(e.phrase.split(" ")).toHaveLength(24);
    expect(phraseProblem(e.phrase)).toBeNull();
    // La pública es Curve25519 «legacy» (EdDSA/ECDH v4), legible por GnuPG 2.2/2.4.
    const pub = await readPublic(e.publicArmored);
    expect(pub.getAlgorithmInfo().algorithm).toBe("eddsaLegacy");
    expect(pub.getUserIDs()[0]).toContain("<ana@rustmail.test>");
    expect(e.body.secret_blob.ct).not.toContain("PRIVATE");

    const k1 = await unwrapWithPassword(e.body.password_wrap, "contraseña-1");
    const u1 = await openSecret(k1, e.body.secret_blob);
    expect(u1.privateKey.getFingerprint().toUpperCase()).toBe(e.fingerprint);
    await expect(unwrapWithPassword(e.body.password_wrap, "otra")).rejects.toThrow(/contraseña/);

    // La frase, escrita sin tildes y en mayúsculas, también abre la clave.
    const sloppy = e.phrase.normalize("NFD").replace(/[̀-ͯ]/g, "").toUpperCase();
    expect(canonicalWords(sloppy).join(" ")).toBe(e.phrase);
    const k2 = await unwrapWithPhrase(e.body.recovery_wrap, sloppy);
    expect(Buffer.from(k2).equals(Buffer.from(k1))).toBe(true);

    // Cambio de contraseña: solo se vuelve a envolver K.
    const w = await wrapWithPassword(k1, "contraseña-2", ITER);
    expect(Buffer.from(await unwrapWithPassword(w, "contraseña-2")).equals(Buffer.from(k1))).toBe(true);
  }, 60_000);

  it("rechaza frases mal escritas", () => {
    const words = canonicalWords("ábaco ".repeat(24));
    expect(words).toHaveLength(24);
    expect(phraseProblem(words.join(" "))).toMatch(/comprobación/);
    expect(phraseProblem("ábaco abdomen")).toMatch(/24 palabras/);
    expect(phraseProblem(`${"ábaco ".repeat(23)}zzzz`)).toMatch(/no son de la lista/);
  });
});

describe("cifrar y descifrar", () => {
  it("ida y vuelta con firma y sobre", async () => {
    const ana = await openpgp.readPrivateKey({ armoredKey: anaSec });
    const ext = await readPublic(externaPub);
    const data = utf8("Texto con ñ y tildes: áéíóú");
    const ct = await encryptBinary(data, [ana.toPublic()], ana);
    const ok = await decrypt(ct, ana, [ana.toPublic()]);
    expect(fromUtf8(ok.data)).toBe("Texto con ñ y tildes: áéíóú");
    expect(ok.signature).toBe("valid");
    // Firmado por una clave que no está entre las conocidas.
    expect((await decrypt(ct, ana, [ext])).signature).toBe("unknown_key");

    const env = await openEnvelope(await sealEnvelope({ v: 1, subject: "Hola", snippet: "x", text: "cuerpo" }, ana.toPublic()), ana);
    expect(env).toMatchObject({ subject: "Hola", text: "cuerpo" });
  });
});

describe("PGP/MIME", () => {
  it("construye y lee un mensaje cifrado y firmado con cabeceras protegidas", async () => {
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

  it("el cuerpo interior lleva las cabeceras reales", () => {
    const inner = buildInner({ from: "a@b.test", to: ["c@d.test"], cc: [], subject: "Año nuevo", text: "x", html: null, attachments: [] }, "<1@b.test>", "Thu, 10 Dec 2026 10:00:00 +0000");
    expect(inner).toContain('protected-headers="v1"');
    expect(inner).toContain("Subject: =?UTF-8?B?");
    expect(inner.includes("\r\n")).toBe(true);
  });
});

describe("interoperabilidad con GnuPG 2.4", () => {
  const keys = async (): Promise<Keys> => {
    const ana = await openpgp.readPrivateKey({ armoredKey: anaSec });
    const ext = await readPublic(externaPub);
    return { privateKey: ana, verify: async (from) => (from === "externa@gpg.test" ? [ext] : []) };
  };

  it("descifra y verifica PGP/MIME de GnuPG (cifrado + firmado)", async () => {
    const shown = await readMime(fromLatin1(gpgPgpMime), "externa@gpg.test", await keys());
    expect(shown.pgp).toMatchObject({ encrypted: true, signature: "valid" });
    expect(shown.subject).toBe("Informe trimestral cifrado");
    expect(shown.text).toContain("pingüino-42");
    expect(shown.attachments.map((a) => a.filename)).toEqual(["datos.csv"]);
  });

  it("sin la clave del remitente: «clave desconocida»", async () => {
    const k = await keys();
    const shown = await readMime(fromLatin1(gpgPgpMime), "otro@gpg.test", { ...k, verify: async () => [] });
    expect(shown.pgp.signature).toBe("unknown_key");
  });

  it("verifica una firma en línea (clearsign)", async () => {
    const shown = await readMime(fromLatin1(gpgInline), "externa@gpg.test", await keys());
    expect(shown.pgp).toMatchObject({ encrypted: false, signature: "valid" });
    expect(shown.text).toContain("Firmado en claro por GnuPG.");
    expect(shown.text).not.toContain("BEGIN PGP");
  });

  it("verifica PGP/MIME firmado y detecta una alteración", async () => {
    const k = await keys();
    const ok = await readMime(fromLatin1(gpgMimeSigned), "externa@gpg.test", k);
    expect(ok.pgp.signature).toBe("valid");
    expect(ok.text).toContain("Texto firmado con PGP/MIME.");
    const tampered = gpgMimeSigned.replace("Texto firmado", "Texto alterado");
    const bad = await readMime(fromLatin1(tampered), "externa@gpg.test", k);
    expect(bad.pgp.signature).toBe("invalid");
  });

  it("cifra para una clave de GnuPG", async () => {
    const ext = await readPublic(externaPub);
    const ana = await openpgp.readPrivateKey({ armoredKey: anaSec });
    const built = await buildEncrypted({ from: "ana@rustmail.test", to: ["externa@gpg.test"], cc: [], subject: "Hola", text: "hola", html: null, attachments: [] }, [ext], ana);
    const pkesk = (await openpgp.readMessage({ armoredMessage: /-----BEGIN PGP MESSAGE-----[\s\S]*-----END PGP MESSAGE-----/.exec(built.raw)![0] })).getEncryptionKeyIDs();
    expect(pkesk.map((id) => id.toHex())).toContain(ext.getSubkeys()[0].getKeyID().toHex());
  });
});
