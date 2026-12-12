import { useCallback, useEffect, useState, type JSX } from "react";
import { NavLink } from "react-router-dom";
import { Clock, FileEdit, Paperclip, Pencil, RotateCw, Trash2, X } from "lucide-react";
import { ApiError, composeApi, type ServerDraft } from "../../api";
import { listDate } from "../../lib/format";
import { useRealtime } from "../../lib/realtime";
import { useToast } from "../../lib/toast";
import { Dialog, IconButton, Spinner } from "../../lib/ui";
import { useCompose } from "../Compose";
import { scheduleLabel } from "./html";
import { t as tGlobal, useT, type ComposeKey } from "../compose.i18n";

export type ComposeView = "drafts" | "scheduled";
export const COMPOSE_VIEWS: ComposeView[] = ["drafts", "scheduled"];

function recipients(d: ServerDraft): string {
  const all = [...d.to, ...d.cc, ...d.bcc];
  if (!all.length) return tGlobal("list.noRecipients");
  return all.length > 2 ? tGlobal("list.recipientsMore", { list: all.slice(0, 2).join(", "), count: all.length - 2 }) : all.join(", ");
}

/** Counters for the sidebar; updated with every mail change. */
export function useDraftCounts() {
  const [c, setC] = useState({ drafts: 0, scheduled: 0 });
  const load = useCallback(() => {
    composeApi.draftCounts().then(setC).catch(() => {});
  }, []);
  useEffect(load, [load]);
  useRealtime("mail_changed", load);
  return c;
}

/** "Drafts" and "Scheduled" entries in the sidebar. */
export function ComposeNavItems({ active }: { active: string | null }) {
  const c = useDraftCounts();
  const t = useT();
  const items: { id: ComposeView; nameKey: ComposeKey; icon: JSX.Element; count: number }[] = [
    { id: "drafts", nameKey: "list.drafts", icon: <FileEdit size={18} />, count: c.drafts },
    { id: "scheduled", nameKey: "list.scheduled", icon: <Clock size={18} />, count: c.scheduled },
  ];
  return (
    <>
      {items.map((it) => (
        <li key={it.id}>
          <NavLink to={`/mail/${it.id}`} className={() => `nav-item${active === it.id ? " active" : ""}`}>
            {it.icon}
            <span className="label-text">{t(it.nameKey)}</span>
            {it.count > 0 && <span className="nav-count cmp-nav-count">{it.count}</span>}
          </NavLink>
        </li>
      ))}
    </>
  );
}

