// Piezas compartidas de la Bóveda: desbloqueo (contraseña o frase), insignias OpenPGP y la frase de recuperación.
import { useMemo, useState, type FormEvent } from "react";
import { AlertTriangle, KeyRound, Lock, LockOpen, ShieldAlert, ShieldCheck, ShieldQuestion } from "lucide-react";
import { Dialog } from "../lib/ui";
import { useAuth } from "../lib/auth";
import { canonicalWords, phraseProblem, pickCheckPositions, wordMatches, type Signature } from "./crypto";
import { rewrapWithPassword, unlockWithPassword, unlockWithPhrase, useVault } from "./store";
import "./vault.css";

const errText = (e: unknown, fallback: string) => (e instanceof Error ? e.message : fallback);

export function UnlockDialog({ onClose, onDone, initialMode = "password" }: { onClose: () => void; onDone?: () => void; initialMode?: "password" | "phrase" }) {
  const v = useVault();
  const stale = !!v.status?.key?.password_stale;
  const [mode, setMode] = useState<"password" | "phrase" | "rewrap">(stale ? "phrase" : initialMode);
  const [password, setPassword] = useState("");
  const [phrase, setPhrase] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const problem = mode === "phrase" && phrase.trim() ? phraseProblem(phrase) : null;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      if (mode === "password") await unlockWithPassword(password);
      else if (mode === "phrase") {
        await unlockWithPhrase(phrase);
        setPhrase("");
        // Con la contraseña restablecida por un administrador hay que volver a asociarla a la clave.
        if (stale) {
          setMode("rewrap");
          setBusy(false);
          return;
        }
      } else await rewrapWithPassword(password);
      onDone?.();
      onClose();
    } catch (err) {
      setError(errText(err, "No se pudo desbloquear"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={mode === "rewrap" ? "Asociar tu contraseña actual" : "Desbloquear tu clave"}
      onClose={onClose}
      width={520}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="submit" form="vlt-unlock" className="btn primary" disabled={busy || (mode === "phrase" ? !!problem || !phrase.trim() : !password)}>
            {busy ? "Abriendo…" : mode === "rewrap" ? "Guardar" : "Desbloquear"}
          </button>
        </>
      }
    >
      <form id="vlt-unlock" onSubmit={submit} className="vlt-form">
        {mode === "password" && (
          <>
            <p className="muted">Tu clave privada se descifra aquí, en el navegador, con tu contraseña de RustMail. El servidor nunca la ve descifrada.</p>
            <label className="field">
              <span>Contraseña</span>
              <input type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} />
            </label>
            <button type="button" className="btn text vlt-link" onClick={() => setMode("phrase")}>
              <KeyRound size={16} /> Recuperar mi cuenta con la frase
            </button>
          </>
        )}
        {mode === "phrase" && (
          <>
            {stale && (
              <p className="vlt-warn">
                <AlertTriangle size={16} /> Un administrador restableció tu contraseña: la clave solo se abre con tu frase de recuperación.
              </p>
            )}
            <label className="field">
              <span>Frase de recuperación (24 palabras)</span>
              <textarea rows={4} value={phrase} onChange={(e) => setPhrase(e.target.value)} autoComplete="off" spellCheck={false} autoCapitalize="none" />
            </label>
            <p className="adm-hint">No importan las tildes ni las mayúsculas. {problem && phrase.trim().split(/\s+/).length >= 24 ? problem : `${canonicalWords(phrase).length} de 24 palabras.`}</p>
            {!stale && (
              <button type="button" className="btn text vlt-link" onClick={() => setMode("password")}>
                Usar mi contraseña
              </button>
            )}
          </>
        )}
        {mode === "rewrap" && (
          <>
            <p className="muted">Clave recuperada. Escribe tu contraseña actual para que la próxima vez se abra con ella.</p>
            <label className="field">
              <span>Contraseña actual</span>
              <input type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} />
            </label>
          </>
        )}
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
      </form>
    </Dialog>
  );
}

