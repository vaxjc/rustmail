// Reading Vault mail and OpenPGP mail (PGP/MIME or inline) in the conversation view.
// Downloads the MIME, decrypts it here and renders it; the HTML goes through DOMPurify before the sandboxed iframe.
import { useEffect, useMemo, useState, type ReactNode } from "react";
import DOMPurify from "dompurify";
import { Paperclip } from "lucide-react";
import type { Message, Thread } from "../api";
import { useAuth } from "../lib/auth";
import { formatBytes } from "../lib/format";
import { envelopeOf, indexEnvelope, showMessage, useVault } from "./store";
import { LockedNotice, PgpBadges } from "./VaultUi";
import { LockedError, looksPgp, type Shown } from "./mime";
import { t as translate, useT } from "./i18n";
import type { Envelope } from "./crypto";

const PGP_TYPES = /^application\/pgp-(encrypted|signature)$/i;

/** Does this message need to go through the Vault/OpenPGP? */
export function needsPgp(m: Message): boolean {
  if (m.vault) return true;
  if (looksPgp(m.text_body) || (m.text_body ?? "").includes("-----BEGIN PGP SIGNED MESSAGE-----")) return true;
  return m.attachments.some((a) => PGP_TYPES.test(a.content_type));
}

export type VaultView = { loading: boolean; error: string | null; locked: boolean; shown: Shown | null; envelope: Envelope | null };

export function useVaultMessage(m: Message, open: boolean): VaultView | null {
  const { user } = useAuth();
  const v = useVault(user?.id);
  const active = needsPgp(m);
  const [view, setView] = useState<VaultView>({ loading: false, error: null, locked: false, shown: null, envelope: null });
  const unlocked = !!v.unlocked;

  useEffect(() => {
    if (!active || !m.vault || !m.vault_meta) return;
    let live = true;
    void envelopeOf(m.id, m.vault_meta).then((envelope) => live && setView((s) => ({ ...s, envelope })));
    return () => {
      live = false;
    };
  }, [active, m.id, m.vault, m.vault_meta, unlocked]);

  useEffect(() => {
    if (!active || !open) return;
    if (m.vault && !unlocked) {
      setView((s) => ({ ...s, locked: true, loading: false }));
      return;
    }
    let live = true;
    setView((s) => ({ ...s, loading: true, error: null, locked: false }));
    showMessage(m.id, m.from.email)
      .then((shown) => live && setView((s) => ({ ...s, shown, loading: false })))
      .catch((e: unknown) => {
        if (!live) return;
        const locked = e instanceof LockedError;
        const msg = e instanceof Error ? e.message : translate("message.decryptFailed");
        setView((s) => ({ ...s, loading: false, locked, error: locked ? null : msg }));
      });
    return () => {
      live = false;
    };
  }, [active, open, m.id, m.vault, m.from.email, unlocked]);

  return active ? view : null;
}

/** Subject and snippet to show (from the encrypted envelope if it's a Vault message). */
export function vaultSubject(m: Message, vv: VaultView | null): string | null {
  return vv?.shown?.subject ?? vv?.envelope?.subject ?? m.subject;
}
export function vaultSnippet(m: Message, vv: VaultView | null): string | null {
  return vv?.envelope?.snippet ?? m.snippet;
}

