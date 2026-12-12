// AI hooks for organizing: AI status, classification of the visible conversations,
// summaries in the list and desktop notifications only for what's important.
import { useCallback, useEffect, useRef, useState } from "react";
import type { Thread } from "../../../api";
import { useRealtime } from "../../../lib/realtime";
import { organize, type AiStatus, type OrganizeSettings, type TriageInfo } from "./organizeApi";
import { t } from "../ai.i18n";

let statusCache: Promise<AiStatus> | null = null;

/** The user's AI status (requested once per page load; `refresh` requests it again). */
export function useAiStatus() {
  const [status, setStatus] = useState<AiStatus | null>(null);
  const load = useCallback((force = false) => {
    if (force || !statusCache) statusCache = organize.status().catch(() => ({ available: false, features: { writing: false, triage: false, digest: false, assistant: false, meetings: false }, month_tokens: 0 }) as AiStatus);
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

/** After saving settings, make the inbox request them again. */
export function forgetOrganizeCaches() {
  settingsCache = null;
  statusCache = null;
}

/** Classification of the list's conversations (refreshed with every mailbox change). */
export function useTriageInfo(threads: Thread[], enabled: boolean) {
  const [info, setInfo] = useState<Record<string, TriageInfo>>({});
  const key = threads.map((th) => th.id).join(",");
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
 * Show the AI summary instead of the snippet (local browser preference). Shared between
 * the list, quick settings and settings: changing it in one place changes it everywhere.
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
      /* no local storage */
    }
    summaryListeners.forEach((l) => l(v));
  }, []);
  return [on, set];
}

const FOLLOWUPS_CHANGED = "rustmail-ai-followups";

/** Tells the sidebar the follow-up list changed (dismiss, search now…). */
export function followupsChanged() {
  window.dispatchEvent(new Event(FOLLOWUPS_CHANGED));
}

/** Number of pending follow-ups, for the sidebar badge (cheap query, no model). */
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
 * Desktop notifications only for what's important: every time the mailbox changes, the messages the AI
 * marked to notify (high priority or "notify" rules) since the last time are requested.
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
            const note = new Notification(it.priority === "alta" ? t("notify.important", { from: it.from }) : it.from, {
              body: it.summary || it.subject || t("notify.newMessage"),
              icon: "/icon-192.png",
              tag: `rustmail-ai-${it.thread_id}`,
            });
            note.onclick = () => {
              window.focus();
              window.location.assign(`/mail/inbox/${encodeURIComponent(it.thread_id)}`);
              note.close();
            };
          } catch {
            /* some mobile browsers only allow notifications from a service worker */
          }
        }
      })
      .catch(() => {});
  }, [enabled]);
  useRealtime("mail_changed", check);
}
