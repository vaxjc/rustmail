// Advanced filter conditions: any header, exact values and regular expressions.
import { Plus, Trash2 } from "lucide-react";
import { IconButton } from "../../lib/ui";
import type { CondField, CondOp, FilterCondition } from "../settings/mailboxApi";
import { t as tr, useT } from "./features.i18n";
import "./features.css";

const FIELDS: CondField[] = ["header", "from", "to", "subject", "body"];
const OPS: CondOp[] = ["contains", "not_contains", "equals", "matches", "not_matches", "exists", "not_exists"];
const HEADER_ONLY: CondOp[] = ["exists", "not_exists"];
const REGEX: CondOp[] = ["matches", "not_matches"];

/** Conditions that are complete enough to send. */
export function cleanConditions(list: FilterCondition[]): FilterCondition[] {
  return list
    .filter((c) => (c.field !== "header" || c.header?.trim()) && (HEADER_ONLY.includes(c.op) || (c.value ?? "").trim()))
    .map((c) => ({
      field: c.field,
      ...(c.field === "header" ? { header: c.header!.trim() } : {}),
      op: c.op,
      ...(HEADER_ONLY.includes(c.op) ? {} : { value: REGEX.includes(c.op) ? c.value : c.value!.trim() }),
    }));
}

/** Short text for the filter list. */
export function describeCondition(c: FilterCondition): string {
  const field = c.field === "header" ? (c.header ?? "") : tr(`filters.field.${c.field}`);
  if (HEADER_ONLY.includes(c.op)) return tr(`filters.desc.${c.op}`, { field });
  return tr(`filters.desc.${c.op}`, { field, value: c.value ?? "" });
}

export function FilterConditions({ value, onChange }: { value: FilterCondition[]; onChange: (v: FilterCondition[]) => void }) {
  const t = useT();
  const set = (i: number, patch: Partial<FilterCondition>) => {
    const next = value.map((c, j) => (j === i ? { ...c, ...patch } : c));
    const c = next[i];
    // "Exists" only makes sense for headers.
    if (c.field !== "header" && HEADER_ONLY.includes(c.op)) next[i] = { ...c, op: "contains" };
    onChange(next);
  };
  return (
    <fieldset className="mft-conds">
      <legend>{t("filters.advanced")}</legend>
      <p className="muted small">{t("filters.advancedHint")}</p>
      {value.map((c, i) => {
        // Regular expressions are checked by the server (its syntax isn't JavaScript's) when continuing.
        return (
          <div key={i} className="mft-cond" role="group" aria-label={t("filters.conditionN", { n: i + 1 })}>
            <select className="mset-select" value={c.field} onChange={(e) => set(i, { field: e.target.value as CondField })} aria-label={t("filters.fieldAria")}>
              {FIELDS.map((f) => (
                <option key={f} value={f}>
                  {t(`filters.field.${f}`)}
                </option>
              ))}
            </select>
            {c.field === "header" && (
              <input
                className="mft-cond-header"
                value={c.header ?? ""}
                placeholder={t("filters.headerPlaceholder")}
                aria-label={t("filters.headerAria")}
                onChange={(e) => set(i, { header: e.target.value })}
              />
            )}
            <select className="mset-select" value={c.op} onChange={(e) => set(i, { op: e.target.value as CondOp })} aria-label={t("filters.opAria")}>
              {OPS.filter((o) => c.field === "header" || !HEADER_ONLY.includes(o)).map((o) => (
                <option key={o} value={o}>
                  {t(`filters.op.${o}`)}
                </option>
              ))}
            </select>
            {!HEADER_ONLY.includes(c.op) && (
              <input
                className="mft-cond-value"
                value={c.value ?? ""}
                placeholder={REGEX.includes(c.op) ? t("filters.regexPlaceholder") : t("filters.valuePlaceholder")}
                aria-label={t("filters.valueAria")}
                spellCheck={false}
                onChange={(e) => set(i, { value: e.target.value })}
              />
            )}
            <IconButton label={t("filters.removeCondition")} onClick={() => onChange(value.filter((_, j) => j !== i))}>
              <Trash2 size={16} />
            </IconButton>
          </div>
        );
      })}
      {value.length < 20 && (
        <button type="button" className="btn text small" onClick={() => onChange([...value, { field: "header", header: "", op: "contains", value: "" }])}>
          <Plus size={16} /> {t("filters.addCondition")}
        </button>
      )}
    </fieldset>
  );
}
