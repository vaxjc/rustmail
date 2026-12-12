// "Filters and blocked addresses" tab.
import { useEffect, useMemo, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { ArrowDown, ArrowUp, Ban, Filter, Pencil, Plus, Trash2 } from "lucide-react";
import type { Label } from "../../api";
import { useToast } from "../../lib/toast";
import { Dialog, IconButton } from "../../lib/ui";
import { ConfirmDialog, EmptyState, ErrorBox, Loading, errMsg, useApi } from "../../admin/common";
import { LabelDialog } from "./LabelDialog";
import {
  criteriaFromSearch, flattenTree, labelTree, mbox,
  type Blocked, type FilterActions, type FilterCriteria, type Forwarding, type MailFilter,
} from "./mailboxApi";
import { formatNumber } from "../../lib/i18n";
import { t as tr, useT } from "./settings.i18n";
import { t as ftr, useT as useFeaturesT } from "../features/features.i18n";
import { FilterConditions, cleanConditions, describeCondition } from "../features/FilterConditions";
import { features } from "../features/featuresApi";

const MB = 1024 * 1024;

export function describeCriteria(c: FilterCriteria): string {
  const parts: string[] = [];
  if (c.from) parts.push(tr("filters.from", { value: c.from }));
  if (c.to) parts.push(tr("filters.to", { value: c.to }));
  if (c.subject) parts.push(tr("filters.subject", { value: c.subject }));
  if (c.has_words) parts.push(tr("filters.hasWords", { value: c.has_words }));
  if (c.not_words) parts.push(tr("filters.notWords", { value: c.not_words }));
  if (c.has_attachment) parts.push(tr("filters.hasAttachment"));
  if (c.size_op && c.size_bytes) parts.push(tr(c.size_op === "larger" ? "filters.sizeLarger" : "filters.sizeSmaller", { size: fmtSize(c.size_bytes) }));
  for (const x of c.conditions ?? []) parts.push(describeCondition(x));
  return parts.join(" · ");
}

export function describeActions(a: FilterActions, labels: Label[]): string {
  const parts: string[] = [];
  if (a.archive) parts.push(tr("filters.actArchive"));
  if (a.mark_read) parts.push(tr("filters.actMarkRead"));
  if (a.star) parts.push(tr("filters.actStar"));
  if (a.label_id) parts.push(tr("filters.actLabel", { name: labels.find((l) => l.id === a.label_id)?.name ?? tr("filters.deletedLabel") }));
  if (a.forward_to) parts.push(tr("filters.actForward", { address: a.forward_to }));
  if (a.delete) parts.push(tr("filters.actDelete"));
  if (a.never_spam) parts.push(tr("filters.actNeverSpam"));
  if (a.important) parts.push(tr("filters.actImportant"));
  if (a.stop) parts.push(ftr("filters.actStop"));
  return parts.join(" · ");
}

function fmtSize(b: number) {
  return b >= MB ? `${formatNumber(b / MB, { maximumFractionDigits: 1 })} MB` : `${formatNumber(Math.round(b / 1024))} KB`;
}

export function FiltersSettings() {
  const filters = useApi(() => mbox.filters(), []);
  const labels = useApi(() => mbox.labels(), []);
  const [params, setParams] = useSearchParams();
  const [editing, setEditing] = useState<MailFilter | { criteria: FilterCriteria } | null>(null);
  const [deleting, setDeleting] = useState<MailFilter | null>(null);
  const toast = useToast();
  const t = useT();
  const ft = useFeaturesT();
  const allLabels = labels.data?.labels ?? [];
  const [moving, setMoving] = useState(false);

  // Manual order: filters apply from top to bottom.
  const move = async (i: number, delta: -1 | 1) => {
    const ids = (filters.data?.filters ?? []).map((f) => f.id);
    const j = i + delta;
    if (j < 0 || j >= ids.length) return;
    [ids[i], ids[j]] = [ids[j], ids[i]];
    setMoving(true);
    try {
      await features.reorderFilters(ids);
      await filters.reload();
    } catch (e) {
      toast(errMsg(e));
    } finally {
      setMoving(false);
    }
  };

  // Entry shortcuts: ?q=<search> ("Create filter from this search") and ?from=<address> ("Filter messages like this").
  useEffect(() => {
    const q = params.get("q");
    const from = params.get("from");
    if (q === null && from === null) return;
    setEditing({ criteria: q !== null ? criteriaFromSearch(q) : { from: from ?? "" } });
    const p = new URLSearchParams(params);
    p.delete("q");
    p.delete("from");
    setParams(p, { replace: true });
  }, [params, setParams]);

  const list = filters.data?.filters ?? [];
  return (
    <div className="mset-section">
      <div className="mset-section-head">
        <div>
          <h2>{t("filters.title")}</h2>
          <p className="muted small">{t("filters.lead")}</p>
          <p className="muted small">{ft("filters.orderHint")}</p>
        </div>
        <button type="button" className="btn primary" onClick={() => setEditing({ criteria: {} })}>
          <Plus size={16} /> {t("filters.create")}
        </button>
      </div>
      {filters.error && <ErrorBox error={filters.error} onRetry={() => void filters.reload()} />}
      {filters.loading && !filters.data ? (
        <Loading />
      ) : list.length === 0 ? (
        <EmptyState icon={<Filter size={28} />} title={t("filters.emptyTitle")}>
          {t("filters.emptyText")}
        </EmptyState>
      ) : (
        <ul className="mset-list" aria-label={t("filters.listAria")}>
          {list.map((f, i) => (
            <li key={f.id} className="mset-list-row">
              <div className="mset-filter-desc">
                <div>
                  <span className="muted small">{t("filters.if")}</span>
                  {describeCriteria(f.criteria)}
                </div>
                <div className="muted small">{t("filters.then", { actions: describeActions(f.actions, allLabels) })}</div>
              </div>
              <div className="mset-list-actions">
                {list.length > 1 && (
                  <>
                    <IconButton label={ft("filters.moveUp")} disabled={moving || i === 0} onClick={() => void move(i, -1)}>
                      <ArrowUp size={18} />
                    </IconButton>
                    <IconButton label={ft("filters.moveDown")} disabled={moving || i === list.length - 1} onClick={() => void move(i, 1)}>
                      <ArrowDown size={18} />
                    </IconButton>
                  </>
                )}
                <IconButton label={t("filters.editAria")} onClick={() => setEditing(f)}>
                  <Pencil size={18} />
                </IconButton>
                <IconButton label={t("filters.deleteAria")} onClick={() => setDeleting(f)}>
                  <Trash2 size={18} />
                </IconButton>
              </div>
            </li>
          ))}
        </ul>
      )}

      <BlockedSection />

      {editing && (
        <FilterDialog
          initial={editing}
          labels={allLabels}
          onLabelsChanged={() => void labels.reload()}
          onClose={() => setEditing(null)}
          onSaved={(applied, wasNew) => {
            setEditing(null);
            toast(applied ? t(wasNew ? "filters.createdApplied" : "filters.savedApplied", { count: applied }) : t(wasNew ? "filters.created" : "filters.saved"));
            void filters.reload();
          }}
        />
      )}
      {deleting && (
        <ConfirmDialog
          title={t("filters.deleteTitle")}
          confirmLabel={t("action.delete")}
          danger
          onClose={() => setDeleting(null)}
          onConfirm={async () => {
            await mbox.deleteFilter(deleting.id);
            toast(t("filters.deleted"));
            void filters.reload();
          }}
        >
          <p>{t("filters.deleteConfirm", { criteria: describeCriteria(deleting.criteria) })}</p>
        </ConfirmDialog>
      )}
    </div>
  );
}

function FilterDialog({
  initial,
  labels,
  onLabelsChanged,
  onClose,
  onSaved,
}: {
  initial: MailFilter | { criteria: FilterCriteria };
  labels: Label[];
  onLabelsChanged: () => void;
  onClose: () => void;
  onSaved: (applied: number, wasNew: boolean) => void;
}) {
  const t = useT();
  const ft = useFeaturesT();
  const existing = "id" in initial ? initial : null;
  const [c, setC] = useState<FilterCriteria>(initial.criteria);
  const [conds, setConds] = useState(initial.criteria.conditions ?? []);
  const [a, setA] = useState<FilterActions>(existing?.actions ?? {});
  const [sizeMb, setSizeMb] = useState(initial.criteria.size_bytes ? String(+(initial.criteria.size_bytes / MB).toFixed(2)) : "");
  const [step, setStep] = useState<1 | 2>(1);
  const [applyExisting, setApplyExisting] = useState(false);
  const [preview, setPreview] = useState<{ count: number; threads: { id: string; subject: string | null }[] } | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [newLabel, setNewLabel] = useState(false);
  const fwd = useApi<Forwarding | null>(() => mbox.forwarding().catch(() => null), []);
  const verified = (fwd.data?.addresses ?? []).filter((x) => x.status === "verified");

  const criteria: FilterCriteria = useMemo(() => {
    const mb = parseFloat(sizeMb.replace(",", "."));
    const out: FilterCriteria = {};
    for (const k of ["from", "to", "subject", "has_words", "not_words"] as const) if (c[k]?.trim()) out[k] = c[k]!.trim();
    if (c.has_attachment) out.has_attachment = true;
    if (c.size_op && mb > 0) {
      out.size_op = c.size_op;
      out.size_bytes = Math.round(mb * MB);
    }
    const advanced = cleanConditions(conds);
    if (advanced.length) out.conditions = advanced;
    return out;
  }, [c, sizeMb, conds]);
  const hasCriteria = Object.keys(criteria).length > 0;
  const hasActions = Object.values(a).some((v) => v === true || (typeof v === "string" && v));

  const next = async () => {
    if (!hasCriteria) return setErr(t("filters.needCriteria"));
    setErr(null);
    setBusy(true);
    try {
      setPreview(await mbox.previewFilter(criteria));
      setStep(2);
    } catch (e) {
      setErr(errMsg(e));
    } finally {
      setBusy(false);
    }
  };

  const save = async () => {
    if (!hasActions) return setErr(t("filters.needAction"));
    setErr(null);
    setBusy(true);
    const body = { criteria, actions: a, apply_existing: applyExisting };
    try {
      const r = existing ? await mbox.updateFilter(existing.id, body) : await mbox.createFilter(body);
      onSaved(r.applied, !existing);
    } catch (e) {
      setErr(errMsg(e, t("filters.saveFailed")));
      setBusy(false);
    }
  };

  const text = (k: "from" | "to" | "subject" | "has_words" | "not_words", label: string, placeholder?: string) => (
    <label className="field">
      <span>{label}</span>
      <input value={c[k] ?? ""} placeholder={placeholder} onChange={(e) => setC({ ...c, [k]: e.target.value })} />
    </label>
  );
  const check = (k: keyof FilterActions, label: string) => (
    <label className="mset-check">
      <input type="checkbox" checked={!!a[k]} onChange={(e) => setA({ ...a, [k]: e.target.checked })} />
      <span>{label}</span>
    </label>
  );

  return (
    <Dialog
      title={existing ? t("filters.edit") : step === 1 ? t("filters.create") : t("filters.whenMatch")}
      onClose={onClose}
      width={540}
      footer={
        step === 1 ? (
          <>
            <button type="button" className="btn text" onClick={onClose}>
              {t("action.cancel")}
            </button>
            <button type="button" className="btn primary" disabled={busy || !hasCriteria} onClick={() => void next()}>
              {busy ? t("filters.searching") : t("action.continue")}
            </button>
          </>
        ) : (
          <>
            <button type="button" className="btn text" onClick={() => setStep(1)}>
              {t("action.back")}
            </button>
            <button type="button" className="btn primary" disabled={busy || !hasActions} onClick={() => void save()}>
              {busy ? t("action.saving") : existing ? t("filters.saveFilter") : t("filters.create")}
            </button>
          </>
        )
      }
    >
      {step === 1 ? (
        <div className="mset-form">
          {text("from", t("filters.fieldFrom"), t("filters.fieldFromPlaceholder"))}
          {text("to", t("filters.fieldTo"))}
          {text("subject", t("filters.fieldSubject"))}
          {text("has_words", t("filters.fieldHasWords"), t("filters.fieldHasWordsPlaceholder"))}
          {text("not_words", t("filters.fieldNotWords"))}
          <div className="mset-size">
            <span className="mset-size-label">{t("filters.size")}</span>
            <select className="mset-select" value={c.size_op ?? ""} onChange={(e) => setC({ ...c, size_op: (e.target.value || null) as FilterCriteria["size_op"] })} aria-label={t("filters.sizeAria")}>
              <option value="">{t("filters.sizeAny")}</option>
              <option value="larger">{t("filters.sizeLargerOpt")}</option>
              <option value="smaller">{t("filters.sizeSmallerOpt")}</option>
            </select>
            <input
              type="number"
              min="0"
              step="0.1"
              inputMode="decimal"
              value={sizeMb}
              disabled={!c.size_op}
              onChange={(e) => setSizeMb(e.target.value)}
              aria-label={t("filters.sizeMbAria")}
            />
            <span>MB</span>
          </div>
          <label className="mset-check">
            <input type="checkbox" checked={!!c.has_attachment} onChange={(e) => setC({ ...c, has_attachment: e.target.checked })} />
            <span>{t("filters.hasAttachment")}</span>
          </label>
          <FilterConditions value={conds} onChange={setConds} />
        </div>
      ) : (
        <div className="mset-form">
          {preview && (
            <p className="mset-note">
              {preview.count === 0
                ? t("filters.previewNone")
                : t("filters.previewSome", { count: preview.count, subject: preview.threads[0]?.subject || t("noSubject") })}
            </p>
          )}
          {check("archive", t("filters.actArchive"))}
          {check("mark_read", t("filters.actMarkRead"))}
          {check("star", t("filters.actStar"))}
          <div className="mset-inline">
            <label className="mset-check">
              <input type="checkbox" checked={!!a.label_id} onChange={(e) => setA({ ...a, label_id: e.target.checked ? labels[0]?.id ?? null : null })} disabled={!labels.length && !a.label_id} />
              <span>{t("filters.applyLabel")}</span>
            </label>
            <select
              className="mset-select"
              value={a.label_id ?? ""}
              onChange={(e) => (e.target.value === "__new" ? setNewLabel(true) : setA({ ...a, label_id: e.target.value || null }))}
              aria-label={t("filters.labelAria")}
            >
              <option value="">{t("filters.chooseLabel")}</option>
              {flattenTree(labelTree(labels)).map((n) => (
                <option key={n.label.id} value={n.label.id}>
                  {"  ".repeat(n.depth)}
                  {n.leaf}
                </option>
              ))}
              <option value="__new">{t("filters.newLabel")}</option>
            </select>
          </div>
          <div className="mset-inline">
            <label className="mset-check">
              <input type="checkbox" checked={!!a.forward_to} onChange={(e) => setA({ ...a, forward_to: e.target.checked ? verified[0]?.address ?? "" : null })} />
              <span>{t("filters.forwardTo")}</span>
            </label>
            {verified.length ? (
              <select className="mset-select" value={a.forward_to ?? ""} onChange={(e) => setA({ ...a, forward_to: e.target.value || null })} aria-label={t("filters.forwardAria")}>
                <option value="">{t("filters.chooseAddress")}</option>
                {verified.map((x) => (
                  <option key={x.id} value={x.address}>
                    {x.address}
                  </option>
                ))}
              </select>
            ) : (
              <input
                type="email"
                value={a.forward_to ?? ""}
                placeholder={t("filters.forwardPlaceholder")}
                onChange={(e) => setA({ ...a, forward_to: e.target.value })}
                aria-label={t("filters.forwardAria")}
              />
            )}
          </div>
          {a.forward_to !== undefined && a.forward_to !== null && (
            <p className="muted small mset-indent">{t("filters.forwardHint")}</p>
          )}
          {check("delete", t("filters.checkDelete"))}
          {check("never_spam", t("filters.checkNeverSpam"))}
          {check("important", t("filters.checkImportant"))}
          {check("stop", ft("filters.checkStop"))}
          {preview && preview.count > 0 && (
            <label className="mset-check mset-apply">
              <input type="checkbox" checked={applyExisting} onChange={(e) => setApplyExisting(e.target.checked)} />
              <span>
                {t(a.forward_to ? "filters.applyExistingForward" : "filters.applyExisting", { count: preview.count })}
              </span>
            </label>
          )}
        </div>
      )}
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
      {newLabel && (
        <LabelDialog
          labels={labels}
          onClose={() => setNewLabel(false)}
          onSaved={(l) => {
            setNewLabel(false);
            setA((x) => ({ ...x, label_id: l.id }));
            onLabelsChanged();
          }}
        />
      )}
    </Dialog>
  );
}

function BlockedSection() {
  const { data, error, loading, reload } = useApi(() => mbox.blocked(), []);
  const [addr, setAddr] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [unblocking, setUnblocking] = useState<Blocked | null>(null);
  const toast = useToast();
  const t = useT();
  const list = data?.blocked ?? [];

  const add = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!addr.trim()) return;
    setBusy(true);
    setErr(null);
    try {
      const r = await mbox.block(addr.trim(), true);
      toast(r.moved ? t("blocked.blockedMoved", { count: r.moved }) : t("blocked.blocked"));
      setAddr("");
      void reload();
    } catch (e2) {
      setErr(errMsg(e2, t("blocked.blockFailed")));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="mset-subsection">
      <h2>{t("blocked.title")}</h2>
      <p className="muted small">{t("blocked.lead")}</p>
      <form className="mset-add-row" onSubmit={(e) => void add(e)}>
        <input type="text" value={addr} onChange={(e) => setAddr(e.target.value)} placeholder={t("blocked.placeholder")} aria-label={t("blocked.inputAria")} />
        <button type="submit" className="btn outline" disabled={busy || !addr.trim()}>
          <Ban size={16} /> {t("blocked.block")}
        </button>
      </form>
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {loading && !data ? (
        <Loading />
      ) : list.length === 0 ? (
        <p className="muted small mset-empty-line">{t("blocked.empty")}</p>
      ) : (
        <ul className="mset-list" aria-label={t("blocked.listAria")}>
          {list.map((b) => (
            <li key={b.id} className="mset-list-row">
              <span className="mset-ellipsis">{b.address}</span>
              <button type="button" className="btn text small" onClick={() => setUnblocking(b)}>
                {t("blocked.unblock")}
              </button>
            </li>
          ))}
        </ul>
      )}
      {unblocking && (
        <ConfirmDialog
          title={t("blocked.unblock")}
          confirmLabel={t("blocked.unblock")}
          onClose={() => setUnblocking(null)}
          onConfirm={async () => {
            await mbox.unblock(unblocking.id);
            toast(t("blocked.unblocked", { address: unblocking.address }));
            void reload();
          }}
        >
          <p>{t("blocked.unblockConfirm", { address: unblocking.address })}</p>
        </ConfirmDialog>
      )}
    </div>
  );
}
