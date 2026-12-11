// Acciones de gestión del buzón en la lista y en la conversación: posponer, mover a etiqueta,
// etiquetar, «Más» (importante, silenciar, filtrar mensajes como este, bloquear).
import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import { useNavigate } from "react-router-dom";
import {
  AlarmClock, AlarmClockOff, Ban, BellOff, Bell, Bookmark, BookmarkX, Check, Filter, FolderInput, MoreVertical, Tag,
} from "lucide-react";
import type { Label } from "../api";
import { useToast } from "../lib/toast";
import { Dialog, IconButton } from "../lib/ui";
import { flattenTree, labelTree, mbox } from "./settings/mailboxApi";

/** Cierra al hacer clic fuera o con Escape. */
function useDismiss(open: boolean, close: () => void) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent | TouchEvent) => {
      if (!ref.current?.contains(e.target as Node)) close();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        close();
      }
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("touchstart", onDown);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("touchstart", onDown);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open, close]);
  return ref;
}

/** Botón con menú desplegable (en móvil, hoja inferior). Flechas arriba/abajo para moverse. */
export function MenuButton({
  label,
  icon,
  children,
  align = "right",
}: {
  label: string;
  icon: ReactNode;
  children: (close: () => void) => ReactNode;
  align?: "left" | "right";
}) {
  const [open, setOpen] = useState(false);
  const close = () => setOpen(false);
  const ref = useDismiss(open, close);
  const menuId = useId();
  useEffect(() => {
    if (open) ref.current?.querySelector<HTMLElement>(".mset-menu [role^=menuitem], .mset-menu input")?.focus();
  }, [open, ref]);
  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const items = [...(ref.current?.querySelectorAll<HTMLElement>(".mset-menu [role^=menuitem]") ?? [])];
    if (!items.length) return;
    e.preventDefault();
    const i = items.indexOf(document.activeElement as HTMLElement);
    const next = e.key === "ArrowDown" ? (i + 1) % items.length : (i - 1 + items.length) % items.length;
    items[next].focus();
  };
  return (
    <div className="popover-anchor" ref={ref} onKeyDown={onKeyDown}>
      <button
        type="button"
        className={`icon-btn${open ? " active" : ""}`}
        aria-label={label}
        title={label}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((o) => !o)}
      >
        {icon}
      </button>
      {open && (
        <>
          <div className="mset-sheet-backdrop" aria-hidden="true" onClick={close} />
          <div id={menuId} className={`mset-menu ${align}`} role="menu" aria-label={label}>
            {children(close)}
          </div>
        </>
      )}
    </div>
  );
}

export function MenuItem({ icon, children, onClick, checked }: { icon?: ReactNode; children: ReactNode; onClick: () => void; checked?: boolean }) {
  return (
    <button
      type="button"
      role={checked === undefined ? "menuitem" : "menuitemcheckbox"}
      aria-checked={checked}
      className="mset-menu-item"
      onClick={onClick}
    >
      <span className="mset-menu-icon" aria-hidden="true">
        {checked !== undefined ? checked ? <Check size={16} /> : null : icon}
      </span>
      <span className="mset-menu-text">{children}</span>
    </button>
  );
}

// ---------- Posponer ----------

function at(d: Date, h: number) {
  const x = new Date(d);
  x.setHours(h, 0, 0, 0);
  return x;
}

/** Propuestas como en el correo web habitual: luego hoy, mañana, el fin de semana, la próxima semana. */
export function snoozePresets(now = new Date()): { label: string; when: Date }[] {
  const out: { label: string; when: Date }[] = [];
  const later = at(now, 18);
  if (later.getTime() - now.getTime() > 60 * 60 * 1000) out.push({ label: "Más tarde hoy", when: later });
  const tomorrow = at(new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1), 8);
  out.push({ label: "Mañana", when: tomorrow });
  const day = now.getDay(); // 0 = domingo
  if (day !== 6 && day !== 0) {
    const sat = new Date(now.getFullYear(), now.getMonth(), now.getDate() + (6 - day));
    out.push({ label: "Este fin de semana", when: at(sat, 8) });
  }
  const mon = new Date(now.getFullYear(), now.getMonth(), now.getDate() + (((8 - day) % 7) || 7));
  out.push({ label: "La próxima semana", when: at(mon, 8) });
  return out;
}

