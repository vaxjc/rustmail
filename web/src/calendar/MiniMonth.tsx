import { useEffect, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { IconButton } from "../lib/ui";
import { addMonths, monthMatrix, sameDay, startOfMonth, weekdayNames } from "./dates";
import { formatDate } from "../lib/i18n";
import { useT } from "./i18n";

export function MiniMonth({ selected, onPick, highlightWeek }: { selected: Date; onPick: (d: Date) => void; highlightWeek: boolean }) {
  const tr = useT();
  const [month, setMonth] = useState(startOfMonth(selected));
  useEffect(() => setMonth(startOfMonth(selected)), [selected]);
  const today = new Date();
  const days = monthMatrix(month);
  const selWeekStart = days.findIndex((d) => sameDay(d, selected)) - (((selected.getDay() + 6) % 7));
  return (
    <div className="mini-month">
      <div className="mini-head">
        <span className="mini-title">
          {formatDate(month, { month: "long" })} {month.getFullYear()}
        </span>
        <IconButton label={tr("mini.prevMonth")} onClick={() => setMonth(addMonths(month, -1))} className="small">
          <ChevronLeft size={16} />
        </IconButton>
        <IconButton label={tr("mini.nextMonth")} onClick={() => setMonth(addMonths(month, 1))} className="small">
          <ChevronRight size={16} />
        </IconButton>
      </div>
      <div className="mini-grid" role="grid">
        {weekdayNames("narrow").map((w, i) => (
          <span key={i} className="mini-dow">
            {w}
          </span>
        ))}
        {days.map((d, i) => {
          const inWeek = highlightWeek && selWeekStart >= 0 && i >= selWeekStart && i < selWeekStart + 7;
          return (
            <button
              key={i}
              type="button"
              className={`mini-day${d.getMonth() !== month.getMonth() ? " other" : ""}${sameDay(d, today) ? " today" : ""}${sameDay(d, selected) ? " sel" : ""}${inWeek ? " in-week" : ""}`}
              onClick={() => onPick(d)}
              aria-label={formatDate(d, { dateStyle: "full" })}
            >
              {d.getDate()}
            </button>
          );
        })}
      </div>
    </div>
  );
}
