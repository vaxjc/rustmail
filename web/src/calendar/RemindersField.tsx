// Editor of a list of reminders ("10 minutes before, by notification").
import { Bell, X } from "lucide-react";
import { IconButton } from "../lib/ui";
import type { Reminder, ReminderMethod } from "./calApi";
import { useT } from "./more.i18n";

const UNITS = [
  ["weeks", 10080],
  ["days", 1440],
  ["hours", 60],
  ["minutes", 1],
] as const;
type Unit = (typeof UNITS)[number][0];
const MAX_MINUTES = 40320;
export const MAX_REMINDERS = 5;

/** The largest unit that divides the minutes exactly. */
function split(minutes: number): { amount: number; unit: Unit } {
  for (const [unit, size] of UNITS) if (minutes > 0 && minutes % size === 0) return { amount: minutes / size, unit };
  return { amount: minutes, unit: "minutes" };
}
const sizeOf = (u: Unit) => UNITS.find(([n]) => n === u)![1];

export function RemindersField({ value, onChange, icon = true }: { value: Reminder[]; onChange: (r: Reminder[]) => void; icon?: boolean }) {
  const tr = useT();
  const update = (i: number, r: Reminder) => onChange(value.map((x, j) => (j === i ? r : x)));
  return (
    <div className="ef-row">
      {icon ? <Bell size={18} className="ef-icon" /> : null}
      <div className="ef-reminders" role="group" aria-label={tr("reminders.label")}>
        {value.length === 0 && <span className="muted small">{tr("reminders.none")}</span>}
        {value.map((r, i) => {
          const { amount, unit } = split(r.minutes);
          return (
            <div key={i} className="ef-reminder">
              <select aria-label={tr("reminders.method")} value={r.method} onChange={(e) => update(i, { ...r, method: e.target.value as ReminderMethod })}>
                <option value="notify">{tr("reminders.notify")}</option>
                <option value="email">{tr("reminders.email")}</option>
              </select>
              <input
                type="number"
                min={0}
                className="num"
                aria-label={tr("reminders.amount")}
                value={amount}
                onChange={(e) => update(i, { ...r, minutes: Math.min(MAX_MINUTES, Math.max(0, Math.floor(Number(e.target.value) || 0)) * sizeOf(unit)) })}
              />
              <select
                aria-label={tr("reminders.unit")}
                value={unit}
                onChange={(e) => update(i, { ...r, minutes: Math.min(MAX_MINUTES, amount * sizeOf(e.target.value as Unit)) })}
              >
                {UNITS.map(([u]) => (
                  <option key={u} value={u}>
                    {tr(`reminders.${u}`)}
                  </option>
                ))}
              </select>
              <IconButton label={tr("reminders.remove")} className="small" onClick={() => onChange(value.filter((_, j) => j !== i))}>
                <X size={16} />
              </IconButton>
            </div>
          );
        })}
        {value.length < MAX_REMINDERS && (
          <button type="button" className="btn text small" onClick={() => onChange([...value, { minutes: 10, method: "notify" }])}>
            {tr("reminders.add")}
          </button>
        )}
      </div>
    </div>
  );
}
