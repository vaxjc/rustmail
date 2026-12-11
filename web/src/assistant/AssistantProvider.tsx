import { AiIcon } from "../lib/AiIcon";
// RustMail Assistant available in every app: panel state, keyboard shortcut (⌘J / Ctrl+J),
// top bar button and "current context" (the thread open in Mail or the event open in Calendar).

import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { useLocation } from "react-router-dom";

import { useAuth } from "../lib/auth";
import { AssistantPanel } from "./AssistantPanel";
import { SHORTCUT_LABEL, type AssistantContext } from "./assistantApi";
import "./assistant.css";
import { useT } from "./i18n";

type Ctx = {
  open: boolean;
  setOpen: (v: boolean) => void;
  toggle: () => void;
  /** Context set by a view (e.g. an event's dialog); takes priority over the URL's. */
  setViewContext: (c: AssistantContext | null) => void;
  context: AssistantContext | null;
};

const AssistantCtx = createContext<Ctx | null>(null);

/** Thread open according to the Mail URL: /mail/:carpeta/:hilo or /mail/label/:etiqueta/:hilo. */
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
  // Context set by a view lasts until the page changes (not when a popover closes).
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

  // No session, no assistant.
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

/** A view declares its context (e.g. the open event); it stays until another view or page. */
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

/** "Assistant" button in the top bar (only with a session). */
export function AssistantButton() {
  const t = useT();
  const a = useContext(AssistantCtx);
  const { user } = useAuth();
  if (!a || !user) return null;
  return (
    <button
      type="button"
      className={`ast-topbtn${a.open ? " on" : ""}`}
      onClick={a.toggle}
      aria-label={t("button.label", { shortcut: SHORTCUT_LABEL })}
      aria-expanded={a.open}
      title={t("button.label", { shortcut: SHORTCUT_LABEL })}
    >
      <AiIcon size={18} />
      <span className="ast-topbtn-label">{t("button.text")}</span>
    </button>
  );
}