/** Aviso en línea con botón para desbloquear. */
export function LockedNotice({ text = "Este mensaje está cifrado. Desbloquea tu clave para leerlo." }: { text?: string }) {
  const { user } = useAuth();
  const v = useVault(user?.id);
  const [open, setOpen] = useState(false);
  if (v.unlocked) return null;
  return (
    <div className="vlt-locked">
      <Lock size={18} />
      <span>{text}</span>
      <button type="button" className="btn outline" onClick={() => setOpen(true)}>
        <LockOpen size={16} /> Desbloquear
      </button>
      {open && <UnlockDialog onClose={() => setOpen(false)} />}
    </div>
  );
}

export function PgpBadges({ encrypted, signature, vault }: { encrypted: boolean; signature: Signature; vault?: boolean }) {
  return (
    <span className="vlt-badges">
      {vault && (
        <span className="vlt-badge vault" title="Guardado cifrado con tu clave: el servidor no puede leerlo">
          <Lock size={13} /> Bóveda
        </span>
      )}
      {encrypted && (
        <span className="vlt-badge ok" title="El remitente lo cifró de extremo a extremo con OpenPGP">
          <Lock size={13} /> Cifrado
        </span>
      )}
      {signature === "valid" && (
        <span className="vlt-badge ok" title="Firma OpenPGP correcta con una clave que conoces">
          <ShieldCheck size={13} /> Firmado y verificado
        </span>
      )}
      {signature === "invalid" && (
        <span className="vlt-badge bad" title="La firma no coincide con el contenido o con la clave del remitente">
          <ShieldAlert size={13} /> Firma no válida
        </span>
      )}
      {signature === "unknown_key" && (
        <span className="vlt-badge warn" title="Firmado con una clave que no tienes: impórtala y verifica su huella para comprobarlo">
          <ShieldQuestion size={13} /> Clave desconocida
        </span>
      )}
    </span>
  );
}

/** Muestra la frase una vez y pide 3 palabras al azar para confirmar que se apuntó. */
export function PhraseStep({ phrase, onConfirmed, busy }: { phrase: string; onConfirmed: () => void; busy?: boolean }) {
  const words = phrase.split(" ");
  const [stage, setStage] = useState<"show" | "check">("show");
  const positions = useMemo(() => pickCheckPositions(3), []);
  const [answers, setAnswers] = useState<string[]>(["", "", ""]);
  const ok = positions.every((p, i) => wordMatches(words[p], answers[i]));
  if (stage === "show")
    return (
      <div className="vlt-phrase-step">
        <p className="vlt-warn">
          <AlertTriangle size={16} /> Apunta estas 24 palabras en papel y guárdalas en un lugar seguro. Solo se muestran ahora. Sin ellas, si olvidas la
          contraseña o un administrador la restablece, el correo de la Bóveda no se puede recuperar: nadie, tampoco el administrador, puede abrirlo.
        </p>
        <ol className="vlt-phrase" aria-label="Frase de recuperación">
          {words.map((w, i) => (
            <li key={i}>
              <span className="muted">{i + 1}</span> {w}
            </li>
          ))}
        </ol>
        <div className="adm-form-actions">
          <button type="button" className="btn primary" onClick={() => setStage("check")}>
            Ya la he apuntado
          </button>
        </div>
      </div>
    );
  return (
    <div className="vlt-phrase-step">
      <p>Para comprobarlo, escribe estas palabras de tu frase:</p>
      <div className="vlt-check">
        {positions.map((p, i) => (
          <label className="field" key={p}>
            <span>Palabra {p + 1}</span>
            <input
              value={answers[i]}
              autoComplete="off"
              autoCapitalize="none"
              spellCheck={false}
              aria-invalid={!!answers[i] && !wordMatches(words[p], answers[i])}
              onChange={(e) => setAnswers((a) => a.map((x, j) => (j === i ? e.target.value : x)))}
            />
          </label>
        ))}
      </div>
      <div className="adm-form-actions">
        <button type="button" className="btn text" onClick={() => setStage("show")}>
          Ver la frase otra vez
        </button>
        <button type="button" className="btn primary" disabled={!ok || busy} onClick={onConfirmed}>
          {busy ? "Guardando…" : "Confirmar"}
        </button>
      </div>
    </div>
  );
}

export { errText };
