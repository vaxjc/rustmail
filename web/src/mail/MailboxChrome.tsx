// Piezas del marco del correo: etiquetas anidadas en la barra lateral, botón de configuración con el panel
// de ajustes rápidos y aviso de respuesta automática activa.
import { useCallback, useEffect, useRef, useState } from "react";
import { Link, NavLink } from "react-router-dom";
import { ChevronDown, ChevronRight, Pencil, Palmtree, Settings, Tag, X } from "lucide-react";
import type { Label } from "../api";
import { useToast } from "../lib/toast";
import { IconButton } from "../lib/ui";
import { labelTree, mbox, type InboxType, type LabelNode, type MailPrefs, type ReadingPane, type Vacation } from "./settings/mailboxApi";
import { useMailPrefs } from "./settings/prefs";
import { AiQuickSettings } from "./ai/organize/AiQuickSettings";

// ---------- Etiquetas en la barra lateral ----------

const COLLAPSE_KEY = "rustmail.labels.collapsed";

/** ¿Se muestra en la barra lateral? Respeta «ocultar» y «solo si hay sin leer» (también si lo cumple una hija). */
function visible(n: LabelNode, activeId: string | null): boolean {
  const v = n.label.visibility ?? "show";
  const self = n.label.id === activeId || v === "show" || (v === "unread" && (n.label.unread ?? 0) > 0);
  return self || n.children.some((c) => visible(c, activeId));
}

export function LabelNav({ labels, activeId, onEdit }: { labels: Label[]; activeId: string | null; onEdit: (l: Label) => void }) {
  const [collapsed, setCollapsed] = useState<Set<string>>(() => {
    try {
      return new Set(JSON.parse(localStorage.getItem(COLLAPSE_KEY) ?? "[]") as string[]);
    } catch {
      return new Set();
    }
  });
  const toggle = (id: string) =>
    setCollapsed((c) => {
      const n = new Set(c);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      localStorage.setItem(COLLAPSE_KEY, JSON.stringify([...n]));
      return n;
    });
  const tree = labelTree(labels);
  const hidden = labels.length - countVisible(tree, activeId);

  const render = (nodes: LabelNode[]): JSX.Element[] =>
    nodes
      .filter((n) => visible(n, activeId))
      .map((n) => {
        const kids = n.children.filter((c) => visible(c, activeId));
        const open = !collapsed.has(n.label.id);
        return (
          <li key={n.label.id} className="label-row">
            <NavLink
              to={`/mail/label/${n.label.id}`}
              className={({ isActive }) => `nav-item mset-label-item${isActive ? " active" : ""}${n.label.unread ? " mset-has-unread" : ""}`}
              style={{ paddingLeft: 20 + n.depth * 14 }}
              title={n.label.name}
            >
              <Tag size={18} color={n.label.color ?? undefined} aria-hidden="true" />
              <span className="label-text mset-ellipsis">{n.leaf}</span>
              {!!n.label.unread && (
                <span className="nav-count" aria-label={`${n.label.unread} sin leer`}>
                  {n.label.unread}
                </span>
              )}
            </NavLink>
            {kids.length > 0 && (
              <button
                type="button"
                className="icon-btn small mset-label-toggle"
                style={{ left: 2 + n.depth * 14 }}
                aria-label={open ? `Contraer ${n.label.name}` : `Desplegar ${n.label.name}`}
                aria-expanded={open}
                onClick={() => toggle(n.label.id)}
              >
                {open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
              </button>
            )}
            <button type="button" className="icon-btn small label-del" aria-label={`Editar etiqueta ${n.label.name}`} title="Editar etiqueta" onClick={() => onEdit(n.label)}>
              <Pencil size={14} />
            </button>
            {kids.length > 0 && open && <ul className="nav-list">{render(kids)}</ul>}
          </li>
        );
      });

  return (
    <>
      <ul className="nav-list">{render(tree)}</ul>
      {hidden > 0 && (
        <Link to="/mail/settings/etiquetas" className="nav-item mset-manage-labels">
          <span className="label-text muted small">Gestionar etiquetas ({hidden} ocultas)</span>
        </Link>
      )}
    </>
  );
}

function countVisible(nodes: LabelNode[], activeId: string | null): number {
  return nodes.reduce((acc, n) => acc + (visible(n, activeId) ? 1 + countVisible(n.children, activeId) : 0), 0);
}

// ---------- Botón de configuración y ajustes rápidos ----------

export function MailSettingsButton() {
  const [open, setOpen] = useState(false);
  const btn = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => {
    setOpen(false);
    btn.current?.focus();
  }, []);
  return (
    <>
      <button
        ref={btn}
        type="button"
        className={`icon-btn${open ? " active" : ""}`}
        aria-label="Configuración"
        title="Configuración"
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => setOpen((o) => !o)}
      >
        <Settings size={22} />
      </button>
      {open && <QuickSettings onClose={close} />}
    </>
  );
}

