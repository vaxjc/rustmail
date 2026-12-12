import { useMemo, useState, type JSX } from "react";
import { CalendarClock, Sun, Sunrise, Sunset } from "lucide-react";
import { Dialog } from "../../lib/ui";
import { scheduleLabel } from "./html";
import { useT, type ComposeKey } from "../compose.i18n";

/** `labelKey` is translated when rendering. */
type Preset = { id: string; labelKey: ComposeKey; at: number; icon: JSX.Element };

function at(d: Date, h: number): number {
  const x = new Date(d);
  x.setHours(h, 0, 0, 0);
  return Math.floor(x.getTime() / 1000);
}

/** Common shortcuts, computed in the browser's local time. */
export function schedulePresets(now = new Date()): Preset[] {
  const out: Preset[] = [];
  if (now.getHours() < 17) out.push({ id: "tarde", labelKey: "schedule.thisEvening", at: at(now, 18), icon: <Sunset size={18} /> });
  const tomorrow = new Date(now);
  tomorrow.setDate(now.getDate() + 1);
  out.push({ id: "manana", labelKey: "schedule.tomorrowMorning", at: at(tomorrow, 8), icon: <Sunrise size={18} /> });
  const monday = new Date(now);
  monday.setDate(now.getDate() + (((8 - now.getDay()) % 7) || 7));
  // If tomorrow is already Monday, the tomorrow shortcut covers it.
  if (monday.toDateString() !== tomorrow.toDateString()) out.push({ id: "lunes", labelKey: "schedule.mondayMorning", at: at(monday, 8), icon: <Sun size={18} /> });
  return out;
}

function toLocalInput(unix: number): string {
  const d = new Date(unix * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** "Schedule send": shortcuts and custom date/time. Returns Unix seconds. */
export function ScheduleDialog({ onClose, onPick }: { onClose: () => void; onPick: (unix: number) => void }) {
  const t = useT();
  const presets = useMemo(() => schedulePresets(), []);
  const [custom, setCustom] = useState(false);
  const [value, setValue] = useState(() => toLocalInput(Math.floor(Date.now() / 1000) + 3600));
  const nowUnix = Math.floor(Date.now() / 1000);
  const chosen = value ? Math.floor(new Date(value).getTime() / 1000) : NaN;
  const valid = Number.isFinite(chosen) && chosen >= nowUnix + 60 && chosen <= nowUnix + 365 * 86400;

  return (
    <Dialog
      title={t("send.schedule")}
      onClose={onClose}
      width={420}
      footer={
        custom ? (
          <>
            <button type="button" className="btn text" onClick={() => setCustom(false)}>
              {t("action.back")}
            </button>
            <button type="button" className="btn primary" disabled={!valid} onClick={() => onPick(chosen)}>
              {t("send.schedule")}
            </button>
          </>
        ) : undefined
      }
    >
      {!custom ? (
        <ul className="cmp-presets">
          {presets.map((p) => (
            <li key={p.id}>
              <button type="button" className="cmp-preset" onClick={() => onPick(p.at)}>
                {p.icon}
                <span className="grow">{t(p.labelKey)}</span>
                <span className="muted small">{scheduleLabel(p.at)}</span>
              </button>
            </li>
          ))}
          <li>
            <button type="button" className="cmp-preset" onClick={() => setCustom(true)}>
              <CalendarClock size={18} />
              <span className="grow">{t("schedule.pick")}</span>
            </button>
          </li>
        </ul>
      ) : (
        <>
          <label className="field">
            <span>{t("schedule.dateTime")}</span>
            <input
              type="datetime-local"
              value={value}
              min={toLocalInput(nowUnix + 60)}
              max={toLocalInput(nowUnix + 365 * 86400)}
              onChange={(e) => setValue(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && valid && onPick(chosen)}
            />
          </label>
          <p className={valid ? "muted small" : "form-error"}>
            {valid ? t("schedule.willSend", { when: scheduleLabel(chosen) }) : t("schedule.range")}
          </p>
        </>
      )}
    </Dialog>
  );
}
