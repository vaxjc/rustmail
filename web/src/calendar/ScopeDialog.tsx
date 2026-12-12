// "This event / This and following / All events", asked when changing or deleting a repeating event.
import { useState } from "react";
import { Dialog } from "../lib/ui";
import type { Scope } from "./calApi";
import { useT } from "./more.i18n";
import { useT as useCalT } from "./i18n";

export function ScopeDialog({
  kind,
  allowed = ["this", "following", "all"],
  onPick,
  onClose,
}: {
  kind: "edit" | "delete";
  allowed?: Scope[];
  onPick: (s: Scope) => void;
  onClose: () => void;
}) {
  const tr = useT();
  const trc = useCalT();
  const [scope, setScope] = useState<Scope>(allowed[0]);
  return (
    <Dialog
      title={kind === "edit" ? tr("scope.editTitle") : tr("scope.deleteTitle")}
      onClose={onClose}
      width={380}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {trc("action.cancel")}
          </button>
          <button type="button" className="btn primary" onClick={() => onPick(scope)}>
            {tr("scope.ok")}
          </button>
        </>
      }
    >
      <div className="scope-options" role="radiogroup">
        {allowed.map((s) => (
          <label key={s} className="ef-check">
            <input type="radio" name="scope" checked={scope === s} onChange={() => setScope(s)} /> {tr(`scope.${s}`)}
          </label>
        ))}
      </div>
    </Dialog>
  );
}
