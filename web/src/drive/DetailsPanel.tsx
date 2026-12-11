// Side panel with details and activity of the selected item.
import { useEffect, useState } from "react";
import { Users, X } from "lucide-react";
import { Avatar, IconButton, Spinner } from "../lib/ui";
import { fullDate, relative } from "../lib/format";
import { useToast } from "../lib/toast";
import { driveApi, errText, type Activity, type Crumb, type Item, type Share, type Version } from "./driveApi";
import { FileIcon, humanSize, previewMode, roleLabel, typeLabel } from "./fileTypes";
import { formatDate } from "../lib/i18n";
import { t, useT } from "./i18n";

/** Activity sentence: "created", "shared with x (Editor)", "renamed: a → b"… (`detail` is
 * written by the server and shown as is). */
function describe(a: Activity, itemName: string): string {
  switch (a.action) {
    case "created":
      return /^(Copia de|Copy of)/.test(a.detail) ? t("activity.createdCopy", { detail: a.detail }) : t("activity.created", { name: a.detail || itemName });
    case "uploaded":
      return t("activity.uploaded", { name: a.detail || itemName });
    case "version":
      return t("activity.version", { detail: a.detail });
    case "renamed":
      return t("activity.renamed", { detail: a.detail });
    case "moved":
      return t("activity.moved", { detail: a.detail });
    case "trashed":
      return t("activity.trashed");
    case "restored":
      return t("activity.restored");
    case "shared":
      return t("activity.shared", { detail: a.detail });
    case "unshared":
      return t("activity.unshared");
    case "link":
      return a.detail.toLowerCase();
    default:
      return a.detail || a.action;
  }
}

export function DetailsPanel({ item, onClose, onShare, onChanged }: { item: Item | null; onClose: () => void; onShare: (it: Item) => void; onChanged: () => void }) {
  const t = useT();
  const [tab, setTab] = useState<"details" | "activity">("details");
  return (
    <aside className="drv-details" aria-label={t("details.title")}>
      <header className="drv-details-head">
        {item ? <FileIcon item={item} size={22} /> : null}
        <h2 title={item?.name}>{item ? item.name : t("details.title")}</h2>
        <IconButton label={t("details.close")} onClick={onClose}>
          <X size={18} />
        </IconButton>
      </header>
      <div className="drv-details-tabs" role="tablist">
        <button type="button" role="tab" aria-selected={tab === "details"} className={tab === "details" ? "on" : ""} onClick={() => setTab("details")}>
          {t("details.title")}
        </button>
        <button type="button" role="tab" aria-selected={tab === "activity"} className={tab === "activity" ? "on" : ""} onClick={() => setTab("activity")}>
          {t("details.activity")}
        </button>
      </div>
      <div className="drv-details-body">
        {!item ? (
          <p className="muted drv-details-empty">{t("details.empty")}</p>
        ) : tab === "details" ? (
          <Details key={item.id + item.updated_at} item={item} onShare={onShare} onChanged={onChanged} />
        ) : (
          <ActivityList key={item.id + item.updated_at} item={item} />
        )}
      </div>
    </aside>
  );
}

