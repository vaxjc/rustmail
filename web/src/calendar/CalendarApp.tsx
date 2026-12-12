import { useCallback, useEffect, useMemo, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { CalendarClock, ChevronLeft, ChevronRight, Plus } from "lucide-react";
import { api, type CalEvent } from "../api";
import { AppShell } from "../shell/AppShell";
import { useHotkeys } from "../lib/hotkeys";
import { useRealtime } from "../lib/realtime";
import { useToast } from "../lib/toast";
import { IconButton } from "../lib/ui";
import { MOBILE } from "../lib/useMedia";
import { addDays, addMonths, DEFAULT_EVENT_COLOR, monthMatrix, rangeTitle, startOfDay, startOfWeek, toUnix } from "./dates";
import { draftFromEvent, EventDialog, EventPopover, type EventDraft } from "./EventDialog";
import { MiniMonth } from "./MiniMonth";
import { MonthGrid } from "./MonthGrid";
import { TimeGrid } from "./TimeGrid";
import { TaskDialog } from "../tasks/TasksPanel";
import { BookingPagesDialog } from "../booking/BookingPagesDialog";
import { isTaskEvent, taskIdOf, TASK_COLOR, useCalendarTasks, useShowTasks } from "../tasks/calendarTasks";
import { formatDate } from "../lib/i18n";
import { t, useT } from "./i18n";
import { usePageTitle } from "../admin/common";
import { calApi, type Scope } from "./calApi";
import { CalendarSidebar, useCalendarColors, useCalendarLists, useHiddenCalendars } from "./Calendars";
import { ScopeDialog } from "./ScopeDialog";
import { t as tm } from "./more.i18n";
import "./calendar-more.css";

type View = "day" | "week" | "month";

export function CalendarApp() {
  const toast = useToast();
  const tr = useT();
  const [params, setParams] = useSearchParams();
  const view: View = (["day", "week", "month"] as const).find((v) => v === params.get("view")) ?? (window.matchMedia(MOBILE).matches ? "day" : "week");
  const [anchor, setAnchor] = useState(() => {
    const d = params.get("date");
    const parsed = d ? new Date(`${d}T00:00:00`) : new Date();
    return isNaN(parsed.getTime()) ? new Date() : parsed;
  });
  const [events, setEvents] = useState<CalEvent[]>([]);
  const [dialog, setDialog] = useState<EventDraft | null>(null);
  const [popover, setPopover] = useState<{ ev: CalEvent; rect: DOMRect } | null>(null);
  const [bookingPages, setBookingPages] = useState(false);
  const [deleting, setDeleting] = useState<CalEvent | null>(null);
  const { lists, reload: reloadCalendars } = useCalendarLists();
  const [hidden, setHidden] = useHiddenCalendars();
  const colors = useCalendarColors(lists);
  const calendarNames = useMemo(() => {
    const m = new Map<string, string>();
    for (const c of [...lists.calendars, ...lists.shared]) m.set(c.id, c.name);
    return m;
  }, [lists]);

  const setView = (v: View) => {
    const p = new URLSearchParams(params);
    p.set("view", v);
    setParams(p, { replace: true });
  };

  const days = useMemo(() => {
    if (view === "day") return [startOfDay(anchor)];
    if (view === "week") return Array.from({ length: 7 }, (_, i) => addDays(startOfWeek(anchor), i));
    return monthMatrix(anchor);
  }, [view, anchor]);

  const range = useMemo(() => {
    const from = days[0];
    const to = addDays(days[days.length - 1], 1);
    return { from: toUnix(from), to: toUnix(to) };
  }, [days]);

  const load = useCallback(() => {
    api
      .events(range.from, range.to)
      .then((r) => setEvents(r.events))
      .catch((e) => toast(e instanceof Error ? e.message : t("app.loadFailed")));
  }, [range, toast]);

  useEffect(load, [load]);
  useRealtime("calendar_changed", load);
  // Tasks with a date: shown alongside events (can be hidden in "My calendars").
  const [showTasks, setShowTasks] = useShowTasks();
  const taskEvents = useCalendarTasks(range.from, range.to, showTasks);
  const shown = useMemo(() => {
    // Hidden calendars are left out; events without a color of their own take their calendar's.
    const visible = events
      .filter((e) => !e.calendar_id || !hidden.has(e.calendar_id))
      .map((e) => (e.color || !e.calendar_id || !colors.has(e.calendar_id) ? e : { ...e, color: colors.get(e.calendar_id)! }));
    return taskEvents.length ? [...visible, ...taskEvents] : visible;
  }, [events, taskEvents, hidden, colors]);
  const deleteSeries = async (ev: CalEvent, scope: Scope) => {
    setDeleting(null);
    try {
      await calApi.deleteEvent(ev.id, scope, ev.recurrence_id ?? null);
      toast(t("popover.deleted"));
      load();
    } catch (e) {
      toast(e instanceof Error ? e.message : tm("error.generic"));
    }
  };
  const [taskOpen, setTaskOpen] = useState<string | null>(null);
  const openEvent = (ev: CalEvent, rect: DOMRect) => (isTaskEvent(ev) ? setTaskOpen(taskIdOf(ev)) : setPopover({ ev, rect }));
  usePageTitle(tr("app.calendar"), null);

  const step = (dir: 1 | -1) =>
    setAnchor((a) => (view === "month" ? addMonths(a, dir) : addDays(a, dir * (view === "week" ? 7 : 1))));

  const openCreate = (start: Date, end: Date, allDay = false) =>
    setDialog({ title: "", description: "", location: "", start, end: allDay ? start : end, allDay, color: DEFAULT_EVENT_COLOR, attendees: [], withMeet: false, hasMeet: false });

  const createDefault = () => {
    const now = new Date();
    const base = view === "day" || view === "week" ? anchor : now;
    const s = new Date(base.getFullYear(), base.getMonth(), base.getDate(), now.getHours() + 1, 0);
    openCreate(s, new Date(s.getTime() + 3600000));
  };

  useHotkeys({
    t: () => setAnchor(new Date()),
    j: () => step(1),
    n: () => step(1),
    k: () => step(-1),
    p: () => step(-1),
    d: () => setView("day"),
    w: () => setView("week"),
    m: () => setView("month"),
    c: createDefault,
  });

  const sidebar = (
    <>
      <button type="button" className="compose-btn" onClick={createDefault}>
        <Plus size={22} /> <span className="label-text">{tr("action.create")}</span>
      </button>
      <div className="label-text-block">
        <MiniMonth
          selected={anchor}
          highlightWeek={view === "week"}
          onPick={(d) => {
            setAnchor(d);
            if (view === "month") setView("day");
          }}
        />
      </div>
      <div className="label-text-block cal-sources">
        <div className="cal-sources-title">{tr("app.myCalendars")}</div>
        <CalendarSidebar lists={lists} reload={reloadCalendars} hidden={hidden} onToggle={setHidden} />
        <label className="cal-source">
          <input type="checkbox" checked={showTasks} onChange={(e) => setShowTasks(e.target.checked)} style={{ accentColor: TASK_COLOR }} />
          {tr("app.tasks")}
        </label>
      </div>
      <div className="label-text-block cal-booking">
        <button type="button" className="cal-booking-btn" onClick={() => setBookingPages(true)} title={tr("app.bookingPagesHint")}>
          <CalendarClock size={18} />
          <span>
            <span className="cal-booking-title">{tr("app.bookingPages")}</span>
            <span className="muted small">{tr("app.bookingPagesHint")}</span>
          </span>
        </button>
      </div>
    </>
  );

  const header = (
    <div className="cal-header">
      <button type="button" className="btn outline today-btn" onClick={() => setAnchor(new Date())}>
        {tr("app.today")}
      </button>
      <IconButton label={tr("app.previous")} onClick={() => step(-1)}>
        <ChevronLeft size={20} />
      </IconButton>
      <IconButton label={tr("app.next")} onClick={() => step(1)}>
        <ChevronRight size={20} />
      </IconButton>
      <h1 className="cal-title">
        <span className="t-long">{rangeTitle(view, anchor)}</span>
        <span className="t-short">{formatDate(anchor, { month: "short" }).replace(".", "")}
          {anchor.getFullYear() !== new Date().getFullYear() && ` ${anchor.getFullYear()}`}</span>
      </h1>
      <select className="view-select" aria-label={tr("app.view")} value={view} onChange={(e) => setView(e.target.value as View)}>
        <option value="day">{tr("view.day")}</option>
        <option value="week">{tr("view.week")}</option>
        <option value="month">{tr("view.month")}</option>
      </select>
      <div className="segmented" role="tablist" aria-label={tr("app.view")}>
        {(
          [
            ["day", "view.day"],
            ["week", "view.week"],
            ["month", "view.month"],
          ] as const
        ).map(([v, key]) => (
          <button key={v} type="button" role="tab" aria-selected={view === v} className={view === v ? "on" : ""} onClick={() => setView(v)}>
            {tr(key)}
          </button>
        ))}
      </div>
    </div>
  );

  return (
    <AppShell app="calendar" sidebar={sidebar} headerCenter={header}>
      <button type="button" className="fab" aria-label={tr("app.createEvent")} onClick={createDefault}>
        <Plus size={24} />
      </button>
      <div className="cal-pane">
        {view === "month" ? (
          <MonthGrid
            anchor={anchor}
            events={shown}
            onCreate={openCreate}
            onOpen={openEvent}
            onDayClick={(d) => {
              setAnchor(d);
              setView("day");
            }}
          />
        ) : (
          <TimeGrid
            days={days}
            events={shown}
            onCreate={openCreate}
            onOpen={openEvent}
            onDayClick={(d) => {
              setAnchor(d);
              setView("day");
            }}
          />
        )}
      </div>
      {bookingPages && <BookingPagesDialog onClose={() => setBookingPages(false)} />}
      {taskOpen && <TaskDialog id={taskOpen} onClose={() => setTaskOpen(null)} />}
      {popover && (
        <EventPopover
          ev={popover.ev}
          anchor={popover.rect}
          onClose={() => setPopover(null)}
          onEdit={() => {
            setDialog(draftFromEvent(popover.ev));
            setPopover(null);
          }}
          onDeleted={() => {
            setPopover(null);
            load();
          }}
          onDeleteSeries={() => {
            setDeleting(popover.ev);
            setPopover(null);
          }}
          calendarName={popover.ev.calendar_id ? calendarNames.get(popover.ev.calendar_id) : undefined}
          onChanged={load}
        />
      )}
      {deleting && <ScopeDialog kind="delete" onPick={(sc) => void deleteSeries(deleting, sc)} onClose={() => setDeleting(null)} />}
      {dialog && (
        <EventDialog
          initial={dialog}
          lists={lists}
          onClose={() => setDialog(null)}
          onSaved={() => {
            setDialog(null);
            load();
          }}
        />
      )}
    </AppShell>
  );
}
