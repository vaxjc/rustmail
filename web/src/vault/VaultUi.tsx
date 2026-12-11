// Shared Vault pieces: unlock (password or phrase), OpenPGP badges and the recovery phrase.
import { useMemo, useState, type FormEvent } from "react";
import { AlertTriangle, KeyRound, Lock, LockOpen, ShieldAlert, ShieldCheck, ShieldQuestion } from "lucide-react";
import { Dialog } from "../lib/ui";
import { useAuth } from "../lib/auth";
import { canonicalWords, phraseProblem, pickCheckPositions, wordMatches, type Signature } from "./crypto";
import { rewrapWithPassword, unlockWithPassword, unlockWithPhrase, useVault } from "./store";
import { useT } from "./i18n";
import "./vault.css";

const errText = (e: unknown, fallback: string) => (e instanceof Error ? e.message : fallback);

export function UnlockDialog({ onClose, onDone, initialMode = "password" }: { onClose: () => void; onDone?: () => void; initialMode?: "password" | "phrase" }) {
  const tr = useT();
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
        // With the password reset by an admin, it has to be associated with the key again.
        if (stale) {
          setMode("rewrap");
          setBusy(false);
          return;
        }
      } else await rewrapWithPassword(password);
      onDone?.();
      onClose();
    } catch (err) {
      setError(errText(err, tr("unlock.failed")));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={mode === "rewrap" ? tr("unlock.titleRewrap") : tr("unlock.title")}
      onClose={onClose}
      width={520}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {tr("action.cancel")}
          </button>
          <button type="submit" form="vlt-unlock" className="btn primary" disabled={busy || (mode === "phrase" ? !!problem || !phrase.trim() : !password)}>
            {busy ? tr("unlock.opening") : mode === "rewrap" ? tr("action.save") : tr("unlock.unlock")}
          </button>
        </>
      }
    >
      <form id="vlt-unlock" onSubmit={submit} className="vlt-form">
        {mode === "password" && (
          <>
            <p className="muted">{tr("unlock.passwordIntro")}</p>
            <label className="field">
              <span>{tr("word.password")}</span>
              <input type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} />
            </label>
            <button type="button" className="btn text vlt-link" onClick={() => setMode("phrase")}>
              <KeyRound size={16} /> {tr("unlock.usePhrase")}
            </button>
          </>
        )}
        {mode === "phrase" && (
          <>
            {stale && (
              <p className="vlt-warn">
                <AlertTriangle size={16} /> {tr("unlock.staleWarn")}
              </p>
            )}
            <label className="field">
              <span>{tr("unlock.phraseLabel")}</span>
              <textarea rows={4} value={phrase} onChange={(e) => setPhrase(e.target.value)} autoComplete="off" spellCheck={false} autoCapitalize="none" />
            </label>
            <p className="adm-hint">{tr("unlock.accents")} {problem && phrase.trim().split(/\s+/).length >= 24 ? problem : tr("unlock.wordCount", { count: canonicalWords(phrase).length })}</p>
            {!stale && (
              <button type="button" className="btn text vlt-link" onClick={() => setMode("password")}>
                {tr("unlock.usePassword")}
              </button>
            )}
          </>
        )}
        {mode === "rewrap" && (
          <>
            <p className="muted">{tr("unlock.recovered")}</p>
            <label className="field">
              <span>{tr("unlock.currentPassword")}</span>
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

/** Inline notice with a button to unlock. */
export function LockedNotice({ text }: { text?: string }) {
  const tr = useT();
  const { user } = useAuth();
  const v = useVault(user?.id);
  const [open, setOpen] = useState(false);
  if (v.unlocked) return null;
  return (
    <div className="vlt-locked">
      <Lock size={18} />
      <span>{text ?? tr("locked.text")}</span>
      <button type="button" className="btn outline" onClick={() => setOpen(true)}>
        <LockOpen size={16} /> {tr("unlock.unlock")}
      </button>
      {open && <UnlockDialog onClose={() => setOpen(false)} />}
    </div>
  );
}

export function PgpBadges({ encrypted, signature, vault }: { encrypted: boolean; signature: Signature; vault?: boolean }) {
  const tr = useT();
  return (
    <span className="vlt-badges">
      {vault && (
        <span className="vlt-badge vault" title={tr("badge.vaultTitle")}>
          <Lock size={13} /> {tr("app.vault")}
        </span>
      )}
      {encrypted && (
        <span className="vlt-badge ok" title={tr("badge.encryptedTitle")}>
          <Lock size={13} /> {tr("badge.encrypted")}
        </span>
      )}
      {signature === "valid" && (
        <span className="vlt-badge ok" title={tr("badge.validTitle")}>
          <ShieldCheck size={13} /> {tr("badge.valid")}
        </span>
      )}
      {signature === "invalid" && (
        <span className="vlt-badge bad" title={tr("badge.invalidTitle")}>
          <ShieldAlert size={13} /> {tr("badge.invalid")}
        </span>
      )}
      {signature === "unknown_key" && (
        <span className="vlt-badge warn" title={tr("badge.unknownTitle")}>
          <ShieldQuestion size={13} /> {tr("badge.unknown")}
        </span>
      )}
    </span>
  );
}

/** Shows the phrase once and asks for 3 random words to confirm it was written down. */
export function PhraseStep({ phrase, onConfirmed, busy }: { phrase: string; onConfirmed: () => void; busy?: boolean }) {
  const tr = useT();
  const words = phrase.split(" ");
  const [stage, setStage] = useState<"show" | "check">("show");
  const positions = useMemo(() => pickCheckPositions(3), []);
  const [answers, setAnswers] = useState<string[]>(["", "", ""]);
  const ok = positions.every((p, i) => wordMatches(words[p], answers[i]));
  if (stage === "show")
    return (
      <div className="vlt-phrase-step">
        <p className="vlt-warn">
          <AlertTriangle size={16} /> {tr("phrase.writeDown")}
        </p>
        <ol className="vlt-phrase" aria-label={tr("phrase.label")}>
          {words.map((w, i) => (
            <li key={i}>
              <span className="muted">{i + 1}</span> {w}
            </li>
          ))}
        </ol>
        <div className="adm-form-actions">
          <button type="button" className="btn primary" onClick={() => setStage("check")}>
            {tr("phrase.done")}
          </button>
        </div>
      </div>
    );
  return (
    <div className="vlt-phrase-step">
      <p>{tr("phrase.checkIntro")}</p>
      <div className="vlt-check">
        {positions.map((p, i) => (
          <label className="field" key={p}>
            <span>{tr("phrase.word", { n: p + 1 })}</span>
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
          {tr("phrase.showAgain")}
        </button>
        <button type="button" className="btn primary" disabled={!ok || busy} onClick={onConfirmed}>
          {busy ? tr("action.saving") : tr("action.confirm")}
        </button>
      </div>
    </div>
  );
}

export { errText };
