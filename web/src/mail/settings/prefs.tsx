// Preferencias del correo: se cargan del servidor (con copia local para pintar al instante) y se
// guardan al cambiarlas. Las usan la bandeja, el panel de ajustes rápidos y la página de configuración.
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { setHour12 } from "../../lib/format";
import { DEFAULT_PREFS, mbox, type MailPrefs } from "./mailboxApi";

const CACHE_KEY = "rustmail.mailprefs";

type Ctx = {
  prefs: MailPrefs;
  loaded: boolean;
  /** Optimista: se aplica ya y se revierte si el servidor lo rechaza (lanza el error). */
  update: (patch: Partial<MailPrefs>) => Promise<void>;
};

const PrefsCtx = createContext<Ctx>({ prefs: DEFAULT_PREFS, loaded: false, update: async () => {} });

function cached(): MailPrefs {
  try {
    const raw = localStorage.getItem(CACHE_KEY);
    if (raw) return { ...DEFAULT_PREFS, ...(JSON.parse(raw) as Partial<MailPrefs>) };
  } catch {
    /* copia local dañada: se ignora */
  }
  return DEFAULT_PREFS;
}

export function MailPrefsProvider({ children }: { children: ReactNode }) {
  const [prefs, setPrefs] = useState<MailPrefs>(cached);
  const [loaded, setLoaded] = useState(false);
  const latest = useRef(prefs);
  latest.current = prefs;

  const store = (p: MailPrefs) => {
    setPrefs(p);
    try {
      localStorage.setItem(CACHE_KEY, JSON.stringify(p));
    } catch {
      /* sin almacenamiento local */
    }
  };

  useEffect(() => {
    let alive = true;
    mbox
      .prefs()
      .then((r) => alive && store(r.prefs))
      .catch(() => {})
      .finally(() => alive && setLoaded(true));
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => setHour12(prefs.time_format === "12h"), [prefs.time_format]);

  const update = useCallback(async (patch: Partial<MailPrefs>) => {
    const before = latest.current;
    store({ ...before, ...patch });
    try {
      const r = await mbox.savePrefs(patch);
      store(r.prefs);
    } catch (e) {
      store(before);
      throw e;
    }
  }, []);

  const value = useMemo(() => ({ prefs, loaded, update }), [prefs, loaded, update]);
  return <PrefsCtx.Provider value={value}>{children}</PrefsCtx.Provider>;
}

export const useMailPrefs = () => useContext(PrefsCtx);

/** Avisos de escritorio: cuando sube el número de no leídos en Recibidos con la pestaña en segundo plano. */
export function useDesktopNotifications(unread: number | undefined, enabled: boolean) {
  const prev = useRef<number | undefined>(undefined);
  useEffect(() => {
    const before = prev.current;
    prev.current = unread;
    if (!enabled || unread === undefined || before === undefined || unread <= before) return;
    if (typeof Notification === "undefined" || Notification.permission !== "granted" || !document.hidden) return;
    const n = unread - before;
    try {
      const note = new Notification("Correo · RustMail", {
        body: n === 1 ? "Tienes un mensaje nuevo en Recibidos" : `Tienes ${n} mensajes nuevos en Recibidos`,
        icon: "/icon-192.png",
        tag: "rustmail-mail",
      });
      note.onclick = () => {
        window.focus();
        note.close();
      };
    } catch {
      /* algunos navegadores móviles solo permiten avisos desde un service worker */
    }
  }, [unread, enabled]);
}
