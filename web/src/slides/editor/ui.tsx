// Editor UI pieces: dropdown menus, colour picker and number fields.
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown, ChevronRight } from "lucide-react";
import { SWATCHES, resolveColor } from "../model/themes";
import { THEME_COLOR_KEYS, type Theme, type ThemeColorKey } from "../model/types";
import { useT, type EditorKey } from "../editor.i18n";

export type MenuEntry =
  | { label: string; icon?: ReactNode; shortcut?: string; onClick?: () => void; disabled?: boolean; checked?: boolean; submenu?: MenuEntry[]; danger?: boolean }
  | "sep";

/** Floating menu in fixed position (portal), closed on a click outside or with Escape. */
export function FloatingMenu({ x, y, items, onClose, label }: { x: number; y: number; items: MenuEntry[]; onClose: () => void; label?: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ x, y });
  const [sub, setSub] = useState<number | null>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const nx = Math.max(4, Math.min(x, window.innerWidth - r.width - 4));
    const ny = Math.max(4, Math.min(y, window.innerHeight - r.height - 4));
    if (nx !== pos.x || ny !== pos.y) setPos({ x: nx, y: ny });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [x, y]);
  useEffect(() => {
    const down = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node) && !(e.target as HTMLElement).closest?.(".sl-menu")) onClose();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    const t = setTimeout(() => document.addEventListener("pointerdown", down), 0);
    document.addEventListener("keydown", key, true);
    return () => {
      clearTimeout(t);
      document.removeEventListener("pointerdown", down);
      document.removeEventListener("keydown", key, true);
    };
  }, [onClose]);
  useEffect(() => {
    ref.current?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
  }, []);
  const onKeyDown = (e: React.KeyboardEvent) => {
    const btns = Array.from(ref.current?.querySelectorAll<HTMLButtonElement>(":scope > button:not(:disabled)") ?? []);
    const i = btns.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === "ArrowDown") {
      e.preventDefault();
      btns[(i + 1) % btns.length]?.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      btns[(i - 1 + btns.length) % btns.length]?.focus();
    }
  };
  return createPortal(
    <div ref={ref} className="sl-menu" role="menu" aria-label={label} style={{ left: pos.x, top: pos.y }} onKeyDown={onKeyDown} onPointerDown={(e) => e.stopPropagation()}>
      {items.map((it, i) =>
        it === "sep" ? (
          <div key={i} className="sl-menu-sep" role="separator" />
        ) : (
          <button
            key={i}
            type="button"
            role={it.checked !== undefined ? "menuitemcheckbox" : "menuitem"}
            aria-checked={it.checked}
            className={`sl-menu-item${it.danger ? " danger" : ""}`}
            disabled={it.disabled}
            onMouseEnter={() => setSub(it.submenu ? i : null)}
            onClick={(e) => {
              if (it.submenu) {
                setSub(i);
                return;
              }
              e.stopPropagation();
              onClose();
              it.onClick?.();
            }}
          >
            <span className="sl-menu-icon">{it.checked ? <Check size={16} /> : it.icon}</span>
            <span className="sl-menu-label">{it.label}</span>
            {it.shortcut && <span className="sl-menu-kbd">{it.shortcut}</span>}
            {it.submenu && <ChevronRight size={14} />}
            {it.submenu && sub === i && <SubMenu items={it.submenu} onClose={onClose} />}
          </button>
        ),
      )}
    </div>,
    document.body,
  );
}

function SubMenu({ items, onClose }: { items: MenuEntry[]; onClose: () => void }) {
  const ref = useRef<HTMLSpanElement>(null);
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);
  useLayoutEffect(() => {
    const r = ref.current?.parentElement?.getBoundingClientRect();
    if (r) setPos({ x: r.right - 4, y: r.top - 4 });
  }, []);
  return <span ref={ref}>{pos && <FloatingMenu x={pos.x} y={pos.y} items={items} onClose={onClose} />}</span>;
}

