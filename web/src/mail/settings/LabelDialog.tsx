// Create or edit a label: name, nesting inside another, colour and visibility in the sidebar.
import { useMemo, useState } from "react";
import type { Label } from "../../api";
import { Dialog } from "../../lib/ui";
import { LABEL_COLORS, flattenTree, labelTree, mbox, type LabelVisibility } from "./mailboxApi";
import { useT } from "./settings.i18n";

export function LabelDialog({
  label,
  labels,
  defaultParent,
  onClose,
  onSaved,
  onDelete,
}: {
  /** No label: create a new one. */
  label?: Label | null;
  labels: Label[];
  defaultParent?: string;
  onClose: () => void;
  onSaved: (l: Label) => void;
  onDelete?: () => void;
}) {
  const t = useT();
  const parts = label?.name.split("/") ?? [];
  const [leaf, setLeaf] = useState(parts.length ? parts[parts.length - 1] : "");
  const [parent, setParent] = useState(parts.length > 1 ? parts.slice(0, -1).join("/") : defaultParent ?? "");
  const [color, setColor] = useState<string | null>(label ? label.color : LABEL_COLORS[0]);
  const [visibility, setVisibility] = useState<LabelVisibility>(label?.visibility ?? "show");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  // Can't be nested inside itself or its children.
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
    if (!valid) return setErr(leaf.includes("/") ? t("labelDialog.slash") : t("labelDialog.nameRequired"));
    setBusy(true);
    setErr(null);
    try {
      const r = label
        ? await mbox.updateLabel(label.id, { name, color, visibility })
        : await mbox.createLabel({ name, color, visibility });
      onSaved(r.label);
    } catch (e) {
      setErr(e instanceof Error ? e.message : t("error.save"));
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={label ? t("labelDialog.edit") : t("labelDialog.new")}
      onClose={onClose}
      width={460}
      footer={
        <>
          {label && onDelete && (
            <button type="button" className="btn text danger mset-foot-left" onClick={onDelete}>
              {t("action.delete")}
            </button>
          )}
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy || !valid} onClick={() => void save()}>
            {busy ? t("action.saving") : label ? t("action.save") : t("action.create")}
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
          <span>{t("labelDialog.name")}</span>
          <input value={leaf} onChange={(e) => setLeaf(e.target.value)} maxLength={80} aria-invalid={leaf.includes("/") || undefined} />
        </label>
        <label className="field">
          <span>{t("labelDialog.nestUnder")}</span>
          <select className="mset-select" value={parent} onChange={(e) => setParent(e.target.value)}>
            <option value="">{t("labelDialog.noParent")}</option>
            {parents.map((n) => (
              <option key={n.label.id} value={n.label.name}>
                {"  ".repeat(n.depth)}
                {n.leaf}
              </option>
            ))}
          </select>
        </label>
        <fieldset className="mset-fieldset">
          <legend>{t("labelDialog.color")}</legend>
          <div className="swatches mset-swatches" role="radiogroup" aria-label={t("labelDialog.color")}>
            <button
              type="button"
              role="radio"
              aria-checked={color === null}
              aria-label={t("labelDialog.noColor")}
              className={`swatch mset-swatch-none${color === null ? " on" : ""}`}
              onClick={() => setColor(null)}
            />
            {LABEL_COLORS.map((c) => (
              <button
                key={c}
                type="button"
                role="radio"
                aria-checked={c === color}
                aria-label={t("labelDialog.colorValue", { color: c })}
                className={`swatch${c === color ? " on" : ""}`}
                style={{ background: c }}
                onClick={() => setColor(c)}
              />
            ))}
          </div>
        </fieldset>
        <label className="field">
          <span>{t("labelDialog.sidebar")}</span>
          <select className="mset-select" value={visibility} onChange={(e) => setVisibility(e.target.value as LabelVisibility)}>
            <option value="show">{t("labelDialog.visShow")}</option>
            <option value="unread">{t("labelDialog.visUnread")}</option>
            <option value="hide">{t("labelDialog.visHide")}</option>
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
