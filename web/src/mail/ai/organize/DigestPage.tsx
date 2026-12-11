// Vista «Resumen de hoy»: lo importante, lo pendiente de responder, las fechas límite y la agenda del día,
// en tarjetas. Se prepara con POST /digest/now (sin entregar) y se guarda en memoria durante la sesión.
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { Link, useNavigate } from "react-router-dom";
import { CalendarClock, CalendarDays, ChevronRight, Flag, Hourglass, Mail, Reply, RotateCw, Video } from "lucide-react";
import { Avatar } from "../../../lib/ui";
import { useToast } from "../../../lib/toast";
import { organize, type DigestData, type DigestItem } from "./organizeApi";
import { AI_BASE, PageHead, clock } from "./AiUi";

type Prepared = { content: string; data: DigestData | null; at: number };

/** Resumen ya preparado en esta pestaña (evita pedirlo al modelo cada vez que se entra). */
let cache: Prepared | null = null;
const FRESH_MS = 30 * 60 * 1000;

export function DigestPage({ enabled, reason }: { enabled: boolean; reason?: string }) {
  const toast = useToast();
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
      setError(e instanceof Error ? e.message : "No se pudo preparar el resumen");
    } finally {
      setLoading(false);
    }
  }, []);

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
      toast("Resumen enviado a tu bandeja de entrada");
    } catch (e) {
      toast(e instanceof Error ? e.message : "No se pudo enviar el resumen");
    } finally {
      setSending(false);
    }
  };

  const d = prep?.data;
  const greeting = (() => {
    const h = new Date().getHours();
    return h < 13 ? "Buenos días" : h < 20 ? "Buenas tardes" : "Buenas noches";
  })();
  const today = new Date().toLocaleDateString("es", { weekday: "long", day: "numeric", month: "long" });

  return (
    <div className="aio-page">
      <div className="aio-scroll">
        <PageHead
          title="Resumen de hoy"
          subtitle={
            <>
              {greeting}. Esto es lo que pasó en tu correo en las últimas 24 horas · <span className="aio-cap">{today}</span>
            </>
          }
          actions={
            enabled && (
              <>
                <span className="muted small aio-generated" aria-live="polite">
                  {loading ? "Preparando…" : prep ? `Generado a las ${clock(prep.at)}` : ""}
                </span>
                <button type="button" className="btn outline small" disabled={loading} onClick={() => void prepare()}>
                  <RotateCw size={15} className={loading ? "aio-spin" : undefined} aria-hidden="true" /> Actualizar
                </button>
                <button type="button" className="btn text small" disabled={sending || loading || !prep} onClick={() => void deliver()}>
                  <Mail size={15} aria-hidden="true" /> {sending ? "Enviando…" : "Enviarme por correo"}
                </button>
              </>
            )
          }
        />

        {!enabled ? (
          <div className="aio-callout">{reason || "El resumen diario no está disponible para tu cuenta. Puedes activarlo en Configuración → IA."}</div>
        ) : error && !prep ? (
          <div className="aio-callout warn" role="alert">
            {error}{" "}
            <button type="button" className="btn text small" onClick={() => void prepare()}>
              Reintentar
            </button>
          </div>
        ) : !prep ? (
          <DigestSkeleton />
        ) : (
          <>
            {error && <div className="aio-callout warn" role="alert">{error}</div>}
            {d && (
              <div className="aio-stats" aria-label="Cifras del día">
                <Stat n={d.received} label={d.received === 1 ? "correo recibido" : "correos recibidos"} />
                <Stat n={d.important.length} label={d.important.length === 1 ? "importante" : "importantes"} tone="alta" />
                <Stat n={d.needs_reply.length} label="por responder" tone="reply" />
                <Stat n={d.events.length} label={d.events.length === 1 ? "evento hoy" : "eventos hoy"} tone="cal" />
              </div>
            )}
            {prep.content && <Narrative text={prep.content} />}
            {d && (
              <div className={`aio-cards${loading ? " aio-dim" : ""}`}>
                <Card icon={<Flag size={16} />} tone="alta" title="Importante" empty="Nada marcado como importante.">
                  {d.important.map((it) => <MailItem key={`i${it.thread_id}`} it={it} />)}
                </Card>
                <Card icon={<Reply size={16} />} tone="reply" title="Requiere respuesta" empty="No tienes nada pendiente de responder.">
                  {d.needs_reply.map((it) => <MailItem key={`r${it.thread_id}`} it={it} />)}
                </Card>
                <Card icon={<CalendarClock size={16} />} tone="due" title="Fechas límite" empty="Sin fechas límite esta semana.">
                  {d.deadlines.map((it) => <MailItem key={`d${it.thread_id}${it.deadline}`} it={it} deadline />)}
                </Card>
                <Card icon={<CalendarDays size={16} />} tone="cal" title="Agenda de hoy" empty="No tienes eventos hoy." more={<Link to="/calendar">Abrir Calendario</Link>}>
                  {d.events.map((ev, i) => (
                    <Link key={`e${i}`} to="/calendar" className="aio-item">
                      <span className="aio-time">
                        {ev.start}
                        {ev.end && <small>{ev.end}</small>}
                      </span>
                      <span className="aio-item-main">
                        <span className="aio-item-title">{ev.title || "(sin título)"}</span>
                        {(ev.location || ev.meet) && (
                          <span className="aio-item-sub">
                            {ev.meet && <Video size={13} aria-label="Con videollamada" />} {ev.location}
                          </span>
                        )}
                      </span>
                    </Link>
                  ))}
                </Card>
                {d.followups.length > 0 && (
                  <Card icon={<Hourglass size={16} />} tone="follow" title="Seguimientos" wide more={<Link to={`${AI_BASE}/seguimiento`}>Ver todos</Link>}>
                    {d.followups.slice(0, 5).map((f) => (
                      <Link key={f.message_id} to={`/mail/sent/${encodeURIComponent(f.thread_id)}`} className="aio-item">
                        <Avatar name={f.to[0] || "?"} size={28} />
                        <span className="aio-item-main">
                          <span className="aio-item-title">{f.subject || "(sin asunto)"}</span>
                          <span className="aio-item-sub">
                            Para {f.to.join(", ")} · sin respuesta desde hace {f.days === 1 ? "1 día" : `${f.days} días`}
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
              {hour !== null ? `El resumen diario por correo llega a las ${String(hour).padStart(2, "0")}:00. ` : ""}
              Puedes cambiarlo en <Link to="/mail/settings/ia">Configuración → IA</Link>.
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
  const [open, setOpen] = useState(false);
  const long = text.length > 360 || text.split("\n").length > 6;
  return (
    <section className="aio-narrative">
      <div className={`aio-narrative-text${long && !open ? " clamp" : ""}`}>{text}</div>
      {long && (
        <button type="button" className="btn text small" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          {open ? "Ver menos" : "Leer el resumen completo"}
        </button>
      )}
    </section>
  );
}

/** Elementos visibles por tarjeta antes de «Mostrar todos». */
const PER_CARD = 5;

function Card({ icon, title, tone, empty, more, wide, children }: { icon: ReactNode; title: string; tone: string; empty?: string; more?: ReactNode; wide?: boolean; children: ReactNode[] }) {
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
              {all ? "Mostrar menos" : `Mostrar todos (${n})`}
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
  const who = it.from || "";
  return (
    <button type="button" className="aio-item" onClick={() => navigate(`/mail/all/${encodeURIComponent(it.thread_id)}`)}>
      {deadline ? <DueDate day={it.deadline} /> : <Avatar name={who || "?"} size={28} />}
      <span className="aio-item-main">
        <span className="aio-item-title">
          {who && <b>{who}</b>}
          {who && " · "}
          {it.subject || "(sin asunto)"}
        </span>
        {it.summary && <span className="aio-item-sub">{it.summary}</span>}
      </span>
      <ChevronRight size={16} className="aio-item-go" aria-hidden="true" />
    </button>
  );
}

function DueDate({ day }: { day?: string }) {
  const d = day ? new Date(`${day}T12:00:00`) : null;
  if (!d || Number.isNaN(d.getTime())) return <span className="aio-due">—</span>;
  const diff = Math.round((d.getTime() - new Date().setHours(12, 0, 0, 0)) / 86400000);
  return (
    <span className={`aio-due${diff <= 1 ? " soon" : ""}`} title={diff === 0 ? "Hoy" : diff === 1 ? "Mañana" : undefined}>
      <small>{d.toLocaleDateString("es", { month: "short" }).replace(".", "")}</small>
      {d.getDate()}
    </span>
  );
}

function DigestSkeleton() {
  return (
    <div aria-busy="true" aria-label="Preparando el resumen">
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
