import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { AlignLeft, CalendarDays, CalendarSearch, Clock, Copy, DoorOpen, Globe, Lock, MapPin, Pencil, Repeat as RepeatIcon, Trash2, Users, Video, X } from "lucide-react";
import { api, type AttendeeStatus, type CalEvent, type EventInput } from "../api";
import { useAuth } from "../lib/auth";
import { FindTime } from "./FindTime";
import { ChipsInput } from "../lib/ChipsInput";
import { isEmail } from "../lib/format";
import { useToast } from "../lib/toast";
import { Dialog, IconButton } from "../lib/ui";
import { useAssistantContext } from "../assistant/AssistantProvider";
import { addDays, dateInput, DEFAULT_EVENT_COLOR, EVENT_COLORS, fromUnix, parseLocal, startOfDay, timeInput, toUnix } from "./dates";
import { formatDate, formatTime } from "../lib/i18n";
import { t, useT } from "./i18n";
import { useT as useMoreT } from "./more.i18n";
import { allZones, calApi, localZone, type Reminder, type Scope } from "./calApi";
import { writableCalendars, type CalendarLists } from "./Calendars";
import { describeRepeat, RepeatField } from "./RepeatField";
import { RemindersField } from "./RemindersField";
import { fromRrule, noRepeat, toRrule, type Repeat } from "./repeat";
import { ScopeDialog } from "./ScopeDialog";

export type EventDraft = {
  id?: string;
  title: string;
  description: string;
  location: string;
  start: Date;
  end: Date;
  allDay: boolean;
  color: string;
  attendees: string[];
  withMeet: boolean;
  hasMeet: boolean;
  /** Calendar it's in (`null`: my default one). */
  calendarId?: string | null;
  /** IANA zone the event is written in (repeats keep its local time across DST changes). */
  timezone?: string;
  repeat?: Repeat;
  /** My reminders (`undefined`: my defaults, for a new event). */
  reminders?: Reminder[];
  /** For an occurrence of a series: its start in the series. */
  occurrence?: number | null;
  /** It belongs to a repeating series. */
  series?: boolean;
  /** The rule when the form opened, to know whether it changed. */
  rrule?: string;
};

export function draftFromEvent(e: CalEvent): EventDraft {
  const start = fromUnix(e.start_at);
  // For "all day" the end is exclusive: the form shows the last included day.
  const end = e.all_day ? addDays(fromUnix(e.end_at), -1) : fromUnix(e.end_at);
  return {
    id: e.id,
    title: e.title,
    description: e.description ?? "",
    location: e.location ?? "",
    start,
    end,
    allDay: e.all_day,
    color: e.color ?? DEFAULT_EVENT_COLOR,
    attendees: e.attendees.map((a) => a.email),
    withMeet: !!e.meet_code,
    hasMeet: !!e.meet_code,
    calendarId: e.calendar_id ?? null,
    timezone: e.timezone ?? "UTC",
    repeat: fromRrule(e.rrule, start),
    reminders: e.reminders ?? [],
    occurrence: e.recurrence_id ?? null,
    series: !!e.series_id,
    rrule: e.rrule ?? "",
  };
}

const sameReminders = (a: Reminder[] = [], b: Reminder[] = []) =>
  a.length === b.length && a.every((r, i) => r.minutes === b[i].minutes && r.method === b[i].method);