export function VaultBody({ m, vv, renderHtml }: { m: Message; vv: VaultView; renderHtml: (html: string) => ReactNode }) {
  const tr = useT();
  const shown = vv.shown;
  const html = useMemo(
    () => (shown?.html ? DOMPurify.sanitize(shown.html, { FORBID_TAGS: ["style", "form", "input", "button", "textarea", "select"], ALLOW_DATA_ATTR: false }) : null),
    [shown?.html],
  );
  const urls = useMemo(() => (shown?.attachments ?? []).map((a) => URL.createObjectURL(new Blob([a.data], { type: a.contentType }))), [shown]);
  useEffect(() => () => urls.forEach((u) => URL.revokeObjectURL(u)), [urls]);
  return (
    <>
      <div className="vlt-msg-badges">
        <PgpBadges vault={m.vault} encrypted={!!shown?.pgp.encrypted} signature={shown?.pgp.signature ?? "none"} />
        {shown?.pgp.signer && shown.pgp.signature !== "none" && <span className="muted small">{tr("message.keyId", { id: shown.pgp.signer.slice(-16) })}</span>}
      </div>
      <div className="msg-body">
        {vv.locked ? (
          <LockedNotice />
        ) : vv.loading ? (
          <p className="muted">{tr("message.decrypting")}</p>
        ) : vv.error ? (
          <p className="form-error">{tr("message.decryptError", { error: vv.error })}</p>
        ) : html ? (
          renderHtml(html)
        ) : (
          <pre className="text-body">{shown?.text ?? ""}</pre>
        )}
      </div>
      {shown && shown.attachments.length > 0 && (
        <div className="attachments">
          <div className="muted small">
            {tr("message.attachments", { count: shown.attachments.length })}
          </div>
          <div className="attachment-chips">
            {shown.attachments.map((a, i) => (
              <a key={i} className="attachment" href={urls[i]} download={a.filename}>
                <Paperclip size={16} />
                <span className="att-name">{a.filename}</span>
                <span className="muted small">{formatBytes(a.size)}</span>
              </a>
            ))}
          </div>
        </div>
      )}
    </>
  );
}

const keyOf = (t: Thread) => t.message_id ?? `t:${t.id}:${(t.vault_meta ?? "").slice(-24)}`;

/**
 * List: subject and snippet of Vault conversations, decrypted from the envelope. What's decrypted is
 * also stored in the local search index.
 */
export function useVaultThreads(threads: Thread[], folder?: string): Thread[] {
  const { user } = useAuth();
  const tr = useT();
  const v = useVault(user?.id);
  const [envs, setEnvs] = useState<Record<string, Envelope | null>>({});
  const unlocked = !!v.unlocked;
  useEffect(() => {
    if (!unlocked) return;
    let live = true;
    for (const t of threads) {
      if (!t.vault_meta || t.vault_local) continue;
      const key = keyOf(t);
      void envelopeOf(key, t.vault_meta).then((env) => {
        if (!live) return;
        setEnvs((s) => (s[key] === env ? s : { ...s, [key]: env }));
        if (env && t.message_id) {
          const from = t.participants[0];
          void indexEnvelope(t, t.message_id, env, { from: from?.email ?? "", fromName: from?.name ?? undefined, at: t.last_message_at, folder }).catch(() => {});
        }
      });
    }
    return () => {
      live = false;
    };
  }, [threads, unlocked, folder]);
  return useMemo(
    () =>
      threads.map((t) => {
        if (!t.vault_meta) return t;
        const env = envs[keyOf(t)];
        if (!env) return { ...t, subject: t.subject ?? (unlocked ? "…" : tr("message.encryptedSubject")), snippet: t.snippet };
        return { ...t, subject: env.subject, snippet: env.snippet };
      }),
    [threads, envs, unlocked, tr],
  );
}

/** Subject of a Vault conversation (from the envelope of the first encrypted message). */
export function useVaultThreadSubject(messages: Message[] | undefined): string | null {
  const { user } = useAuth();
  const v = useVault(user?.id);
  const first = messages?.find((m) => m.vault && m.vault_meta);
  const [subject, setSubject] = useState<string | null>(null);
  useEffect(() => {
    setSubject(null);
    if (!first?.vault_meta || !v.unlocked) return;
    let live = true;
    void envelopeOf(first.id, first.vault_meta).then((e) => live && setSubject(e?.subject ?? null));
    return () => {
      live = false;
    };
  }, [first?.id, first?.vault_meta, v.unlocked]);
  return subject;
}
