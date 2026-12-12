// Answer to an invitation from the link in its email (/rsvp/:token), for guests without an account.
// The link in the email only opens this page: the answer is given with a click here, never by just
// opening it (mail scanners follow links).
import { useEffect, useState } from "react";
import { useParams, useSearchParams } from "react-router-dom";
import { CalendarCheck, CalendarX2, MapPin, Video } from "lucide-react";
import { api, type AttendeeStatus, type Invitation } from "../api";
import { Spinner } from "../lib/ui";
import { Notice, PublicLayout, whenText } from "./PublicLayout";
import { useT } from "./i18n";

type Answer = Exclude<AttendeeStatus, "needs_action">;
const ANSWERS = [
  ["accepted", "rsvp.yes"],
  ["tentative", "rsvp.maybe"],
  ["declined", "rsvp.no"],
] as const;

export function RsvpPage() {
  const { token = "" } = useParams();
  const [params] = useSearchParams();
  const tr = useT();
  const [inv, setInv] = useState<Invitation | null>(null);
  const [meet, setMeet] = useState<string | null>(null);
  const [missing, setMissing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const suggested = ANSWERS.find(([a]) => a === params.get("r"))?.[0] ?? null;

  useEffect(() => {
    api
      .invitation(token)
      .then((r) => {
        setInv(r.invitation);
        setMeet(r.meet_url ? new URL(r.meet_url).pathname : null);
      })
      .catch(() => setMissing(true));
  }, [token]);

  if (missing)
    return (
      <PublicLayout>
        <Notice icon={<CalendarX2 size={28} />} title={tr("rsvp.missing")} text={tr("rsvp.missingText")} />
      </PublicLayout>
    );
  if (!inv)
    return (
      <PublicLayout>
        <Spinner />
      </PublicLayout>
    );

  const answer = async (s: Answer) => {
    setBusy(true);
    setError(null);
    try {
      const r = await api.answerInvitation(token, s);
      setInv(r.invitation);
      setSaved(true);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <PublicLayout>
      <Notice icon={<CalendarCheck size={28} />} title={inv.title}>
        <p className="bk-when">{whenText(inv.start_at, inv.end_at, inv.all_day)}</p>
        <p className="muted small">{tr("rsvp.from", { name: inv.organizer, email: inv.email })}</p>
        {inv.location && (
          <p className="small bk-inline">
            <MapPin size={14} /> {inv.location}
          </p>
        )}
        {inv.description && <p className="bk-desc">{inv.description}</p>}
        <h2 className="bk-question">{tr("rsvp.question")}</h2>
        <div className="bk-answers" role="group" aria-label={tr("rsvp.question")}>
          {ANSWERS.map(([s, key]) => (
            <button
              key={s}
              type="button"
              disabled={busy}
              aria-pressed={inv.status === s}
              className={`btn ${inv.status === s ? "primary" : suggested === s && inv.status === "needs_action" ? "primary" : "outline"}`}
              onClick={() => void answer(s)}
            >
              {tr(key)}
            </button>
          ))}
        </div>
        <p className="muted small" aria-live="polite">
          {saved ? tr("rsvp.saved") : inv.status !== "needs_action" ? tr("rsvp.current", { answer: tr(ANSWERS.find(([a]) => a === inv.status)?.[1] ?? "rsvp.yes") }) : ""}
        </p>
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        {meet && (
          <div className="bk-actions">
            <a className="btn outline" href={meet}>
              <Video size={16} /> {tr("book.callLink")}
            </a>
          </div>
        )}
      </Notice>
    </PublicLayout>
  );
}
