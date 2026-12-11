// Public /p/:token page: open a password-protected message (no RustMail account).
// The password doesn't leave the browser: an access key is derived so the server (which rate-limits
// attempts) hands over the ciphertext, and the message is decrypted right here.
import { useEffect, useMemo, useRef, useState } from "react";
import { useParams } from "react-router-dom";
import { Download, Lock, Paperclip, Reply, Send, ShieldAlert, Timer } from "lucide-react";
import { formatBytes, fullDate } from "../../lib/format";
import { Wordmark, Spinner } from "../../lib/ui";
import { decryptJson, deriveKeys, encryptJson, fromB64, toB64, type Keys, type ProtectedPayload, type ReplyPayload } from "./crypto";
import { PublicError, remaining, secApi, type PublicMeta, type Unlocked } from "./secApi";
import { useT } from "./protected.i18n";
import "./protected.css";

type Opened = { keys: Keys; payload: ProtectedPayload; info: Unlocked; replies: { id: string; text: string; at: number }[] };

function who(p: { name: string | null; email: string }) {
  return p.name ? `${p.name} <${p.email}>` : p.email;
}

export function ProtectedReader() {
  const { token = "" } = useParams();
  const [meta, setMeta] = useState<PublicMeta | null>(null);
  const [fatal, setFatal] = useState<"notFound" | "loadFailed" | null>(null);
  const [opened, setOpened] = useState<Opened | null>(null);
  const t = useT();

  useEffect(() => {
    document.title = t("page.docTitle");
  }, [t]);

  useEffect(() => {
    secApi
      .meta(token)
      .then(setMeta)
      .catch((e) => setFatal(e instanceof PublicError && e.status === 404 ? "notFound" : "loadFailed"));
  }, [token]);

  let body;
  if (fatal) body = <Notice icon={<ShieldAlert size={28} />} title={t("page.invalid")} text={fatal === "notFound" ? t("page.notFound") : t("page.loadFailed")} />;
  else if (!meta) body = <Spinner />;
  else if (opened) body = <MessageView token={token} opened={opened} onReplies={(r) => setOpened({ ...opened, replies: r })} />;
  else if (meta.status === "expired" || meta.status === "revoked")
    body = (
      <Notice
        icon={<Timer size={28} />}
        title={meta.status === "expired" ? t("page.expired") : t("page.withdrawn")}
        text={t("page.gone", { sender: who(meta.sender) })}
      />
    );
  else body = <Unlock token={token} meta={meta} onOpen={setOpened} onMeta={setMeta} />;

  return (
    <div className="prot-page">
      <header className="prot-page-head">
        <Wordmark size={28} />
        <span className="prot-page-tag">
          <Lock size={14} aria-hidden="true" /> {t("page.tag")}
        </span>
      </header>
      <main className="prot-page-main">{body}</main>
      <footer className="prot-page-foot muted small">{t("page.footer")}</footer>
    </div>
  );
}

function Notice({ icon, title, text }: { icon: React.ReactNode; title: string; text: string }) {
  return (
    <section className="prot-card prot-notice">
      <div className="prot-notice-icon">{icon}</div>
      <h1>{title}</h1>
      <p className="muted">{text}</p>
    </section>
  );
}

