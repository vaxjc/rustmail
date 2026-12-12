// The "Repeat" field of the event form: a menu of common repeats and an editor for the rest.
import { Repeat as RepeatIcon } from "lucide-react";
import { formatDate } from "../lib/i18n";
import { DAY_CODES, fromPreset, fromRrule, nthOfMonth, presetOf, type DayCode, type Freq, type Preset, type Repeat } from "./repeat";
import { t, useT } from "./more.i18n";

/** Name of a weekday code in the current language ("MO" → "Monday"). */
const dayName = (c: DayCode, weekday: "long" | "short" = "long") => {
  // 2024-01-01 was a Monday.
  const d = new Date(2024, 0, 1 + DAY_CODES.indexOf(c));
  return formatDate(d, { weekday });
};

const nthKey = (n: number) => (n === -1 ? "nth.last" : (`nth.${n}` as "nth.1" | "nth.2" | "nth.3" | "nth.4"));
const UNIT_KEYS = { daily: "repeat.unit.day", weekly: "repeat.unit.week", monthly: "repeat.unit.month", yearly: "repeat.unit.year" } as const;
const unitKey = (f: Freq) => UNIT_KEYS[f];

function presetLabel(p: Preset, start: Date): string {
  const day = dayName(DAY_CODES[(start.getDay() + 6) % 7]);
  switch (p) {
    case "none":
      return t("repeat.none");
    case "daily":
      return t("repeat.daily");
    case "weekly":
      return t("repeat.weekly", { day });
    case "weekdays":
      return t("repeat.weekdays");
    case "monthlyDay":
      return t("repeat.monthlyDay", { day: start.getDate() });
    case "monthlyNth":
      return t("repeat.monthlyNth", { nth: t(nthKey(nthOfMonth(start))), day });
    case "yearly":
      return t("repeat.yearly", { date: formatDate(start, { day: "numeric", month: "long" }) });
    case "custom":
      return t("repeat.custom");
  }
}

/** Short text of an event's repeat, for the popover ("" if it doesn't repeat). */
export function describeRepeat(rule: string | null | undefined, start: Date): string {
  if (!rule) return "";
  const r = fromRrule(rule, start);
  if (!r.freq) return "";
  if (r.raw) return t("repeat.otherRule");
  const p = presetOf(r, start);
  let text: string;
  if (p !== "custom") text = presetLabel(p, start);
  else {
    text = t("repeat.summary", { count: r.interval, unit: t(unitKey(r.freq), { count: r.interval }) });
    if (r.freq === "weekly") text += ` (${DAY_CODES.filter((c) => r.byDay.includes(c)).map((c) => dayName(c, "short")).join(", ")})`;
  }
  if (r.ends === "count") text += t("repeat.countSuffix", { count: r.count });
  if (r.ends === "until" && r.until) text += t("repeat.untilSuffix", { date: formatDate(new Date(`${r.until}T00:00:00`)) });
  return text;
}

export function RepeatField({ value, start, onChange }: { value: Repeat; start: Date; onChange: (r: Repeat) => void }) {
  const tr = useT();
  const preset = presetOf(value, start);
  const presets: Preset[] = ["none", "daily", "weekly", "weekdays", "monthlyDay", "monthlyNth", "yearly", "custom"];
  const set = (patch: Partial<Repeat>) => onChange({ ...value, ...patch, raw: undefined });
  const custom = preset === "custom" && !value.raw;
  return (
    <div className="ef-row">
      <RepeatIcon size={18} className="ef-icon" />
      <div className="ef-repeat">
        <select aria-label={tr("repeat.label")} value={preset} onChange={(e) => onChange(fromPreset(e.target.value as Preset, start, value))}>
          {presets.map((p) => (
            <option key={p} value={p}>
              {p === "custom" && value.raw ? tr("repeat.otherRule") : presetLabel(p, start)}
            </option>
          ))}
        </select>
        {custom && value.freq && (
          <div className="ef-repeat-custom">
            <label className="ef-inline">
              {tr("repeat.every")}
              <input
                type="number"
                min={1}
                max={999}
                className="num"
                value={value.interval}
                onChange={(e) => set({ interval: Math.max(1, Math.min(999, Number(e.target.value) || 1)) })}
              />
              <select aria-label={tr("reminders.unit")} value={value.freq} onChange={(e) => set({ freq: e.target.value as Freq })}>
                {(["daily", "weekly", "monthly", "yearly"] as const).map((f) => (
                  <option key={f} value={f}>
                    {tr(unitKey(f), { count: value.interval })}
                  </option>
                ))}
              </select>
            </label>
            {value.freq === "weekly" && (
              <div className="ef-days" role="group" aria-label={tr("repeat.onDays")}>
                {DAY_CODES.map((c) => {
                  const on = value.byDay.includes(c);
                  return (
                    <button
                      key={c}
                      type="button"
                      className={`chip-toggle day${on ? " on" : ""}`}
                      aria-pressed={on}
                      aria-label={dayName(c)}
                      onClick={() => {
                        const next = on ? value.byDay.filter((x) => x !== c) : [...value.byDay, c];
                        if (next.length) set({ byDay: next });
                      }}
                    >
                      {dayName(c, "short").slice(0, 2)}
                    </button>
                  );
                })}
              </div>
            )}
            {value.freq === "monthly" && (
              <label className="ef-inline">
                {tr("repeat.monthlyOn")}
                <select value={value.monthly} onChange={(e) => set({ monthly: e.target.value as "day" | "weekday" })}>
                  <option value="day">{tr("repeat.sameDay", { day: start.getDate() })}</option>
                  <option value="weekday">{tr("repeat.sameWeekday", { nth: tr(nthKey(nthOfMonth(start))), day: dayName(DAY_CODES[(start.getDay() + 6) % 7]) })}</option>
                </select>
              </label>
            )}
            <fieldset className="ef-ends">
              <legend>{tr("repeat.ends")}</legend>
              <label className="ef-inline">
                <input type="radio" name="ends" checked={value.ends === "never"} onChange={() => set({ ends: "never" })} /> {tr("repeat.never")}
              </label>
              <label className="ef-inline">
                <input type="radio" name="ends" checked={value.ends === "until"} onChange={() => set({ ends: "until" })} /> {tr("repeat.onDate")}
                <input
                  type="date"
                  aria-label={tr("repeat.onDate")}
                  value={value.until}
                  onChange={(e) => set({ ends: "until", until: e.target.value })}
                />
              </label>
              <label className="ef-inline">
                <input type="radio" name="ends" checked={value.ends === "count"} onChange={() => set({ ends: "count" })} /> {tr("repeat.after")}
                <input
                  type="number"
                  min={1}
                  max={5000}
                  className="num"
                  aria-label={tr("repeat.after")}
                  value={value.count}
                  onChange={(e) => set({ ends: "count", count: Math.max(1, Math.min(5000, Number(e.target.value) || 1)) })}
                />
                {tr("repeat.times", { count: value.count })}
              </label>
            </fieldset>
          </div>
        )}
      </div>
    </div>
  );
}
