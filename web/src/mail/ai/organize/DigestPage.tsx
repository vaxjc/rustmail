// "Today's summary" view: what's important, what's awaiting a reply, deadlines and the day's agenda,
// in cards. Prepared with POST /digest/now (without delivering) and kept in memory during the session.
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { Link, useNavigate } from "react-router-dom";
import { CalendarClock, CalendarDays, ChevronRight, Flag, Hourglass, Mail, Reply, RotateCw, Video } from "lucide-react";
import { Avatar } from "../../../lib/ui";
import { useToast } from "../../../lib/toast";
import { organize, type DigestData, type DigestItem } from "./organizeApi";
import { AI_BASE, PageHead, clock } from "./AiUi";
import { formatDate } from "../../../lib/i18n";
import { useT } from "../ai.i18n";

type Prepared = { content: string; data: DigestData | null; at: number };

/** Summary already prepared in this tab (avoids asking the model every time the view is opened). */
let cache: Prepared | null = null;
const FRESH_MS = 30 * 60 * 1000;

export function DigestPage({ enabled, reason }: { enabled: boolean; reason?: string }) {
  const toast = useToast();
  const t = useT();
  const [prep, setPrep] = useState<Prepared | null>(cache);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const [hour, setHour] = useState<number | null>(null);

  const prepare = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const r = await organize.digestNow(false);
      cache = { content: r.content, data: r.data ?? null, at: Date.now() };
      setPrep(cache);
    } catch (e) {
      setError(e instanceof Error ? e.message : t("digest.prepareFailed"));
    } finally {
      setLoading(false);
    }
  }, [t]);

  useEffect(() => {
    organize
      .digest()
      .then((r) => setHour(r.hour))
      .catch(() => {});
    if (enabled && (!cache || Date.now() - cache.at > FRESH_MS)) void prepare();
  }, [enabled, prepare]);

  const deliver = async () => {
    setSending(true);
    try {
      await organize.digestNow(true);
      toast(t("digest.sent"));
    } catch (e) {
      toast(e instanceof Error ? e.message : t("digest.sendFailed"));
    } finally {
      setSending(false);
    }
  };

  const d = prep?.data;
  const greeting = (() => {
    const h = new Date().getHours();
    return h < 13 ? t("digest.morning") : h < 20 ? t("digest.afternoon") : t("digest.evening");
  })();
  const today = formatDate(new Date(), { weekday: "long", day: "numeric", month: "long" });

  return (
    <div className="aio-page">
      <div className="aio-scroll">
        <PageHead
          title={t("digest.title")}
          subtitle={t.rich("digest.subtitle", { greeting, today, cap: (c) => <span className="aio-cap">{c}</span> })}
          actions={
            enabled && (
              <>
                <span className="muted small aio-generated" aria-live="polite">
                  {loading ? t("digest.preparing") : prep ? t("digest.generatedAt", { time: clock(prep.at) }) : ""}
                </span>
                <button type="button" className="btn outline small" disabled={loading} onClick={() => void prepare()}>
                  <RotateCw size={15} className={loading ? "aio-spin" : undefined} aria-hidden="true" /> {t("digest.update")}
                </button>
                <button type="button" className="btn text small" disabled={sending || loading || !prep} onClick={() => void deliver()}>
                  <Mail size={15} aria-hidden="true" /> {sending ? t("digest.sending") : t("digest.email")}
                </button>
              </>
            )
          }
        />

        {!enabled ? (
          <div className="aio-callout">{reason || t("digest.unavailable")}</div>
        ) : error && !prep ? (
          <div className="aio-callout warn" role="alert">
            {error}{" "}
            <button type="button" className="btn text small" onClick={() => void prepare()}>
              {t("digest.retry")}
            </button>
          </div>
        ) : !prep ? (
          <DigestSkeleton />
        ) : (
          <>
            {error && <div className="aio-callout warn" role="alert">{error}</div>}
            {d && (
              <div className="aio-stats" aria-label={t("digest.stats")}>
                <Stat n={d.received} label={t("digest.received", { count: d.received })} />
                <Stat n={d.important.length} label={t("digest.important", { count: d.important.length })} tone="alta" />
                <Stat n={d.needs_reply.length} label={t("digest.toReply")} tone="reply" />
                <Stat n={d.events.length} label={t("digest.events", { count: d.events.length })} tone="cal" />
              </div>
            )}
            {prep.content && <Narrative text={prep.content} />}
            {d && (
              <div className={`aio-cards${loading ? " aio-dim" : ""}`}>
                <Card icon={<Flag size={16} />} tone="alta" title={t("digest.cardImportant")} empty={t("digest.cardImportantEmpty")}>
                  {d.important.map((it) => <MailItem key={`i${it.thread_id}`} it={it} />)}
                </Card>
                <Card icon={<Reply size={16} />} tone="reply" title={t("digest.cardReply")} empty={t("digest.cardReplyEmpty")}>
                  {d.needs_reply.map((it) => <MailItem key={`r${it.thread_id}`} it={it} />)}
                </Card>
                <Card icon={<CalendarClock size={16} />} tone="due" title={t("digest.cardDeadlines")} empty={t("digest.cardDeadlinesEmpty")}>
                  {d.deadlines.map((it) => <MailItem key={`d${it.thread_id}${it.deadline}`} it={it} deadline />)}
                </Card>
                <Card icon={<CalendarDays size={16} />} tone="cal" title={t("digest.cardAgenda")} empty={t("digest.cardAgendaEmpty")} more={<Link to="/calendar">{t("digest.openCalendar")}</Link>}>
                  {d.events.map((ev, i) => (
                    <Link key={`e${i}`} to="/calendar" className="aio-item">
                      <span className="aio-time">
                        {ev.start}
                        {ev.end && <small>{ev.end}</small>}
                      </span>
                      <span className="aio-item-main">
                        <span className="aio-item-title">{ev.title || t("digest.noTitle")}</span>
                        {(ev.location || ev.meet) && (
                          <span className="aio-item-sub">
                            {ev.meet && <Video size={13} aria-label={t("digest.withVideo")} />} {ev.location}
                          </span>
                        )}
                      </span>
                    </Link>
                  ))}
                </Card>
                {d.followups.length > 0 && (
                  <Card icon={<Hourglass size={16} />} tone="follow" title={t("digest.cardFollowups")} wide more={<Link to={`${AI_BASE}/seguimiento`}>{t("digest.viewAll")}</Link>}>
                    {d.followups.slice(0, 5).map((f) => (
                      <Link key={f.message_id} to={`/mail/sent/${encodeURIComponent(f.thread_id)}`} className="aio-item">
                        <Avatar name={f.to[0] || "?"} size={28} />
                        <span className="aio-item-main">
                          <span className="aio-item-title">{f.subject || t("noSubject")}</span>
                          <span className="aio-item-sub">
                            {t("digest.followupSub", { to: f.to.join(", "), days: t("days", { count: f.days }) })}
                          </span>
                        </span>
                        <ChevronRight size={16} className="aio-item-go" aria-hidden="true" />
                      </Link>
                    ))}
                  </Card>
                )}
              </div>
            )}
            <p className="muted small aio-foot">
              {hour !== null ? t("digest.footHour", { hour: String(hour).padStart(2, "0") }) : ""}
              {t.rich("digest.footChange", { link: (c) => <Link to="/mail/settings/ia">{c}</Link> })}
            </p>
          </>
        )}
      </div>
    </div>
  );
}

