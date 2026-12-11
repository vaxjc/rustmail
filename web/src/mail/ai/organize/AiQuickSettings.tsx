// Ajuste «Resúmenes de IA en la lista»: grupo «IA» de los ajustes rápidos y casilla en Configuración → IA.
import { AiIcon } from "../../../lib/AiIcon";
import { useAiStatus, useAiSummaries } from "./hooks";
import "./organize.css";

export function SummariesCheck({ disabled }: { disabled?: boolean }) {
  const [on, set] = useAiSummaries();
  return (
    <label className="mset-check">
      <input type="checkbox" checked={on} disabled={disabled} onChange={(e) => set(e.target.checked)} />
      <span>
        Resúmenes de IA en la lista
        <span className="muted small mset-radio-hint">Muestra el resumen de una línea de la IA en lugar del principio del mensaje. Solo en este navegador.</span>
      </span>
    </label>
  );
}

/** Grupo «IA» del panel de ajustes rápidos (oculto si la IA no está disponible). */
export function AiQuickSettings() {
  const { status } = useAiStatus();
  if (!status?.available || !status.features.triage) return null;
  return (
    <fieldset className="mset-qs-group">
      <legend>
        <span className="aio-qs-legend">
          <AiIcon size={14} className="aio-spark" aria-hidden="true" /> IA
        </span>
      </legend>
      <SummariesCheck />
    </fieldset>
  );
}
