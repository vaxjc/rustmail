// Shows calendar reminders in the app (a toast and, if allowed, a system notification). The server
// decides when one is due and sends it once over the realtime channel; the ones sent while this tab
// was closed (the last hour, events not over yet) are fetched when it opens.
import { useCallback, useEffect } from "react";
import { useRealtime } from "../lib/realtime";
import { chime, useToast } from "../lib/toast";
import { formatTime } from "../lib/i18n";
import { calApi } from "./calApi";
import { t } from "./more.i18n";

const SEEN_KEY = "rm.calendar.remindersSeen";
type Seen = Record<string, number>;

function readSeen(): Seen {
  try {
    const v = JSON.parse(localStorage.getItem(SEEN_KEY) ?? "{}");
    return v && typeof v === "object" ? (v as Seen) : {};
  } catch {
    return {};
  }
}

/** Marks a reminder as shown; `false` if it already was (in this or another tab). */
function markSeen(key: string): boolean {
  const now = Date.now();
  const seen = readSeen();
  if (seen[key]) return false;
  for (const [k, at] of Object.entries(seen)) if (now - at > 2 * 86400000) delete seen[k];
  seen[key] = now;
  try {
    localStorage.setItem(SEEN_KEY, JSON.stringify(seen));
  } catch {
    /* storage off: may show twice, never zero times */
  }
  return true;
}

export function CalendarReminders({ enabled }: { enabled: boolean }) {
  const toast = useToast();

  const show = useCallback(
    (r: { event_id: string; title: string; start_at: number; occurrence?: number; minutes?: number }) => {
      if (!markSeen(`${r.event_id}:${r.occurrence ?? r.start_at}:${r.minutes ?? ""}`)) return;
      const startsIn = r.start_at * 1000 - Date.now();
      const title = r.title || "—";
      const text = startsIn > 60000 ? t("reminder.toast", { title, time: formatTime(new Date(r.start_at * 1000)) }) : t("reminder.now", { title });
      toast(text);
      chime();
      if (typeof Notification !== "undefined" && Notification.permission === "granted" && document.visibilityState !== "visible") {
        try {
          new Notification(t("reminder.title"), { body: text, tag: `rm-reminder-${r.event_id}-${r.start_at}` });
        } catch {
          /* some browsers only allow notifications from a service worker */
        }
      }
    },
    [toast],
  );

  useEffect(() => {
    if (!enabled) return;
    calApi
      .recentReminders()
      .then((r) => r.reminders.forEach(show))
      .catch(() => undefined);
  }, [enabled, show]);

  useRealtime("calendar_reminder", (p) => {
    const m = p as { event_id?: unknown; title?: unknown; start_at?: unknown; occurrence?: unknown; minutes?: unknown } | undefined;
    if (!enabled || !m || typeof m.event_id !== "string" || typeof m.start_at !== "number") return;
    show({ event_id: m.event_id, title: typeof m.title === "string" ? m.title : "", start_at: m.start_at, occurrence: typeof m.occurrence === "number" ? m.occurrence : undefined, minutes: typeof m.minutes === "number" ? m.minutes : undefined });
  });

  return null;
}
