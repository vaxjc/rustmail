// "AI summaries in the list" setting: "AI" group in quick settings and checkbox in Settings → AI.
import { AiIcon } from "../../../lib/AiIcon";
import { useAiStatus, useAiSummaries } from "./hooks";
import { useT } from "../ai.i18n";
import "./organize.css";

export function SummariesCheck({ disabled }: { disabled?: boolean }) {
  const t = useT();
  const [on, set] = useAiSummaries();
  return (
    <label className="mset-check">
      <input type="checkbox" checked={on} disabled={disabled} onChange={(e) => set(e.target.checked)} />
      <span>
        {t("summaries.label")}
        <span className="muted small mset-radio-hint">{t("summaries.hint")}</span>
      </span>
    </label>
  );
}

/** "AI" group in the quick settings panel (hidden if AI isn't available). */
export function AiQuickSettings() {
  const { status } = useAiStatus();
  const t = useT();
  if (!status?.available || !status.features.triage) return null;
  return (
    <fieldset className="mset-qs-group">
      <legend>
        <span className="aio-qs-legend">
          <AiIcon size={14} className="aio-spark" aria-hidden="true" /> {t("quick.legend")}
        </span>
      </legend>
      <SummariesCheck />
    </fieldset>
  );
}