function Stat({ n, label, tone }: { n: number; label: string; tone?: string }) {
  return (
    <div className={`aio-stat${tone ? ` aio-tone-${tone}` : ""}`}>
      <strong>{n}</strong>
      <span>{label}</span>
    </div>
  );
}

function Narrative({ text }: { text: string }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const long = text.length > 360 || text.split("\n").length > 6;
  return (
    <section className="aio-narrative">
      <div className={`aio-narrative-text${long && !open ? " clamp" : ""}`}>{text}</div>
      {long && (
        <button type="button" className="btn text small" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          {open ? t("digest.less") : t("digest.readFull")}
        </button>
      )}
    </section>
  );
}

/** Items visible per card before "Show all". */
const PER_CARD = 5;

function Card({ icon, title, tone, empty, more, wide, children }: { icon: ReactNode; title: string; tone: string; empty?: string; more?: ReactNode; wide?: boolean; children: ReactNode[] }) {
  const t = useT();
  const [all, setAll] = useState(false);
  const n = children.length;
  const shown = all ? children : children.slice(0, PER_CARD);
  return (
    <section className={`aio-card aio-tone-${tone}${wide ? " wide" : ""}`} aria-label={title}>
      <header className="aio-card-head">
        <span className="aio-card-icon" aria-hidden="true">{icon}</span>
        <h2>{title}</h2>
        {n > 0 && <span className="aio-card-count">{n}</span>}
        {more && <span className="aio-card-more">{more}</span>}
      </header>
      {n > 0 ? (
        <div className="aio-card-body">
          {shown}
          {n > PER_CARD && (
            <button type="button" className="btn text small aio-card-all" aria-expanded={all} onClick={() => setAll((a) => !a)}>
              {all ? t("digest.showLess") : t("digest.showAll", { count: n })}
            </button>
          )}
        </div>
      ) : (
        <p className="aio-card-empty">{empty}</p>
      )}
    </section>
  );
}