const whenFmt = (d: Date) =>
  d.toLocaleString("es", { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

function localInput(d: Date) {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}

export function SnoozeDialog({ onPick, onClose }: { onPick: (unix: number) => void; onClose: () => void }) {
  const presets = useMemo(() => snoozePresets(), []);
  const [custom, setCustom] = useState(false);
  const [value, setValue] = useState(() => localInput(presets[0].when));
  const [err, setErr] = useState<string | null>(null);
  const pickCustom = () => {
    const d = new Date(value);
    if (Number.isNaN(d.getTime())) return setErr("Elige una fecha y hora.");
    if (d.getTime() < Date.now() + 60 * 1000) return setErr("Elige un momento en el futuro.");
    onPick(Math.floor(d.getTime() / 1000));
  };
  return (
    <Dialog
      title={custom ? "Elegir fecha y hora" : "Posponer hasta…"}
      onClose={onClose}
      width={400}
      footer={
        custom ? (
          <>
            <button type="button" className="btn text" onClick={() => setCustom(false)}>
              Atrás
            </button>
            <button type="button" className="btn primary" onClick={pickCustom}>
              Posponer
            </button>
          </>
        ) : undefined
      }
    >
      {custom ? (
        <>
          <label className="field">
            <span>Fecha y hora</span>
            <input type="datetime-local" value={value} min={localInput(new Date())} onChange={(e) => setValue(e.target.value)} />
          </label>
          {err && (
            <p className="form-error" role="alert">
              {err}
            </p>
          )}
        </>
      ) : (
        <div className="mset-snooze-list" role="list">
          {presets.map((p) => (
            <button key={p.label} type="button" role="listitem" className="mset-snooze-opt" onClick={() => onPick(Math.floor(p.when.getTime() / 1000))}>
              <span>{p.label}</span>
              <span className="muted small">{whenFmt(p.when)}</span>
            </button>
          ))}
          <button type="button" role="listitem" className="mset-snooze-opt" onClick={() => setCustom(true)}>
            <span>Elegir fecha y hora</span>
            <AlarmClock size={16} aria-hidden="true" />
          </button>
        </div>
      )}
    </Dialog>
  );
}

/** Botón «Posponer» que abre el diálogo y aplica la acción. */
export function SnoozeButton({ threadIds, onDone }: { threadIds: string[]; onDone: () => void }) {
  const [open, setOpen] = useState(false);
  const toast = useToast();
  return (
    <>
      <IconButton label="Posponer" onClick={() => setOpen(true)}>
        <AlarmClock size={18} />
      </IconButton>
      {open && (
        <SnoozeDialog
          onClose={() => setOpen(false)}
          onPick={async (until) => {
            setOpen(false);
            try {
              await mbox.threadState(threadIds, "snooze", { until });
              toast(`Pospuesto hasta ${whenFmt(new Date(until * 1000))}`, {
                label: "Deshacer",
                run: () => void mbox.threadState(threadIds, "unsnooze").then(onDone),
              });
            } catch (e) {
              toast(e instanceof Error ? e.message : "No se pudo posponer");
            }
            onDone();
          }}
        />
      )}
    </>
  );
}

// ---------- Etiquetas: etiquetar y mover a ----------

function LabelPicker({
  labels,
  checked,
  onPick,
  close,
}: {
  labels: Label[];
  checked?: (id: string) => boolean;
  onPick: (l: Label) => void;
  close: () => void;
}) {
  const [q, setQ] = useState("");
  const nodes = flattenTree(labelTree(labels)).filter((n) => n.label.name.toLowerCase().includes(q.trim().toLowerCase()));
  const navigate = useNavigate();
  return (
    <>
      {labels.length > 6 && (
        <div className="mset-menu-search">
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Buscar etiqueta" aria-label="Buscar etiqueta" />
        </div>
      )}
      <div className="mset-menu-scroll">
        {nodes.map((n) => (
          <button
            key={n.label.id}
            type="button"
            role={checked ? "menuitemcheckbox" : "menuitem"}
            aria-checked={checked ? checked(n.label.id) : undefined}
            className="mset-menu-item"
            style={{ paddingLeft: 12 + (q ? 0 : n.depth * 16) }}
            onClick={() => {
              onPick(n.label);
              close();
            }}
          >
            <span className="mset-menu-icon" aria-hidden="true">
              {checked ? checked(n.label.id) ? <Check size={16} /> : null : <Tag size={16} color={n.label.color ?? undefined} />}
            </span>
            <span className="mset-menu-text">{q ? n.label.name : n.leaf}</span>
          </button>
        ))}
        {nodes.length === 0 && <div className="mset-menu-empty muted small">No hay etiquetas{q ? " que coincidan" : ""}.</div>}
      </div>
      <div className="mset-menu-sep" />
      <MenuItem
        icon={<Tag size={16} />}
        onClick={() => {
          close();
          navigate("/mail/settings/etiquetas?nueva=1");
        }}
      >
        Gestionar etiquetas
      </MenuItem>
    </>
  );
}

/** Etiquetar: marca/desmarca etiquetas de las conversaciones (reutiliza add_label / remove_label). */
export function LabelButton({
  labels,
  applied,
  onToggle,
}: {
  labels: Label[];
  /** ¿Tienen todas las conversaciones esta etiqueta? */
  applied: (id: string) => boolean;
  onToggle: (labelId: string, add: boolean) => void;
}) {
  return (
    <MenuButton label="Etiquetar" icon={<Tag size={18} />}>
      {(close) => (
        <>
          <div className="mset-menu-title">Etiquetar como:</div>
          <LabelPicker labels={labels} checked={applied} onPick={(l) => onToggle(l.id, !applied(l.id))} close={close} />
        </>
      )}
    </MenuButton>
  );
}

/** Mover a: añade la etiqueta y saca de Recibidos. */
export function MoveToButton({ labels, threadIds, onDone }: { labels: Label[]; threadIds: string[]; onDone: () => void }) {
  const toast = useToast();
  return (
    <MenuButton label="Mover a" icon={<FolderInput size={18} />}>
      {(close) => (
        <>
          <div className="mset-menu-title">Mover a:</div>
          <LabelPicker
            labels={labels}
            close={close}
            onPick={async (l) => {
              try {
                await mbox.threadState(threadIds, "move_to", { label_id: l.id });
                toast(`Movido a «${l.name}»`);
              } catch (e) {
                toast(e instanceof Error ? e.message : "No se pudo mover");
              }
              onDone();
            }}
          />
        </>
      )}
    </MenuButton>
  );
}

// ---------- Más: importante, silenciar, filtrar, bloquear ----------

export function MoreButton({
  threadIds,
  important,
  muted,
  snoozed,
  sender,
  onDone,
}: {
  threadIds: string[];
  important: boolean;
  muted: boolean;
  snoozed?: boolean;
  /** Remitente (no yo) para «Filtrar mensajes como este» y «Bloquear». */
  sender?: { email: string; name?: string | null } | null;
  onDone: () => void;
}) {
  const toast = useToast();
  const navigate = useNavigate();
  const [blocking, setBlocking] = useState(false);
  const run = async (action: Parameters<typeof mbox.threadState>[1], msg: string) => {
    try {
      await mbox.threadState(threadIds, action);
      toast(msg);
    } catch (e) {
      toast(e instanceof Error ? e.message : "La acción falló");
    }
    onDone();
  };
  return (
    <>
      <MenuButton label="Más acciones" icon={<MoreVertical size={18} />}>
        {(close) => (
          <>
            <MenuItem
              icon={important ? <BookmarkX size={16} /> : <Bookmark size={16} />}
              onClick={() => {
                close();
                void run(important ? "unimportant" : "important", important ? "Marcado como no importante" : "Marcado como importante");
              }}
            >
              {important ? "Marcar como no importante" : "Marcar como importante"}
            </MenuItem>
            <MenuItem
              icon={muted ? <Bell size={16} /> : <BellOff size={16} />}
              onClick={() => {
                close();
                void run(muted ? "unmute" : "mute", muted ? "Ya no está silenciada" : "Conversación silenciada: las respuestas nuevas no llegarán a Recibidos");
              }}
            >
              {muted ? "Dejar de silenciar" : "Silenciar"}
            </MenuItem>
            {snoozed && (
              <MenuItem
                icon={<AlarmClockOff size={16} />}
                onClick={() => {
                  close();
                  void run("unsnooze", "Devuelto a Recibidos");
                }}
              >
                Dejar de posponer
              </MenuItem>
            )}
            {sender && (
              <>
                <div className="mset-menu-sep" />
                <MenuItem
                  icon={<Filter size={16} />}
                  onClick={() => {
                    close();
                    navigate(`/mail/settings/filtros?from=${encodeURIComponent(sender.email)}`);
                  }}
                >
                  Filtrar mensajes como este
                </MenuItem>
                <MenuItem
                  icon={<Ban size={16} />}
                  onClick={() => {
                    close();
                    setBlocking(true);
                  }}
                >
                  Bloquear a «{sender.name || sender.email}»
                </MenuItem>
              </>
            )}
          </>
        )}
      </MenuButton>
      {blocking && sender && (
        <BlockDialog
          address={sender.email}
          name={sender.name}
          onClose={() => setBlocking(false)}
          onBlocked={(moved) => {
            setBlocking(false);
            toast(moved ? `Bloqueado. ${moved === 1 ? "Un mensaje movido" : `${moved} mensajes movidos`} a Spam.` : "Remitente bloqueado. Sus mensajes irán a Spam.");
            onDone();
          }}
        />
      )}
    </>
  );
}

export function BlockDialog({
  address,
  name,
  onClose,
  onBlocked,
}: {
  address: string;
  name?: string | null;
  onClose: () => void;
  onBlocked: (moved: number) => void;
}) {
  const [move, setMove] = useState(true);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const go = async () => {
    setBusy(true);
    setErr(null);
    try {
      const r = await mbox.block(address, move);
      onBlocked(r.moved);
    } catch (e) {
      setErr(e instanceof Error ? e.message : "No se pudo bloquear");
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Bloquear remitente"
      onClose={onClose}
      width={440}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary adm-danger" disabled={busy} onClick={() => void go()}>
            {busy ? "Bloqueando…" : "Bloquear"}
          </button>
        </>
      }
    >
      <p className="mset-dialog-text">
        Los mensajes futuros de <strong>{name ? `${name} <${address}>` : address}</strong> irán directamente a Spam. Puedes desbloquearlo cuando quieras en
        Configuración → Filtros y direcciones bloqueadas.
      </p>
      <label className="mset-check">
        <input type="checkbox" checked={move} onChange={(e) => setMove(e.target.checked)} />
        <span>Mover también a Spam los mensajes que ya tienes de este remitente</span>
      </label>
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
    </Dialog>
  );
}