/** Button that opens a menu below. */
export function MenuButton({ label, icon, items, className, title, disabled, caret = true }: { label?: ReactNode; icon?: ReactNode; items: MenuEntry[] | (() => MenuEntry[]); className?: string; title?: string; disabled?: boolean; caret?: boolean }) {
  const [open, setOpen] = useState<{ x: number; y: number } | null>(null);
  const ref = useRef<HTMLButtonElement>(null);
  return (
    <>
      <button
        ref={ref}
        type="button"
        className={className ?? "sl-tb-btn"}
        aria-haspopup="menu"
        aria-expanded={!!open}
        title={title}
        aria-label={title ?? (typeof label === "string" ? label : undefined)}
        disabled={disabled}
        onClick={() => {
          const r = ref.current!.getBoundingClientRect();
          setOpen(open ? null : { x: r.left, y: r.bottom + 2 });
        }}
      >
        {icon}
        {label && <span className="sl-tb-label">{label}</span>}
        {caret && <ChevronDown size={14} className="sl-caret" />}
      </button>
      {open && <FloatingMenu x={open.x} y={open.y} items={typeof items === "function" ? items() : items} onClose={() => setOpen(null)} label={title} />}
    </>
  );
}

/** Colour picker: theme colours (follow the theme), fixed range and free colour. */
export function ColorPicker({ value, onChange, theme, allowNone, label, icon }: { value: string | null | undefined; onChange: (c: string | null) => void; theme: Theme; allowNone?: boolean; label: string; icon?: ReactNode }) {
  const [open, setOpen] = useState<{ x: number; y: number } | null>(null);
  const ref = useRef<HTMLButtonElement>(null);
  const shown = value ? resolveColor(value, theme) : "transparent";
  return (
    <>
      <button
        ref={ref}
        type="button"
        className="sl-color-btn"
        title={label}
        aria-label={label}
        onClick={() => {
          const r = ref.current!.getBoundingClientRect();
          setOpen(open ? null : { x: r.left, y: r.bottom + 2 });
        }}
      >
        {icon}
        <span className={`sl-swatch${!value ? " none" : ""}`} style={{ background: shown }} />
      </button>
      {open &&
        createPortal(
          <ColorPopover
            x={open.x}
            y={open.y}
            theme={theme}
            value={value}
            allowNone={allowNone}
            onPick={(c) => {
              onChange(c);
              setOpen(null);
            }}
            onClose={() => setOpen(null)}
          />,
          document.body,
        )}
    </>
  );
}

const THEME_COLOR_NAMES: Record<ThemeColorKey, [EditorKey, number?]> = {
  bg: ["color.bg"],
  surface: ["color.surface"],
  text: ["color.text"],
  muted: ["color.muted"],
  title: ["color.title"],
  accent1: ["color.accent", 1],
  accent2: ["color.accent", 2],
  accent3: ["color.accent", 3],
  accent4: ["color.accent", 4],
};