function QuickSettings({ onClose }: { onClose: () => void }) {
  const { prefs, update } = useMailPrefs();
  const toast = useToast();
  const panel = useRef<HTMLDivElement>(null);

  useEffect(() => {
    panel.current?.querySelector<HTMLElement>("a, button, input")?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);

  const set = (patch: Partial<MailPrefs>) => void update(patch).catch((e) => toast(e instanceof Error ? e.message : "No se pudo guardar"));

  const group = <T extends string>(name: string, legend: string, value: T, options: { value: T; label: string }[], key: keyof MailPrefs) => (
    <fieldset className="mset-qs-group">
      <legend>{legend}</legend>
      {options.map((o) => (
        <label key={o.value} className="mset-radio">
          <input type="radio" name={name} checked={value === o.value} onChange={() => set({ [key]: o.value } as Partial<MailPrefs>)} />
          <span>{o.label}</span>
        </label>
      ))}
    </fieldset>
  );

  return (
    <>
      <div className="mset-qs-backdrop" onClick={onClose} aria-hidden="true" />
      <div className="mset-qs" role="dialog" aria-modal="false" aria-labelledby="mset-qs-title" ref={panel}>
        <div className="mset-qs-head">
          <h2 id="mset-qs-title">Ajustes rápidos</h2>
          <IconButton label="Cerrar" onClick={onClose}>
            <X size={20} />
          </IconButton>
        </div>
        <Link to="/mail/settings/general" className="btn outline mset-qs-all" onClick={onClose}>
          Ver toda la configuración
        </Link>
        {group("qs_density", "Densidad", prefs.density, [
          { value: "default", label: "Predeterminada" },
          { value: "comfortable", label: "Cómoda" },
          { value: "compact", label: "Compacta" },
        ], "density")}
        {group<InboxType>("qs_inbox", "Tipo de bandeja de entrada", prefs.inbox_type, [
          { value: "default", label: "Predeterminada" },
          { value: "important_first", label: "Importantes primero" },
          { value: "unread_first", label: "No leídos primero" },
          { value: "starred_first", label: "Destacados primero" },
        ], "inbox_type")}
        {group<ReadingPane>("qs_pane", "Panel de lectura", prefs.reading_pane, [
          { value: "none", label: "Ninguno" },
          { value: "right", label: "A la derecha de la lista" },
          { value: "below", label: "Debajo de la lista" },
        ], "reading_pane")}
        <p className="muted small mset-qs-hint">El panel de lectura se usa en pantallas anchas.</p>
        <fieldset className="mset-qs-group">
          <legend>Conversaciones</legend>
          <label className="mset-check">
            <input type="checkbox" checked={prefs.conversation_view} onChange={(e) => set({ conversation_view: e.target.checked })} />
            <span>Vista de conversación</span>
          </label>
        </fieldset>
        <AiQuickSettings />
      </div>
    </>
  );
}

// ---------- Aviso de respuesta automática ----------

export function VacationBanner() {
  const [state, setState] = useState<{ vacation: Vacation; active: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  const toast = useToast();
  const load = useCallback(() => {
    mbox.vacation().then(setState).catch(() => {});
  }, []);
  useEffect(load, [load]);
  if (!state?.active) return null;
  const v = state.vacation;
  const end = async () => {
    setBusy(true);
    try {
      setState(await mbox.saveVacation({ ...v, enabled: false }));
      toast("Respuesta automática desactivada");
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo desactivar");
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="mset-banner" role="status">
      <Palmtree size={18} aria-hidden="true" />
      <span className="mset-banner-text">
        La respuesta automática está activada{v.ends_at ? ` hasta el ${new Date((v.ends_at - 1) * 1000).toLocaleDateString("es", { day: "numeric", month: "long" })}` : ""}
        {v.subject ? <>: «{v.subject}»</> : null}
      </span>
      <span className="mset-banner-actions">
        <Link to="/mail/settings/respuesta-automatica" className="btn text small">
          Configuración
        </Link>
        <button type="button" className="btn text small" disabled={busy} onClick={() => void end()}>
          Finalizar ahora
        </button>
      </span>
    </div>
  );
}
