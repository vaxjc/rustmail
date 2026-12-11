// Common pieces of the settings tabs.
import { useState, type ReactNode } from "react";
import { useToast } from "../../lib/toast";
import { useMailPrefs } from "./prefs";
import type { MailPrefs } from "./mailboxApi";
import { useT } from "./settings.i18n";

/** A settings row: title and explanation on the left, control on the right (stacked on mobile). */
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

/** Group of mutually exclusive options. */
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

/** Saves a preferences change and reports the result. */
export function useSavePref() {
  const { update } = useMailPrefs();
  const toast = useToast();
  const t = useT();
  const [status, setStatus] = useState("");
  const save = async (patch: Partial<MailPrefs>) => {
    setStatus(t("status.saving"));
    try {
      await update(patch);
      setStatus(t("status.saved"));
    } catch (e) {
      setStatus("");
      toast(e instanceof Error ? e.message : t("error.save"));
    }
  };
  return { save, status };
}
