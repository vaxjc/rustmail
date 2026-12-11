// AI classification marks on a list row: priority dot and "Needs reply".
import type { TriageInfo } from "./organizeApi";
import { useT } from "../ai.i18n";

const PRIORITY_KEY = { alta: "priority.alta", normal: "priority.normal", baja: "priority.baja" } as const;

export function PriorityDot({ info }: { info?: TriageInfo }) {
  const t = useT();
  const p = info?.priority;
  if (!p || p === "normal") return null;
  return <span className={`aio-dot aio-dot-${p}`} role="img" aria-label={t(PRIORITY_KEY[p])} title={t(PRIORITY_KEY[p])} />;
}

export function ReplyChip({ info }: { info?: TriageInfo }) {
  const t = useT();
  if (!info?.needs_reply) return null;
  return (
    <span className="aio-chip" title={info.deadline ? t("needsReplyDeadline", { deadline: info.deadline }) : t("needsReply")}>
      {t("needsReply")}
    </span>
  );
}
