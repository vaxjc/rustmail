// Version history (generic): Drive versions, preview, restore and naming.
import { useCallback, useEffect, useState } from "react";
import { History, Pencil, X } from "lucide-react";
import { Spinner } from "../lib/ui";
import { fullDate } from "../lib/format";
import { useToast } from "../lib/toast";
import { errText } from "../drive/driveApi";
import { officeApi, type OfficeVersion } from "./officeApi";
import type { OfficeProvider } from "./collab";
import { useT } from "./i18n";

export function VersionHistory({
  itemId,
  provider,
  canEdit,
  selected,
  onSelect,
  onClose,
}: {
  itemId: string;
  provider: OfficeProvider | null;
  canEdit: boolean;
  /** Version being previewed (`null` = the current one). */
  selected: number | null;
  onSelect: (v: OfficeVersion | null) => void;
  onClose: () => void;
}) {
  const t = useT();
  const toast = useToast();
  const [list, setList] = useState<OfficeVersion[] | null>(null);
  const [namedOnly, setNamedOnly] = useState(false);
  const reload = useCallback(() => {
    officeApi.versions(itemId).then((r) => setList(r.versions), (e) => toast(errText(e)));
  }, [itemId, toast]);
  useEffect(() => {
    // When the history opens, what's pending is saved, so the current version is complete.
    if (canEdit) officeApi.flush(itemId).catch(() => {}).finally(reload);
    else reload();
  }, [itemId, canEdit, reload]);
  useEffect(() => provider?.onControl((m) => (m.t === "version" || m.t === "reset") && reload()), [provider, reload]);

  const rename = async (v: OfficeVersion | null) => {
    const name = prompt(t("versions.namePrompt"), v?.name ?? "");
    if (name === null) return;
    try {
      await officeApi.nameVersion(itemId, v?.version ?? null, name);
      reload();
    } catch (e) {
      toast(errText(e));
    }
  };

  const shown = (list ?? []).filter((v) => !namedOnly || v.name || v.current);
  return (
    <aside className="ofc-side" aria-label={t("versions.title")}>
      <div className="ofc-side-head">
        <h2>{t("versions.title")}</h2>
        <button type="button" className="icon-btn" aria-label={t("versions.close")} title={t("action.close")} onClick={onClose}>
          <X size={18} />
        </button>
      </div>
      <div className="ofc-side-tools">
        <label className="ofc-side-toggle">
          <input type="checkbox" checked={namedOnly} onChange={(e) => setNamedOnly(e.target.checked)} /> {t("versions.namedOnly")}
        </label>
        {canEdit && (
          <button type="button" className="btn text small" onClick={() => void rename(null)}>
            {t("versions.nameCurrent")}
          </button>
        )}
      </div>
      <div className="ofc-side-body">
        {list === null && <Spinner />}
        {list?.length === 0 && (
          <div className="ofc-empty">
            <History size={32} />
            <p>{t("versions.empty")}</p>
          </div>
        )}
        {shown.map((v) => {
          const on = v.current ? selected === null : selected === v.version;
          return (
            <div key={v.version} className={`ofc-version${on ? " on" : ""}`}>
              <button type="button" className="ofc-version-main" onClick={() => onSelect(v.current ? null : v)} aria-pressed={on}>
                <strong>{v.name ?? fullDate(v.created_at)}</strong>
                {v.name && <span className="muted">{fullDate(v.created_at)}</span>}
                <span className="muted">
                  {v.current ? t("versions.current") : ""}
                  {v.created_by_name || "—"} · v{v.version}
                </span>
              </button>
              {canEdit && (
                <button type="button" className="icon-btn" aria-label={t("versions.name")} title={t("versions.name")} onClick={() => void rename(v)}>
                  <Pencil size={16} />
                </button>
              )}
            </div>
          );
        })}
        <p className="ofc-hint">{t("versions.hint")}</p>
      </div>
    </aside>
  );
}
