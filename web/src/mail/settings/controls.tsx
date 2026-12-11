// Piezas comunes de las pestañas de configuración.
import { useState, type ReactNode } from "react";
import { useToast } from "../../lib/toast";
import { useMailPrefs } from "./prefs";
import type { MailPrefs } from "./mailboxApi";

/** Una fila de configuración: título y explicación a la izquierda, control a la derecha (apilado en móvil). */
export function SettingRow({ title, hint, children, id }: { title: string; hint?: ReactNode; children: ReactNode; id?: string }) {
  return (
    <div className="mset-row" role="group" aria-labelledby={id}>
      <div className="mset-row-label">
        <strong id={id}>{title}</strong>
        {hint && <div className="muted small">{hint}</div>}
      </div>
      <div className="mset-row-control">{children}</div>
    </div>
  );
}

/** Grupo de opciones exclusivas. */
export function Radios<T extends string>({
  name,
  value,
  options,
  onChange,
}: {
  name: string;
  value: T;
  options: { value: T; label: ReactNode; hint?: ReactNode }[];
  onChange: (v: T) => void;
}) {
  return (
    <div className="mset-radios">
      {options.map((o) => (
        <label key={o.value} className="mset-radio">
          <input type="radio" name={name} value={o.value} checked={value === o.value} onChange={() => onChange(o.value)} />
          <span>
            {o.label}
            {o.hint && <span className="muted small mset-radio-hint">{o.hint}</span>}
          </span>
        </label>
      ))}
    </div>
  );
}

/** Guarda un cambio de preferencias y avisa del resultado. */
export function useSavePref() {
  const { update } = useMailPrefs();
  const toast = useToast();
  const [status, setStatus] = useState("");
  const save = async (patch: Partial<MailPrefs>) => {
    setStatus("Guardando…");
    try {
      await update(patch);
      setStatus("Cambios guardados");
    } catch (e) {
      setStatus("");
      toast(e instanceof Error ? e.message : "No se pudo guardar");
    }
  };
  return { save, status };
}
