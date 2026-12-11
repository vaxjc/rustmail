// Conversation: badge for the alias that received each message, expiry countdown and, on sent
// protected messages, status (opened / not opened), "Revoke" and reading secure replies.
import { useEffect, useState, useSyncExternalStore } from "react";
import { EyeOff, Lock, MailOpen, Timer } from "lucide-react";
import { fullDate } from "../../lib/format";
import { useToast } from "../../lib/toast";
import { Dialog } from "../../lib/ui";
import { decryptJson, deriveKeys, fromB64, type ReplyPayload } from "./crypto";
import { refreshThreadSecurity, remaining, secApi, subscribeThreadSecurity, threadSecurityCached, type MessageSecurity, type ProtectedInfo } from "./secApi";
import { useT } from "./protected.i18n";
import "./protected.css";

function useMessageSecurity(threadId: string, messageId: string): MessageSecurity | null {
  const data = useSyncExternalStore(
    (f) => subscribeThreadSecurity(threadId, f),
    () => threadSecurityCached(threadId),
  );
  useEffect(() => {
    void refreshThreadSecurity(threadId);
  }, [threadId, messageId]);
  return data?.[messageId] ?? null;
}

function useNow(every = 30_000) {
  const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
  useEffect(() => {
    const id = setInterval(() => setNow(Math.floor(Date.now() / 1000)), every);
    return () => clearInterval(id);
  }, [every]);
  return now;
}

/** Chips next to the sender: alias that received it, "Expires in…", "Protected". */
export function MessageSecurityChips({ threadId, messageId }: { threadId: string; messageId: string }) {
  const s = useMessageSecurity(threadId, messageId);
  const now = useNow();
  const t = useT();
  if (!s) return null;
  const left = s.expires_at != null ? s.expires_at - now : null;
  return (
    <span className="prot-chips">
      {s.alias && (
        <span className="prot-chip alias" title={aliasTitle(s.alias, t)}>
          <EyeOff size={12} aria-hidden="true" />
          <span className="prot-chip-text">{s.alias.address}</span>
        </span>
      )}
      {s.expired ? (
        <span className="prot-chip expired">
          <Timer size={12} aria-hidden="true" /> {t("msg.expired")}
        </span>
      ) : (
        left != null && (
          <span className={`prot-chip timer${left < 3600 ? " soon" : ""}`} title={t("msg.willDelete", { date: fullDate(s.expires_at!) })}>
            <Timer size={12} aria-hidden="true" /> {t("msg.expiresIn", { duration: remaining(left) })}
          </span>
        )
      )}
      {s.protected && (
        <span className={`prot-chip lock ${s.protected.status}`}>
          <Lock size={12} aria-hidden="true" /> {s.protected.status === "active" ? t("msg.protected") : s.protected.status === "revoked" ? t("msg.revoked") : t("msg.linkExpired")}
        </span>
      )}
    </span>
  );
}

function aliasTitle(a: NonNullable<MessageSecurity["alias"]>, t: ReturnType<typeof useT>): string {
  const base = a.note ? t("msg.receivedAliasNote", { note: a.note }) : t("msg.receivedAlias");
  return a.deleted ? t("msg.aliasDeleted", { text: base }) : !a.enabled ? t("msg.aliasDisabled", { text: base }) : base;
}

/** Under the message: protected send status or secure reply notice. */
export function MessageSecurityPanel({ threadId, messageId }: { threadId: string; messageId: string }) {
  const s = useMessageSecurity(threadId, messageId);
  const t = useT();
  const [reading, setReading] = useState<string | null>(null);
  if (!s?.protected && !s?.protected_reply) return null;
  return (
    <>
      {s.protected && <ProtectedStatus threadId={threadId} p={s.protected} onRead={() => setReading(s.protected!.id)} />}
      {s.protected_reply && (
        <div className="prot-panel">
          <div className="prot-panel-head">
            <Lock size={16} aria-hidden="true" />
            <span>
              {t.rich("msg.protectedReply", { from: s.protected_reply.from, b: (c) => <strong>{c}</strong> })}{" "}
              {s.protected_reply.available ? t("msg.replyAvailable") : t("msg.replyUnavailable")}
            </span>
            {s.protected_reply.available && (
              <button type="button" className="btn outline small" onClick={() => setReading(s.protected_reply!.protected_id)}>
                {t("msg.readReply")}
              </button>
            )}
          </div>
        </div>
      )}
      {reading && <RepliesDialog protectedId={reading} onClose={() => setReading(null)} />}
    </>
  );
}

