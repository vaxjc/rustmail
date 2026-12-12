import { useEffect, useRef, useState, type MouseEvent as RMouseEvent } from "react";
import type { CalEvent } from "../api";
import { addDays, DAY_MS, DEFAULT_EVENT_COLOR, fromUnix, hourLabel, sameDay, startOfDay, timeLabel, weekdayShort } from "./dates";
import { formatDate } from "../lib/i18n";
import { useT } from "./i18n";

const HOUR_PX = 48;
const SNAP_MIN = 15;

type Placed = { ev: CalEvent; top: number; height: number; col: number; cols: number };

/** Lays out a day's events: overlapping ones are split into columns. */
export function layoutDay(day: Date, events: CalEvent[]): Placed[] {
  const dayStart = day.getTime();
  const dayEnd = dayStart + DAY_MS;
  const items = events
    .filter((e) => !isAllDayLike(e))
    // Only events that really overlap this day (checked before the 15-minute minimum below, which
    // would otherwise make an event from an earlier day show up at midnight on the following ones).
    // A zero-length event belongs to the day it starts on.
    .filter((ev) => ev.start_at * 1000 < dayEnd && (ev.end_at * 1000 > dayStart || ev.start_at * 1000 >= dayStart))
    .map((ev) => {
      const s = Math.max(ev.start_at * 1000, dayStart);
      const e = Math.min(ev.end_at * 1000, dayEnd);
      return { ev, s, e: Math.max(e, s + 15 * 60000) };
    })
    .filter((x) => x.s < dayEnd && x.e > dayStart)
    .sort((a, b) => a.s - b.s || b.e - a.e);

  const out: Placed[] = [];
  let cluster: { item: (typeof items)[number]; col: number }[] = [];
  let clusterEnd = -1;
  const flush = () => {
    const cols = Math.max(1, ...cluster.map((c) => c.col + 1));
    for (const c of cluster)
      out.push({
        ev: c.item.ev,
        top: ((c.item.s - dayStart) / 3600000) * HOUR_PX,
        height: Math.max(18, ((c.item.e - c.item.s) / 3600000) * HOUR_PX - 2),
        col: c.col,
        cols,
      });
    cluster = [];
  };
  for (const it of items) {
    if (it.s >= clusterEnd && cluster.length) flush();
    const colEnds: number[] = [];
    for (const c of cluster) colEnds[c.col] = Math.max(colEnds[c.col] ?? 0, c.item.e);
    let col = colEnds.findIndex((end) => end <= it.s);
    if (col === -1) col = colEnds.length;
    cluster.push({ item: it, col });
    clusterEnd = Math.max(clusterEnd, it.e);
  }
  if (cluster.length) flush();
  return out;
}

/** All day, or 24 h or more: they go in the top strip. */
export function isAllDayLike(e: CalEvent): boolean {
  return e.all_day || e.end_at - e.start_at >= 86400;
}

