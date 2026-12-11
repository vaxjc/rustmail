// "Follow-ups" view: sent mail waiting for a reply that hasn't received one.
import { useCallback, useEffect, useRef, useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { Check, Reply, Search } from "lucide-react";
import { Avatar } from "../../../lib/ui";
import { useToast } from "../../../lib/toast";
import { useRealtime } from "../../../lib/realtime";
import { fullDate } from "../../../lib/format";
import { useCompose } from "../../Compose";
import { organize, type Followup } from "./organizeApi";
import { followupsChanged } from "./hooks";
import { PageHead, RowMenu, SkeletonRows } from "./AiUi";
import { useT } from "../ai.i18n";

/** Old route (/mail/seguimiento): redirected to /mail/ia/seguimiento. */
export const FOLLOWUP_VIEW = "seguimiento";

/** Time to "Undo" before really dismissing (there's no way to recover a dismissed one). */
const UNDO_MS = 5000;

export function FollowupList({ available, reason }: { available: boolean; reason?: string }) {
  const navigate = useNavigate();
  const toast = useToast();
  const t = useT();
  const { open: openCompose } = useCompose();
  const [items, setItems] = useState<Followup[] | null>(null);
  const [days, setDays] = useState(3);
  const [scanning, setScanning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Dismissals pending confirmation (can be undone for a few seconds).
  const pending = useRef(new Map<string, number>());

  const load = useCallback(() => {
    organize
      .followups()
      .then((r) => {
        setItems(r.followups.filter((f) => !pending.current.has(f.message_id)));
        setDays(r.days);
        setError(null);
      })
      .catch((e) => setError(e instanceof Error ? e.message : t("loadFailed")));
  }, [t]);
  useEffect(load, [load]);
  useRealtime("mail_changed", load);

  // When leaving the view, pending dismissals are confirmed.
  useEffect(() => {
    const map = pending.current;
    return () => {
      map.forEach((timer, id) => {
        window.clearTimeout(timer);
        void organize.dismissFollowup(id).then(followupsChanged, () => {});
      });
      map.clear();
    };
  }, []);

  const scan = async () => {
    setScanning(true);
    try {
      const r = await organize.scanFollowups();
      setItems(r.followups);
      followupsChanged();
      toast(
        !r.checked
          ? t("follow.noneToCheck")
          : r.found
            ? t("follow.found", { count: r.found, checked: r.checked })
            : t("follow.nothingNew", { checked: r.checked }),
      );
    } catch (e) {
      toast(e instanceof Error ? e.message : t("follow.scanFailed"));
    } finally {
      setScanning(false);
    }
  };

  const dismiss = (f: Followup) => {
    setItems((l) => l?.filter((x) => x.message_id !== f.message_id) ?? null);
    const commit = () => {
      pending.current.delete(f.message_id);
      organize
        .dismissFollowup(f.message_id)
        .then(followupsChanged)
        .catch(() => {
          toast(t("follow.dismissFailed"));
          load();
        });
    };
    pending.current.set(f.message_id, window.setTimeout(commit, UNDO_MS));
    toast(
      t("follow.dismissed"),
      {
        label: t("undo"),
        run: () => {
          const timer = pending.current.get(f.message_id);
          if (timer === undefined) return;
          window.clearTimeout(timer);
          pending.current.delete(f.message_id);
          setItems((l) => (l ? [...l, f].sort((a, b) => a.sent_at - b.sent_at) : [f]));
        },
      },
      { duration: UNDO_MS },
    );
  };

  const reply = (f: Followup) =>
    openCompose(
      {
        to: f.to,
        subject: f.subject ? (/^re:/i.test(f.subject) ? f.subject : `Re: ${f.subject}`) : "",
        replyToMessageId: f.message_id,
      },
      "reply",
    );

  const open = (f: Followup) => navigate(`/mail/sent/${encodeURIComponent(f.thread_id)}`);

  return (
    <div className="aio-page">
      <div className="aio-scroll">
        <PageHead
          title={t("follow.title")}
          subtitle={t.rich("follow.subtitle", { days: t("days", { count: days }), link: (c) => <Link to="/mail/settings/ia">{c}</Link> })}
          actions={
            <button type="button" className="btn outline small" disabled={!available || scanning} onClick={() => void scan()}>
              <Search size={15} className={scanning ? "aio-pulse" : undefined} aria-hidden="true" /> {scanning ? t("follow.searching") : t("follow.searchNow")}
            </button>
          }
        />
        {!available && reason && <div className="aio-callout warn">{reason}</div>}
        {error ? (
          <div className="aio-callout warn" role="alert">
            {error}{" "}
            <button type="button" className="btn text small" onClick={load}>
              {t("follow.retry")}
            </button>
          </div>
        ) : items === null ? (
          <div className="aio-panel">
            <SkeletonRows n={3} />
          </div>
        ) : items.length === 0 ? (
          <div className="aio-empty">
            <span className="aio-empty-icon" aria-hidden="true">
              <Check size={26} />
            </span>
            <strong>{t("follow.emptyTitle")}</strong>
            <span className="muted">{t("follow.emptyText")}</span>
          </div>
        ) : (
          <ul className="aio-panel aio-rows" aria-label={t("follow.listAria")}>
            {items.map((f) => {
              const who = f.to[0] || "?";
              const actions = [
                { label: t("follow.reply"), icon: <Reply size={16} />, run: () => reply(f) },
                { label: t("follow.dismiss"), icon: <Check size={16} />, run: () => dismiss(f) },
              ];
              return (
                <li key={f.message_id} className="aio-row" onClick={() => open(f)}>
                  <Avatar name={who} size={36} />
                  <div className="aio-row-main">
                    <span className="aio-row-top">
                      <span className="aio-row-name">{t("follow.to", { to: f.to.join(", ") })}</span>
                    </span>
                    <Link to={`/mail/sent/${encodeURIComponent(f.thread_id)}`} className="aio-row-title" onClick={(e) => e.stopPropagation()}>
                      {f.subject || t("noSubject")}
                    </Link>
                    {f.reason && <span className="aio-row-sub">{f.reason}</span>}
                    <span className="aio-wait" title={t("follow.sentOn", { date: fullDate(f.sent_at) })}>
                      {t("follow.noReplyFor", { days: t("days", { count: f.days }) })}
                    </span>
                  </div>
                  <div className="aio-row-actions" onClick={(e) => e.stopPropagation()}>
                    <button type="button" className="btn text small" onClick={() => reply(f)}>
                      <Reply size={15} aria-hidden="true" /> {t("follow.reply")}
                    </button>
                    <button type="button" className="btn text small aio-quiet" onClick={() => dismiss(f)}>
                      <Check size={15} aria-hidden="true" /> {t("follow.dismiss")}
                    </button>
                  </div>
                  <RowMenu label={t("follow.actionsFor", { subject: f.subject || t("follow.noSubject") })} actions={actions} />
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </div>
  );
}