function Details({ item, onShare, onChanged }: { item: Item; onShare: (it: Item) => void; onChanged: () => void }) {
  const t = useT();
  const toast = useToast();
  const [path, setPath] = useState<Crumb[] | null>(null);
  const [shares, setShares] = useState<{ shares: Share[]; link: string | null } | null>(null);
  const [versions, setVersions] = useState<Version[] | null>(null);
  const [desc, setDesc] = useState(item.description);
  const canEdit = item.role === "owner" || item.role === "editor";
  const isImage = previewMode(item) === "image";

  useEffect(() => {
    if (item.trashed_at) return;
    driveApi.get(item.id).then((r) => setPath(r.path)).catch(() => setPath([]));
    if (canEdit)
      driveApi
        .shares(item.id)
        .then((r) => setShares({ shares: r.shares, link: r.link && r.link.audience !== "off" ? r.link.audience : null }))
        .catch(() => undefined);
    if (item.kind !== "folder")
      driveApi
        .versions(item.id)
        .then((r) => setVersions(r.versions))
        .catch(() => undefined);
  }, [item.id, item.kind, item.trashed_at, canEdit]);

  return (
    <div className="drv-props">
      {isImage && !item.trashed_at && (
        <div className="drv-details-thumb">
          <img src={driveApi.contentUrl(item.id)} alt="" loading="lazy" />
        </div>
      )}
      {canEdit && !item.trashed_at && (
        <section>
          <h3>{t("details.access")}</h3>
          {shares === null ? (
            <Spinner />
          ) : (
            <div className="drv-access">
              <span className="drv-access-avatars">
                <Avatar name={item.owner_name || item.owner_email} email={item.owner_email} size={28} />
                {shares.shares.slice(0, 4).map((s) =>
                  s.kind === "group" ? (
                    <span key={s.id} className="drv-group-avatar small" title={s.email}>
                      <Users size={14} />
                    </span>
                  ) : (
                    <Avatar key={s.id} name={s.name || s.email} src={s.avatar_url} email={s.email} size={28} />
                  ),
                )}
              </span>
              <span className="muted small">
                {shares.shares.length === 0 && !shares.link
                  ? t("details.private")
                  : [shares.shares.length ? t("details.people", { count: shares.shares.length }) : "", shares.link === "anyone" ? t("details.anyoneLink") : shares.link === "org" ? t("details.orgLink") : ""]
                      .filter(Boolean)
                      .join(" · ")}
              </span>
              <button type="button" className="btn outline small" onClick={() => onShare(item)}>
                {t("details.manageAccess")}
              </button>
            </div>
          )}
        </section>
      )}
      <section>
        <h3>{item.kind === "folder" ? t("details.folderDetails") : t("details.fileDetails")}</h3>
        <dl className="drv-dl">
          <dt>{t("details.type")}</dt>
          <dd>{typeLabel(item)}</dd>
          {item.kind !== "folder" && (
            <>
              <dt>{t("details.size")}</dt>
              <dd>{humanSize(item.size)}</dd>
            </>
          )}
          {path && (
            <>
              <dt>{t("details.location")}</dt>
              <dd>{path.length > 1 ? path.slice(0, -1).map((c) => c.name).join(" › ") : item.role === "owner" ? t("nav.my") : t("nav.shared")}</dd>
            </>
          )}
          <dt>{t("details.owner")}</dt>
          <dd>{item.role === "owner" ? t("list.me") : item.owner_name || item.owner_email}</dd>
          <dt>{t("details.yourAccess")}</dt>
          <dd>{roleLabel(item.role)}</dd>
          <dt>{t("details.modified")}</dt>
          <dd title={fullDate(item.updated_at)}>
            {relative(item.updated_at)}
            {item.modified_by_name ? ` · ${item.modified_by === item.owner_id && item.role === "owner" ? t("list.me") : item.modified_by_name}` : ""}
          </dd>
          <dt>{t("details.created")}</dt>
          <dd title={fullDate(item.created_at)}>{formatDate(item.created_at * 1000, { day: "numeric", month: "long", year: "numeric" })}</dd>
          {item.trashed_at && (
            <>
              <dt>{t("details.inTrash")}</dt>
              <dd>{t("details.deletedForever", { when: relative(item.trashed_at + 30 * 86400) })}</dd>
            </>
          )}
        </dl>
      </section>
      {versions && versions.length > 1 && (
        <section>
          <h3>{t("details.versions")}</h3>
          <ul className="drv-versions">
            {versions.map((v) => (
              <li key={v.version}>
                <span>
                  <strong>v{v.version}</strong> · {humanSize(v.size)}
                  <span className="muted small"> · {v.created_by_name} · {relative(v.created_at)}</span>
                </span>
                <a className="btn text small" href={`${driveApi.contentUrl(item.id, true)}&version=${v.version}`} download>
                  {t("action.download")}
                </a>
              </li>
            ))}
          </ul>
        </section>
      )}
      <section>
        <h3>{t("details.description")}</h3>
        {canEdit && !item.trashed_at ? (
          <textarea
            className="drv-desc"
            value={desc}
            maxLength={2000}
            placeholder={t("details.addDescription")}
            onChange={(e) => setDesc(e.target.value)}
            onBlur={async () => {
              if (desc === item.description) return;
              try {
                await driveApi.patch(item.id, { description: desc });
                onChanged();
              } catch (e) {
                toast(errText(e));
              }
            }}
          />
        ) : (
          <p className="muted">{item.description || t("details.noDescription")}</p>
        )}
      </section>
    </div>
  );
}

function ActivityList({ item }: { item: Item }) {
  const t = useT();
  const [list, setList] = useState<Activity[] | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    driveApi
      .activity(item.id)
      .then((r) => setList(r.activity))
      .catch((e) => setErr(errText(e)));
  }, [item.id]);
  if (err) return <p className="drv-error">{err}</p>;
  if (!list) return <Spinner />;
  if (!list.length) return <p className="muted">{t("details.noActivity")}</p>;
  return (
    <ol className="drv-activity">
      {list.map((a, i) => (
        <li key={i}>
          <Avatar name={a.user_name || a.user_email} email={a.user_email} size={28} />
          <div>
            <p>
              <strong>{a.user_name || a.user_email}</strong> {describe(a, item.name)}
            </p>
            <span className="muted small" title={fullDate(a.at)}>
              {relative(a.at)}
            </span>
          </div>
        </li>
      ))}
    </ol>
  );
}