function ProtectedStatus({ threadId, p, onRead }: { threadId: string; p: ProtectedInfo; onRead: () => void }) {
  const toast = useToast();
  const t = useT();
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const now = useNow();
  const revoke = async () => {
    setBusy(true);
    try {
      await secApi.revoke(p.id);
      toast(t("msg.revokedToast"));
      await refreshThreadSecurity(threadId, 0);
      setConfirm(false);
    } catch (e) {
      toast(e instanceof Error ? e.message : t("msg.revokeFailed"));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className={`prot-panel ${p.status}`}>
      <div className="prot-panel-head">
        <Lock size={16} aria-hidden="true" />
        <span>
          {p.status === "active" ? (
            t.rich("msg.sentProtected", { duration: remaining(p.expires_at - now), b: (c) => <strong>{c}</strong> })
          ) : p.status === "revoked" ? (
            <strong>{t("msg.revokedDeleted")}</strong>
          ) : (
            <strong>{t("msg.linkExpiredDeleted")}</strong>
          )}
        </span>
        {p.replies > 0 && p.status === "active" && (
          <button type="button" className="btn outline small" onClick={onRead}>
            {t("msg.readReplies", { count: p.replies })}
          </button>
        )}
        {p.status === "active" && (
          <button type="button" className="btn text small danger" onClick={() => setConfirm(true)}>
            {t("msg.revoke")}
          </button>
        )}
      </div>
      <ul className="prot-rcpts">
        {p.recipients.map((r) => (
          <li key={r.address}>
            <span className="prot-rcpt-addr">{r.address}</span>
            {r.opened_at ? (
              <span className="prot-state opened" title={t("msg.opens", { count: r.open_count })}>
                <MailOpen size={13} aria-hidden="true" /> {t("msg.opened", { date: fullDate(r.opened_at) })}
              </span>
            ) : (
              <span className="prot-state">{t("msg.notOpened")}</span>
            )}
            {r.locked && <span className="prot-state locked">{t("msg.lockedOut")}</span>}
            {!r.locked && r.failures > 0 && <span className="prot-state warn">{t("msg.failures", { count: r.failures })}</span>}
          </li>
        ))}
      </ul>
      {confirm && (
        <Dialog
          title={t("msg.revokeTitle")}
          onClose={() => setConfirm(false)}
          width={420}
          footer={
            <>
              <button type="button" className="btn text" onClick={() => setConfirm(false)}>
                {t("action.cancel")}
              </button>
              <button type="button" className="btn primary prot-danger" disabled={busy} onClick={() => void revoke()}>
                {busy ? t("msg.revoking") : t("msg.revoke")}
              </button>
            </>
          }
        >
          <p>
            {t("msg.revokeText")}
          </p>
        </Dialog>
      )}
    </div>
  );
}

function RepliesDialog({ protectedId, onClose }: { protectedId: string; onClose: () => void }) {
  const t = useT();
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [list, setList] = useState<{ id: string; from: string; text: string; at: number }[] | null>(null);
  const open = async () => {
    setBusy(true);
    setErr(null);
    try {
      const r = await secApi.replies(protectedId);
      if (!r.replies.length) {
        setList([]);
        return;
      }
      const keys = await deriveKeys(password, fromB64(r.salt), r.iterations);
      const out = [];
      for (const x of r.replies) {
        const p = await decryptJson<ReplyPayload>(keys.enc, x.iv, x.ciphertext).catch(() => null);
        if (!p) throw new Error(t("msg.wrongPassword"));
        out.push({ id: x.id, from: x.from, text: p.text, at: x.created_at });
      }
      setList(out);
    } catch (e) {
      setErr(e instanceof Error ? e.message : t("msg.repliesFailed"));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog title={t("msg.repliesTitle")} onClose={onClose} width={520}>
      {list ? (
        list.length ? (
          <ul className="prot-replies">
            {list.map((r) => (
              <li key={r.id}>
                <div className="muted small">
                  <strong>{r.from}</strong> · {fullDate(r.at)}
                </div>
                <pre className="prot-reply-text">{r.text}</pre>
              </li>
            ))}
          </ul>
        ) : (
          <p className="muted">{t("msg.noReplies")}</p>
        )
      ) : (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void open();
          }}
        >
          <p className="muted small prot-explain">{t("msg.repliesExplain")}</p>
          <label className="field">
            <span>{t("msg.messagePassword")}</span>
            <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="off" />
          </label>
          {err && (
            <p className="form-error" role="alert">
              {err}
            </p>
          )}
          <button type="submit" className="btn primary" disabled={!password || busy}>
            {busy ? t("msg.decrypting") : t("msg.open")}
          </button>
        </form>
      )}
    </Dialog>
  );
}
