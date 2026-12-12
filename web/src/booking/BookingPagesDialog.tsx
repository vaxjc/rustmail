// Booking pages, the owner's side (from the calendar): create pages, set the weekly availability and
// the rules (duration, margins, notice, limit per day), copy the link and see the upcoming bookings.
import { useEffect, useState } from "react";
import { CalendarPlus, Copy, ExternalLink, Pencil, Plus, Trash2, X } from "lucide-react";
import { api, type Availability, type Booking, type BookingPage, type BookingPageInput } from "../api";
import { useToast } from "../lib/toast";
import { Dialog, IconButton } from "../lib/ui";
import { formatDate } from "../lib/i18n";
import { localZone, whenText } from "./PublicLayout";
import { useT } from "./i18n";
import { useT as useMoreT } from "../calendar/more.i18n";
import { ChipsInput } from "../lib/ChipsInput";

const DAYS = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"] as const;
type Day = (typeof DAYS)[number];
const DURATIONS = [15, 20, 30, 45, 60, 90, 120];

const toTime = (m: number) => `${String(Math.floor(m / 60) % 24).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`;
const fromTime = (s: string) => {
  const [h, m] = s.split(":").map(Number);
  return (h || 0) * 60 + (m || 0);
};

function zones(): string[] {
  try {
    const list = (Intl as unknown as { supportedValuesOf?: (k: string) => string[] }).supportedValuesOf?.("timeZone");
    if (list?.length) return list.includes("UTC") ? list : ["UTC", ...list];
  } catch {
    /* old browser */
  }
  return ["UTC", localZone()];
}

const blank = (): BookingPageInput => ({
  title: "",
  description: "",
  duration_min: 30,
  buffer_before_min: 0,
  buffer_after_min: 0,
  min_notice_min: 240,
  max_days_ahead: 60,
  max_per_day: 0,
  timezone: localZone(),
  availability: Object.fromEntries(DAYS.slice(0, 5).map((d) => [d, [[540, 1020]]])) as Availability,
  location: "",
  with_meet: true,
  active: true,
});

