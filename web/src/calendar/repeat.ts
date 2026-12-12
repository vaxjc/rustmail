// The repeat of an event as the form edits it, and its iCalendar RRULE (the server expands it).

export const DAY_CODES = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"] as const;
export type DayCode = (typeof DAY_CODES)[number];
export type Freq = "daily" | "weekly" | "monthly" | "yearly";

export type Repeat = {
  /** `null`: doesn't repeat. */
  freq: Freq | null;
  interval: number;
  /** Weekly: the days. */
  byDay: DayCode[];
  /** Monthly: on the same day number, or on the same "n-th weekday". */
  monthly: "day" | "weekday";
  ends: "never" | "until" | "count";
  /** `YYYY-MM-DD` (last day included). */
  until: string;
  count: number;
  /** A rule the form can't show (kept as it is unless changed). */
  raw?: string;
};

/** Monday = 0. */
export const dayIndex = (d: Date) => (d.getDay() + 6) % 7;
export const dayCode = (d: Date): DayCode => DAY_CODES[dayIndex(d)];

/** Which "n-th weekday" of its month a date is: 1–4, or -1 when it's the last one. */
export function nthOfMonth(d: Date): number {
  const last = new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate();
  return d.getDate() + 7 > last ? -1 : Math.floor((d.getDate() - 1) / 7) + 1;
}

export const noRepeat = (start: Date): Repeat => ({
  freq: null,
  interval: 1,
  byDay: [dayCode(start)],
  monthly: "day",
  ends: "never",
  until: "",
  count: 10,
});

/** The RRULE of a repeat that starts on `start` ("" if it doesn't repeat). */
export function toRrule(r: Repeat, start: Date): string {
  if (!r.freq) return "";
  if (r.raw) return r.raw;
  const parts = [`FREQ=${r.freq.toUpperCase()}`];
  if (r.interval > 1) parts.push(`INTERVAL=${Math.min(999, Math.floor(r.interval))}`);
  if (r.freq === "weekly") {
    const days = DAY_CODES.filter((c) => r.byDay.includes(c));
    if (days.length && !(days.length === 1 && days[0] === dayCode(start))) parts.push(`BYDAY=${days.join(",")}`);
  }
  if (r.freq === "monthly" && r.monthly === "weekday") parts.push(`BYDAY=${nthOfMonth(start)}${dayCode(start)}`);
  if (r.ends === "count") parts.push(`COUNT=${Math.max(1, Math.min(5000, Math.floor(r.count)))}`);
  if (r.ends === "until" && /^\d{4}-\d{2}-\d{2}$/.test(r.until)) parts.push(`UNTIL=${r.until.replaceAll("-", "")}`);
  return parts.join(";");
}

/** The form's repeat for a rule (a rule it can't show keeps `raw`). */
export function fromRrule(rule: string | null | undefined, start: Date): Repeat {
  const base = noRepeat(start);
  if (!rule) return base;
  const kv = new Map<string, string>();
  for (const p of rule.replace(/^RRULE:/i, "").split(";")) {
    const [k, v] = p.split("=");
    if (k && v !== undefined) kv.set(k.trim().toUpperCase(), v.trim().toUpperCase());
  }
  const freq = (kv.get("FREQ") ?? "").toLowerCase();
  if (!["daily", "weekly", "monthly", "yearly"].includes(freq)) return { ...base, freq: "daily", raw: rule };
  const r: Repeat = { ...base, freq: freq as Freq, interval: Number(kv.get("INTERVAL") ?? 1) || 1 };
  let shown = true;
  for (const k of kv.keys()) if (!["FREQ", "INTERVAL", "BYDAY", "COUNT", "UNTIL", "WKST"].includes(k)) shown = false;
  const byDay = kv.get("BYDAY");
  if (byDay) {
    if (r.freq === "weekly" && byDay.split(",").every((d) => (DAY_CODES as readonly string[]).includes(d))) r.byDay = byDay.split(",") as DayCode[];
    else if (r.freq === "monthly" && byDay === `${nthOfMonth(start)}${dayCode(start)}`) r.monthly = "weekday";
    else shown = false;
  }
  if (kv.has("COUNT")) {
    r.ends = "count";
    r.count = Number(kv.get("COUNT")) || 1;
  } else if (kv.has("UNTIL")) {
    const u = kv.get("UNTIL")!;
    r.ends = "until";
    r.until = `${u.slice(0, 4)}-${u.slice(4, 6)}-${u.slice(6, 8)}`;
  }
  if (!shown) r.raw = rule;
  return r;
}

/** Presets of the repeat menu. */
export type Preset = "none" | "daily" | "weekly" | "weekdays" | "monthlyDay" | "monthlyNth" | "yearly" | "custom";

export function presetOf(r: Repeat, start: Date): Preset {
  if (!r.freq) return "none";
  if (r.raw || r.interval !== 1 || r.ends !== "never") return "custom";
  if (r.freq === "daily") return "daily";
  if (r.freq === "weekly") {
    const days = DAY_CODES.filter((c) => r.byDay.includes(c));
    if (days.join() === "MO,TU,WE,TH,FR") return "weekdays";
    return days.length === 1 && days[0] === dayCode(start) ? "weekly" : "custom";
  }
  if (r.freq === "monthly") return r.monthly === "weekday" ? "monthlyNth" : "monthlyDay";
  return "yearly";
}

export function fromPreset(p: Preset, start: Date, current: Repeat): Repeat {
  const base = { ...noRepeat(start), until: current.until, count: current.count };
  switch (p) {
    case "none":
      return base;
    case "daily":
      return { ...base, freq: "daily" };
    case "weekly":
      return { ...base, freq: "weekly" };
    case "weekdays":
      return { ...base, freq: "weekly", byDay: ["MO", "TU", "WE", "TH", "FR"] };
    case "monthlyDay":
      return { ...base, freq: "monthly" };
    case "monthlyNth":
      return { ...base, freq: "monthly", monthly: "weekday" };
    case "yearly":
      return { ...base, freq: "yearly" };
    case "custom":
      return { ...current, freq: current.freq ?? "weekly", raw: undefined };
  }
}
