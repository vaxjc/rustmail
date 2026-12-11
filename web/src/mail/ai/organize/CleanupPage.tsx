// "Cleanup" view: newsletter and bulk mail senders piling up in Inbox, with archive all,
// create filter (per row or in bulk) and "Undo".
import { useCallback, useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";
import { Archive, Check, Filter, RotateCw, Search } from "lucide-react";
import { api } from "../../../api";
import { Avatar } from "../../../lib/ui";
import { useToast } from "../../../lib/toast";
import { useRealtime } from "../../../lib/realtime";
import { listDate } from "../../../lib/format";
import { organize, type CleanupSender } from "./organizeApi";
import { PageHead, RowMenu, SkeletonRows } from "./AiUi";
import { useT } from "../ai.i18n";

/** A sender's Inbox conversations (so it can be undone). At most 500. */
async function inboxThreadsFrom(address: string): Promise<string[]> {
  const ids: string[] = [];
  let cursor: number | null = null;
  for (let page = 0; page < 5; page++) {
    const r = await api.threads({ folder: "inbox", q: `from:${address}`, cursor, limit: 100 });
    ids.push(...r.threads.map((th) => th.id));
    if (r.next_cursor === null) break;
    cursor = r.next_cursor;
  }
  return ids;
}

export function CleanupPage({ onChanged }: { onChanged: () => void }) {
  const toast = useToast();
  const t = useT();
  const navigate = useNavigate();
  const [senders, setSenders] = useState<CleanupSender[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<Set<string>>(new Set());
  const [selected, setSelected] = useState<Set<string>>(new Set());

  const load = useCallback(
    () =>
      organize
        .cleanup()
        .then((r) => {
          setSenders(r.senders);
          setError(null);
          setSelected((s) => new Set([...s].filter((a) => r.senders.some((x) => x.address === a))));
        })
        .catch((e) => setError(e instanceof Error ? e.message : t("loadFailed"))),
    [t],
  );
  useEffect(() => {
    void load();
  }, [load]);
  useRealtime("mail_changed", () => void load());

  const max = useMemo(() => Math.max(1, ...(senders ?? []).map((s) => s.count)), [senders]);
  const total = (senders ?? []).reduce((a, s) => a + s.count, 0);
  const unread = (senders ?? []).reduce((a, s) => a + s.unread, 0);

  const markBusy = (addrs: string[], on: boolean) =>
    setBusy((b) => {
      const n = new Set(b);
      addrs.forEach((a) => (on ? n.add(a) : n.delete(a)));
      return n;
    });
  const hide = (addrs: string[]) => {
    setSenders((l) => l?.filter((s) => !addrs.includes(s.address)) ?? null);
    setSelected((s) => new Set([...s].filter((a) => !addrs.includes(a))));
  };

  const restore = async (ids: string[], filters: string[] = []) => {
    try {
      await Promise.all(filters.map((f) => organize.deleteFilter(f)));
      if (ids.length) await api.threadActions(ids, "inbox");
      toast(t("undone"));
    } catch (e) {
      toast(e instanceof Error ? e.message : t("undoFailed"));
    } finally {
      onChanged();
      void load();
    }
  };

  const archive = async (list: CleanupSender[]) => {
    const addrs = list.map((s) => s.address);
    markBusy(addrs, true);
    try {
      const ids = (await Promise.all(addrs.map(inboxThreadsFrom))).flat();
      let threads = 0;
      for (const a of addrs) threads += (await organize.archiveSender(a)).threads;
      hide(addrs);
      toast(
        list.length === 1
          ? t("cleanup.archivedFrom", { count: threads, name: list[0].name || list[0].address })
          : t("cleanup.archivedFromMany", { count: threads, senders: list.length }),
        ids.length ? { label: t("cleanup.undo"), run: () => void restore([...new Set(ids)]) } : undefined,
        { duration: 8000 },
      );
      onChanged();
    } catch (e) {
      toast(e instanceof Error ? e.message : t("cleanup.archiveFailed"));
      void load();
    } finally {
      markBusy(addrs, false);
    }
  };

  const filter = async (list: CleanupSender[]) => {
    const addrs = list.map((s) => s.address);
    markBusy(addrs, true);
    const made: string[] = [];
    try {
      const ids = (await Promise.all(addrs.map(inboxThreadsFrom))).flat();
      for (const a of addrs) made.push((await organize.createArchiveFilter(a)).filter.id);
      hide(addrs);
      toast(
        list.length === 1 ? t("cleanup.filterCreated", { address: list[0].address }) : t("cleanup.filtersCreated", { count: list.length }),
        { label: t("cleanup.undo"), run: () => void restore([...new Set(ids)], made) },
        { duration: 8000 },
      );
      onChanged();
    } catch (e) {
      toast(e instanceof Error ? e.message : t("cleanup.filterFailed"));
      void load();
    } finally {
      markBusy(addrs, false);
    }
  };

  const toggle = (a: string) =>
    setSelected((s) => {
      const n = new Set(s);
      if (n.has(a)) n.delete(a);
      else n.add(a);
      return n;
    });
  const allOn = !!senders?.length && selected.size === senders.length;
  const chosen = (senders ?? []).filter((s) => selected.has(s.address));

  return (
    <div className="aio-page">
      <div className="aio-scroll">
        <PageHead
          title={t("cleanup.title")}
          subtitle={
            senders && senders.length > 0 ? (
              t.rich(unread ? "cleanup.subtitleUnread" : "cleanup.subtitle", {
                senders: t("cleanup.bulkSenders", { count: senders.length }),
                mails: t("mails", { count: total }),
                unread,
                b: (c) => <b>{c}</b>,
              })
            ) : (
              t("cleanup.lead")
            )
          }
          actions={
            <button type="button" className="btn outline small" onClick={() => void load()}>
              <RotateCw size={15} aria-hidden="true" /> {t("cleanup.refresh")}
            </button>
          }
        />

        {error ? (
          <div className="aio-callout warn" role="alert">
            {error}{" "}
            <button type="button" className="btn text small" onClick={() => void load()}>
              {t("cleanup.retry")}
            </button>
          </div>
        ) : senders === null ? (
          <div className="aio-panel">
            <SkeletonRows n={5} />
          </div>
        ) : senders.length === 0 ? (
          <div className="aio-empty">
            <span className="aio-empty-icon" aria-hidden="true">
              <Check size={26} />
            </span>
            <strong>{t("cleanup.clean")}</strong>
            <span className="muted">{t("cleanup.cleanText")}</span>
          </div>
        ) : (
          <div className="aio-panel">
            <div className={`aio-bulk${selected.size ? " on" : ""}`}>
              <label className="aio-check" title={allOn ? t("cleanup.deselect") : t("cleanup.selectAll")}>
                <input
                  type="checkbox"
                  checked={allOn}
                  ref={(el) => {
                    if (el) el.indeterminate = selected.size > 0 && !allOn;
                  }}
                  onChange={() => setSelected(allOn ? new Set() : new Set(senders.map((s) => s.address)))}
                  aria-label={t("cleanup.selectAllAria")}
                />
              </label>
              {selected.size ? (
                <>
                  <span className="aio-bulk-n">{t("cleanup.selected", { count: selected.size })}</span>
                  <span className="aio-bulk-actions">
                    <button type="button" className="btn outline small" disabled={busy.size > 0} onClick={() => void archive(chosen)}>
                      <Archive size={15} aria-hidden="true" /> {t("cleanup.archiveAll")}
                    </button>
                    <button type="button" className="btn text small" disabled={busy.size > 0} onClick={() => void filter(chosen)}>
                      <Filter size={15} aria-hidden="true" /> {t("cleanup.createFilters")}
                    </button>
                  </span>
                </>
              ) : (
                <span className="muted small aio-bulk-hint">{t("cleanup.bulkHint")}</span>
              )}
            </div>
            <ul className="aio-rows" aria-label={t("cleanup.listAria")}>
              {senders.map((s) => {
                const name = s.name || s.address.split("@")[0];
                const isBusy = busy.has(s.address);
                const actions = [
                  { label: t("cleanup.archiveAll"), icon: <Archive size={16} />, run: () => void archive([s]), disabled: isBusy },
                  { label: t("cleanup.createFilter"), icon: <Filter size={16} />, run: () => void filter([s]), disabled: isBusy },
                  { label: t("cleanup.viewMails"), icon: <Search size={16} />, run: () => navigate(`/mail/inbox?q=${encodeURIComponent(`from:${s.address}`)}`) },
                ];
                return (
                  <li key={s.address} className={`aio-row aio-sender${selected.has(s.address) ? " sel" : ""}${isBusy ? " busy" : ""}`} onClick={() => toggle(s.address)}>
                    <label className="aio-check" onClick={(e) => e.stopPropagation()}>
                      <input type="checkbox" checked={selected.has(s.address)} onChange={() => toggle(s.address)} aria-label={t("cleanup.select", { name })} />
                    </label>
                    <Avatar name={name} size={36} />
                    <div className="aio-row-main">
                      <span className="aio-row-top">
                        <span className="aio-row-name">{name}</span>
                        <span className="aio-row-date">{listDate(s.last_at)}</span>
                      </span>
                      <span className="aio-row-sub">{s.address}</span>
                      <span className="aio-volume">
                        <span className="aio-vbar" aria-hidden="true">
                          <span style={{ width: `${Math.max(6, (s.count / max) * 100)}%` }} />
                        </span>
                        <span className="aio-volume-text">
                          {t("mails", { count: s.count })}
                          {s.unread ? <span className="aio-unread"> · {t("unread", { count: s.unread })}</span> : null}
                        </span>
                      </span>
                    </div>
                    <div className="aio-row-actions" onClick={(e) => e.stopPropagation()}>
                      <button type="button" className="btn outline small" disabled={isBusy} onClick={() => void archive([s])}>
                        <Archive size={15} aria-hidden="true" /> {t("cleanup.archiveAll")}
                      </button>
                      <button type="button" className="btn text small" disabled={isBusy} onClick={() => void filter([s])}>
                        <Filter size={15} aria-hidden="true" /> {t("cleanup.createFilter")}
                      </button>
                    </div>
                    <RowMenu label={t("actionsFor", { name })} actions={actions} />
                  </li>
                );
              })}
            </ul>
          </div>
        )}
        <p className="muted small aio-foot">{t("cleanup.foot")}</p>
      </div>
    </div>
  );
}