function Unlock({ token, meta, onOpen, onMeta }: { token: string; meta: PublicMeta; onOpen: (o: Opened) => void; onMeta: (m: PublicMeta) => void }) {
  const t = useT();
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const now = Math.floor(Date.now() / 1000);
  const locked = meta.status === "locked";

  const submit = async () => {
    if (!meta.salt || !meta.iterations) return;
    setBusy(true);
    setErr(null);
    try {
      const keys = await deriveKeys(password, fromB64(meta.salt), meta.iterations);
      const info = await secApi.unlock(token, toB64(keys.auth));
      const payload = await decryptJson<ProtectedPayload>(keys.enc, info.iv, info.ciphertext);
      const replies = await decryptReplies(keys, info.replies);
      onOpen({ keys, payload, info, replies });
    } catch (e) {
      if (e instanceof PublicError) {
        if (e.status === 403) setErr(t("page.wrongPassword", { count: e.extra.remaining ?? 0 }));
        else if (e.status === 429) {
          if (e.extra.locked_until !== undefined) onMeta({ ...meta, status: "locked", locked_until: e.extra.locked_until });
          setErr(e.message);
        } else if (e.status === 410) onMeta({ ...meta, status: (e.extra.status as PublicMeta["status"]) ?? "expired" });
        else setErr(e.message);
      } else setErr(t("page.decryptFailed"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="prot-card prot-unlock">
      <div className="prot-notice-icon">
        <Lock size={28} />
      </div>
      <h1>{t("page.sentYou", { sender: who(meta.sender) })}</h1>
      <p className="muted">
        {meta.expires_at ? t("page.enterPasswordExpires", { duration: remaining(meta.expires_at - now) }) : t("page.enterPassword")}
      </p>
      {locked ? (
        <p className="prot-locked" role="alert">
          {meta.locked_until
            ? t("page.tooMany", { duration: remaining(meta.locked_until - now) })
            : t("page.lockedForever")}
        </p>
      ) : (
        <form
          className="prot-unlock-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (password) void submit();
          }}
        >
          {meta.hint && (
            <p className="prot-hint">
              {t.rich("page.hint", { hint: meta.hint, b: (c) => <strong>{c}</strong> })}
            </p>
          )}
          <label className="field">
            <span>{t("page.password")}</span>
            <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoFocus autoComplete="off" disabled={busy} />
          </label>
          {err && (
            <p className="form-error" role="alert">
              {err}
            </p>
          )}
          <button type="submit" className="btn primary prot-wide" disabled={!password || busy}>
            {busy ? t("page.decrypting") : t("page.open")}
          </button>
        </form>
      )}
    </section>
  );
}

async function decryptReplies(keys: Keys, list: { id: string; iv: string; ciphertext: string; created_at: number }[]) {
  const out = [];
  for (const r of list) {
    const p = await decryptJson<ReplyPayload>(keys.enc, r.iv, r.ciphertext).catch(() => null);
    if (p) out.push({ id: r.id, text: p.text, at: r.created_at });
  }
  return out;
}

/** Sender's HTML: no scripts or external resources, in a sandboxed iframe. */
function cleanHtml(html: string): string {
  const doc = new DOMParser().parseFromString(`<body>${html}</body>`, "text/html");
  doc.querySelectorAll("script, iframe, object, embed, link, meta, form, base").forEach((n) => n.remove());
  doc.querySelectorAll("*").forEach((el) => {
    for (const a of [...el.attributes]) {
      const v = a.value.trim().toLowerCase();
      if (a.name.startsWith("on") || ((a.name === "href" || a.name === "src") && v.startsWith("javascript:"))) el.removeAttribute(a.name);
    }
  });
  return doc.body.innerHTML;
}

function Body({ html, text }: { html: string; text: string }) {
  const t = useT();
  const ref = useRef<HTMLIFrameElement>(null);
  const [height, setHeight] = useState(160);
  const srcDoc = useMemo(
    () =>
      `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:"><base target="_blank"><style>body{margin:0;font:15px/1.55 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;color:#1d2030;overflow-wrap:anywhere}img{max-width:100%;height:auto}table{max-width:100%}pre{white-space:pre-wrap}blockquote{margin:0 0 0 8px;padding-left:10px;border-left:2px solid #ddd;color:#555}</style></head><body>${cleanHtml(html)}</body></html>`,
    [html],
  );
  if (!html.trim()) return <pre className="prot-text">{text}</pre>;
  return (
    <iframe
      ref={ref}
      title={t("page.content")}
      className="prot-frame"
      sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox"
      srcDoc={srcDoc}
      style={{ height }}
      onLoad={() => {
        const d = ref.current?.contentDocument;
        if (d?.documentElement) setHeight(Math.max(80, d.documentElement.scrollHeight + 8));
      }}
    />
  );
}

function MessageView({ token, opened, onReplies }: { token: string; opened: Opened; onReplies: (r: Opened["replies"]) => void }) {
  const t = useT();
  const { payload: p, info } = opened;
  const urls = useMemo(
    () => p.attachments.map((a) => URL.createObjectURL(new Blob([fromB64(a.data)], { type: a.content_type || "application/octet-stream" }))),
    [p.attachments],
  );
  useEffect(() => () => urls.forEach((u) => URL.revokeObjectURL(u)), [urls]);

  return (
    <>
      <article className="prot-card prot-message">
        <h1 className="prot-subject">{p.subject || t("page.noSubject")}</h1>
        <div className="prot-meta small">
          <div>
            <span className="muted">{t("page.from")}</span> {who(p.from)}
          </div>
          <div>
            <span className="muted">{t("page.to")}</span> {info.recipient}
          </div>
          <div className="muted">{fullDate(p.sent_at)}</div>
        </div>
        <p className="prot-expiry small">
          <Timer size={14} aria-hidden="true" /> {t("page.willDelete", { date: fullDate(info.expires_at) })}
        </p>
        <Body html={p.html} text={p.text} />
        {p.attachments.length > 0 && (
          <div className="prot-atts">
            <div className="muted small">
              {t("page.attachments", { count: p.attachments.length })}
            </div>
            <div className="prot-att-list">
              {p.attachments.map((a, i) => (
                <a key={i} className="attachment prot-att" href={urls[i]} download={a.filename || t("page.attachmentName", { n: i + 1 })}>
                  <Paperclip size={16} aria-hidden="true" />
                  <span className="att-name">{a.filename || t("page.attachmentName", { n: i + 1 })}</span>
                  <span className="muted small">{formatBytes(a.size)}</span>
                  <Download size={14} aria-hidden="true" />
                </a>
              ))}
            </div>
          </div>
        )}
      </article>
      {info.owner ? (
        <p className="prot-card muted small">{t("page.owner")}</p>
      ) : (
        <ReplyBox token={token} opened={opened} onReplies={onReplies} />
      )}
    </>
  );
}

function ReplyBox({ token, opened, onReplies }: { token: string; opened: Opened; onReplies: (r: Opened["replies"]) => void }) {
  const t = useT();
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [sent, setSent] = useState(false);
  const send = async () => {
    setBusy(true);
    setErr(null);
    try {
      const payload: ReplyPayload = { v: 1, text: text.trim(), sent_at: Math.floor(Date.now() / 1000) };
      const { iv, ciphertext } = await encryptJson(opened.keys.enc, payload);
      const r = await secApi.reply(token, { auth: toB64(opened.keys.auth), iv, ciphertext });
      onReplies([...opened.replies, { id: r.id, text: payload.text, at: r.created_at }]);
      setText("");
      setSent(true);
    } catch (e) {
      setErr(e instanceof Error ? e.message : t("page.replyFailed"));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="prot-card prot-reply">
      <h2>
        <Reply size={18} aria-hidden="true" /> {t("page.replyTitle")}
      </h2>
      {opened.replies.length > 0 && (
        <ul className="prot-replies">
          {opened.replies.map((r) => (
            <li key={r.id}>
              <div className="muted small">{t("page.yourReply", { date: fullDate(r.at) })}</div>
              <pre className="prot-reply-text">{r.text}</pre>
            </li>
          ))}
        </ul>
      )}
      <p className="muted small">{t("page.replyExplain", { sender: who(opened.payload.from) })}</p>
      <textarea className="prot-textarea" rows={5} value={text} maxLength={100_000} onChange={(e) => (setText(e.target.value), setSent(false))} aria-label={t("page.replyAria")} />
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
      {sent && (
        <p className="prot-ok small" role="status">
          {t("page.replySent")}
        </p>
      )}
      <button type="button" className="btn primary" disabled={!text.trim() || busy} onClick={() => void send()}>
        <Send size={16} /> {busy ? t("page.sending") : t("page.send")}
      </button>
    </section>
  );
}
