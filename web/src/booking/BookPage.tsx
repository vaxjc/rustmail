// Public booking page (/book/:slug): whoever has the link picks a free time and books it, with no
// account. Times are shown in the visitor's time zone.
import { useEffect, useMemo, useState } from "react";
import { useParams } from "react-router-dom";
import { CalendarCheck, CalendarX2, ChevronLeft, ChevronRight, Clock, Globe, MapPin, Video } from "lucide-react";
import { api, ApiError, type PublicBookingPage } from "../api";
import { useT as useMoreT } from "../calendar/more.i18n";
import { Avatar, IconButton, Spinner } from "../lib/ui";
import { formatDate, formatTime } from "../lib/i18n";
import { Notice, PublicLayout, localZone, whenText } from "./PublicLayout";
import { useT } from "./i18n";

const dayKey = (d: Date) => `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;
const startOfMonth = (d: Date) => new Date(d.getFullYear(), d.getMonth(), 1);

export function BookPage() {
  const { slug = "" } = useParams();
  const tr = useT();
  const trm = useMoreT();
  const [page, setPage] = useState<PublicBookingPage | null>(null);
  const [missing, setMissing] = useState(false);
  const [month, setMonth] = useState(() => startOfMonth(new Date()));
  const [slots, setSlots] = useState<number[] | null>(null);
  const [day, setDay] = useState<string | null>(null);
  const [chosen, setChosen] = useState<number | null>(null);
  const [done, setDone] = useState<{ start: number; manage: string; meet: string | null; email: string } | null>(null);
  const [reload, setReload] = useState(0);

  useEffect(() => {
    api
      .publicBookingPage(slug)
      .then((r) => setPage(r.page))
      .catch(() => setMissing(true));
  }, [slug]);

  // Free starts of the month shown (from now on).
  useEffect(() => {
    if (!page) return;
    let live = true;
    setSlots(null);
    const from = Math.max(Math.floor(month.getTime() / 1000), Math.floor(Date.now() / 1000));
    const to = Math.floor(new Date(month.getFullYear(), month.getMonth() + 1, 1).getTime() / 1000);
    if (to <= from) {
      setSlots([]);
      return;
    }
    api
      .publicSlots(slug, from, to)
      .then((r) => live && setSlots(r.slots))
      .catch(() => live && setSlots([]));
    return () => {
      live = false;
    };
  }, [page, slug, month, reload]);

  const byDay = useMemo(() => {
    const m = new Map<string, number[]>();
    for (const s of slots ?? []) {
      const k = dayKey(new Date(s * 1000));
      m.set(k, [...(m.get(k) ?? []), s]);
    }
    return m;
  }, [slots]);

  // The first day with free times is chosen by itself.
  useEffect(() => {
    if (slots && (!day || !byDay.has(day))) setDay(slots.length ? dayKey(new Date(slots[0] * 1000)) : null);
  }, [slots, byDay, day]);

  if (missing)
    return (
      <PublicLayout>
        <Notice icon={<CalendarX2 size={28} />} title={tr("book.missing")} text={tr("book.missingText")} />
      </PublicLayout>
    );
  if (!page)
    return (
      <PublicLayout>
        <Spinner />
      </PublicLayout>
    );

  if (done)
    return (
      <PublicLayout>
        <Notice icon={<CalendarCheck size={28} />} title={tr("book.confirmed")} text={tr("book.confirmedText", { email: done.email })}>
          <p className="bk-when">{whenText(done.start, done.start + page.duration_min * 60)}</p>
          <p className="muted small">{tr("book.withOwner", { title: page.title, name: page.owner.name })}</p>
          <div className="bk-actions">
            {done.meet && (
              <a className="btn primary" href={done.meet}>
                <Video size={16} /> {tr("book.callLink")}
              </a>
            )}
            <a className="btn outline" href={done.manage}>
              {tr("book.manage")}
            </a>
          </div>
        </Notice>
      </PublicLayout>
    );

  const first = startOfMonth(new Date());
  const last = startOfMonth(new Date(Date.now() + page.max_days_ahead * 86400000));
  const daySlots = day ? (byDay.get(day) ?? []) : [];

  return (
    <PublicLayout wide>
      <section className="bk-card bk-book">
        <aside className="bk-info">
          <div className="bk-owner">
            <Avatar name={page.owner.name} src={page.owner.avatar_url} size={44} />
            <span className="muted">
              {page.team?.length ? trm("book.team", { names: [page.owner.name, ...page.team].join(", ") }) : page.owner.name}
            </span>
          </div>
          <h1>{page.title}</h1>
          <ul className="bk-facts">
            <li>
              <Clock size={16} /> {tr("book.minutes", { count: page.duration_min })}
            </li>
            {page.with_meet && (
              <li>
                <Video size={16} /> {tr("book.videoCall")}
              </li>
            )}
            {page.location && (
              <li>
                <MapPin size={16} /> {page.location}
              </li>
            )}
            <li>
              <Globe size={16} /> {tr("book.zone", { zone: localZone() })}
            </li>
          </ul>
          {page.description && <p className="bk-desc">{page.description}</p>}
        </aside>
        {chosen ? (
          <BookForm
            slug={slug}
            start={chosen}
            minutes={page.duration_min}
            onBack={() => setChosen(null)}
            onTaken={() => {
              setChosen(null);
              setReload((n) => n + 1);
            }}
            onDone={setDone}
          />
        ) : (
          <div className="bk-pick">
            <div className="bk-month-head">
              <IconButton label={tr("book.prevMonth")} disabled={month <= first} onClick={() => setMonth((m) => new Date(m.getFullYear(), m.getMonth() - 1, 1))}>
                <ChevronLeft size={18} />
              </IconButton>
              <strong>{formatDate(month, { month: "long", year: "numeric" })}</strong>
              <IconButton label={tr("book.nextMonth")} disabled={month >= last} onClick={() => setMonth((m) => new Date(m.getFullYear(), m.getMonth() + 1, 1))}>
                <ChevronRight size={18} />
              </IconButton>
            </div>
            <MonthDays month={month} byDay={byDay} day={day} onDay={setDay} loading={!slots} />
            <div className="bk-slots" aria-live="polite">
              {!slots ? null : daySlots.length === 0 ? (
                <p className="muted small">{slots.length ? tr("book.pickDay") : tr("book.noneThisMonth")}</p>
              ) : (
                <>
                  <h2 className="bk-slots-title">{formatDate(new Date(daySlots[0] * 1000), { weekday: "long", day: "numeric", month: "long" })}</h2>
                  <div className="bk-slot-list">
                    {daySlots.map((s) => (
                      <button key={s} type="button" className="bk-slot" onClick={() => setChosen(s)}>
                        {formatTime(new Date(s * 1000))}
                      </button>
                    ))}
                  </div>
                </>
              )}
            </div>
          </div>
        )}
      </section>
    </PublicLayout>
  );
}

function MonthDays({ month, byDay, day, onDay, loading }: { month: Date; byDay: Map<string, number[]>; day: string | null; onDay: (k: string) => void; loading: boolean }) {
  const tr = useT();
  // Weeks start on Monday.
  const lead = (month.getDay() + 6) % 7;
  const count = new Date(month.getFullYear(), month.getMonth() + 1, 0).getDate();
  const names = Array.from({ length: 7 }, (_, i) => formatDate(new Date(2024, 0, 1 + i), { weekday: "narrow" }));
  return (
    <div className={`bk-days${loading ? " loading" : ""}`} role="grid" aria-label={tr("book.days")}>
      {names.map((n, i) => (
        <span key={`h${i}`} className="bk-dow" aria-hidden="true">
          {n}
        </span>
      ))}
      {Array.from({ length: lead }, (_, i) => (
        <span key={`e${i}`} />
      ))}
      {Array.from({ length: count }, (_, i) => {
        const d = new Date(month.getFullYear(), month.getMonth(), i + 1);
        const k = dayKey(d);
        const free = byDay.has(k);
        return (
          <button
            key={k}
            type="button"
            className={`bk-day${free ? " free" : ""}${day === k ? " on" : ""}`}
            disabled={!free}
            aria-pressed={day === k}
            aria-label={formatDate(d, { weekday: "long", day: "numeric", month: "long" })}
            onClick={() => onDay(k)}
          >
            {i + 1}
          </button>
        );
      })}
    </div>
  );
}

function BookForm({
  slug,
  start,
  minutes,
  onBack,
  onTaken,
  onDone,
}: {
  slug: string;
  start: number;
  minutes: number;
  onBack: () => void;
  onTaken: () => void;
  onDone: (d: { start: number; manage: string; meet: string | null; email: string }) => void;
}) {
  const tr = useT();
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [notes, setNotes] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [taken, setTaken] = useState(false);

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const r = await api.book(slug, { start, name, email, notes });
      // The link to manage it is the page's own, whatever address the server was given.
      onDone({ start, manage: `${location.origin}/book/manage/${r.token}`, meet: r.meet_url ? `${location.origin}${new URL(r.meet_url).pathname}` : null, email });
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) setTaken(true);
      else setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  if (taken)
    return (
      <div className="bk-form">
        <p role="alert">{tr("book.taken")}</p>
        <button type="button" className="btn primary" onClick={onTaken}>
          {tr("book.otherTime")}
        </button>
      </div>
    );

  return (
    <form className="bk-form" onSubmit={(e) => void submit(e)}>
      <button type="button" className="btn text small bk-back" onClick={onBack}>
        <ChevronLeft size={16} /> {tr("book.back")}
      </button>
      <p className="bk-when">{whenText(start, start + minutes * 60)}</p>
      <label className="field">
        <span>{tr("book.name")}</span>
        <input required maxLength={120} autoComplete="name" value={name} onChange={(e) => setName(e.target.value)} autoFocus />
      </label>
      <label className="field">
        <span>{tr("book.email")}</span>
        <input required type="email" maxLength={254} autoComplete="email" value={email} onChange={(e) => setEmail(e.target.value)} />
      </label>
      <label className="field">
        <span>{tr("book.notes")}</span>
        <textarea rows={3} maxLength={2000} value={notes} onChange={(e) => setNotes(e.target.value)} placeholder={tr("book.notesPlaceholder")} />
      </label>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <button type="submit" className="btn primary bk-wide" disabled={busy || !name.trim() || !email.trim()}>
        {busy ? tr("book.booking") : tr("book.confirm")}
      </button>
      <p className="muted small">{tr("book.privacy")}</p>
    </form>
  );
}
