// Página pública /p/:token: abrir un mensaje protegido con contraseña (sin cuenta de RustMail).
// La contraseña no sale del navegador: se deriva una clave de acceso para que el servidor (que limita
// los intentos) entregue el cifrado, y el mensaje se descifra aquí mismo.
import { useEffect, useMemo, useRef, useState } from "react";
import { useParams } from "react-router-dom";
import { Download, Lock, Paperclip, Reply, Send, ShieldAlert, Timer } from "lucide-react";
import { formatBytes, fullDate } from "../../lib/format";
import { Wordmark, Spinner } from "../../lib/ui";
import { decryptJson, deriveKeys, encryptJson, fromB64, toB64, type Keys, type ProtectedPayload, type ReplyPayload } from "./crypto";
import { PublicError, remaining, secApi, type PublicMeta, type Unlocked } from "./secApi";
import "./protected.css";

type Opened = { keys: Keys; payload: ProtectedPayload; info: Unlocked; replies: { id: string; text: string; at: number }[] };

function who(p: { name: string | null; email: string }) {
  return p.name ? `${p.name} <${p.email}>` : p.email;
}

export function ProtectedReader() {
  const { token = "" } = useParams();
  const [meta, setMeta] = useState<PublicMeta | null>(null);
  const [fatal, setFatal] = useState<string | null>(null);
  const [opened, setOpened] = useState<Opened | null>(null);

  useEffect(() => {
    document.title = "Mensaje protegido · RustMail";
    secApi
      .meta(token)
      .then(setMeta)
      .catch((e) => setFatal(e instanceof PublicError && e.status === 404 ? "Este enlace no existe o se ha escrito mal." : "No se pudo cargar el mensaje."));
  }, [token]);

  let body;
  if (fatal) body = <Notice icon={<ShieldAlert size={28} />} title="Enlace no válido" text={fatal} />;
  else if (!meta) body = <Spinner />;
  else if (opened) body = <MessageView token={token} opened={opened} onReplies={(r) => setOpened({ ...opened, replies: r })} />;
  else if (meta.status === "expired" || meta.status === "revoked")
    body = (
      <Notice
        icon={<Timer size={28} />}
        title={meta.status === "expired" ? "Este mensaje ha caducado" : "El remitente ha retirado este mensaje"}
        text={`El contenido se ha borrado y ya no se puede abrir. Si lo necesitas, pide a ${who(meta.sender)} que te lo vuelva a enviar.`}
      />
    );
  else body = <Unlock token={token} meta={meta} onOpen={setOpened} onMeta={setMeta} />;

  return (
    <div className="prot-page">
      <header className="prot-page-head">
        <Wordmark size={28} />
        <span className="prot-page-tag">
          <Lock size={14} aria-hidden="true" /> Mensaje protegido
        </span>
      </header>
      <main className="prot-page-main">{body}</main>
      <footer className="prot-page-foot muted small">El mensaje se descifra en tu navegador. RustMail no conoce la contraseña.</footer>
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
        if (e.status === 403) setErr(`Contraseña incorrecta. ${e.extra.remaining === 1 ? "Te queda 1 intento" : `Te quedan ${e.extra.remaining} intentos`} antes de un bloqueo temporal.`);
        else if (e.status === 429) {
          if (e.extra.locked_until !== undefined) onMeta({ ...meta, status: "locked", locked_until: e.extra.locked_until });
          setErr(e.message);
        } else if (e.status === 410) onMeta({ ...meta, status: (e.extra.status as PublicMeta["status"]) ?? "expired" });
        else setErr(e.message);
      } else setErr("No se pudo descifrar el mensaje.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="prot-card prot-unlock">
      <div className="prot-notice-icon">
        <Lock size={28} />
      </div>
      <h1>{who(meta.sender)} te ha enviado un mensaje protegido</h1>
      <p className="muted">
        Escribe la contraseña que te ha dado el remitente.
        {meta.expires_at && <> El enlace caduca en {remaining(meta.expires_at - now)}.</>}
      </p>
      {locked ? (
        <p className="prot-locked" role="alert">
          {meta.locked_until
            ? `Demasiados intentos fallidos. Vuelve a probar dentro de ${remaining(meta.locked_until - now)}.`
            : "Este enlace se ha bloqueado por demasiados intentos fallidos. Pide al remitente que te lo vuelva a enviar."}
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
              <strong>Pista:</strong> {meta.hint}
            </p>
          )}
          <label className="field">
            <span>Contraseña</span>
            <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoFocus autoComplete="off" disabled={busy} />
          </label>
          {err && (
            <p className="form-error" role="alert">
              {err}
            </p>
          )}
          <button type="submit" className="btn primary prot-wide" disabled={!password || busy}>
            {busy ? "Descifrando…" : "Abrir mensaje"}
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

/** HTML del remitente: sin scripts ni recursos externos, en un iframe aislado. */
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
      title="Contenido del mensaje"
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
  const { payload: p, info } = opened;
  const urls = useMemo(
    () => p.attachments.map((a) => URL.createObjectURL(new Blob([fromB64(a.data)], { type: a.content_type || "application/octet-stream" }))),
    [p.attachments],
  );
  useEffect(() => () => urls.forEach((u) => URL.revokeObjectURL(u)), [urls]);

  return (
    <>
      <article className="prot-card prot-message">
        <h1 className="prot-subject">{p.subject || "(sin asunto)"}</h1>
        <div className="prot-meta small">
          <div>
            <span className="muted">De</span> {who(p.from)}
          </div>
          <div>
            <span className="muted">Para</span> {info.recipient}
          </div>
          <div className="muted">{fullDate(p.sent_at)}</div>
        </div>
        <p className="prot-expiry small">
          <Timer size={14} aria-hidden="true" /> Este mensaje se borrará el {fullDate(info.expires_at)}.
        </p>
        <Body html={p.html} text={p.text} />
        {p.attachments.length > 0 && (
          <div className="prot-atts">
            <div className="muted small">
              {p.attachments.length} {p.attachments.length === 1 ? "archivo adjunto" : "archivos adjuntos"}
            </div>
            <div className="prot-att-list">
              {p.attachments.map((a, i) => (
                <a key={i} className="attachment prot-att" href={urls[i]} download={a.filename || `adjunto-${i + 1}`}>
                  <Paperclip size={16} aria-hidden="true" />
                  <span className="att-name">{a.filename || `adjunto-${i + 1}`}</span>
                  <span className="muted small">{formatBytes(a.size)}</span>
                  <Download size={14} aria-hidden="true" />
                </a>
              ))}
            </div>
          </div>
        )}
      </article>
      {info.owner ? (
        <p className="prot-card muted small">Eres el remitente: las respuestas se leen desde el mensaje en Enviados.</p>
      ) : (
        <ReplyBox token={token} opened={opened} onReplies={onReplies} />
      )}
    </>
  );
}

function ReplyBox({ token, opened, onReplies }: { token: string; opened: Opened; onReplies: (r: Opened["replies"]) => void }) {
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
      setErr(e instanceof Error ? e.message : "No se pudo enviar la respuesta");
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="prot-card prot-reply">
      <h2>
        <Reply size={18} aria-hidden="true" /> Responder de forma segura
      </h2>
      {opened.replies.length > 0 && (
        <ul className="prot-replies">
          {opened.replies.map((r) => (
            <li key={r.id}>
              <div className="muted small">Tu respuesta · {fullDate(r.at)}</div>
              <pre className="prot-reply-text">{r.text}</pre>
            </li>
          ))}
        </ul>
      )}
      <p className="muted small">La respuesta se cifra con la misma contraseña y llega a {who(opened.payload.from)}.</p>
      <textarea className="prot-textarea" rows={5} value={text} maxLength={100_000} onChange={(e) => (setText(e.target.value), setSent(false))} aria-label="Tu respuesta" />
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
      {sent && (
        <p className="prot-ok small" role="status">
          Respuesta enviada.
        </p>
      )}
      <button type="button" className="btn primary" disabled={!text.trim() || busy} onClick={() => void send()}>
        <Send size={16} /> {busy ? "Enviando…" : "Enviar respuesta"}
      </button>
    </section>
  );
}
