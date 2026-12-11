/** Icono de la IA de RustMail: un pequeño asistente hexagonal (la forma del logotipo) con un hexágono
 *  satélite. Evita las típicas «chispas».
 *  Acepta las mismas props básicas que los iconos de lucide-react para poder sustituirlos sin más. */
export function AiIcon({
  size = 20,
  strokeWidth = 2,
  className,
  ...rest
}: { size?: number | string; strokeWidth?: number | string; className?: string } & React.SVGProps<SVGSVGElement>) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      className={["rustmail-ai-icon", className].filter(Boolean).join(" ")}
      aria-hidden="true"
      {...rest}
    >
      {/* Cabeza hexagonal, como el logotipo */}
      <path d="M11 5.4 17.6 9.2v7.6L11 20.6 4.4 16.8V9.2Z" />
      {/* Cara amable */}
      <circle cx="8.7" cy="12.4" r="1.15" fill="currentColor" stroke="none" />
      <circle cx="13.3" cy="12.4" r="1.15" fill="currentColor" stroke="none" />
      <path d="M8.9 15.6c1.3 1 2.9 1 4.2 0" />
      {/* Hexágono satélite */}
      <path d="M19.6 1.9 21.9 3.2v2.6L19.6 7.1 17.3 5.8V3.2Z" fill="currentColor" stroke="none" />
    </svg>
  );
}
