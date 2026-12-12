// A booking from the link in its confirmation (/book/manage/:token): see it, join the call, cancel it.
import { useEffect, useState } from "react";
import { Link, useParams } from "react-router-dom";
import { CalendarCheck, CalendarX2, Video } from "lucide-react";
import { api } from "../api";
import { Spinner } from "../lib/ui";
import { Notice, PublicLayout, whenText } from "./PublicLayout";
import { useT } from "./i18n";

type Data = Awaited<ReturnType<typeof api.publicBooking>>;

export function ManageBooking() {
  const { token = "" } = useParams();
  const tr = useT();
  const [data, setData] = useState<Data | null>(null);
  const [missing, setMissing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = () =>
    api
      .publicBooking(token)
      .then(setData)
      .catch(() => setMissing(true));
  useEffect(() => void load(), [token]); // eslint-disable-line react-hooks/exhaustive-deps

  if (missing)
    return (
      <PublicLayout>
        <Notice icon={<CalendarX2 size={28} />} title={tr("manage.missing")} text={tr("manage.missingText")} />
      </PublicLayout>
    );
  if (!data)
    return (
      <PublicLayout>
        <Spinner />
      </PublicLayout>
    );

  const b = data.booking;
  const cancelled = b.status === "cancelled";
  const past = b.end_at * 1000 < Date.now();
  const again = data.page?.active ? `/book/${data.page.slug}` : null;

  const cancel = async () => {
    if (!confirm(tr("manage.confirm"))) return;
    setBusy(true);
    setError(null);
    try {
      await api.cancelBooking(token);
      await load();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <PublicLayout>
      <Notice
        icon={cancelled ? <CalendarX2 size={28} /> : <CalendarCheck size={28} />}
        title={cancelled ? tr("manage.cancelled") : past ? tr("manage.past") : tr("manage.confirmed")}
      >
        <p className="bk-when">{whenText(b.start_at, b.end_at)}</p>
        {data.page && <p className="muted small">{tr("book.withOwner", { title: data.page.title, name: data.owner ?? "" })}</p>}
        {data.page?.location && <p className="small">{data.page.location}</p>}
        {error && (
          <p className="form-error" role="alert">
            {error}
          </p>
        )}
        <div className="bk-actions">
          {!cancelled && !past && data.meet_url && (
            <a className="btn primary" href={new URL(data.meet_url).pathname}>
              <Video size={16} /> {tr("book.callLink")}
            </a>
          )}
          {!cancelled && !past && (
            <button type="button" className="btn outline danger" disabled={busy} onClick={() => void cancel()}>
              {tr("manage.cancel")}
            </button>
          )}
          {(cancelled || past) && again && (
            <Link className="btn primary" to={again}>
              {tr("manage.again")}
            </Link>
          )}
        </div>
        {!cancelled && !past && again && (
          <p className="muted small">
            {tr("manage.reschedule")} <Link to={again}>{tr("manage.again")}</Link>
          </p>
        )}
      </Notice>
    </PublicLayout>
  );
}