function MailItem({ it, deadline }: { it: DigestItem; deadline?: boolean }) {
  const navigate = useNavigate();
  const t = useT();
  const who = it.from || "";
  return (
    <button type="button" className="aio-item" onClick={() => navigate(`/mail/all/${encodeURIComponent(it.thread_id)}`)}>
      {deadline ? <DueDate day={it.deadline} /> : <Avatar name={who || "?"} size={28} />}
      <span className="aio-item-main">
        <span className="aio-item-title">
          {who && <b>{who}</b>}
          {who && " · "}
          {it.subject || t("noSubject")}
        </span>
        {it.summary && <span className="aio-item-sub">{it.summary}</span>}
      </span>
      <ChevronRight size={16} className="aio-item-go" aria-hidden="true" />
    </button>
  );
}

function DueDate({ day }: { day?: string }) {
  const t = useT();
  const d = day ? new Date(`${day}T12:00:00`) : null;
  if (!d || Number.isNaN(d.getTime())) return <span className="aio-due">—</span>;
  const diff = Math.round((d.getTime() - new Date().setHours(12, 0, 0, 0)) / 86400000);
  return (
    <span className={`aio-due${diff <= 1 ? " soon" : ""}`} title={diff === 0 ? t("digest.today") : diff === 1 ? t("digest.tomorrow") : undefined}>
      <small>{formatDate(d, { month: "short" }).replace(".", "")}</small>
      {d.getDate()}
    </span>
  );
}

function DigestSkeleton() {
  const t = useT();
  return (
    <div aria-busy="true" aria-label={t("digest.preparingAria")}>
      <div className="aio-stats">
        {[0, 1, 2, 3].map((i) => (
          <div key={i} className="aio-stat">
            <span className="aio-skel aio-skel-line" style={{ width: 32, height: 22 }} />
            <span className="aio-skel aio-skel-line short" style={{ width: "70%" }} />
          </div>
        ))}
      </div>
      <div className="aio-narrative">
        <span className="aio-skel aio-skel-line" style={{ width: "92%" }} />
        <span className="aio-skel aio-skel-line" style={{ width: "80%" }} />
        <span className="aio-skel aio-skel-line short" style={{ width: "55%" }} />
      </div>
      <div className="aio-cards">
        {[0, 1, 2, 3].map((i) => (
          <section key={i} className="aio-card">
            <span className="aio-skel aio-skel-line" style={{ width: "40%", height: 14 }} />
            {[0, 1].map((j) => (
              <div key={j} className="aio-skel-row">
                <span className="aio-skel aio-skel-avatar" />
                <span className="aio-skel-lines">
                  <span className="aio-skel aio-skel-line" style={{ width: "75%" }} />
                  <span className="aio-skel aio-skel-line short" style={{ width: "50%" }} />
                </span>
              </div>
            ))}
          </section>
        ))}
      </div>
    </div>
  );
}
