import { AiIcon } from "../lib/AiIcon";
// Asistente RustMail disponible en todas las aplicaciones: estado del panel, atajo de teclado (⌘J / Ctrl+J),
// botón para la barra superior y «contexto actual» (el hilo abierto en Correo o el evento abierto en Calendario).

import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { useLocation } from "react-router-dom";

import { useAuth } from "../lib/auth";
import { AssistantPanel } from "./AssistantPanel";
import { SHORTCUT_LABEL, type AssistantContext } from "./assistantApi";
import "./assistant.css";

type Ctx = {
  open: boolean;
  setOpen: (v: boolean) => void;
  toggle: () => void;
  /** Contexto que fija una vista (p. ej. el diálogo de un evento); tiene prioridad sobre el de la URL. */
  setViewContext: (c: AssistantContext | null) => void;
  context: AssistantContext | null;
};

const AssistantCtx = createContext<Ctx | null>(null);

/** Hilo abierto según la URL de Correo: /mail/:carpeta/:hilo o /mail/label/:etiqueta/:hilo. */
function threadFromPath(path: string): AssistantContext | null {
  const m = /^\/mail\/(?:label\/[^/]+|[^/]+)\/([^/?#]+)/.exec(path);
  if (!m || path.startsWith("/mail/settings")) return null;
  return { kind: "thread", id: decodeURIComponent(m[1]) };
}

export function AssistantProvider({ children }: { children: ReactNode }) {
  const { user } = useAuth();
  const [open, setOpenState] = useState(false);
  const [viewContext, setViewContext] = useState<AssistantContext | null>(null);
  const location = useLocation();
  const urlContext = useMemo(() => threadFromPath(location.pathname), [location.pathname]);
  const context = viewContext ?? urlContext;
  // El contexto que fija una vista dura hasta que se cambia de página (no al cerrar un popover).
  useEffect(() => setViewContext(null), [location.pathname]);
  const setOpen = useCallback((v: boolean) => setOpenState(v), []);
  const toggle = useCallback(() => setOpenState((o) => !o), []);

  useEffect(() => {
    if (!user) return;
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.code === "KeyJ") {
        e.preventDefault();
        setOpenState((o) => !o);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [user]);

  // Sin sesión no hay asistente.
  useEffect(() => {
    if (!user) setOpenState(false);
  }, [user]);

  const value = useMemo(() => ({ open, setOpen, toggle, setViewContext, context }), [open, setOpen, toggle, context]);
  return (
    <AssistantCtx.Provider value={value}>
      {children}
      {user && open && <AssistantPanel context={context} onClose={() => setOpenState(false)} />}
    </AssistantCtx.Provider>
  );
}

export function useAssistant() {
  return useContext(AssistantCtx);
}

/** Una vista declara su contexto (p. ej. el evento abierto); se mantiene hasta otra vista u otra página. */
export function useAssistantContext(c: AssistantContext | null) {
  const a = useContext(AssistantCtx);
  const set = a?.setViewContext;
  const key = c ? `${c.kind}:${c.id}:${c.label ?? ""}` : "";
  useEffect(() => {
    if (!set || !key) return;
    const [kind, id, ...rest] = key.split(":");
    set({ kind: kind as AssistantContext["kind"], id, label: rest.join(":") || undefined });
  }, [set, key]);
}

/** Botón «Asistente» de la barra superior (solo con sesión). */
export function AssistantButton() {
  const a = useContext(AssistantCtx);
  const { user } = useAuth();
  if (!a || !user) return null;
  return (
    <button
      type="button"
      className={`ast-topbtn${a.open ? " on" : ""}`}
      onClick={a.toggle}
      aria-label={`Asistente RustMail (${SHORTCUT_LABEL})`}
      aria-expanded={a.open}
      title={`Asistente RustMail (${SHORTCUT_LABEL})`}
    >
      <AiIcon size={18} />
      <span className="ast-topbtn-label">Asistente</span>
    </button>
  );
}
