// "Find a time": when the guests from the organization are busy on a day (never what they're doing)
// and the slots free for everyone, to pick one with a click.
import { useEffect, useMemo, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { api } from "../api";
import { IconButton } from "../lib/ui";
import { formatDate, formatTime } from "../lib/i18n";
import { addDays, startOfDay, toUnix } from "./dates";
import { useT } from "./i18n";

const FIRST_HOUR = 7;
const LAST_HOUR = 21;
/** Suggestions only within usual working hours. */
const WORK = [8, 19] as const;

type Row = { email: string; busy: [number, number][] };

export function FindTime({
  day,
  durationMin,
  attendees,
  me,
  onPick,
}: {
  day: Date;
  durationMin: number;
  attendees: string[];
  me: string;
  onPick: (start: Date) => void;
}) {
  const tr = useT();
  const [date, setDate] = useState(() => startOfDay(day));
  const [rows, setRows] = useState<Row[] | null>(null);
  const [unknown, setUnknown] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const key = attendees.join(",");

  useEffect(() => {
    let live = true;
    setRows(null);
    setError(null);
    const from = toUnix(date);
    api
      .freeBusy(key ? key.split(",") : [], from, toUnix(addDays(date, 1)))
      .then((r) => {
        if (!live) return;
        setRows(r.people);
        setUnknown(r.unknown);
      })
      .catch((e) => live && setError(e instanceof Error ? e.message : String(e)));
    return () => {
      live = false;
    };
  }, [date, key]);

  const span = (LAST_HOUR - FIRST_HOUR) * 3600;
  const base = toUnix(date) + FIRST_HOUR * 3600;

  const suggestions = useMemo(() => {
    if (!rows) return [];
    const dur = Math.max(5, durationMin) * 60;
    const busy = rows.flatMap((r) => r.busy);
    const now = Date.now() / 1000;
    const out: number[] = [];
    const day0 = toUnix(date);
    for (let s = day0 + WORK[0] * 3600; s + dur <= day0 + WORK[1] * 3600 && out.length < 8; s += 1800) {
      if (s < now) continue;
      if (!busy.some(([a, b]) => a < s + dur && b > s)) out.push(s);
    }
    return out;
  }, [rows, date, durationMin]);

  const pct = (t: number) => Math.min(100, Math.max(0, ((t - base) / span) * 100));
  const label = (email: string) => (email.toLowerCase() === me.toLowerCase() ? tr("find.you") : email);

  return (
    <section className="find-time" aria-label={tr("find.title")}>
      <div className="ft-head">
        <IconButton label={tr("find.prevDay")} className="small" onClick={() => setDate((d) => addDays(d, -1))}>
          <ChevronLeft size={16} />
        </IconButton>
        <strong className="ft-day">{formatDate(date, { weekday: "long", day: "numeric", month: "long" })}</strong>
        <IconButton label={tr("find.nextDay")} className="small" onClick={() => setDate((d) => addDays(d, 1))}>
          <ChevronRight size={16} />
        </IconButton>
      </div>
      {error && <p className="form-error">{error}</p>}
      {!rows && !error && <p className="muted small">{tr("find.loading")}</p>}
      {rows && (
        <>
          <div className="ft-grid" role="table">
            <div className="ft-row ft-scale" role="row" aria-hidden="true">
              <span className="ft-name" />
              <div className="ft-track">
                {Array.from({ length: LAST_HOUR - FIRST_HOUR + 1 }, (_, i) =>
                  i % 2 === 0 ? (
                    <span key={i} className="ft-tick" style={{ left: `${(i / (LAST_HOUR - FIRST_HOUR)) * 100}%` }}>
                      {formatTime(new Date(date.getFullYear(), date.getMonth(), date.getDate(), FIRST_HOUR + i))}
                    </span>
                  ) : null,
                )}
              </div>
            </div>
            {rows.map((r) => (
              <div className="ft-row" role="row" key={r.email}>
                <span className="ft-name" role="rowheader" title={r.email}>
                  {label(r.email)}
                </span>
                <div className="ft-track" role="cell">
                  {r.busy
                    .filter(([a, b]) => b > base && a < base + span)
                    .map(([a, b]) => (
                      <span
                        key={`${a}-${b}`}
                        className="ft-busy"
                        style={{ left: `${pct(a)}%`, width: `${Math.max(0.8, pct(b) - pct(a))}%` }}
                        title={`${formatTime(new Date(a * 1000))} – ${formatTime(new Date(b * 1000))}`}
                      />
                    ))}
                  {r.busy.length === 0 && <span className="sr-only">{tr("find.free")}</span>}
                </div>
              </div>
            ))}
          </div>
          {unknown.length > 0 && <p className="muted small">{tr("find.unknown", { list: unknown.join(", ") })}</p>}
          <div className="ft-suggest">
            <span className="small">{suggestions.length ? tr("find.freeForAll") : tr("find.none")}</span>
            <div className="ft-chips">
              {suggestions.map((s) => (
                <button key={s} type="button" className="chip-btn" onClick={() => onPick(new Date(s * 1000))}>
                  {formatTime(new Date(s * 1000))}
                </button>
              ))}
            </div>
          </div>
        </>
      )}
    </section>
  );
}
