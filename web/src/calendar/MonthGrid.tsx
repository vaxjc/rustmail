import type { CalEvent } from "../api";
import { DAY_MS, DEFAULT_EVENT_COLOR, fromUnix, monthMatrix, sameDay, timeLabel, weekdayNames } from "./dates";
import { isAllDayLike } from "./TimeGrid";
import { formatDate } from "../lib/i18n";
import { useT } from "./i18n";

const MAX_PER_DAY = 3;

export function MonthGrid({
  anchor,
  events,
  onCreate,
  onOpen,
  onDayClick,
}: {
  anchor: Date;
  events: CalEvent[];
  onCreate: (start: Date, end: Date) => void;
  onOpen: (ev: CalEvent, rect: DOMRect) => void;
  onDayClick: (d: Date) => void;
}) {
  const tr = useT();
  const days = monthMatrix(anchor);
  const today = new Date();
  const forDay = (d: Date) => {
    const s = d.getTime();
    return events
      .filter((e) => e.start_at * 1000 < s + DAY_MS && e.end_at * 1000 > s)
      .sort((a, b) => Number(isAllDayLike(b)) - Number(isAllDayLike(a)) || a.start_at - b.start_at);
  };
  return (
    <div className="month">
      <div className="month-dows">
        {weekdayNames().map((w, i) => (
          <div key={i}>{w}</div>
        ))}
      </div>
      <div className="month-grid">
        {days.map((d, i) => {
          const evs = forDay(d);
          return (
            <div
              key={i}
              className={`month-cell${d.getMonth() !== anchor.getMonth() ? " other" : ""}`}
              onClick={(e) => {
                if (e.target !== e.currentTarget) return;
                onCreate(new Date(d.getFullYear(), d.getMonth(), d.getDate(), 9), new Date(d.getFullYear(), d.getMonth(), d.getDate(), 10));
              }}
            >
              <button type="button" className={`month-date${sameDay(d, today) ? " today" : ""}`} onClick={() => onDayClick(d)}>
                {d.getDate() === 1 ? `${d.getDate()} ${formatDate(d, { month: "short" })}` : d.getDate()}
              </button>
              {evs.slice(0, MAX_PER_DAY).map((e) =>
                isAllDayLike(e) ? (
                  <button
                    key={`${e.id}:${e.start_at}`}
                    type="button"
                    className="ev-pill"
                    style={{ background: e.color ?? DEFAULT_EVENT_COLOR }}
                    onClick={(ev) => onOpen(e, (ev.currentTarget as HTMLElement).getBoundingClientRect())}
                  >
                    {e.title || tr("event.untitled")}
                  </button>
                ) : (
                  <button key={`${e.id}:${e.start_at}`} type="button" className="ev-dot-row" onClick={(ev) => onOpen(e, (ev.currentTarget as HTMLElement).getBoundingClientRect())}>
                    <span className="ev-dot" style={{ background: e.color ?? DEFAULT_EVENT_COLOR }} />
                    <span className="ev-dot-time">{timeLabel(fromUnix(e.start_at))}</span>
                    <span className="ev-dot-title">{e.title || tr("event.untitled")}</span>
                  </button>
                ),
              )}
              {evs.length > MAX_PER_DAY && (
                <button type="button" className="month-more" onClick={() => onDayClick(d)}>
                  {tr("grid.more", { count: evs.length - MAX_PER_DAY })}
                </button>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
