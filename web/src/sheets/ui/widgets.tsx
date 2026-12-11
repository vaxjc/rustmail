// Small UI pieces: floating dropdown menu, colour palette, context menu.

import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown, ChevronRight } from "lucide-react";
import { useT } from "../i18n";

/** Floating layer with fixed position (scrolling bars don't clip it). */
export function Floating({
  at,
  onClose,
  children,
  className,
  label,
}: {
  at: { x: number; y: number; alignRight?: boolean };
  onClose: () => void;
  children: ReactNode;
  className?: string;
  label?: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number }>({ left: at.x, top: at.y });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    let left = at.alignRight ? at.x - r.width : at.x;
    let top = at.y;
    if (left + r.width > window.innerWidth - 6) left = Math.max(6, window.innerWidth - r.width - 6);
    if (left < 6) left = 6;
    if (top + r.height > window.innerHeight - 6) top = Math.max(6, Math.min(at.y - r.height - 4, window.innerHeight - r.height - 6));
    setPos({ left, top });
  }, [at.x, at.y, at.alignRight]);
  useEffect(() => {
    const down = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onClose();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    const t = window.setTimeout(() => {
      window.addEventListener("mousedown", down, true);
    }, 0);
    window.addEventListener("keydown", key, true);
    return () => {
      window.clearTimeout(t);
      window.removeEventListener("mousedown", down, true);
      window.removeEventListener("keydown", key, true);
    };
  }, [onClose]);
  return createPortal(
    <div ref={ref} className={"sh-float " + (className ?? "")} style={pos} role="dialog" aria-label={label}>
      {children}
    </div>,
    document.body,
  );
}

/** Toolbar button that opens a floating layer. */
export function DropButton({
  label,
  icon,
  children,
  className,
  wide,
  disabled,
}: {
  label: string;
  icon: ReactNode;
  children: (close: () => void) => ReactNode;
  className?: string;
  wide?: boolean;
  disabled?: boolean;
}) {
  const [open, setOpen] = useState<{ x: number; y: number } | null>(null);
  const btn = useRef<HTMLButtonElement>(null);
  return (
    <>
      <button
        ref={btn}
        type="button"
        className={"ofc-tb sh-drop " + (className ?? "") + (open ? " on" : "")}
        aria-label={label}
        title={label}
        aria-haspopup="true"
        aria-expanded={!!open}
        disabled={disabled}
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => {
          if (open) return setOpen(null);
          const r = btn.current!.getBoundingClientRect();
          setOpen({ x: r.left, y: r.bottom + 4 });
        }}
      >
        {icon}
        {wide !== false && <ChevronDown size={12} className="sh-drop-chev" />}
      </button>
      {open && (
        <Floating at={open} onClose={() => setOpen(null)} label={label}>
          {children(() => setOpen(null))}
        </Floating>
      )}
    </>
  );
}

export const PALETTE = [
  ["#000000", "#434343", "#666666", "#999999", "#b7b7b7", "#cccccc", "#d9d9d9", "#efefef", "#f3f3f3", "#ffffff"],
  ["#980000", "#ff0000", "#ff9900", "#ffff00", "#00ff00", "#00ffff", "#4a86e8", "#0000ff", "#9900ff", "#ff00ff"],
  ["#e6b8af", "#f4cccc", "#fce5cd", "#fff2cc", "#d9ead3", "#d0e0e3", "#c9daf8", "#cfe2f3", "#d9d2e9", "#ead1dc"],
  ["#dd7e6b", "#ea9999", "#f9cb9c", "#ffe599", "#b6d7a8", "#a2c4c9", "#a4c2f4", "#9fc5e8", "#b4a7d6", "#d5a6bd"],
  ["#cc4125", "#e06666", "#f6b26b", "#ffd966", "#93c47d", "#76a5af", "#6d9eeb", "#6fa8dc", "#8e7cc3", "#c27ba0"],
  ["#a61c00", "#cc0000", "#e69138", "#f1c232", "#6aa84f", "#45818e", "#3c78d8", "#3d85c6", "#674ea7", "#a64d79"],
  ["#5b0f00", "#660000", "#783f04", "#7f6000", "#274e13", "#0c343d", "#1c4587", "#073763", "#20124d", "#4c1130"],
];

export function ColorPalette({ value, onPick, resetLabel }: { value?: string; onPick: (c: string | undefined) => void; resetLabel?: string }) {
  const t = useT();
  const [custom, setCustom] = useState(value ?? "#000000");
  return (
    <div className="sh-palette">
      <button type="button" className="sh-palette-reset" onClick={() => onPick(undefined)}>
        {resetLabel ?? t("palette.reset")}
      </button>
      <div className="sh-palette-grid" role="listbox" aria-label={t("palette.colors")}>
        {PALETTE.flat().map((c) => (
          <button
            type="button"
            key={c}
            role="option"
            aria-selected={value?.toLowerCase() === c}
            aria-label={c}
            title={c}
            className={"sh-swatch" + (value?.toLowerCase() === c ? " on" : "")}
            style={{ background: c }}
            onClick={() => onPick(c)}
          />
        ))}
      </div>
      <label className="sh-palette-custom">
        {t("palette.custom")}
        <input type="color" value={custom} onChange={(e) => setCustom(e.target.value)} onBlur={() => onPick(custom)} />
        <button type="button" className="btn small outline" onClick={() => onPick(custom)}>
          {t("action.apply")}
        </button>
      </label>
    </div>
  );
}

export type CtxItem =
  | "sep"
  | { label: string; icon?: ReactNode; shortcut?: string; onClick?: () => void; disabled?: boolean; checked?: boolean; submenu?: CtxItem[]; hidden?: boolean };

export function MenuList({ items, close }: { items: CtxItem[]; close: () => void }) {
  const [sub, setSub] = useState<number | null>(null);
  return (
    <div className="sh-menu" role="menu">
      {items.map((it, i) => {
        if (it === "sep") return <div key={i} className="sh-menu-sep" role="separator" />;
        if (it.hidden) return null;
        return (
          <div key={i} className="sh-menu-row" onMouseEnter={() => setSub(it.submenu ? i : null)}>
            <button
              type="button"
              role="menuitem"
              className="sh-menu-item"
              disabled={it.disabled}
              onClick={() => {
                if (it.submenu) return setSub(sub === i ? null : i);
                close();
                it.onClick?.();
              }}
            >
              <span className="sh-menu-ic">{it.checked ? <Check size={15} /> : it.icon}</span>
              <span className="sh-menu-label">{it.label}</span>
              {it.shortcut && <span className="sh-menu-kbd">{it.shortcut}</span>}
              {it.submenu && <ChevronRight size={14} />}
            </button>
            {it.submenu && sub === i && (
              <div className="sh-submenu">
                <MenuList items={it.submenu} close={close} />
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
}
