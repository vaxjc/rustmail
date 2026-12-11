import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { X } from "lucide-react";
import { useAvatarLookup } from "./avatars";
import { colorFor, initials } from "./format";

/** Marca de RustMail (hexágono óxido con un sobre blanco), la misma que `assets/brand/mark.svg`. */
export function Logo({ size = 32 }: { size?: number }) {
  // Ids únicos por instancia: puede haber varios logotipos en la página.
  const id = useId().replace(/:/g, "");
  const g = `rm-g-${id}`;
  const sh = `rm-s-${id}`;
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden="true" className="rm-logo">
      <defs>
        <linearGradient id={g} x1="10" y1="4" x2="54" y2="62" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="#FF8A4C" />
          <stop offset=".55" stopColor="#E8572A" />
          <stop offset="1" stopColor="#B8321A" />
        </linearGradient>
        <linearGradient id={sh} x1="32" y1="4" x2="32" y2="34" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="#fff" stopOpacity=".35" />
          <stop offset="1" stopColor="#fff" stopOpacity="0" />
        </linearGradient>
      </defs>
      <path d="M32 5.5 55.2 18.9v26.2L32 58.5 8.8 45.1V18.9Z" fill={`url(#${g})`} stroke={`url(#${g})`} strokeWidth="6" strokeLinejoin="round" />
      <path d="M32 5.5 55.2 18.9v8L32 13.5 8.8 26.9v-8Z" fill={`url(#${sh})`} />
      <rect x="17" y="22" width="30" height="21" rx="3.5" fill="#fff" />
      <path d="m19.5 25.2 12.5 9.3 12.5-9.3" fill="none" stroke="#C93E1E" strokeWidth="3.2" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

/** Logotipo completo «RustMail» (marca + nombre), para las páginas que no son un módulo concreto
 *  (inicio de sesión, instalación, páginas públicas). Dentro de un módulo se muestra solo la marca
 *  y el nombre del módulo. */
export function Wordmark({ size = 32 }: { size?: number }) {
  return (
    <span className="rm-wordmark" role="img" aria-label="RustMail">
      <Logo size={size} />
      <span className="rm-wordmark-text" style={{ fontSize: Math.round(size * 0.62) }} aria-hidden="true">
        Rust<span className="rm-wordmark-accent">Mail</span>
      </span>
    </span>
  );
}

/**
 * Foto de perfil o, si no hay (o no carga), las iniciales sobre un color estable.
 * - `src`: `avatar_url` que ya trae la respuesta (`null` = sin foto).
 * - Sin `src`, se busca por `email` o `userId` en el directorio de fotos de la organización (solo con sesión).
 */
export function Avatar({
  name,
  size = 32,
  src,
  email,
  userId,
}: {
  name: string;
  size?: number;
  src?: string | null;
  email?: string | null;
  userId?: string | null;
}) {
  const looked = useAvatarLookup(src === undefined ? email : null, src === undefined ? userId : null);
  const url = src === undefined ? looked : src;
  const [failed, setFailed] = useState<string | null>(null);
  const showImg = !!url && failed !== url;
  return (
    <span
      className={showImg ? "avatar has-img" : "avatar"}
      style={{ width: size, height: size, background: showImg ? undefined : colorFor(name), fontSize: size * 0.42 }}
      aria-hidden="true"
    >
      {showImg ? <img src={url} alt="" width={size} height={size} loading="lazy" decoding="async" draggable={false} onError={() => setFailed(url)} /> : initials(name)}
    </span>
  );
}

export function IconButton({
  label,
  onClick,
  children,
  active,
  className,
  disabled,
}: {
  label: string;
  onClick?: () => void;
  children: ReactNode;
  active?: boolean;
  className?: string;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      className={`icon-btn${active ? " active" : ""}${className ? " " + className : ""}`}
      aria-label={label}
      title={label}
      onClick={onClick}
      disabled={disabled}
    >
      {children}
    </button>
  );
}

export function Dialog({
  title,
  onClose,
  children,
  footer,
  width = 480,
}: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  width?: number;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const prev = document.activeElement as HTMLElement | null;
    const first = ref.current?.querySelector<HTMLElement>("input, textarea, select, button:not(.dialog-close)");
    first?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      prev?.focus();
    };
  }, [onClose]);
  return (
    <div className="dialog-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="dialog" role="dialog" aria-modal="true" aria-label={title} style={{ width }} ref={ref}>
        <div className="dialog-head">
          <h2>{title}</h2>
          <IconButton label="Cerrar" onClick={onClose} className="dialog-close">
            <X size={18} />
          </IconButton>
        </div>
        <div className="dialog-body">{children}</div>
        {footer && <div className="dialog-foot">{footer}</div>}
      </div>
    </div>
  );
}

export function Spinner() {
  return <span className="spinner" role="status" aria-label="Cargando" />;
}
