// Marcas de la clasificación con IA en una fila de la lista: punto de prioridad y «Requiere respuesta».
import type { TriageInfo } from "./organizeApi";

const PRIORITY_LABEL = { alta: "Prioridad alta", normal: "Prioridad normal", baja: "Prioridad baja" } as const;

export function PriorityDot({ info }: { info?: TriageInfo }) {
  const p = info?.priority;
  if (!p || p === "normal") return null;
  return <span className={`aio-dot aio-dot-${p}`} role="img" aria-label={PRIORITY_LABEL[p]} title={PRIORITY_LABEL[p]} />;
}

export function ReplyChip({ info }: { info?: TriageInfo }) {
  if (!info?.needs_reply) return null;
  return (
    <span className="aio-chip" title={info.deadline ? `Requiere respuesta (fecha límite: ${info.deadline})` : "Requiere respuesta"}>
      Requiere respuesta
    </span>
  );
}
