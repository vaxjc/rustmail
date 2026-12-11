import { useState } from "react";
import { EyeOff } from "lucide-react";
import { useAuth } from "../../lib/auth";
import type { Draft } from "./useDraftSync";
import { useT } from "../compose.i18n";

/** With more than this many visible recipients (To + Cc), moving to Bcc is suggested. */
export const MANY_VISIBLE = 5;

/**
 * Non-blocking notice: with many recipients in To/Cc everyone will see everyone's addresses.
 * "Move to Bcc" leaves your own address in To (the message needs at least one visible
 * recipient) and moves the rest to blind copy.
 */
export function ManyRecipientsHint({ draft, set, onShowBcc }: { draft: Draft; set: (p: Partial<Draft>) => void; onShowBcc: () => void }) {
  const { user } = useAuth();
  const t = useT();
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
      <span>{t("many.hint")}</span>
      <button type="button" className="btn small" onClick={move}>
        {t("many.move")}
      </button>
      <button type="button" className="btn text small" onClick={() => setDismissed(true)}>
        {t("many.noThanks")}
      </button>
    </div>
  );
}
