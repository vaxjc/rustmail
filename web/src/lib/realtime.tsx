import { createContext, useContext, useEffect, useRef, type ReactNode } from "react";
import { wsUrl } from "../api";

type Kind = "mail_changed" | "calendar_changed" | "tasks_changed" | "calendar_reminder";
/** Messages that carry data reach the listener with it (the others with `undefined`). */
type Listener = (payload?: unknown) => void;

const RealtimeCtx = createContext<{ subscribe: (k: Kind, l: Listener) => () => void } | null>(null);

/** A single /api/ws WebSocket per tab, with exponential reconnection (1s → 30s). */
export function RealtimeProvider({ children, enabled }: { children: ReactNode; enabled: boolean }) {
  const listeners = useRef(new Map<Kind, Set<Listener>>());

  useEffect(() => {
    if (!enabled) return;
    let ws: WebSocket | null = null;
    let retry = 0;
    let timer: number | undefined;
    let closed = false;

    const emit = (k: Kind, payload?: unknown) => listeners.current.get(k)?.forEach((l) => l(payload));
    const connect = () => {
      ws = new WebSocket(wsUrl("/api/ws"));
      ws.onopen = () => {
        // On reconnect we may have lost events: refresh everything.
        if (retry > 0) {
          emit("mail_changed");
          emit("calendar_changed");
          emit("tasks_changed");
        }
        retry = 0;
      };
      ws.onmessage = (e) => {
        try {
          const msg = JSON.parse(String(e.data)) as { type?: string };
          if (msg.type === "mail_changed" || msg.type === "calendar_changed" || msg.type === "tasks_changed") emit(msg.type);
          else if (msg.type === "calendar_reminder") emit(msg.type, msg);
        } catch {
          /* ignore */
        }
      };
      ws.onclose = () => {
        if (closed) return;
        const delay = Math.min(30000, 1000 * 2 ** retry);
        retry++;
        timer = window.setTimeout(connect, delay);
      };
    };
    connect();
    return () => {
      closed = true;
      window.clearTimeout(timer);
      ws?.close();
    };
  }, [enabled]);

  const subscribe = (k: Kind, l: Listener) => {
    if (!listeners.current.has(k)) listeners.current.set(k, new Set());
    listeners.current.get(k)!.add(l);
    return () => {
      listeners.current.get(k)?.delete(l);
    };
  };

  return <RealtimeCtx.Provider value={{ subscribe }}>{children}</RealtimeCtx.Provider>;
}

export function useRealtime(kind: Kind, listener: Listener) {
  const ctx = useContext(RealtimeCtx);
  const ref = useRef(listener);
  ref.current = listener;
  useEffect(() => {
    if (!ctx) return;
    return ctx.subscribe(kind, (p) => ref.current(p));
  }, [ctx, kind]);
}
