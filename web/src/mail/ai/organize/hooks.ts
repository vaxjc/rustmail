// Ganchos de la IA para organizar: estado de la IA, clasificación de las conversaciones visibles,
// resúmenes en la lista y avisos de escritorio solo de lo importante.
import { useCallback, useEffect, useRef, useState } from "react";
import type { Thread } from "../../../api";
import { useRealtime } from "../../../lib/realtime";
import { organize, type AiStatus, type OrganizeSettings, type TriageInfo } from "./organizeApi";

let statusCache: Promise<AiStatus> | null = null;

/** Estado de la IA del usuario (se pide una vez por carga de página; `refresh` lo vuelve a pedir). */
export function useAiStatus() {
  const [status, setStatus] = useState<AiStatus | null>(null);
  const load = useCallback((force = false) => {
    if (force || !statusCache) statusCache = organize.status().catch(() => ({ available: false, features: { writing: false, triage: false, digest: false, assistant: false }, month_tokens: 0 }) as AiStatus);
    void statusCache.then(setStatus);
  }, []);
  useEffect(() => load(), [load]);
  return { status, refresh: () => load(true) };
}

let settingsCache: Promise<OrganizeSettings | null> | null = null;

export function useOrganizeSettings(enabled: boolean) {
  const [s, setS] = useState<OrganizeSettings | null>(null);
  useEffect(() => {
    if (!enabled) return;
    if (!settingsCache) settingsCache = organize.settings().catch(() => null);
    void settingsCache.then(setS);
  }, [enabled]);
  return s;
}

/** Tras guardar los ajustes, que la bandeja los vuelva a pedir. */
export function forgetOrganizeCaches() {
  settingsCache = null;
  statusCache = null;
}

/** Clasificación de las conversaciones de la lista (se refresca con cada cambio del buzón). */
export function useTriageInfo(threads: Thread[], enabled: boolean) {
  const [info, setInfo] = useState<Record<string, TriageInfo>>({});
  const key = threads.map((t) => t.id).join(",");
  const load = useCallback(() => {
    if (!enabled || !key) return;
    const ids = [...new Set(key.split(","))].slice(0, 100);
    organize
      .threads(ids)
      .then((r) => setInfo(r.threads))
      .catch(() => {});
  }, [key, enabled]);
  useEffect(load, [load]);
  useRealtime("mail_changed", load);
  return enabled ? info : {};
}

const SUMMARY_KEY = "rustmail.ai.resumenes";
const summaryListeners = new Set<(v: boolean) => void>();

function readSummaries() {
  try {
    return localStorage.getItem(SUMMARY_KEY) === "1";
  } catch {
    return false;
  }
}

/**
 * Mostrar el resumen de la IA en lugar del fragmento (preferencia local del navegador). Compartida entre
 * la lista, los ajustes rápidos y la configuración: cambiarla en un sitio la cambia en todos.
 */
export function useAiSummaries(): [boolean, (v: boolean) => void] {
  const [on, setOn] = useState(readSummaries);
  useEffect(() => {
    summaryListeners.add(setOn);
    return () => {
      summaryListeners.delete(setOn);
    };
  }, []);
  const set = useCallback((v: boolean) => {
    try {
      localStorage.setItem(SUMMARY_KEY, v ? "1" : "0");
    } catch {
      /* sin almacenamiento local */
    }
    summaryListeners.forEach((l) => l(v));
  }, []);
  return [on, set];
}

const FOLLOWUPS_CHANGED = "rustmail-ai-followups";

/** Avisa a la barra lateral de que la lista de seguimientos cambió (descartar, buscar ahora…). */
export function followupsChanged() {
  window.dispatchEvent(new Event(FOLLOWUPS_CHANGED));
}

/** Número de seguimientos pendientes, para la insignia de la barra lateral (consulta barata, sin modelo). */
export function useFollowupCount(enabled: boolean) {
  const [n, setN] = useState(0);
  const load = useCallback(() => {
    if (!enabled) return;
    organize
      .followups()
      .then((r) => setN(r.followups.length))
      .catch(() => {});
  }, [enabled]);
  useEffect(() => {
    load();
    window.addEventListener(FOLLOWUPS_CHANGED, load);
    return () => window.removeEventListener(FOLLOWUPS_CHANGED, load);
  }, [load]);
  useRealtime("mail_changed", load);
  return enabled ? n : 0;
}

/**
 * Avisos de escritorio solo de lo importante: cada vez que cambia el buzón se piden los mensajes que la IA
 * marcó para avisar (prioridad alta o reglas «notificar») desde la última vez.
 */
export function useSmartNotifications(enabled: boolean) {
  const since = useRef<number | null>(null);
  useEffect(() => {
    since.current = null;
    if (!enabled) return;
    organize
      .notify()
      .then((r) => {
        since.current = r.now;
      })
      .catch(() => {});
  }, [enabled]);
  const check = useCallback(() => {
    if (!enabled || since.current === null) return;
    organize
      .notify(since.current)
      .then((r) => {
        since.current = r.now;
        if (typeof Notification === "undefined" || Notification.permission !== "granted" || !document.hidden) return;
        for (const it of r.items.slice(0, 3)) {
          try {
            const note = new Notification(it.priority === "alta" ? `Importante: ${it.from}` : it.from, {
              body: it.summary || it.subject || "Mensaje nuevo",
              icon: "/icon-192.png",
              tag: `rustmail-ai-${it.thread_id}`,
            });
            note.onclick = () => {
              window.focus();
              window.location.assign(`/mail/inbox/${encodeURIComponent(it.thread_id)}`);
              note.close();
            };
          } catch {
            /* algunos navegadores móviles solo permiten avisos desde un service worker */
          }
        }
      })
      .catch(() => {});
  }, [enabled]);
  useRealtime("mail_changed", check);
}