export function TimeGrid({
  days,
  events,
  onCreate,
  onOpen,
  onDayClick,
}: {
  days: Date[];
  events: CalEvent[];
  onCreate: (start: Date, end: Date, allDay?: boolean) => void;
  onOpen: (ev: CalEvent, rect: DOMRect) => void;
  onDayClick: (d: Date) => void;
}) {
  const tr = useT();
  const scrollRef = useRef<HTMLDivElement>(null);
  const [now, setNow] = useState(new Date());
  const [drag, setDrag] = useState<{ day: number; a: number; b: number } | null>(null);

  useEffect(() => {
    const t = window.setInterval(() => setNow(new Date()), 60000);
    return () => window.clearInterval(t);
  }, []);
  useEffect(() => {
    // Starts by showing working hours.
    if (scrollRef.current) scrollRef.current.scrollTop = 7.5 * HOUR_PX;
  }, []);

  const minutesAt = (e: RMouseEvent | MouseEvent, col: HTMLElement) => {
    const y = e.clientY - col.getBoundingClientRect().top;
    const m = Math.round(((y / HOUR_PX) * 60) / SNAP_MIN) * SNAP_MIN;
    return Math.max(0, Math.min(24 * 60, m));
  };

  const startDrag = (e: RMouseEvent<HTMLDivElement>, dayIdx: number) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest(".ev")) return;
    const col = e.currentTarget;
    const startMin = Math.floor(minutesAt(e, col) / 30) * 30;
    let state = { day: dayIdx, a: startMin, b: startMin + 30 };
    setDrag(state);
    const move = (ev: MouseEvent) => {
      const m = minutesAt(ev, col);
      state = { ...state, b: Math.max(state.a + SNAP_MIN, m) };
      setDrag(state);
    };
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
      setDrag(null);
      const day = days[state.day];
      const s = new Date(day.getFullYear(), day.getMonth(), day.getDate(), 0, state.a);
      const en = new Date(day.getFullYear(), day.getMonth(), day.getDate(), 0, state.b);
      onCreate(s, en);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };

  const allDay = (d: Date) => {
    const s = d.getTime();
    return events.filter((e) => isAllDayLike(e) && e.start_at * 1000 < s + DAY_MS && e.end_at * 1000 > s);
  };
  const anyAllDay = days.some((d) => allDay(d).length > 0);

  return (
    <div className="timegrid">
      <div className="tg-head">
        <div className="tg-gutter" />
        {days.map((d, i) => {
          const today = sameDay(d, now);
          return (
            <div key={i} className={`tg-dayhead${today ? " today" : ""}`}>
              <span className="tg-dow">{weekdayShort(d)}</span>
              <button type="button" className="tg-date" onClick={() => onDayClick(d)} aria-label={formatDate(d, { dateStyle: "full" })}>
                {d.getDate()}
              </button>
            </div>
          );
        })}
      </div>
      <div className={`tg-allday${anyAllDay ? "" : " is-empty"}`}>
        <div className="tg-gutter small muted">{anyAllDay ? tr("grid.allDay") : ""}</div>
        {days.map((d, i) => (
          <div
            key={i}
            className="tg-allday-cell"
            onDoubleClick={() => onCreate(startOfDay(d), addDays(startOfDay(d), 1), true)}
          >
            {allDay(d).map((e) => (
              <button
                key={`${e.id}:${e.start_at}`}
                type="button"
                className="ev-pill"
                style={{ background: e.color ?? DEFAULT_EVENT_COLOR }}
                onClick={(ev) => onOpen(e, (ev.currentTarget as HTMLElement).getBoundingClientRect())}
              >
                {e.title || tr("event.untitled")}
              </button>
            ))}
          </div>
        ))}
      </div>
      <div className="tg-scroll" ref={scrollRef}>
        <div className="tg-body" style={{ height: 24 * HOUR_PX }}>
          <div className="tg-gutter">
            {Array.from({ length: 24 }, (_, h) => (
              <div key={h} className="tg-hour-label" style={{ top: h * HOUR_PX }}>
                {h > 0 ? hourLabel(h) : ""}
              </div>
            ))}
          </div>
          {days.map((d, i) => (
            <div key={i} className="tg-col" onMouseDown={(e) => startDrag(e, i)}>
              {Array.from({ length: 24 }, (_, h) => (
                <div key={h} className="tg-hour-line" style={{ top: h * HOUR_PX }} />
              ))}
              {layoutDay(d, events).map((p) => {
                const s = fromUnix(p.ev.start_at);
                const e = fromUnix(p.ev.end_at);
                const short = p.height < 36;
                return (
                  <button
                    key={`${p.ev.id}:${p.ev.start_at}`}
                    type="button"
                    className={`ev${short ? " short" : ""}`}
                    style={{
                      top: p.top,
                      height: p.height,
                      left: `calc(${(p.col / p.cols) * 100}% + 1px)`,
                      width: `calc(${100 / p.cols}% - 4px)`,
                      background: p.ev.color ?? DEFAULT_EVENT_COLOR,
                    }}
                    onClick={(ev) => onOpen(p.ev, (ev.currentTarget as HTMLElement).getBoundingClientRect())}
                  >
                    <span className="ev-title">{p.ev.title || tr("event.untitled")}</span>
                    <span className="ev-time">
                      {short ? `, ${timeLabel(s)}` : `${timeLabel(s)} – ${timeLabel(e)}`}
                    </span>
                    {!short && p.ev.location && <span className="ev-loc">{p.ev.location}</span>}
                  </button>
                );
              })}
              {drag && drag.day === i && (
                <div className="ev ghost" style={{ top: (drag.a / 60) * HOUR_PX, height: ((drag.b - drag.a) / 60) * HOUR_PX - 2, left: 1, width: "calc(100% - 4px)" }}>
                  <span className="ev-title">{tr("event.untitled")}</span>
                  <span className="ev-time">
                    {fmtMin(drag.a)} – {fmtMin(drag.b)}
                  </span>
                </div>
              )}
              {sameDay(d, now) && (
                <div className="now-line" style={{ top: ((now.getHours() * 60 + now.getMinutes()) / 60) * HOUR_PX }}>
                  <span className="now-dot" />
                </div>
              )}
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}

function fmtMin(m: number): string {
  return timeLabel(new Date(2000, 0, 1, Math.floor(m / 60) % 24, m % 60));
}
