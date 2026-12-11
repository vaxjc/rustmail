import { useMemo, useState } from "react";
import { CalendarClock, Sun, Sunrise, Sunset } from "lucide-react";
import { Dialog } from "../../lib/ui";
import { scheduleLabel } from "./html";

type Preset = { id: string; label: string; at: number; icon: JSX.Element };

function at(d: Date, h: number): number {
  const x = new Date(d);
  x.setHours(h, 0, 0, 0);
  return Math.floor(x.getTime() / 1000);
}

/** Atajos habituales, calculados en la hora local del navegador. */
export function schedulePresets(now = new Date()): Preset[] {
  const out: Preset[] = [];
  if (now.getHours() < 17) out.push({ id: "tarde", label: "Esta tarde", at: at(now, 18), icon: <Sunset size={18} /> });
  const tomorrow = new Date(now);
  tomorrow.setDate(now.getDate() + 1);
  out.push({ id: "manana", label: "Mañana por la mañana", at: at(tomorrow, 8), icon: <Sunrise size={18} /> });
  const monday = new Date(now);
  monday.setDate(now.getDate() + (((8 - now.getDay()) % 7) || 7));
  // Si mañana ya es lunes, el atajo de mañana lo cubre.
  if (monday.toDateString() !== tomorrow.toDateString()) out.push({ id: "lunes", label: "El lunes por la mañana", at: at(monday, 8), icon: <Sun size={18} /> });
  return out;
}

function toLocalInput(unix: number): string {
  const d = new Date(unix * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** «Programar envío»: atajos y fecha/hora a medida. Devuelve segundos Unix. */
export function ScheduleDialog({ onClose, onPick }: { onClose: () => void; onPick: (unix: number) => void }) {
  const presets = useMemo(() => schedulePresets(), []);
  const [custom, setCustom] = useState(false);
  const [value, setValue] = useState(() => toLocalInput(Math.floor(Date.now() / 1000) + 3600));
  const nowUnix = Math.floor(Date.now() / 1000);
  const chosen = value ? Math.floor(new Date(value).getTime() / 1000) : NaN;
  const valid = Number.isFinite(chosen) && chosen >= nowUnix + 60 && chosen <= nowUnix + 365 * 86400;

  return (
    <Dialog
      title="Programar envío"
      onClose={onClose}
      width={420}
      footer={
        custom ? (
          <>
            <button type="button" className="btn text" onClick={() => setCustom(false)}>
              Atrás
            </button>
            <button type="button" className="btn primary" disabled={!valid} onClick={() => onPick(chosen)}>
              Programar envío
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
                <span className="grow">{p.label}</span>
                <span className="muted small">{scheduleLabel(p.at)}</span>
              </button>
            </li>
          ))}
          <li>
            <button type="button" className="cmp-preset" onClick={() => setCustom(true)}>
              <CalendarClock size={18} />
              <span className="grow">Elegir fecha y hora</span>
            </button>
          </li>
        </ul>
      ) : (
        <>
          <label className="field">
            <span>Fecha y hora</span>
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
            {valid ? `Se enviará ${scheduleLabel(chosen)}.` : "Elige un momento entre dentro de un minuto y un año."}
          </p>
        </>
      )}
    </Dialog>
  );
}
