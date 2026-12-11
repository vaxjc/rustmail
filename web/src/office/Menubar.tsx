// Barra de menús de los editores (Archivo, Editar, Ver, Insertar, Formato, Herramientas…).
import { useEffect, useRef, useState, type ReactNode } from "react";
import { Check, ChevronRight } from "lucide-react";

export type MenuEntry =
  | "sep"
  | {
      label: string;
      icon?: ReactNode;
      /** Atajo que se muestra (p. ej. «Ctrl+B»); no lo registra. */
      shortcut?: string;
      onClick?: () => void;
      disabled?: boolean;
      checked?: boolean;
      submenu?: MenuEntry[];
      /** Oculto (p. ej. sin permiso). */
      hidden?: boolean;
    };

export type MenuDef = { id: string; label: string; items: MenuEntry[] };

function Items({ items, close }: { items: MenuEntry[]; close: () => void }) {
  const [sub, setSub] = useState<number | null>(null);
  return (
    <>
      {items.map((it, i) => {
        if (it === "sep") return <div key={i} className="ofc-menu-sep" role="separator" />;
        if (it.hidden) return null;
        const hasSub = !!it.submenu?.length;
        return (
          <div key={i} className="ofc-menu-row" onMouseEnter={() => setSub(hasSub ? i : null)}>
            <button
              type="button"
              role="menuitem"
              className="ofc-menu-item"
              disabled={it.disabled}
              aria-haspopup={hasSub ? "menu" : undefined}
              aria-expanded={hasSub ? sub === i : undefined}
              onClick={() => {
                if (hasSub) {
                  // Al pasar el ratón ya se abre: el clic solo lo abre (no lo cierra), salvo en táctil.
                  setSub(sub === i && !matchMedia("(hover: hover)").matches ? null : i);
                  return;
                }
                close();
                it.onClick?.();
              }}
            >
              <span className="ofc-menu-ic">{it.checked ? <Check size={16} /> : it.icon}</span>
              <span className="ofc-menu-label">{it.label}</span>
              {it.shortcut && <span className="ofc-menu-kbd">{it.shortcut}</span>}
              {hasSub && <ChevronRight size={16} className="ofc-menu-chev" />}
            </button>
            {hasSub && sub === i && (
              <div className="ofc-menu ofc-submenu" role="menu">
                <Items items={it.submenu!} close={close} />
              </div>
            )}
          </div>
        );
      })}
    </>
  );
}

/** Menú desplegable suelto (p. ej. el «⋮» del móvil o un botón de la barra de herramientas). */
export function DropMenu({ trigger, items, label, align = "left" }: { trigger: ReactNode; items: MenuEntry[]; label: string; align?: "left" | "right" }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const down = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && setOpen(false);
    const key = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", down);
    document.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("mousedown", down);
      document.removeEventListener("keydown", key);
    };
  }, [open]);
  return (
    <div className="ofc-drop" ref={ref}>
      <button type="button" className="ofc-drop-btn" aria-label={label} title={label} aria-haspopup="menu" aria-expanded={open} onMouseDown={(e) => e.preventDefault()} onClick={() => setOpen(!open)}>
        {trigger}
      </button>
      {open && (
        <div className={`ofc-menu ofc-menu-${align}`} role="menu">
          <Items items={items} close={() => setOpen(false)} />
        </div>
      )}
    </div>
  );
}

export function Menubar({ menus }: { menus: MenuDef[] }) {
  const [open, setOpen] = useState<string | null>(null);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const down = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && setOpen(null);
    const key = (e: KeyboardEvent) => e.key === "Escape" && setOpen(null);
    document.addEventListener("mousedown", down);
    document.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("mousedown", down);
      document.removeEventListener("keydown", key);
    };
  }, [open]);
  return (
    <div className="ofc-menubar" role="menubar" ref={ref}>
      {menus.map((m) => (
        <div key={m.id} className="ofc-menubar-entry">
          <button
            type="button"
            role="menuitem"
            className={`ofc-menubar-btn${open === m.id ? " on" : ""}`}
            aria-haspopup="menu"
            aria-expanded={open === m.id}
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => setOpen(open === m.id ? null : m.id)}
            onMouseEnter={() => open && setOpen(m.id)}
          >
            {m.label}
          </button>
          {open === m.id && (
            <div className="ofc-menu" role="menu">
              <Items items={m.items} close={() => setOpen(null)} />
            </div>
          )}
        </div>
      ))}
    </div>
  );
}