export function EventDialog({
  initial,
  onClose,
  onSaved,
  lists,
  defaultReminders,
}: {
  initial: EventDraft;
  onClose: () => void;
  onSaved: () => void;
  lists?: CalendarLists;
  defaultReminders?: Reminder[];
}) {
  const toast = useToast();
  const tr = useT();
  const trm = useMoreT();
  const [d, setD] = useState<EventDraft>(() => ({
    ...initial,
    timezone: initial.timezone ?? localZone(),
    repeat: initial.repeat ?? noRepeat(initial.start),
    reminders: initial.reminders ?? defaultReminders ?? [{ minutes: 10, method: "notify" }],
  }));
  const [asking, setAsking] = useState<Scope[] | null>(null);
  // A new event starts with my default reminders (until the form changes them).
  const remindersTouched = useRef(!!initial.id || !!initial.reminders || !!defaultReminders);
  useEffect(() => {
    if (remindersTouched.current) return;
    let live = true;
    calApi
      .settings()
      .then((s) => live && !remindersTouched.current && setD((x) => ({ ...x, reminders: s.default_reminders })))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, []);
  const zones = useState(allZones)[0];
  const calendars = lists ? writableCalendars(lists) : [];
  const resources = (lists?.resources ?? []).filter((r) => r.resource_email && !d.attendees.includes(r.resource_email));
  // With an existing event open, the assistant takes it as "current context".
  useAssistantContext(initial.id ? { kind: "event", id: initial.id, label: initial.title } : null);
  const [busy, setBusy] = useState(false);
  const [finding, setFinding] = useState(false);
  const me = useAuth().user?.email ?? "";
  const set = <K extends keyof EventDraft>(k: K, v: EventDraft[K]) => setD((x) => ({ ...x, [k]: v }));

  const save = async (scope?: Scope) => {
    let start = d.start;
    let end = d.end;
    if (d.allDay) {
      start = startOfDay(d.start);
      end = addDays(startOfDay(d.end), 1);
    }
    if (end <= start) return toast(t("dialog.badTime"));
    const bad = d.attendees.find((a) => !isEmail(a));
    if (bad) return toast(t("dialog.badAddress", { address: bad }));
    const body: EventInput = {
      title: d.title.trim() || t("event.untitled"),
      description: d.description || null,
      location: d.location || null,
      start_at: toUnix(start),
      end_at: toUnix(end),
      all_day: d.allDay,
      color: d.color,
      attendees: d.attendees,
      with_meet: d.withMeet,
      timezone: d.timezone,
      rrule: toRrule(d.repeat ?? noRepeat(start), start),
    };
    if (d.calendarId) body.calendar_id = d.calendarId;
    // Compared as the form writes them (the server may spell the same rule differently).
    const ruleChanged = body.rrule !== (initial.rrule ? toRrule(fromRrule(initial.rrule, initial.start), initial.start) : "");
    if (d.id && !ruleChanged) delete body.rrule;
    // A repeating event: which occurrences change.
    if (d.id && d.series && !scope) {
      setAsking(ruleChanged ? ["following", "all"] : ["this", "following", "all"]);
      return;
    }
    setAsking(null);
    setBusy(true);
    try {
      if (d.id) {
        const patch: Partial<EventInput> = { ...body };
        if (scope === "this") {
          delete patch.rrule;
          delete patch.calendar_id;
        }
        await calApi.updateEvent(d.id, patch, scope, scope ? d.occurrence : null);
        if (!sameReminders(d.reminders, initial.reminders)) await calApi.setReminders(d.id, d.reminders ?? []);
      } else await api.createEvent({ ...body, reminders: d.reminders });
      toast(d.attendees.length ? (d.id ? t("dialog.savedNotified") : t("dialog.savedInvited")) : t("dialog.saved"));
      onSaved();
    } catch (e) {
      toast(e instanceof Error ? e.message : t("dialog.saveFailed"));
    } finally {
      setBusy(false);
    }
  };

  if (asking) return <ScopeDialog kind="edit" allowed={asking} onPick={(sc) => void save(sc)} onClose={() => setAsking(null)} />;

  return (
    <Dialog
      title={d.id ? tr("dialog.edit") : tr("dialog.new")}
      onClose={onClose}
      width={560}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {tr("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy} onClick={() => void save()}>
            {tr("action.save")}
          </button>
        </>
      }
    >
      <div className="event-form" onKeyDown={(e) => (e.metaKey || e.ctrlKey) && e.key === "Enter" && void save()}>
        <input className="event-title-input" placeholder={tr("dialog.titlePlaceholder")} aria-label={tr("dialog.title")} value={d.title} onChange={(e) => set("title", e.target.value)} autoFocus />
        <div className="ef-row">
          <Clock size={18} className="ef-icon" />
          <div className="ef-times">
            <input type="date" aria-label={tr("dialog.startDate")} value={dateInput(d.start)} onChange={(e) => {
              if (!e.target.value) return;
              const ns = parseLocal(e.target.value, timeInput(d.start));
              const dur = d.end.getTime() - d.start.getTime();
              setD((x) => ({ ...x, start: ns, end: new Date(ns.getTime() + dur) }));
            }} />
            {!d.allDay && <input type="time" step={900} aria-label={tr("dialog.startTime")} value={timeInput(d.start)} onChange={(e) => {
              const ns = parseLocal(dateInput(d.start), e.target.value);
              const dur = d.end.getTime() - d.start.getTime();
              setD((x) => ({ ...x, start: ns, end: new Date(ns.getTime() + dur) }));
            }} />}
            <span>–</span>
            {!d.allDay && <input type="time" step={900} aria-label={tr("dialog.endTime")} value={timeInput(d.end)} onChange={(e) => set("end", parseLocal(dateInput(d.end), e.target.value))} />}
            <input type="date" aria-label={tr("dialog.endDate")} value={dateInput(d.end)} onChange={(e) => e.target.value && set("end", parseLocal(e.target.value, timeInput(d.end)))} />
          </div>
        </div>
        <label className="ef-check">
          <input type="checkbox" checked={d.allDay} onChange={(e) => set("allDay", e.target.checked)} /> {tr("dialog.allDay")}
        </label>
        <RepeatField value={d.repeat ?? noRepeat(d.start)} start={d.start} onChange={(r) => set("repeat", r)} />
        {!d.allDay && (
          <div className="ef-row">
            <Globe size={18} className="ef-icon" />
            <select className="ef-select" aria-label={trm("field.zone")} title={trm("field.zone")} value={d.timezone} onChange={(e) => set("timezone", e.target.value)}>
              {(zones.includes(d.timezone ?? "") ? zones : [d.timezone ?? "UTC", ...zones]).map((z) => (
                <option key={z} value={z}>
                  {z.replaceAll("_", " ")}
                </option>
              ))}
            </select>
          </div>
        )}
        <div className="ef-row">
          <Users size={18} className="ef-icon" />
          <ChipsInput label={tr("dialog.guests")} placeholder={tr("dialog.guestsPlaceholder")} value={d.attendees} onChange={(v) => set("attendees", v)} />
        </div>
        {resources.length > 0 && (
          <div className="ef-row">
            <DoorOpen size={18} className="ef-icon" />
            <select
              className="ef-select"
              aria-label={trm("field.room")}
              value=""
              onChange={(e) => e.target.value && set("attendees", [...d.attendees, e.target.value])}
            >
              <option value="">{trm("field.room")}</option>
              {resources.map((r) => (
                <option key={r.id} value={r.resource_email!}>
                  {r.capacity ? trm("field.roomCapacity", { name: r.name, count: r.capacity }) : r.name}
                </option>
              ))}
            </select>
          </div>
        )}
        {!d.allDay && (
          <div className="ef-check">
            <button type="button" className="btn text small" aria-expanded={finding} onClick={() => setFinding((f) => !f)}>
              <CalendarSearch size={16} /> {finding ? tr("find.hide") : tr("find.open")}
            </button>
          </div>
        )}
        {finding && !d.allDay && (
          <FindTime
            day={d.start}
            durationMin={Math.max(15, Math.round((d.end.getTime() - d.start.getTime()) / 60000))}
            attendees={d.attendees.filter(isEmail)}
            me={me}
            onPick={(ns) => {
              const dur = d.end.getTime() - d.start.getTime();
              setD((x) => ({ ...x, start: ns, end: new Date(ns.getTime() + dur) }));
              setFinding(false);
            }}
          />
        )}
        <div className="ef-row">
          <Video size={18} className="ef-icon" />
          {d.hasMeet ? (
            <span className="muted">{tr("dialog.hasMeet")}</span>
          ) : (
            <label className="ef-check inline">
              <input type="checkbox" checked={d.withMeet} onChange={(e) => set("withMeet", e.target.checked)} /> {tr("dialog.addMeet")}
            </label>
          )}
        </div>
        {calendars.length > 1 && (
          <div className="ef-row">
            <CalendarDays size={18} className="ef-icon" />
            <select
              className="ef-select"
              aria-label={trm("field.calendar")}
              title={trm("field.calendar")}
              value={d.calendarId ?? calendars.find((c) => c.is_default)?.id ?? calendars[0].id}
              onChange={(e) => set("calendarId", e.target.value)}
            >
              {calendars.map((c) => (
                <option key={c.id} value={c.id}>
                  {c.owner ? `${c.name} (${c.owner.name || c.owner.email})` : c.name}
                </option>
              ))}
            </select>
          </div>
        )}
        <RemindersField
          value={d.reminders ?? []}
          onChange={(r) => {
            remindersTouched.current = true;
            set("reminders", r);
          }}
        />
        <div className="ef-row">
          <MapPin size={18} className="ef-icon" />
          <input placeholder={tr("dialog.locationPlaceholder")} aria-label={tr("dialog.location")} value={d.location} onChange={(e) => set("location", e.target.value)} />
        </div>
        <div className="ef-row">
          <AlignLeft size={18} className="ef-icon" />
          <textarea placeholder={tr("dialog.descriptionPlaceholder")} aria-label={tr("dialog.description")} rows={3} value={d.description} onChange={(e) => set("description", e.target.value)} />
        </div>
        <div className="ef-row">
          <span className="ef-icon" />
          <div className="swatches" role="radiogroup" aria-label={tr("dialog.color")}>
            {EVENT_COLORS.map((c) => (
              <button key={c} type="button" role="radio" aria-checked={c === d.color} aria-label={tr("dialog.colorSwatch", { color: c })} className={`swatch${c === d.color ? " on" : ""}`} style={{ background: c }} onClick={() => set("color", c)} />
            ))}
          </div>
        </div>
      </div>
    </Dialog>
  );
}

const STATUS: Record<string, "status.accepted" | "status.declined" | "status.tentative" | "status.needs_action"> = {
  accepted: "status.accepted",
  declined: "status.declined",
  tentative: "status.tentative",
  needs_action: "status.needs_action",
};

export function EventPopover({
  ev,
  anchor,
  onClose,
  onEdit,
  onDeleted,
  onDeleteSeries,
  calendarName,
  onChanged,
}: {
  ev: CalEvent;
  anchor: DOMRect;
  onClose: () => void;
  onEdit: () => void;
  onDeleted: () => void;
  /** Deleting an occurrence of a repeating event: ask which ones. */
  onDeleteSeries?: () => void;
  calendarName?: string;
  /** My reminders for it changed (to reload the view). */
  onChanged?: () => void;
}) {
  const toast = useToast();
  const tr = useT();
  const trm = useMoreT();
  const canEdit = ev.can_edit ?? ev.is_owner;
  const repeat = describeRepeat(ev.rrule, fromUnix(ev.start_at));
  // The event being viewed becomes the assistant's "current context".
  useAssistantContext({ kind: "event", id: ev.id, label: ev.title });
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number }>({ left: anchor.right + 8, top: anchor.top });

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    let left = anchor.right + 8;
    if (left + w > window.innerWidth - 8) left = Math.max(8, anchor.left - w - 8);
    const top = Math.min(Math.max(8, anchor.top), window.innerHeight - h - 8);
    setPos({ left, top });
  }, [anchor]);

  useEffect(() => {
    const onDown = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && onClose();
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    const t = window.setTimeout(() => document.addEventListener("mousedown", onDown), 0);
    document.addEventListener("keydown", onKey);
    return () => {
      window.clearTimeout(t);
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [onClose]);

  const s = fromUnix(ev.start_at);
  const e = fromUnix(ev.end_at);
  const day = formatDate(s, { weekday: "long", day: "numeric", month: "long" });
  const when = ev.all_day ? day : `${day} · ${formatTime(s)} – ${formatTime(e)}`;
  const meetUrl = ev.meet_code ? `${location.origin}/meet/${ev.meet_code}` : null;

  return (
    <div className="event-popover" ref={ref} style={pos} role="dialog" aria-label={ev.title}>
      <div className="ep-actions">
        {canEdit && (
          <>
            <IconButton label={tr("popover.edit")} onClick={onEdit}>
              <Pencil size={18} />
            </IconButton>
            <IconButton
              label={tr("popover.delete")}
              onClick={async () => {
                if (ev.series_id && onDeleteSeries) return onDeleteSeries();
                if (!confirm(ev.attendees.length ? t("popover.deleteConfirmGuests") : t("popover.deleteConfirm"))) return;
                try {
                  await api.deleteEvent(ev.id);
                  toast(t("popover.deleted"));
                  onDeleted();
                } catch (err) {
                  toast(err instanceof Error ? err.message : t("popover.deleteFailed"));
                }
              }}
            >
              <Trash2 size={18} />
            </IconButton>
          </>
        )}
        <IconButton label={tr("action.close")} onClick={onClose}>
          <X size={18} />
        </IconButton>
      </div>
      <div className="ep-title">
        <span className="ep-color" style={{ background: ev.color ?? DEFAULT_EVENT_COLOR }} />
        <div>
          <h3>{ev.title || tr("event.untitled")}</h3>
          <div className="muted small">{when}</div>
          {repeat && (
            <div className="muted small ep-repeat">
              <RepeatIcon size={13} /> {repeat}
            </div>
          )}
        </div>
      </div>
      {ev.busy_only && (
        <div className="ep-row">
          <Lock size={18} />
          <span className="muted">{trm("popover.busyOnly")}</span>
        </div>
      )}
      {calendarName && (
        <div className="ep-row">
          <CalendarDays size={18} />
          <span className="small">
            {trm("popover.calendar", { name: calendarName })}
            {!canEdit && !ev.my_status && !ev.busy_only && <span className="muted"> · {trm("popover.readOnly")}</span>}
          </span>
        </div>
      )}
      {meetUrl && (
        <div className="ep-row">
          <Video size={18} />
          <div>
            <Link to={`/meet/${ev.meet_code}`} className="btn primary small">
              {tr("popover.join")}
            </Link>
            <div className="ep-link">
              <span className="muted small">{meetUrl}</span>
              <IconButton
                label={tr("popover.copyLink")}
                className="small"
                onClick={() => void navigator.clipboard.writeText(meetUrl).then(() => toast(t("popover.linkCopied")))}
              >
                <Copy size={14} />
              </IconButton>
            </div>
          </div>
        </div>
      )}
      {ev.location && (
        <div className="ep-row">
          <MapPin size={18} />
          <span>{ev.location}</span>
        </div>
      )}
      {ev.description && (
        <div className="ep-row">
          <AlignLeft size={18} />
          <span className="ep-desc">{ev.description}</span>
        </div>
      )}
      {!ev.is_owner && ev.my_status && <Rsvp ev={ev} />}
      {!canEdit && ev.my_status && <GuestReminders ev={ev} onSaved={onChanged} />}
      {ev.attendees.length > 0 && (
        <div className="ep-row">
          <Users size={18} />
          <div>
            <div className="small">{tr("popover.guests", { count: ev.attendees.length + 1 })}</div>
            <ul className="ep-attendees">
              <li>
                {ev.owner.name || ev.owner.email} <span className="muted small">· {tr("popover.organizer")}</span>
              </li>
              {ev.attendees.map((a) => (
                <li key={a.email}>
                  {a.name ? <span title={a.email}>{a.name}</span> : a.email} <span className="muted small">· {STATUS[a.status] ? tr(STATUS[a.status]) : a.status}</span>
                </li>
              ))}
            </ul>
          </div>
        </div>
      )}
    </div>
  );
}

const ANSWERS = [
  ["accepted", "rsvp.yes"],
  ["tentative", "rsvp.maybe"],
  ["declined", "rsvp.no"],
] as const;

/** A guest's answer, from the popover. */
function Rsvp({ ev }: { ev: CalEvent }) {
  const tr = useT();
  const toast = useToast();
  const [status, setStatus] = useState<AttendeeStatus>(ev.my_status ?? "needs_action");
  useEffect(() => setStatus(ev.my_status ?? "needs_action"), [ev.my_status]);
  const answer = async (s: Exclude<AttendeeStatus, "needs_action">) => {
    const before = status;
    setStatus(s);
    try {
      await api.rsvp(ev.id, s);
    } catch (e) {
      setStatus(before);
      toast(e instanceof Error ? e.message : t("rsvp.failed"));
    }
  };
  return (
    <div className="ep-rsvp" role="group" aria-label={tr("rsvp.going")}>
      <span className="small">{tr("rsvp.going")}</span>
      <div className="ep-rsvp-btns">
        {ANSWERS.map(([s, key]) => (
          <button key={s} type="button" className={`chip-toggle${status === s ? " on" : ""}`} aria-pressed={status === s} onClick={() => void answer(s)}>
            {tr(key)}
          </button>
        ))}
      </div>
    </div>
  );
}

/** A guest's own reminders for an event they're invited to (saved as they change). */
function GuestReminders({ ev, onSaved }: { ev: CalEvent; onSaved?: () => void }) {
  const toast = useToast();
  const [list, setList] = useState<Reminder[]>(ev.reminders ?? []);
  const timer = useRef<number | undefined>(undefined);
  const pending = useRef<Reminder[] | null>(null);
  const flush = useRef(() => {});
  flush.current = () => {
    window.clearTimeout(timer.current);
    const r = pending.current;
    pending.current = null;
    if (r) calApi.setReminders(ev.id, r).then(() => onSaved?.(), (e: unknown) => toast(e instanceof Error ? e.message : String(e)));
  };
  // Closing the popover saves what was still waiting.
  useEffect(() => () => flush.current(), []);
  const change = (r: Reminder[]) => {
    setList(r);
    pending.current = r;
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => flush.current(), 600);
  };
  return (
    <div className="event-form ep-reminders">
      <RemindersField value={list} onChange={change} />
    </div>
  );
}