export function BookingPagesDialog({ onClose }: { onClose: () => void }) {
  const tr = useT();
  const toast = useToast();
  const [pages, setPages] = useState<BookingPage[] | null>(null);
  const [bookings, setBookings] = useState<Booking[]>([]);
  const [editing, setEditing] = useState<{ id?: string; draft: BookingPageInput } | null>(null);

  const load = () =>
    api
      .bookingPages()
      .then((r) => {
        setPages(r.pages);
        setBookings(r.bookings);
      })
      .catch((e) => toast(e instanceof Error ? e.message : String(e)));
  useEffect(() => void load(), []); // eslint-disable-line react-hooks/exhaustive-deps

  const link = (p: BookingPage) => `${location.origin}/book/${p.slug}`;

  if (editing)
    return (
      <PageEditor
        id={editing.id}
        initial={editing.draft}
        onClose={() => setEditing(null)}
        onSaved={() => {
          setEditing(null);
          void load();
        }}
      />
    );

  return (
    <Dialog title={tr("pages.title")} onClose={onClose} width={640}>
      <p className="muted small bk-intro">{tr("pages.intro")}</p>
      {pages === null ? null : pages.length === 0 ? (
        <div className="bk-empty">
          <CalendarPlus size={28} />
          <p>{tr("pages.empty")}</p>
        </div>
      ) : (
        <ul className="bk-page-list">
          {pages.map((p) => (
            <li key={p.id} className={p.active ? "" : "paused"}>
              <span className="bk-color" style={{ background: p.color ?? "var(--brand)" }} />
              <div className="bk-page-main-col">
                <strong>{p.title}</strong>
                <span className="muted small">
                  {tr("book.minutes", { count: p.duration_min })}
                  {!p.active && ` · ${tr("pages.paused")}`}
                </span>
                <a className="small bk-link" href={link(p)} target="_blank" rel="noreferrer">
                  {link(p).replace(/^https?:\/\//, "")}
                </a>
              </div>
              <div className="bk-row-actions">
                <IconButton label={tr("pages.copy")} onClick={() => void navigator.clipboard.writeText(link(p)).then(() => toast(tr("pages.copied")))}>
                  <Copy size={16} />
                </IconButton>
                <a className="icon-btn" href={link(p)} target="_blank" rel="noreferrer" aria-label={tr("pages.open")} title={tr("pages.open")}>
                  <ExternalLink size={16} />
                </a>
                <IconButton label={tr("pages.edit")} onClick={() => setEditing({ id: p.id, draft: { ...p, hosts: p.hosts?.map((h) => h.email) ?? [] } })}>
                  <Pencil size={16} />
                </IconButton>
                <IconButton
                  label={tr("pages.delete")}
                  onClick={async () => {
                    if (!confirm(tr("pages.deleteConfirm", { title: p.title }))) return;
                    try {
                      await api.deleteBookingPage(p.id);
                      void load();
                    } catch (e) {
                      toast(e instanceof Error ? e.message : String(e));
                    }
                  }}
                >
                  <Trash2 size={16} />
                </IconButton>
              </div>
            </li>
          ))}
        </ul>
      )}
      <button type="button" className="btn outline" onClick={() => setEditing({ draft: blank() })}>
        <Plus size={16} /> {tr("pages.new")}
      </button>
      {bookings.length > 0 && (
        <section className="bk-upcoming">
          <h3>{tr("pages.upcoming")}</h3>
          <ul>
            {bookings.map((b) => (
              <li key={b.id}>
                <strong>{b.name}</strong> <span className="muted small">{b.email}</span>
                <div className="small">
                  {whenText(b.start_at, b.end_at)}
                  {pages && ` · ${pages.find((p) => p.id === b.page_id)?.title ?? ""}`}
                </div>
              </li>
            ))}
          </ul>
        </section>
      )}
    </Dialog>
  );
}

function PageEditor({ id, initial, onClose, onSaved }: { id?: string; initial: BookingPageInput; onClose: () => void; onSaved: () => void }) {
  const tr = useT();
  const toast = useToast();
  const [d, setD] = useState<BookingPageInput>(initial);
  const trm = useMoreT();
  const [busy, setBusy] = useState(false);
  const set = <K extends keyof BookingPageInput>(k: K, v: BookingPageInput[K]) => setD((x) => ({ ...x, [k]: v }));
  const avail = d.availability ?? {};
  const setDay = (day: Day, ranges: [number, number][]) => set("availability", { ...avail, [day]: ranges });

  const save = async () => {
    setBusy(true);
    try {
      const team = (d.mode ?? "single") !== "single";
      const body: BookingPageInput = { ...d, slug: d.slug?.trim() || undefined, location: d.location?.trim() || null, hosts: team ? (d.hosts ?? []) : [] };
      if (id) await api.updateBookingPage(id, body);
      else await api.createBookingPage(body);
      toast(tr("pages.saved"));
      onSaved();
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const num = (k: "buffer_before_min" | "buffer_after_min" | "max_days_ahead" | "max_per_day", label: string, max: number, unit?: string) => (
    <label className="field bk-num">
      <span>{label}</span>
      <span className="bk-num-in">
        <input type="number" min={0} max={max} value={d[k] ?? 0} onChange={(e) => set(k, Math.max(0, Math.min(max, Number(e.target.value) || 0)))} />
        {unit && <span className="muted small">{unit}</span>}
      </span>
    </label>
  );

  return (
    <Dialog
      title={id ? tr("pages.editTitle") : tr("pages.newTitle")}
      onClose={onClose}
      width={640}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {tr("pages.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy || !d.title?.trim()} onClick={() => void save()}>
            {tr("pages.save")}
          </button>
        </>
      }
    >
      <div className="bk-editor">
        <label className="field">
          <span>{tr("pages.fieldTitle")}</span>
          <input value={d.title ?? ""} maxLength={120} placeholder={tr("pages.titlePlaceholder")} onChange={(e) => set("title", e.target.value)} autoFocus />
        </label>
        <label className="field">
          <span>{tr("pages.fieldLink")}</span>
          <span className="bk-slug">
            <span className="muted">{location.host}/book/</span>
            <input value={d.slug ?? ""} maxLength={60} placeholder={tr("pages.slugAuto")} onChange={(e) => set("slug", e.target.value)} />
          </span>
        </label>
        <label className="field">
          <span>{tr("pages.fieldDescription")}</span>
          <textarea rows={2} maxLength={2000} value={d.description ?? ""} onChange={(e) => set("description", e.target.value)} />
        </label>
        <div className="bk-grid2">
          <label className="field">
            <span>{tr("pages.fieldDuration")}</span>
            <select value={d.duration_min} onChange={(e) => set("duration_min", Number(e.target.value))}>
              {[...new Set([...DURATIONS, d.duration_min ?? 30])].sort((a, b) => a - b).map((m) => (
                <option key={m} value={m}>
                  {tr("book.minutes", { count: m })}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>{tr("pages.fieldZone")}</span>
            <select value={d.timezone} onChange={(e) => set("timezone", e.target.value)}>
              {zones().map((z) => (
                <option key={z} value={z}>
                  {z}
                </option>
              ))}
            </select>
          </label>
        </div>

        <label className="field">
          <span>{trm("pages.mode")}</span>
          <select value={d.mode ?? "single"} onChange={(e) => set("mode", e.target.value as BookingPageInput["mode"])}>
            <option value="single">{trm("pages.modeSingle")}</option>
            <option value="round_robin">{trm("pages.modeRoundRobin")}</option>
            <option value="collective">{trm("pages.modeCollective")}</option>
          </select>
        </label>
        {(d.mode ?? "single") !== "single" && (
          <div className="field">
            <span>{trm("pages.hosts")}</span>
            <ChipsInput label={trm("pages.hosts")} placeholder={trm("pages.hostsPlaceholder")} value={d.hosts ?? []} onChange={(v) => set("hosts", v)} />
          </div>
        )}

        <fieldset className="bk-week">
          <legend>{tr("pages.fieldHours")}</legend>
          {DAYS.map((day, i) => {
            const ranges = (avail[day] ?? []) as [number, number][];
            const on = ranges.length > 0;
            const name = formatDate(new Date(2024, 0, 1 + i), { weekday: "long" });
            return (
              <div key={day} className="bk-weekday">
                <label className="bk-weekday-name">
                  <input type="checkbox" checked={on} onChange={(e) => setDay(day, e.target.checked ? [[540, 1020]] : [])} /> {name}
                </label>
                <div className="bk-ranges">
                  {!on && <span className="muted small">{tr("pages.unavailable")}</span>}
                  {ranges.map((r, j) => (
                    <span key={j} className="bk-range">
                      <input
                        type="time"
                        step={900}
                        aria-label={tr("pages.from", { day: name })}
                        value={toTime(r[0])}
                        onChange={(e) => setDay(day, ranges.map((x, k) => (k === j ? [fromTime(e.target.value), x[1]] : x)))}
                      />
                      <span>–</span>
                      <input
                        type="time"
                        step={900}
                        aria-label={tr("pages.to", { day: name })}
                        value={r[1] >= 1440 ? "23:59" : toTime(r[1])}
                        onChange={(e) => setDay(day, ranges.map((x, k) => (k === j ? [x[0], e.target.value === "23:59" ? 1440 : fromTime(e.target.value)] : x)))}
                      />
                      <IconButton label={tr("pages.removeRange")} className="small" onClick={() => setDay(day, ranges.filter((_, k) => k !== j))}>
                        <X size={14} />
                      </IconButton>
                    </span>
                  ))}
                  {on && ranges.length < 8 && (
                    <IconButton
                      label={tr("pages.addRange")}
                      className="small"
                      onClick={() => {
                        const last = ranges[ranges.length - 1];
                        const s = Math.min(1380, last ? last[1] + 60 : 540);
                        setDay(day, [...ranges, [s, Math.min(1440, s + 120)]]);
                      }}
                    >
                      <Plus size={14} />
                    </IconButton>
                  )}
                </div>
              </div>
            );
          })}
        </fieldset>

        <div className="bk-grid2">
          <label className="field bk-num">
            <span>{tr("pages.fieldNotice")}</span>
            <span className="bk-num-in">
              <input
                type="number"
                min={0}
                max={720}
                value={Math.round((d.min_notice_min ?? 0) / 60)}
                onChange={(e) => set("min_notice_min", Math.max(0, Math.min(720, Number(e.target.value) || 0)) * 60)}
              />
              <span className="muted small">{tr("pages.hours")}</span>
            </span>
          </label>
          {num("max_days_ahead", tr("pages.fieldAhead"), 365, tr("pages.days"))}
          {num("buffer_before_min", tr("pages.fieldBefore"), 240, tr("pages.min"))}
          {num("buffer_after_min", tr("pages.fieldAfter"), 240, tr("pages.min"))}
          {num("max_per_day", tr("pages.fieldPerDay"), 50, tr("pages.perDayHint"))}
        </div>
        <label className="field">
          <span>{tr("pages.fieldLocation")}</span>
          <input value={d.location ?? ""} maxLength={300} placeholder={tr("pages.locationPlaceholder")} onChange={(e) => set("location", e.target.value)} />
        </label>
        <label className="ef-check inline">
          <input type="checkbox" checked={!!d.with_meet} onChange={(e) => set("with_meet", e.target.checked)} /> {tr("pages.withMeet")}
        </label>
        <label className="ef-check inline">
          <input type="checkbox" checked={!!d.active} onChange={(e) => set("active", e.target.checked)} /> {tr("pages.active")}
        </label>
      </div>
    </Dialog>
  );
}
