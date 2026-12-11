import { CopyButton } from "../admin/common";

/** Bloque de código con botón de copiar. Las líneas largas se desplazan dentro del bloque, nunca la página. */
export function CodeBlock({
  code,
  label,
  copyLabel = "Copiar",
  compact,
  wrap,
}: {
  code: string;
  label?: string;
  copyLabel?: string;
  compact?: boolean;
  /** Parte las líneas en vez de desplazar (para valores que hay que ver enteros, como una clave). */
  wrap?: boolean;
}) {
  return (
    <div className={`dev-code${compact ? " compact" : ""}${wrap ? " wrap" : ""}`}>
      {label && <div className="dev-code-label">{label}</div>}
      <div className="dev-code-body">
        <pre tabIndex={0}>
          <code>{code}</code>
        </pre>
        <div className="dev-code-copy">
          <CopyButton text={code} label={copyLabel} />
        </div>
      </div>
    </div>
  );
}
