// Conversación: insignia del alias que recibió cada mensaje, contador de caducidad y, en los mensajes
// protegidos enviados, estado (abierto / no abierto), «Revocar» y lectura de respuestas seguras.
import { useEffect, useState, useSyncExternalStore } from "react";
import { EyeOff, Lock, MailOpen, Timer } from "lucide-react";
import { fullDate } from "../../lib/format";
import { useToast } from "../../lib/toast";
import { Dialog } from "../../lib/ui";
import { decryptJson, deriveKeys, fromB64, type ReplyPayload } from "./crypto";
import { refreshThreadSecurity, remaining, secApi, subscribeThreadSecurity, threadSecurityCached, type MessageSecurity, type ProtectedInfo } from "./secApi";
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
    const t = setInterval(() => setNow(Math.floor(Date.now() / 1000)), every);
    return () => clearInterval(t);
  }, [every]);
  return now;
}

/** Fichas junto al remitente: alias que lo recibió, «Caduca en…», «Protegido». */
export function MessageSecurityChips({ threadId, messageId }: { threadId: string; messageId: string }) {
  const s = useMessageSecurity(threadId, messageId);
  const now = useNow();
  if (!s) return null;
  const left = s.expires_at != null ? s.expires_at - now : null;
  return (
    <span className="prot-chips">
      {s.alias && (
        <span className="prot-chip alias" title={`Recibido en tu alias${s.alias.note ? ` «${s.alias.note}»` : ""}${s.alias.deleted ? " (borrado)" : !s.alias.enabled ? " (desactivado)" : ""}`}>
          <EyeOff size={12} aria-hidden="true" />
          <span className="prot-chip-text">{s.alias.address}</span>
        </span>
      )}
      {s.expired ? (
        <span className="prot-chip expired">
          <Timer size={12} aria-hidden="true" /> Caducado
        </span>
      ) : (
        left != null && (
          <span className={`prot-chip timer${left < 3600 ? " soon" : ""}`} title={`Se borrará el ${fullDate(s.expires_at!)}`}>
            <Timer size={12} aria-hidden="true" /> Caduca en {remaining(left)}
          </span>
        )
      )}
      {s.protected && (
        <span className={`prot-chip lock ${s.protected.status}`}>
          <Lock size={12} aria-hidden="true" /> {s.protected.status === "active" ? "Protegido" : s.protected.status === "revoked" ? "Revocado" : "Enlace caducado"}
        </span>
      )}
    </span>
  );
}

/** Bajo el mensaje: estado del envío protegido o aviso de respuesta segura. */
export function MessageSecurityPanel({ threadId, messageId }: { threadId: string; messageId: string }) {
  const s = useMessageSecurity(threadId, messageId);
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
              Respuesta protegida de <strong>{s.protected_reply.from}</strong>.{" "}
              {s.protected_reply.available ? "Ábrela con la contraseña del mensaje original." : "Ya no está disponible: el mensaje original caducó o se revocó."}
            </span>
            {s.protected_reply.available && (
              <button type="button" className="btn outline small" onClick={() => setReading(s.protected_reply!.protected_id)}>
                Leer respuesta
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
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const now = useNow();
  const revoke = async () => {
    setBusy(true);
    try {
      await secApi.revoke(p.id);
      toast("Mensaje protegido revocado: el enlace ya no funciona y el contenido se ha borrado.");
      await refreshThreadSecurity(threadId, 0);
      setConfirm(false);
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo revocar");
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
            <>
              <strong>Enviado protegido con contraseña</strong> a destinatarios externos. El enlace caduca en {remaining(p.expires_at - now)}.
            </>
          ) : p.status === "revoked" ? (
            <strong>Revocado: el contenido protegido se ha borrado.</strong>
          ) : (
            <strong>El enlace caducó y el contenido protegido se ha borrado.</strong>
          )}
        </span>
        {p.replies > 0 && p.status === "active" && (
          <button type="button" className="btn outline small" onClick={onRead}>
            {p.replies === 1 ? "Leer 1 respuesta" : `Leer ${p.replies} respuestas`}
          </button>
        )}
        {p.status === "active" && (
          <button type="button" className="btn text small danger" onClick={() => setConfirm(true)}>
            Revocar
          </button>
        )}
      </div>
      <ul className="prot-rcpts">
        {p.recipients.map((r) => (
          <li key={r.address}>
            <span className="prot-rcpt-addr">{r.address}</span>
            {r.opened_at ? (
              <span className="prot-state opened" title={`${r.open_count} ${r.open_count === 1 ? "apertura" : "aperturas"}`}>
                <MailOpen size={13} aria-hidden="true" /> Abierto · {fullDate(r.opened_at)}
              </span>
            ) : (
              <span className="prot-state">No abierto</span>
            )}
            {r.locked && <span className="prot-state locked">Bloqueado por intentos fallidos</span>}
            {!r.locked && r.failures > 0 && <span className="prot-state warn">{r.failures === 1 ? "1 intento fallido" : `${r.failures} intentos fallidos`}</span>}
          </li>
        ))}
      </ul>
      {confirm && (
        <Dialog
          title="¿Revocar el mensaje protegido?"
          onClose={() => setConfirm(false)}
          width={420}
          footer={
            <>
              <button type="button" className="btn text" onClick={() => setConfirm(false)}>
                Cancelar
              </button>
              <button type="button" className="btn primary prot-danger" disabled={busy} onClick={() => void revoke()}>
                {busy ? "Revocando…" : "Revocar"}
              </button>
            </>
          }
        >
          <p>
            El enlace dejará de funcionar para todos los destinatarios externos y se borrará la copia cifrada (y sus respuestas). No se puede deshacer. Tu
            copia en Enviados y la de los destinatarios internos no cambian.
          </p>
        </Dialog>
      )}
    </div>
  );
}

function RepliesDialog({ protectedId, onClose }: { protectedId: string; onClose: () => void }) {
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
        if (!p) throw new Error("Contraseña incorrecta.");
        out.push({ id: x.id, from: x.from, text: p.text, at: x.created_at });
      }
      setList(out);
    } catch (e) {
      setErr(e instanceof Error ? e.message : "No se pudieron abrir las respuestas");
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog title="Respuestas protegidas" onClose={onClose} width={520}>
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
          <p className="muted">No hay respuestas disponibles.</p>
        )
      ) : (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void open();
          }}
        >
          <p className="muted small prot-explain">Las respuestas van cifradas con la contraseña que pusiste al enviar. Se descifran aquí, en tu navegador.</p>
          <label className="field">
            <span>Contraseña del mensaje</span>
            <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="off" />
          </label>
          {err && (
            <p className="form-error" role="alert">
              {err}
            </p>
          )}
          <button type="submit" className="btn primary" disabled={!password || busy}>
            {busy ? "Descifrando…" : "Abrir"}
          </button>
        </form>
      )}
    </Dialog>
  );
}
