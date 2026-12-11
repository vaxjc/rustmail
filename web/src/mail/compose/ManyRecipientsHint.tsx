import { useState } from "react";
import { EyeOff } from "lucide-react";
import { useAuth } from "../../lib/auth";
import type { Draft } from "./useDraftSync";

/** Con más de estos destinatarios visibles (Para + Cc) se sugiere pasar a Cco. */
export const MANY_VISIBLE = 5;

/**
 * Aviso no bloqueante: con muchos destinatarios en Para/Cc todos verán las direcciones de todos.
 * «Mover a Cco» deja tu propia dirección en Para (el mensaje necesita al menos un destinatario
 * visible) y pasa el resto a copia oculta.
 */
export function ManyRecipientsHint({ draft, set, onShowBcc }: { draft: Draft; set: (p: Partial<Draft>) => void; onShowBcc: () => void }) {
  const { user } = useAuth();
  const [dismissed, setDismissed] = useState(false);
  const visible = draft.to.length + draft.cc.length;
  if (dismissed || visible <= MANY_VISIBLE) return null;
  const self = (draft.from || user?.email || "").toLowerCase();
  const move = () => {
    const seen = new Set<string>();
    const bcc = [...draft.bcc, ...draft.to, ...draft.cc].filter((a) => {
      const k = a.trim().toLowerCase();
      if (!k || k === self || seen.has(k)) return false;
      seen.add(k);
      return true;
    });
    set({ to: self ? [self] : [], cc: [], bcc });
    onShowBcc();
  };
  return (
    <div className="rcpt-hint" role="status">
      <EyeOff size={14} aria-hidden="true" />
      <span>Muchos destinatarios verán todas las direcciones. ¿Mover a CCO?</span>
      <button type="button" className="btn small" onClick={move}>
        Mover a CCO
      </button>
      <button type="button" className="btn text small" onClick={() => setDismissed(true)}>
        No, gracias
      </button>
    </div>
  );
}
