// Crear o editar una etiqueta: nombre, anidar dentro de otra, color y visibilidad en la barra lateral.
import { useMemo, useState } from "react";
import type { Label } from "../../api";
import { Dialog } from "../../lib/ui";
import { LABEL_COLORS, flattenTree, labelTree, mbox, type LabelVisibility } from "./mailboxApi";

export function LabelDialog({
  label,
  labels,
  defaultParent,
  onClose,
  onSaved,
  onDelete,
}: {
  /** Sin etiqueta: crear una nueva. */
  label?: Label | null;
  labels: Label[];
  defaultParent?: string;
  onClose: () => void;
  onSaved: (l: Label) => void;
  onDelete?: () => void;
}) {
  const parts = label?.name.split("/") ?? [];
  const [leaf, setLeaf] = useState(parts.length ? parts[parts.length - 1] : "");
  const [parent, setParent] = useState(parts.length > 1 ? parts.slice(0, -1).join("/") : defaultParent ?? "");
  const [color, setColor] = useState<string | null>(label ? label.color : LABEL_COLORS[0]);
  const [visibility, setVisibility] = useState<LabelVisibility>(label?.visibility ?? "show");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  // No se puede anidar dentro de sí misma ni de sus hijas.
  const parents = useMemo(
    () =>
      flattenTree(labelTree(labels)).filter(
        (n) => !label || (n.label.id !== label.id && !n.label.name.toLowerCase().startsWith(label.name.toLowerCase() + "/")),
      ),
    [labels, label],
  );
  const name = (parent ? `${parent}/` : "") + leaf.trim();
  const valid = leaf.trim().length > 0 && !leaf.includes("/");

  const save = async () => {
    if (!valid) return setErr(leaf.includes("/") ? "El nombre no puede contener «/». Usa «Anidar dentro de»." : "Escribe un nombre.");
    setBusy(true);
    setErr(null);
    try {
      const r = label
        ? await mbox.updateLabel(label.id, { name, color, visibility })
        : await mbox.createLabel({ name, color, visibility });
      onSaved(r.label);
    } catch (e) {
      setErr(e instanceof Error ? e.message : "No se pudo guardar");
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={label ? "Editar etiqueta" : "Nueva etiqueta"}
      onClose={onClose}
      width={460}
      footer={
        <>
          {label && onDelete && (
            <button type="button" className="btn text danger mset-foot-left" onClick={onDelete}>
              Eliminar
            </button>
          )}
          <button type="button" className="btn text" onClick={onClose}>
            Cancelar
          </button>
          <button type="button" className="btn primary" disabled={busy || !valid} onClick={() => void save()}>
            {busy ? "Guardando…" : label ? "Guardar" : "Crear"}
          </button>
        </>
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <label className="field">
          <span>Nombre de la etiqueta</span>
          <input value={leaf} onChange={(e) => setLeaf(e.target.value)} maxLength={80} aria-invalid={leaf.includes("/") || undefined} />
        </label>
        <label className="field">
          <span>Anidar dentro de</span>
          <select className="mset-select" value={parent} onChange={(e) => setParent(e.target.value)}>
            <option value="">(Ninguna: etiqueta principal)</option>
            {parents.map((n) => (
              <option key={n.label.id} value={n.label.name}>
                {"  ".repeat(n.depth)}
                {n.leaf}
              </option>
            ))}
          </select>
        </label>
        <fieldset className="mset-fieldset">
          <legend>Color</legend>
          <div className="swatches mset-swatches" role="radiogroup" aria-label="Color">
            <button
              type="button"
              role="radio"
              aria-checked={color === null}
              aria-label="Sin color"
              className={`swatch mset-swatch-none${color === null ? " on" : ""}`}
              onClick={() => setColor(null)}
            />
            {LABEL_COLORS.map((c) => (
              <button
                key={c}
                type="button"
                role="radio"
                aria-checked={c === color}
                aria-label={`Color ${c}`}
                className={`swatch${c === color ? " on" : ""}`}
                style={{ background: c }}
                onClick={() => setColor(c)}
              />
            ))}
          </div>
        </fieldset>
        <label className="field">
          <span>En la barra lateral</span>
          <select className="mset-select" value={visibility} onChange={(e) => setVisibility(e.target.value as LabelVisibility)}>
            <option value="show">Mostrar</option>
            <option value="unread">Mostrar si tiene mensajes sin leer</option>
            <option value="hide">Ocultar</option>
          </select>
        </label>
        {err && (
          <p className="form-error" role="alert">
            {err}
          </p>
        )}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
