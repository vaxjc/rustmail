// Pestaña «Etiquetas»: crear, renombrar, anidar, colorear, mostrar u ocultar y eliminar.
import { useEffect, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { Pencil, Plus, Tag, Trash2 } from "lucide-react";
import type { Label } from "../../api";
import { useToast } from "../../lib/toast";
import { IconButton } from "../../lib/ui";
import { ConfirmDialog, EmptyState, ErrorBox, Loading, errMsg, useApi } from "../../admin/common";
import { LabelDialog } from "./LabelDialog";
import { flattenTree, labelTree, mbox, type LabelVisibility } from "./mailboxApi";

export function LabelsSettings() {
  const { data, error, loading, reload, setData } = useApi(() => mbox.labels(), []);
  const [params, setParams] = useSearchParams();
  const [editing, setEditing] = useState<Label | "new" | null>(null);
  const [deleting, setDeleting] = useState<Label | null>(null);
  const toast = useToast();
  const labels = data?.labels ?? [];

  // /mail/settings/etiquetas?nueva=1 (desde «Gestionar etiquetas») abre el alta.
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
      toast(errMsg(e, "No se pudo guardar"));
      void reload();
    }
  };

  const children = (l: Label) => labels.filter((x) => x.name.toLowerCase().startsWith(l.name.toLowerCase() + "/")).length;

  return (
    <div className="mset-section">
      <div className="mset-section-head">
        <div>
          <h2>Etiquetas</h2>
          <p className="muted small">Para anidar, elige «Anidar dentro de» al crear o editar (se muestran como «Padre/Hijo»).</p>
        </div>
        <button type="button" className="btn primary" onClick={() => setEditing("new")}>
          <Plus size={16} /> Crear etiqueta
        </button>
      </div>
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {loading && !data ? (
        <Loading />
      ) : labels.length === 0 ? (
        <EmptyState icon={<Tag size={28} />} title="Aún no tienes etiquetas">
          Las etiquetas te ayudan a ordenar el correo. Crea una y aplícala desde la lista o desde un filtro.
        </EmptyState>
      ) : (
        <ul className="mset-list" aria-label="Etiquetas">
          {flattenTree(labelTree(labels)).map((n) => (
            <li key={n.label.id} className="mset-list-row">
              <div className="mset-label-name" style={{ paddingLeft: n.depth * 20 }}>
                <Tag size={16} color={n.label.color ?? "var(--text-3)"} aria-hidden="true" />
                <span className="mset-ellipsis" title={n.label.name}>
                  {n.leaf}
                </span>
                <span className="muted small mset-nowrap">
                  {n.label.total ?? 0} conv.{n.label.unread ? ` · ${n.label.unread} sin leer` : ""}
                </span>
              </div>
              <div className="mset-list-actions">
                <select
                  className="mset-select small"
                  value={n.label.visibility ?? "show"}
                  onChange={(e) => void setVisibility(n.label, e.target.value as LabelVisibility)}
                  aria-label={`Visibilidad de ${n.label.name} en la barra lateral`}
                >
                  <option value="show">Mostrar</option>
                  <option value="unread">Si hay sin leer</option>
                  <option value="hide">Ocultar</option>
                </select>
                <IconButton label={`Editar ${n.label.name}`} onClick={() => setEditing(n.label)}>
                  <Pencil size={18} />
                </IconButton>
                <IconButton label={`Eliminar ${n.label.name}`} onClick={() => setDeleting(n.label)}>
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
            toast(editing === "new" ? `Etiqueta «${l.name}» creada` : "Etiqueta guardada");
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
          title="Eliminar etiqueta"
          confirmLabel="Eliminar"
          danger
          onClose={() => setDeleting(null)}
          onConfirm={async () => {
            await mbox.deleteLabel(deleting.id);
            toast("Etiqueta eliminada");
            void reload();
          }}
        >
          <p>
            ¿Eliminar la etiqueta <strong>{deleting.name}</strong>
            {children(deleting) > 0 && <> y sus {children(deleting)} subetiquetas</>}? Las conversaciones no se borran: solo pierden la etiqueta.
          </p>
        </ConfirmDialog>
      )}
    </div>
  );
}
