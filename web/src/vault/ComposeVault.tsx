// Redactar: candado «Cifrado de extremo a extremo». Disponible cuando todos los destinatarios tienen clave
// conocida (compañeros, contactos, WKD, Autocrypt o importada). El MIME (PGP/MIME, RFC 3156) se construye,
// firma y cifra aquí; el servidor solo lo reparte y guarda en Enviados una copia cifrada con tu clave.
import { useEffect, useMemo, useState } from "react";
import { Lock, LockOpen } from "lucide-react";
import { composeApi, type Identity } from "../api";
import { useAuth } from "../lib/auth";
import type { Draft } from "../mail/compose/useDraftSync";
import { encryptBinary, readPublic, sealEnvelope, toB64, utf8 } from "./crypto";
import { vaultApi, type ContactKey } from "./api";
import { buildEncrypted, htmlToText, type OutgoingAttachment } from "./mime";
import { lookupRecipients, useVault, vaultState } from "./store";
import { UnlockDialog } from "./VaultUi";
import "./vault.css";

export function useVaultCompose({ draft, from, identities }: { draft: Draft; from: string; identities: Identity[] }) {
  const { user } = useAuth();
  const v = useVault(user?.id);
  const [on, setOn] = useState(false);
  const [keys, setKeys] = useState<Record<string, ContactKey>>({});
  const [checking, setChecking] = useState(false);
  const [unlock, setUnlock] = useState(false);
  const recipients = useMemo(() => [...new Set([...draft.to, ...draft.cc, ...draft.bcc].map((a) => a.trim().toLowerCase()).filter(Boolean))], [draft.to, draft.cc, draft.bcc]);
  const enabled = !!v.status?.policy.allow_pgp && !!v.status?.key;

  useEffect(() => {
    if (!enabled || !recipients.length) return;
    const missing = recipients.filter((r) => !keys[r]);
    if (!missing.length) return;
    setChecking(true);
    const t = window.setTimeout(() => {
      lookupRecipients(missing, true)
        .then((k) => setKeys((s) => ({ ...s, ...k })))
        .catch(() => {})
        .finally(() => setChecking(false));
    }, 500);
    return () => window.clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [recipients.join(","), enabled]);

  const missing = recipients.filter((r) => !keys[r]);
  const available = enabled && recipients.length > 0 && missing.length === 0;
  const active = on && available && !!v.unlocked;
  const identity = identities.find((i) => i.email.toLowerCase() === from.toLowerCase());

  const reason = !enabled
    ? null
    : !recipients.length
      ? null
      : checking
        ? "Buscando claves…"
        : missing.length
          ? `Sin clave conocida: ${missing.slice(0, 3).join(", ")}${missing.length > 3 ? "…" : ""}`
          : !v.unlocked
            ? "Desbloquea tu clave para cifrar"
            : null;

  const panel = enabled ? (
    <div className={`vlt-compose${active ? " on" : ""}`}>
      <button
        type="button"
        className={`btn ${active ? "primary" : "outline"} vlt-e2ee`}
        aria-pressed={active}
        disabled={!available}
        onClick={() => (v.unlocked ? setOn((x) => !x) : setUnlock(true))}
        title={available ? "Cifrar y firmar con OpenPGP para los destinatarios" : (reason ?? "Añade destinatarios")}
      >
        {active ? <Lock size={16} /> : <LockOpen size={16} />} Cifrado de extremo a extremo
      </button>
      <span className="muted small">
        {active
          ? "Solo los destinatarios podrán leer el asunto, el texto y los adjuntos. Se envía al momento (sin deshacer ni programar)."
          : (reason ?? (recipients.length ? "Todos los destinatarios tienen clave: puedes cifrar." : ""))}
      </span>
      {unlock && <UnlockDialog onClose={() => setUnlock(false)} onDone={() => setOn(true)} />}
    </div>
  ) : null;

  const send = async (d: Draft, html: string) => {
    const u = vaultState().unlocked;
    if (!u) throw new Error("Desbloquea tu clave");
    const pubs = await Promise.all(recipients.map((r) => readPublic(keys[r].public_key)));
    const attachments: OutgoingAttachment[] = [];
    for (const a of d.attachments) {
      const r = await fetch(composeApi.uploadUrl(a.id), { credentials: "same-origin" });
      if (!r.ok) throw new Error(`No se pudo leer el adjunto ${a.filename}`);
      attachments.push({ filename: a.filename, contentType: a.content_type, data: new Uint8Array(await r.arrayBuffer()) });
    }
    const text = htmlToText(html);
    const msg = {
      from,
      fromName: identity?.hidden ? undefined : identity?.name || user?.name,
      to: d.to,
      cc: d.cc,
      subject: d.subject,
      text,
      html,
      attachments,
      attachKey: v.status?.key?.attach_key ? v.status.key.public_key : undefined,
    };
    // Cifrado también para mí: así puedo leer lo enviado desde otro programa con mi clave.
    const built = await buildEncrypted(msg, [...pubs, u.publicKey], u.privateKey);
    const sentCopy = await encryptBinary(utf8(built.inner), [u.publicKey]);
    const meta = await sealEnvelope(
      {
        v: 1,
        subject: d.subject,
        snippet: text.slice(0, 200),
        text: text.slice(0, 4000),
        attachments: attachments.map((a, index) => ({ index, filename: a.filename, content_type: a.contentType, size: a.data.length })),
      },
      u.publicKey,
    );
    return vaultApi.send({ raw: toB64(utf8(built.raw)), bcc: d.bcc, sent_copy: toB64(sentCopy), sent_meta: meta, reply_to_message_id: d.replyToMessageId ?? null });
  };

  return { panel, active, send };
}