function ColorPopover({ x, y, theme, value, allowNone, onPick, onClose }: { x: number; y: number; theme: Theme; value: string | null | undefined; allowNone?: boolean; onPick: (c: string | null) => void; onClose: () => void }) {
  const t = useT();
  const colorName = (k: ThemeColorKey) => t(THEME_COLOR_NAMES[k][0], { n: THEME_COLOR_NAMES[k][1] });
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ x, y });
  useLayoutEffect(() => {
    const r = ref.current?.getBoundingClientRect();
    if (r) setPos({ x: Math.max(4, Math.min(x, window.innerWidth - r.width - 4)), y: Math.max(4, Math.min(y, window.innerHeight - r.height - 4)) });
  }, [x, y]);
  useEffect(() => {
    const down = (e: PointerEvent) => !ref.current?.contains(e.target as Node) && onClose();
    const key = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    const t = setTimeout(() => document.addEventListener("pointerdown", down), 0);
    document.addEventListener("keydown", key);
    return () => {
      clearTimeout(t);
      document.removeEventListener("pointerdown", down);
      document.removeEventListener("keydown", key);
    };
  }, [onClose]);
  const custom = value && !value.startsWith("$") ? value : resolveColor(value ?? "#000000", theme);
  return (
    <div ref={ref} className="sl-color-pop" style={{ left: pos.x, top: pos.y }} onPointerDown={(e) => e.stopPropagation()}>
      <div className="sl-color-title">{t("color.themeColors")}</div>
      <div className="sl-color-grid">
        {THEME_COLOR_KEYS.map((k) => (
          <button key={k} type="button" className={`sl-color-cell${value === `$${k}` ? " on" : ""}`} title={colorName(k)} aria-label={colorName(k)} style={{ background: theme.colors[k] }} onClick={() => onPick(`$${k}`)} />
        ))}
      </div>
      <div className="sl-color-title">{t("color.standard")}</div>
      <div className="sl-color-grid">
        {SWATCHES.map((c) => (
          <button key={c} type="button" className={`sl-color-cell${value === c ? " on" : ""}`} title={c} aria-label={c} style={{ background: c }} onClick={() => onPick(c)} />
        ))}
      </div>
      <div className="sl-color-foot">
        <label className="sl-color-custom">
          {t("color.custom")}
          <input type="color" value={/^#[0-9a-f]{6}$/i.test(custom) ? custom : "#000000"} onChange={(e) => onPick(e.target.value)} />
        </label>
        {allowNone && (
          <button type="button" className="btn text small" onClick={() => onPick(null)}>
            {t("color.none")}
          </button>
        )}
      </div>
    </div>
  );
}

/** Number field that commits on blur or with Enter. */
export function NumField({ label, value, onChange, step = 1, min, max, suffix, width = 64 }: { label: string; value: number; onChange: (v: number) => void; step?: number; min?: number; max?: number; suffix?: string; width?: number }) {
  const [text, setText] = useState(String(round(value)));
  useEffect(() => setText(String(round(value))), [value]);
  const commit = () => {
    let v = Number(text.replace(",", "."));
    if (!Number.isFinite(v)) return setText(String(round(value)));
    if (min !== undefined) v = Math.max(min, v);
    if (max !== undefined) v = Math.min(max, v);
    if (v !== value) onChange(v);
    else setText(String(round(value)));
  };
  return (
    <label className="sl-num">
      <span>{label}</span>
      <input
        type="text"
        inputMode="decimal"
        value={text}
        style={{ width }}
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter") commit();
          if (e.key === "ArrowUp" || e.key === "ArrowDown") {
            e.preventDefault();
            const v = round(value + (e.key === "ArrowUp" ? step : -step));
            onChange(min !== undefined ? Math.max(min, v) : v);
          }
        }}
      />
      {suffix && <em>{suffix}</em>}
    </label>
  );
}

const round = (v: number) => Math.round(v * 10) / 10;

/** Simple modal dialog. */
export function Modal({ title, children, onClose, actions, wide }: { title: string; children: ReactNode; onClose: () => void; actions?: ReactNode; wide?: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    document.addEventListener("keydown", key, true);
    ref.current?.querySelector<HTMLElement>("input, textarea, button")?.focus();
    return () => document.removeEventListener("keydown", key, true);
  }, [onClose]);
  return createPortal(
    <div className="sl-modal-back" onPointerDown={(e) => e.target === e.currentTarget && onClose()}>
      <div ref={ref} className={`sl-modal${wide ? " wide" : ""}`} role="dialog" aria-modal="true" aria-label={title} onKeyDown={(e) => e.stopPropagation()}>
        <h2>{title}</h2>
        <div className="sl-modal-body">{children}</div>
        {actions && <div className="sl-modal-actions">{actions}</div>}
      </div>
    </div>,
    document.body,
  );
}