/** "Drafts" or "Scheduled" folder. */
export function DraftList({ view }: { view: ComposeView }) {
  const toast = useToast();
  const t = useT();
  const compose = useCompose();
  const [drafts, setDrafts] = useState<ServerDraft[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [preview, setPreview] = useState<ServerDraft | null>(null);
  const scheduled = view === "scheduled";

  const load = useCallback(() => {
    composeApi
      .drafts({ status: scheduled ? "scheduled" : "draft", limit: 200 })
      .then((r) => {
        setDrafts(r.drafts);
        setError(null);
      })
      .catch((e) => setError(e instanceof Error ? e.message : tGlobal("list.loadFailed")));
  }, [scheduled]);

  useEffect(() => {
    setDrafts(null);
    load();
  }, [load]);
  useRealtime("mail_changed", load);

  const discard = async (d: ServerDraft) => {
    setDrafts((x) => x?.filter((y) => y.id !== d.id) ?? null);
    try {
      await composeApi.deleteDraft(d.id);
      toast(t("draft.discarded"));
    } catch (e) {
      toast(e instanceof Error ? e.message : t("list.discardFailed"));
      load();
    }
  };

  const cancel = async (d: ServerDraft, edit: boolean) => {
    setPreview(null);
    try {
      await composeApi.cancelDraft(d.id);
      setDrafts((x) => x?.filter((y) => y.id !== d.id) ?? null);
      if (edit) await compose.openDraft(d.id);
      toast(t("list.cancelled"));
    } catch (e) {
      toast(e instanceof ApiError && e.status === 409 ? t("send.tooLate") : e instanceof Error ? e.message : t("list.cancelFailed"));
      load();
    }
  };

  const title = scheduled ? t("list.scheduled") : t("list.drafts");
  return (
    <div className="thread-list-wrap cmp-list-wrap">
      <div className="toolbar" role="toolbar" aria-label={scheduled ? t("list.scheduledActions") : t("list.draftsActions")}>
        <IconButton label={t("action.refresh")} onClick={load}>
          <RotateCw size={18} />
        </IconButton>
        <span className="toolbar-right muted small">{drafts ? t("list.count", { count: drafts.length }) : ""}</span>
      </div>
      <h1 className="list-title">{title}</h1>
      {error ? (
        <div className="empty error">{error}</div>
      ) : !drafts ? (
        <div className="empty">
          <Spinner />
        </div>
      ) : drafts.length === 0 ? (
        <div className="empty">
          {scheduled ? t("list.emptyScheduled") : t("list.emptyDrafts")}
        </div>
      ) : (
        <ul className="cmp-list" aria-label={title}>
          {drafts.map((d) => (
            <li key={d.id} className="cmp-row">
              <button
                type="button"
                className="cmp-row-main"
                onClick={() => (scheduled ? setPreview(d) : void compose.openDraft(d.id))}
                aria-label={t(scheduled ? "list.openScheduled" : "list.openDraft", { subject: d.subject || t("list.noSubject") })}
              >
                <span className="cmp-row-to">
                  {scheduled ? (
                    <span className="cmp-row-tag sched">
                      <Clock size={12} /> {scheduleLabel(d.send_at ?? 0)}
                    </span>
                  ) : (
                    <span className="cmp-row-tag">{t("list.draftTag")}</span>
                  )}
                  <span className="cmp-ellipsis">{recipients(d)}</span>
                </span>
                <span className="cmp-row-text">
                  <span className="cmp-row-subject">{d.subject || t("list.noSubject")}</span>
                  {d.snippet && <span className="cmp-row-snippet"> — {d.snippet}</span>}
                  {d.last_error && <span className="cmp-row-error"> · {d.last_error}</span>}
                </span>
                {d.attachments.length > 0 && <Paperclip size={15} className="cmp-row-clip" aria-label={t("att.has")} />}
                <span className="cmp-row-date">{listDate(d.updated_at)}</span>
              </button>
              <span className="cmp-row-actions">
                {scheduled ? (
                  <IconButton label={t("list.cancelSend")} onClick={() => void cancel(d, false)}>
                    <X size={18} />
                  </IconButton>
                ) : (
                  <IconButton label={t("draft.discard")} onClick={() => void discard(d)}>
                    <Trash2 size={18} />
                  </IconButton>
                )}
              </span>
            </li>
          ))}
        </ul>
      )}
      {preview && (
        <Dialog
          title={preview.subject || t("list.noSubject")}
          onClose={() => setPreview(null)}
          width={560}
          footer={
            <>
              <button type="button" className="btn text" onClick={() => void cancel(preview, false)}>
                {t("list.cancelSend")}
              </button>
              <button type="button" className="btn primary" onClick={() => void cancel(preview, true)}>
                <Pencil size={16} /> {t("action.edit")}
              </button>
            </>
          }
        >
          <dl className="cmp-preview">
            <dt>{t("list.willSend")}</dt>
            <dd>{scheduleLabel(preview.send_at ?? 0)}</dd>
            {preview.from && (
              <>
                <dt>{t("field.from")}</dt>
                <dd>{preview.from}</dd>
              </>
            )}
            <dt>{t("field.to")}</dt>
            <dd>{[...preview.to, ...preview.cc].join(", ") || "—"}</dd>
            {preview.bcc.length > 0 && (
              <>
                <dt>{t("field.bcc")}</dt>
                <dd>{preview.bcc.join(", ")}</dd>
              </>
            )}
            {preview.attachments.length > 0 && (
              <>
                <dt>{t("att.short")}</dt>
                <dd>{preview.attachments.map((a) => a.filename).join(", ")}</dd>
              </>
            )}
          </dl>
          <pre className="text-body cmp-preview-body">{preview.text}</pre>
          <p className="muted small">{t("list.editHint")}</p>
        </Dialog>
      )}
    </div>
  );
}
