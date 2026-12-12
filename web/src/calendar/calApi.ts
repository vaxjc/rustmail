// Calendar, part 2: several calendars (shared, subscriptions, rooms), repeating events with
// "this / following / all", reminders, the private feed and importing .ics files.
import { req, type CalEvent, type EventInput } from "../api";

export type ReminderMethod = "notify" | "email";
export type Reminder = { minutes: number; method: ReminderMethod };
export type Scope = "this" | "following" | "all";
export type Permission = "freebusy" | "read" | "edit";

export type Calendar = {
  id: string;
  name: string;
  color: string;
  kind: "personal" | "subscription" | "resource";
  is_default: boolean;
  /** For calendars shared with me: whose it is and what I can do. */
  owner: { name: string; email: string } | null;
  permission: Permission | null;
  /** For my own calendars: who I share them with. */
  shares: { email: string; name: string; permission: Permission }[];
  source_url: string | null;
  fetched_at: number | null;
  fetch_error: string | null;
  resource_email: string | null;
  resource_type: "room" | "equipment" | null;
  capacity: number | null;
  description: string;
};
export type CalendarInput = Partial<Pick<Calendar, "name" | "color" | "description" | "capacity">> & {
  resource_type?: "room" | "equipment";
  email?: string;
};
export type ImportSummary = { created: number; updated: number; removed: number; skipped: number };
export type CalendarSettings = { default_reminders: Reminder[]; feed_url: string | null };
export type RecentReminder = { event_id: string; start_at: number; occurrence: number; minutes: number; sent_at: number; title: string };

const enc = encodeURIComponent;
const scopeQs = (scope?: Scope, occurrence?: number | null) => {
  const p = new URLSearchParams();
  if (scope) p.set("scope", scope);
  if (occurrence != null) p.set("occurrence", String(occurrence));
  const s = p.toString();
  return s ? `?${s}` : "";
};

export const calApi = {
  calendars: () => req<{ calendars: Calendar[]; shared: Calendar[]; resources: Calendar[] }>("GET", "/api/calendar/calendars"),
  createCalendar: (c: CalendarInput) => req<{ calendar: Calendar }>("POST", "/api/calendar/calendars", c),
  updateCalendar: (id: string, c: CalendarInput) => req<{ calendar: Calendar }>("PATCH", `/api/calendar/calendars/${enc(id)}`, c),
  deleteCalendar: (id: string) => req<{ ok: true }>("DELETE", `/api/calendar/calendars/${enc(id)}`),
  setShares: (id: string, shares: { email: string; permission: Permission }[]) =>
    req<{ calendar: Calendar }>("PUT", `/api/calendar/calendars/${enc(id)}/shares`, { shares }),
  refresh: (id: string) => req<{ summary: ImportSummary; calendar: Calendar }>("POST", `/api/calendar/calendars/${enc(id)}/refresh`, {}),
  subscribe: (url: string, name?: string, color?: string) => req<{ calendar: Calendar }>("POST", "/api/calendar/subscriptions", { url, name, color }),
  importIcs: (ics: string, calendar_id?: string) => req<{ summary: ImportSummary; calendar_id: string }>("POST", "/api/calendar/import", { ics, calendar_id }),
  settings: () => req<CalendarSettings>("GET", "/api/calendar/settings"),
  saveSettings: (default_reminders: Reminder[]) => req<CalendarSettings>("PUT", "/api/calendar/settings", { default_reminders }),
  newFeed: () => req<{ feed_url: string }>("POST", "/api/calendar/feed", {}),
  deleteFeed: () => req<{ feed_url: null }>("DELETE", "/api/calendar/feed"),
  recentReminders: () => req<{ reminders: RecentReminder[] }>("GET", "/api/calendar/reminders/recent"),
  setReminders: (id: string, reminders: Reminder[]) => req<{ reminders: Reminder[] }>("PUT", `/api/calendar/events/${enc(id)}/reminders`, { reminders }),
  updateEvent: (id: string, e: Partial<EventInput>, scope?: Scope, occurrence?: number | null) =>
    req<{ event: CalEvent; split: CalEvent | null }>("PATCH", `/api/calendar/events/${enc(id)}${scopeQs(scope, occurrence)}`, e),
  deleteEvent: (id: string, scope?: Scope, occurrence?: number | null) =>
    req<{ ok: true }>("DELETE", `/api/calendar/events/${enc(id)}${scopeQs(scope, occurrence)}`),
  createResource: (c: CalendarInput) => req<{ resource: Calendar }>("POST", "/api/admin/calendar/resources", c),
  updateResource: (id: string, c: CalendarInput) => req<{ resource: Calendar }>("PATCH", `/api/admin/calendar/resources/${enc(id)}`, c),
  deleteResource: (id: string) => req<{ ok: true }>("DELETE", `/api/admin/calendar/resources/${enc(id)}`),
};

/** Whether an event belongs to a repeating series (an occurrence, changed or not). */
export const isSeries = (e: CalEvent) => !!e.series_id;

/** Unique key of an event as shown (occurrences share the series' id). */
export const eventKey = (e: CalEvent) => `${e.id}:${e.start_at}`;

/** The browser's IANA zone. */
export const localZone = () => {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  } catch {
    return "UTC";
  }
};

/** IANA zones the browser knows (a short list if it can't say). */
export function allZones(): string[] {
  const intl = Intl as unknown as { supportedValuesOf?: (k: string) => string[] };
  const list = intl.supportedValuesOf?.("timeZone") ?? [];
  const base = list.length ? list : ["UTC", "Europe/London", "Europe/Madrid", "Europe/Berlin", "America/New_York", "America/Los_Angeles", "Asia/Tokyo"];
  return base.includes("UTC") ? base : ["UTC", ...base];
}
