// Common pieces of the "RustMail AI" pages: page header, loading skeletons and per-row "More" menu.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { EllipsisVertical } from "lucide-react";
import { AiIcon } from "../../../lib/AiIcon";
import "./organize.css";
import { formatTime } from "../../../lib/i18n";
import { useT } from "../ai.i18n";

/** Paths of the AI views inside mail (/mail/ia/<view>). */
export const AI_BASE = "/mail/ia";
export type AiView = "resumen" | "seguimiento" | "limpieza";
export const AI_VIEWS: AiView[] = ["resumen", "seguimiento", "limpieza"];

export function PageHead({ title, subtitle, actions }: { title: string; subtitle?: ReactNode; actions?: ReactNode }) {
  const t = useT();
  return (
    <header className="aio-head">
      <div className="aio-head-text">
        <span className="aio-eyebrow">
          <AiIcon size={14} aria-hidden="true" /> {t("brand")}
        </span>
        <h1>{title}</h1>
        {subtitle && <p className="aio-sub">{subtitle}</p>}
      </div>
      {actions && <div className="aio-head-actions">{actions}</div>}
    </header>
  );
}

/** Skeleton rows while a list loads. */
export function SkeletonRows({ n = 4 }: { n?: number }) {
  const t = useT();
  return (
    <div className="aio-skel-list" aria-busy="true" aria-label={t("loading")}>
      {Array.from({ length: n }, (_, i) => (
        <div key={i} className="aio-skel-row">
          <span className="aio-skel aio-skel-avatar" />
          <span className="aio-skel-lines">
            <span className="aio-skel aio-skel-line" style={{ width: `${55 - i * 7}%` }} />
            <span className="aio-skel aio-skel-line short" style={{ width: `${35 + i * 6}%` }} />
          </span>
        </div>
      ))}
    </div>
  );
}

export type MenuAction = { label: string; icon?: ReactNode; run: () => void; disabled?: boolean };

/** "More actions" menu for a row: on mobile it replaces the row's buttons. */
export function RowMenu({ label, actions }: { label: string; actions: MenuAction[] }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);
  return (
    <div className="popover-anchor aio-row-more" ref={ref} onClick={(e) => e.stopPropagation()}>
      <button type="button" className={`icon-btn${open ? " active" : ""}`} aria-label={label} title={label} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        <EllipsisVertical size={18} />
      </button>
      {open && (
        <div className="popover menu aio-menu" role="menu">
          {actions.map((a) => (
            <button
              key={a.label}
              type="button"
              role="menuitem"
              className="menu-item"
              disabled={a.disabled}
              onClick={() => {
                setOpen(false);
                a.run();
              }}
            >
              {a.icon}
              {a.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/** "HH:MM" of an instant (ms). */
export function clock(ms: number) {
  return formatTime(ms, { hour: "2-digit", minute: "2-digit" });
}
