import { CopyButton } from "../admin/common";
import { useT } from "./i18n";

/** Code block with a copy button. Long lines scroll inside the block, never the page. */
export function CodeBlock({
  code,
  label,
  copyLabel,
  compact,
  wrap,
}: {
  code: string;
  label?: string;
  copyLabel?: string;
  compact?: boolean;
  /** Wraps lines instead of scrolling (for values that must be seen whole, like a key). */
  wrap?: boolean;
}) {
  const t = useT();
  return (
    <div className={`dev-code${compact ? " compact" : ""}${wrap ? " wrap" : ""}`}>
      {label && <div className="dev-code-label">{label}</div>}
      <div className="dev-code-body">
        <pre tabIndex={0}>
          <code>{code}</code>
        </pre>
        <div className="dev-code-copy">
          <CopyButton text={code} label={copyLabel ?? t("action.copy")} />
        </div>
      </div>
    </div>
  );
}
