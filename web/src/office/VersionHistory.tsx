// Historial de versiones (genérico): versiones de Drive, vista previa, restaurar y poner nombre.
import { useCallback, useEffect, useState } from "react";
import { History, Pencil, X } from "lucide-react";
import { Spinner } from "../lib/ui";
import { fullDate } from "../lib/format";
import { useToast } from "../lib/toast";
import { errText } from "../drive/driveApi";
import { officeApi, type OfficeVersion } from "./officeApi";
import type { OfficeProvider } from "./collab";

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
  /** Versión en vista previa (`null` = la actual). */
  selected: number | null;
  onSelect: (v: OfficeVersion | null) => void;
  onClose: () => void;
}) {
  const toast = useToast();
  const [list, setList] = useState<OfficeVersion[] | null>(null);
  const [namedOnly, setNamedOnly] = useState(false);
  const reload = useCallback(() => {
    officeApi.versions(itemId).then((r) => setList(r.versions), (e) => toast(errText(e)));
  }, [itemId, toast]);
  useEffect(() => {
    // Al abrir el historial se guarda lo pendiente, para que la versión actual esté completa.
    if (canEdit) officeApi.flush(itemId).catch(() => {}).finally(reload);
    else reload();
  }, [itemId, canEdit, reload]);
  useEffect(() => provider?.onControl((m) => (m.t === "version" || m.t === "reset") && reload()), [provider, reload]);

  const rename = async (v: OfficeVersion | null) => {
    const name = prompt("Nombre de la versión (vacío para quitarlo)", v?.name ?? "");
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
    <aside className="ofc-side" aria-label="Historial de versiones">
      <div className="ofc-side-head">
        <h2>Historial de versiones</h2>
        <button type="button" className="icon-btn" aria-label="Cerrar historial" title="Cerrar" onClick={onClose}>
          <X size={18} />
        </button>
      </div>
      <div className="ofc-side-tools">
        <label className="ofc-side-toggle">
          <input type="checkbox" checked={namedOnly} onChange={(e) => setNamedOnly(e.target.checked)} /> Solo con nombre
        </label>
        {canEdit && (
          <button type="button" className="btn text small" onClick={() => void rename(null)}>
            Poner nombre a la actual
          </button>
        )}
      </div>
      <div className="ofc-side-body">
        {list === null && <Spinner />}
        {list?.length === 0 && (
          <div className="ofc-empty">
            <History size={32} />
            <p>Aún no hay versiones guardadas.</p>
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
                  {v.current ? "Versión actual · " : ""}
                  {v.created_by_name || "—"} · v{v.version}
                </span>
              </button>
              {canEdit && (
                <button type="button" className="icon-btn" aria-label="Poner nombre" title="Poner nombre" onClick={() => void rename(v)}>
                  <Pencil size={16} />
                </button>
              )}
            </div>
          );
        })}
        <p className="ofc-hint">Se guarda una versión cada poco mientras se edita; se conservan las más recientes según la configuración de Drive.</p>
      </div>
    </aside>
  );
}
