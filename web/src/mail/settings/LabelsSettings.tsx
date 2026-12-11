// "Labels" tab: create, rename, nest, colour, show or hide and delete.
import { useEffect, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { Pencil, Plus, Tag, Trash2 } from "lucide-react";
import type { Label } from "../../api";
import { useToast } from "../../lib/toast";
import { IconButton } from "../../lib/ui";
import { ConfirmDialog, EmptyState, ErrorBox, Loading, errMsg, useApi } from "../../admin/common";
import { LabelDialog } from "./LabelDialog";
import { flattenTree, labelTree, mbox, type LabelVisibility } from "./mailboxApi";
import { useT } from "./settings.i18n";

export function LabelsSettings() {
  const { data, error, loading, reload, setData } = useApi(() => mbox.labels(), []);
  const [params, setParams] = useSearchParams();
  const [editing, setEditing] = useState<Label | "new" | null>(null);
  const [deleting, setDeleting] = useState<Label | null>(null);
  const toast = useToast();
  const t = useT();
  const labels = data?.labels ?? [];

  // /mail/settings/etiquetas?nueva=1 (from "Manage labels") opens the create dialog.
  useEffect(() => {
    if (params.get("nueva")) {
      setEditing("new");
      const p = new URLSearchParams(params);
      p.delete("nueva");
      setParams(p, { replace: true });
    }
  }, [params, setParams]);

  const setVisibility = async (l: Label, visibility: LabelVisibility) => {
    setData((d) => (d ? { labels: d.labels.map((x) => (x.id === l.id ? { ...x, visibility } : x)) } : d));
    try {
      await mbox.updateLabel(l.id, { visibility });
    } catch (e) {
      toast(errMsg(e, t("error.save")));
      void reload();
    }
  };

  const children = (l: Label) => labels.filter((x) => x.name.toLowerCase().startsWith(l.name.toLowerCase() + "/")).length;

  return (
    <div className="mset-section">
      <div className="mset-section-head">
        <div>
          <h2>{t("labels.title")}</h2>
          <p className="muted small">{t("labels.lead")}</p>
        </div>
        <button type="button" className="btn primary" onClick={() => setEditing("new")}>
          <Plus size={16} /> {t("labels.create")}
        </button>
      </div>
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {loading && !data ? (
        <Loading />
      ) : labels.length === 0 ? (
        <EmptyState icon={<Tag size={28} />} title={t("labels.emptyTitle")}>
          {t("labels.emptyText")}
        </EmptyState>
      ) : (
        <ul className="mset-list" aria-label={t("labels.listAria")}>
          {flattenTree(labelTree(labels)).map((n) => (
            <li key={n.label.id} className="mset-list-row">
              <div className="mset-label-name" style={{ paddingLeft: n.depth * 20 }}>
                <Tag size={16} color={n.label.color ?? "var(--text-3)"} aria-hidden="true" />
                <span className="mset-ellipsis" title={n.label.name}>
                  {n.leaf}
                </span>
                <span className="muted small mset-nowrap">
                  {t("labels.convCount", { count: n.label.total ?? 0 })}
                  {n.label.unread ? ` · ${t("labels.unreadCount", { count: n.label.unread })}` : ""}
                </span>
              </div>
              <div className="mset-list-actions">
                <select
                  className="mset-select small"
                  value={n.label.visibility ?? "show"}
                  onChange={(e) => void setVisibility(n.label, e.target.value as LabelVisibility)}
                  aria-label={t("labels.visibilityAria", { name: n.label.name })}
                >
                  <option value="show">{t("labels.visShow")}</option>
                  <option value="unread">{t("labels.visUnread")}</option>
                  <option value="hide">{t("labels.visHide")}</option>
                </select>
                <IconButton label={t("labels.editAria", { name: n.label.name })} onClick={() => setEditing(n.label)}>
                  <Pencil size={18} />
                </IconButton>
                <IconButton label={t("labels.deleteAria", { name: n.label.name })} onClick={() => setDeleting(n.label)}>
                  <Trash2 size={18} />
                </IconButton>
              </div>
            </li>
          ))}
        </ul>
      )}
      {editing && (
        <LabelDialog
          label={editing === "new" ? null : editing}
          labels={labels}
          onClose={() => setEditing(null)}
          onSaved={(l) => {
            setEditing(null);
            toast(editing === "new" ? t("labels.created", { name: l.name }) : t("labels.saved"));
            void reload();
          }}
          onDelete={
            editing !== "new"
              ? () => {
                  setDeleting(editing);
                  setEditing(null);
                }
              : undefined
          }
        />
      )}
      {deleting && (
        <ConfirmDialog
          title={t("labels.deleteTitle")}
          confirmLabel={t("action.delete")}
          danger
          onClose={() => setDeleting(null)}
          onConfirm={async () => {
            await mbox.deleteLabel(deleting.id);
            toast(t("labels.deleted"));
            void reload();
          }}
        >
          <p>
            {children(deleting) > 0
              ? t.rich("labels.deleteConfirmChildren", { name: deleting.name, count: children(deleting), b: (c) => <strong>{c}</strong> })
              : t.rich("labels.deleteConfirm", { name: deleting.name, b: (c) => <strong>{c}</strong> })}
          </p>
        </ConfirmDialog>
      )}
    </div>
  );
}
