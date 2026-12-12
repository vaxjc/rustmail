// Settings → AI → Time zone: the server uses it for the daily summary, the dates in suggested
// actions and the names of recordings. If it was never set, the browser's is saved.
import { useEffect, useMemo } from "react";
import { SettingRow } from "./controls";
import { useT } from "./push.i18n";

export const browserTimeZone = () => Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";

function zones(current: string | null): string[] {
  let list: string[] = [];
  try {
    list = (Intl as unknown as { supportedValuesOf?: (k: string) => string[] }).supportedValuesOf?.("timeZone") ?? [];
  } catch {
    list = [];
  }
  const all = new Set(list.length ? list : ["UTC"]);
  all.add("UTC");
  all.add(browserTimeZone());
  if (current) all.add(current);
  return [...all].sort();
}

export function TimeZoneSetting({ value, disabled, onSave }: { value: string | null; disabled?: boolean; onSave: (tz: string) => Promise<unknown> }) {
  const t = useT();
  const options = useMemo(() => zones(value), [value]);
  const here = browserTimeZone();
  useEffect(() => {
    if (value === null && !disabled) void onSave(here);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [value === null]);

  return (
    <SettingRow title={t("tz.title")} hint={t("tz.hint")} id="aio-s-tz">
      <select className="mset-select" value={value ?? here} disabled={disabled} onChange={(e) => void onSave(e.target.value)} aria-label={t("tz.title")}>
        {options.map((z) => (
          <option key={z} value={z}>
            {z === here ? t("tz.browser", { zone: z }) : z.replace(/_/g, " ")}
          </option>
        ))}
      </select>
    </SettingRow>
  );
}
